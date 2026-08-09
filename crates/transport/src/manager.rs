//! Connection lifecycle: discovery → connect → heartbeat → disconnect.
//!
//! [`ConnectionManager`] composes the `discovery` module (Milestone 5) and
//! [`Connection`] (Milestones 2/3), and emits [`Event::StateChanged`]
//! transitions so subscribers can react to lifecycle changes. Reconnection
//! with backoff arrives in Milestone 7.

use crate::{discovery, Connection, ConnectionState, Event, DISCOVERY_PORT};
use protocol::Packet;
use std::net::SocketAddr;
use std::time::Duration;
use tokio::net::{TcpStream, UdpSocket};
use tokio::sync::broadcast;
use uuid::Uuid;

/// Data learned about a peer from its `DeviceInfo` discovery reply.
struct PeerInfo {
    device_id: Uuid,
    name: String,
    tcp_port: u16,
}

/// Owns the full connect lifecycle and reports transitions as events.
pub struct ConnectionManager;

impl Default for ConnectionManager {
    fn default() -> Self {
        Self::new()
    }
}

impl ConnectionManager {
    /// Create an empty manager. State lives across a single `run` call.
    pub fn new() -> Self {
        Self
    }

    /// Run the lifecycle to a terminal disconnected state.
    ///
    /// Transitions: `Idle → Discovering → Connecting → Connected`, then stays
    /// connected with a 5s heartbeat until a clean `Goodbye` disconnect ends
    /// the loop (timeout-driven reconnection lands in Milestone 7).
    pub async fn run(&mut self, event_tx: broadcast::Sender<Event>) {
        self.transition(
            &event_tx,
            ConnectionState::Idle,
            ConnectionState::Discovering,
        )
        .await;

        let socket = match UdpSocket::bind(("0.0.0.0", 0)).await {
            Ok(s) => s,
            Err(e) => {
                tracing::error!(error = %e, "failed to bind discovery socket");
                return;
            }
        };
        if let Err(e) = socket.set_broadcast(true) {
            tracing::error!(error = %e, "failed to enable broadcast on discovery socket");
            return;
        }

        let (requester, info) = match self.discover(&socket).await {
            Some(found) => found,
            None => {
                tracing::error!("discovery returned nothing");
                return;
            }
        };

        self.transition(
            &event_tx,
            ConnectionState::Discovering,
            ConnectionState::Connecting,
        )
        .await;

        let conn = match self.connect(requester, info).await {
            Some(conn) => conn,
            None => {
                tracing::error!("failed to connect to the discovered device");
                return;
            }
        };

        self.transition(
            &event_tx,
            ConnectionState::Connecting,
            ConnectionState::Connected,
        )
        .await;

        self.run_connected(&event_tx, conn).await;
    }

    /// Broadcast a discovery probe every 2s until a `DeviceInfo` reply arrives.
    async fn discover(&self, socket: &UdpSocket) -> Option<(SocketAddr, PeerInfo)> {
        let broadcast_addr: SocketAddr = format!("255.255.255.255:{DISCOVERY_PORT}")
            .parse()
            .expect("valid broadcast address");
        let mut buf = vec![0u8; 2048];

        loop {
            if let Err(e) = discovery::broadcast_discovery(socket, broadcast_addr).await {
                tracing::warn!(error = %e, "discovery broadcast failed");
            }

            match tokio::time::timeout(Duration::from_secs(2), socket.recv_from(&mut buf)).await {
                Ok(Ok((n, from))) => {
                    if let Ok(Packet::DeviceInfo {
                        device_id,
                        name,
                        platform,
                        protocol_version,
                        tcp_port,
                        capabilities,
                    }) = protocol::decode_frame(&buf[..n])
                    {
                        tracing::info!(
                            %device_id,
                            %name,
                            ?platform,
                            %protocol_version,
                            %tcp_port,
                            ?capabilities,
                            "discovered device"
                        );
                        return Some((
                            from,
                            PeerInfo {
                                device_id,
                                name,
                                tcp_port,
                            },
                        ));
                    }
                }
                Ok(Err(e)) => tracing::warn!(error = %e, "discovery recv failed"),
                Err(_) => {} // timeout; probe again
            }
        }
    }

    /// Open the TCP connection to the discovered device and complete the
    /// `Hello` handshake.
    async fn connect(&self, requester: SocketAddr, info: PeerInfo) -> Option<Connection> {
        let peer_addr = SocketAddr::new(requester.ip(), info.tcp_port);
        let stream = match TcpStream::connect(peer_addr).await {
            Ok(s) => s,
            Err(e) => {
                tracing::error!(error = %e, %peer_addr, "TCP connect failed");
                return None;
            }
        };
        let conn = match Connection::from_stream(stream).await {
            Ok(c) => c,
            Err(e) => {
                tracing::error!(error = %e, "failed to spawn Connection");
                return None;
            }
        };
        let mut events = conn.subscribe();
        tracing::info!(
            peer = %info.name,
            peer_device = %info.device_id,
            %peer_addr,
            "connected; sending Hello"
        );
        let _ = conn.send(Packet::Hello);

        // Await the peer's Hello (→ Event::Connected), answering any Ping in
        // the meantime.
        loop {
            match events.recv().await {
                Ok(Event::Connected { device_id }) => {
                    tracing::info!(%device_id, "peer Hello received; handshake complete");
                    return Some(conn);
                }
                Ok(Event::PingReceived) => {
                    let _ = conn.send(Packet::Pong);
                }
                Ok(Event::PongReceived) => {}
                Ok(Event::DeviceInfoReceived { .. }) => {}
                // StateChanged is emitted only by the manager's own event
                // channel, never by a connection's read loop.
                Ok(Event::StateChanged { .. }) => {}
                Ok(Event::ErrorReceived { message }) => {
                    tracing::warn!(%message, "received Error event");
                }
                Ok(Event::Disconnected { reason }) => {
                    tracing::warn!(%reason, "peer disconnected during handshake");
                    return None;
                }
                Err(_) => {
                    tracing::warn!("event stream closed during handshake");
                    return None;
                }
            }
        }
    }

    /// Steady-state: heartbeat `Ping` every 5s, answer inbound `Ping`s, and
    /// terminate on a clean `Goodbye` disconnect.
    async fn run_connected(&mut self, event_tx: &broadcast::Sender<Event>, conn: Connection) {
        let sender = conn.outgoing_sender();
        let heartbeat = tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(5)).await;
                if sender.send(Packet::Ping).is_err() {
                    tracing::info!("heartbeat stopped (connection closed)");
                    break;
                }
                tracing::info!("heartbeat: sent Ping");
            }
        });

        let mut events = conn.subscribe();
        loop {
            match events.recv().await {
                Ok(Event::PingReceived) => {
                    tracing::info!("received Ping; replying Pong");
                    let _ = conn.send(Packet::Pong);
                }
                Ok(Event::PongReceived) => tracing::info!("heartbeat pong received"),
                // StateChanged is emitted only by the manager's own event
                // channel, never by a connection's read loop.
                Ok(Event::StateChanged { .. }) => {}
                Ok(Event::DeviceInfoReceived {
                    device_id,
                    name,
                    platform,
                    capabilities,
                }) => {
                    tracing::info!(%device_id, %name, ?platform, ?capabilities, "received DeviceInfo");
                }
                Ok(Event::ErrorReceived { message }) => {
                    tracing::warn!(%message, "received Error event");
                }
                Ok(Event::Connected { device_id }) => {
                    tracing::info!(%device_id, "peer (re)connected");
                }
                Ok(Event::Disconnected { reason }) => {
                    tracing::info!(%reason, "disconnected");
                    self.transition(
                        event_tx,
                        ConnectionState::Connected,
                        ConnectionState::Disconnected(reason.clone()),
                    )
                    .await;
                    break;
                }
                Err(_) => {
                    tracing::warn!("event stream closed");
                    break;
                }
            }
        }
        heartbeat.abort();
    }

    async fn transition(
        &self,
        event_tx: &broadcast::Sender<Event>,
        from: ConnectionState,
        to: ConnectionState,
    ) {
        let _ = event_tx.send(Event::StateChanged { from, to });
    }
}
