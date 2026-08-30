//! Connection lifecycle: discovery → connect → heartbeat → (re)connect.
//!
//! [`ConnectionManager`] composes the `discovery` module (Milestone 5) and
//! [`Connection`] (Milestones 2/3), and emits [`Event::StateChanged`] and
//! [`Event::ReconnectAttempt`] so subscribers can observe the lifecycle. A
//! clean `Goodbye` is terminal; anything else triggers reconnection with
//! exponential backoff and jitter (Milestone 7).

use crate::{discovery, Connection, ConnectionState, Event, DISCOVERY_PORT, GOODBYE_REASON};
use crate::trust::{self, GateDecision, PairingContext, PairingOutcome};
use protocol::Packet;
use rand::Rng;
use rustls::pki_types::ServerName;
use rustls::ClientConfig;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::{TcpStream, UdpSocket};
use tokio::sync::broadcast;
use tokio::time::Instant;
use uuid::Uuid;

/// Data learned about a peer from its `DeviceInfo` discovery reply.
struct PeerInfo {
    device_id: Uuid,
    name: String,
    tcp_port: u16,
}

/// Why the steady-state connected loop ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DisconnectCause {
    /// Peer sent `Goodbye`: terminal, must not reconnect.
    Clean,
    /// Heartbeat timeout or socket error: reconnect with backoff.
    Unexpected,
}

/// Result of one full connect attempt (TCP + TLS + trust gate).
enum ConnectOutcome {
    /// The connection is established and the manager may proceed to `run_connected`.
    Connected(Connection),
    /// Transport/TLS failure: M7 may retry with backoff.
    Failed,
    /// The human refused the pairing prompt: the attempt is terminal and must
    /// NOT be retried (a deliberate refusal, not an unexpected drop).
    Rejected,
}

/// Exponential backoff delay for a reconnect attempt:
/// `min(30s, 1s * 2^attempt)` with ±20% random jitter.
fn backoff_delay(attempt: u32) -> Duration {
    let exponent = attempt.min(30);
    let base_ms: u64 = (1000u64 << exponent).min(30_000);
    let jitter = 0.8 + rand::thread_rng().gen::<f64>() * 0.4; // [0.8, 1.2)
    Duration::from_millis((base_ms as f64 * jitter) as u64)
}

/// Owns the full connect lifecycle and reports transitions as events.
///
/// `tls` is the mutual-TLS client configuration (Milestone 12) every outbound
/// TCP connection is wrapped with before the Echo framing begins. Both peers
/// present certificates, so the manager always connects over TLS.
///
/// `pairing` carries the M13 trust gate ingredients: this device's own cert
/// fingerprint, the platform's [`TrustStore`](crate::trust::TrustStore), and
/// the [`PairingControl`](crate::trust::PairingControl) handle the application
/// layer uses to answer a first-connect prompt.
pub struct ConnectionManager {
    tls: Arc<ClientConfig>,
    pairing: PairingContext,
}

impl ConnectionManager {
    /// Create a manager that wraps every connection in mutual TLS using `config`
    /// and gates first connections on the M13 trust store.
    pub fn new(tls: Arc<ClientConfig>, pairing: PairingContext) -> Self {
        Self { tls, pairing }
    }

    /// Run the lifecycle until a terminal clean disconnect.
    ///
    /// Transitions: `Idle → Discovering → Connecting → Connected`, then stays
    /// connected with a 5s heartbeat. A clean `Goodbye` ends the loop;
    /// heartbeat timeouts and socket errors enter the reconnect loop
    /// (`Connected → Reconnecting → … → Connected`) with exponential backoff.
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

        let conn = match self.connect(&event_tx, requester, info).await {
            ConnectOutcome::Connected(conn) => conn,
            ConnectOutcome::Failed => {
                tracing::error!("failed to connect to the discovered device");
                return;
            }
            ConnectOutcome::Rejected => {
                tracing::warn!("pairing rejected by the user; connection attempt ended (not retried)");
                return;
            }
        };

        self.transition(
            &event_tx,
            ConnectionState::Connecting,
            ConnectionState::Connected,
        )
        .await;

        let mut cause = self.run_connected(&event_tx, conn).await;

        // An unexpected disconnect triggers reconnection with exponential
        // backoff; a clean `Goodbye` is terminal.
        while cause == DisconnectCause::Unexpected {
            self.transition(
                &event_tx,
                ConnectionState::Connected,
                ConnectionState::Reconnecting,
            )
            .await;

            let mut attempt: u32 = 0;
            loop {
                let delay = backoff_delay(attempt);
                let _ = event_tx.send(Event::ReconnectAttempt {
                    attempt,
                    next_delay: delay,
                });
                tracing::info!(attempt, ?delay, "reconnect attempt scheduled");

                tokio::time::sleep(delay).await;

                let Some((requester, info)) =
                    self.discover_bounded(&socket, Duration::from_secs(4)).await
                else {
                    attempt += 1;
                    continue;
                };

                match self.connect(&event_tx, requester, info).await {
                    ConnectOutcome::Connected(conn) => {
                        self.transition(
                            &event_tx,
                            ConnectionState::Reconnecting,
                            ConnectionState::Connecting,
                        )
                        .await;
                        tracing::info!("reconnecting to the device");
                        self.transition(
                            &event_tx,
                            ConnectionState::Connecting,
                            ConnectionState::Connected,
                        )
                        .await;
                        cause = self.run_connected(&event_tx, conn).await;
                    }
                    // A rejected pairing is a deliberate refusal: M7 must not
                    // back off and retry it.
                    ConnectOutcome::Rejected => {
                        tracing::warn!("pairing rejected while reconnecting; stopping (not retried)");
                        cause = DisconnectCause::Clean;
                        break;
                    }
                    ConnectOutcome::Failed => {
                        attempt += 1;
                        continue;
                    }
                }
                break;
            }
        }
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

    /// Probe for a `DeviceInfo` reply, bounded by `window`. Returns `None`
    /// once the window elapses (used during reconnection).
    async fn discover_bounded(
        &self,
        socket: &UdpSocket,
        window: Duration,
    ) -> Option<(SocketAddr, PeerInfo)> {
        let broadcast_addr: SocketAddr = format!("255.255.255.255:{DISCOVERY_PORT}")
            .parse()
            .expect("valid broadcast address");
        let mut buf = vec![0u8; 2048];
        let deadline = Instant::now() + window;

        loop {
            if let Err(e) = discovery::broadcast_discovery(socket, broadcast_addr).await {
                tracing::warn!(error = %e, "discovery broadcast failed");
            }

            let now = Instant::now();
            if now >= deadline {
                return None;
            }

            match tokio::time::timeout(deadline - now, socket.recv_from(&mut buf)).await {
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
                Err(_) => return None, // window elapsed while waiting
            }
        }
    }

    /// Open the TCP connection to the discovered device, wrap it in mutual TLS,
    /// run the M13 trust gate on the peer's cert fingerprint, and complete the
    /// `Hello` handshake.
    async fn connect(
        &mut self,
        event_tx: &broadcast::Sender<Event>,
        requester: SocketAddr,
        info: PeerInfo,
    ) -> ConnectOutcome {
        let peer_addr = SocketAddr::new(requester.ip(), info.tcp_port);
        let stream = match TcpStream::connect(peer_addr).await {
            Ok(s) => s,
            Err(e) => {
                tracing::error!(error = %e, %peer_addr, "TCP connect failed");
                return ConnectOutcome::Failed;
            }
        };

        // Milestone 12: wrap the raw TCP stream in mutual TLS before any Echo
        // framing bytes hit the wire. `server_name` is the peer's IP (rustls
        // supports IP SNI; the accept-any verifier ignores it anyway).
        let server_name = ServerName::try_from(requester.ip())
            .expect("ServerName is infallible from a concrete IpAddr");
        let tls_stream = match tokio_rustls::TlsConnector::from(self.tls.clone())
            .connect(server_name, stream)
            .await
        {
            Ok(s) => s,
            Err(e) => {
                tracing::error!(error = %e, %peer_addr, "TLS handshake failed");
                return ConnectOutcome::Failed;
            }
        };

        // Milestone 13: before any `Hello`, get the peer's cert fingerprint
        // from the completed TLS session and check the trust store. The
        // post-handshake session object is exposed through
        // `CommonState::peer_certificates()` (first cert → M11 fingerprint).
        let Some(peer_fp) = tls_stream
            .get_ref()
            .1
            .peer_certificates()
            .and_then(|certs| certs.first())
            .map(|der| crate::keys::cert_fingerprint(der.as_ref()))
        else {
            tracing::error!(%peer_addr, "peer presented no certificate; cannot establish trust");
            return ConnectOutcome::Failed;
        };

        // Milestone 13/14 trust gate. `peer_device_id` (the peer's stable UUID
        // from its discovery `DeviceInfo`) lets us tell an already-paired device
        // from a brand-new one, and (M14) detect when a *trusted* device
        // presents a different key than the one we persisted.
        let peer_device_id = info.device_id;
        let decision = trust::classify_peer(&self.pairing, &peer_fp, &peer_device_id);

        if decision != GateDecision::Trusted {
            let code = trust::pairing_code(&self.pairing.local_fp, &peer_fp);
            if let GateDecision::KeyChange { old_fingerprint: old } = decision {
                let _ = event_tx.send(Event::TrustedPeerKeyChanged {
                    device_id: peer_device_id,
                    old_fingerprint: old,
                    new_fingerprint: peer_fp,
                });
                tracing::error!(
                    device = %peer_device_id,
                    old = %crate::keys::fingerprint_hex(&old),
                    new = %crate::keys::fingerprint_hex(&peer_fp),
                    "trusted device presented a different key; re-approval required"
                );
            } else {
                tracing::warn!(
                    code = %code,
                    fingerprint = %crate::keys::fingerprint_hex(&peer_fp),
                    "peer not trusted; pairing required"
                );
                let _ = event_tx.send(Event::PairingRequired {
                    code,
                    peer_fingerprint: peer_fp,
                });
            }

            match trust::await_pairing(&self.pairing, &peer_fp, Some(peer_device_id), &info.name)
                .await
            {
                PairingOutcome::Confirmed => {
                    // `trust` replaces any entry for this device_id, so a
                    // key-change confirm atomically swaps the old fingerprint.
                    let _ = event_tx.send(Event::PairingConfirmed);
                    tracing::info!(
                        fingerprint = %crate::keys::fingerprint_hex(&peer_fp),
                        "pairing confirmed; proceeding to Hello"
                    );
                }
                // A deliberate refusal (button) or the 60s timeout both end the
                // attempt without M7 reconnection backoff.
                PairingOutcome::Rejected => {
                    let _ = event_tx.send(Event::PairingRejected);
                    tracing::warn!(
                        fingerprint = %crate::keys::fingerprint_hex(&peer_fp),
                        "pairing rejected; tearing connection down (no retry)"
                    );
                    return ConnectOutcome::Rejected;
                }
                PairingOutcome::TimedOut => {
                    let _ = event_tx.send(Event::UntrustedPeerRejected {
                        fingerprint: peer_fp,
                    });
                    tracing::warn!(
                        fingerprint = %crate::keys::fingerprint_hex(&peer_fp),
                        "pairing timed out after 60s; treating as a rejection (no retry)"
                    );
                    return ConnectOutcome::Rejected;
                }
            }
        }

        // Guard: we reach `Hello` only if the peer is already trusted, or a
        // fresh `PairingConfirmed` just trusted it in this same attempt.
        debug_assert!(
            self.pairing.is_trusted(&peer_fp),
            "no path to Hello without a trusted peer"
        );

        let conn = match Connection::from_stream(tls_stream).await {
            Ok(c) => c,
            Err(e) => {
                tracing::error!(error = %e, "failed to spawn Connection");
                return ConnectOutcome::Failed;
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
                    return ConnectOutcome::Connected(conn);
                }
                Ok(Event::PingReceived) => {
                    let _ = conn.send(Packet::Pong);
                }
                Ok(Event::PongReceived) => {}
                Ok(Event::DeviceInfoReceived { .. }) => {}
                // StateChanged, ReconnectAttempt, and the pairing events are
                // emitted only around connect/pairing, never by a connection's
                // read loop — ignore any stale copies during the handshake.
                Ok(Event::StateChanged { .. })
                | Ok(Event::ReconnectAttempt { .. })
                | Ok(Event::PairingRequired { .. })
                | Ok(Event::PairingConfirmed)
                | Ok(Event::PairingRejected)
                | Ok(Event::TrustedPeerKeyChanged { .. })
                | Ok(Event::UntrustedPeerRejected { .. }) => {}
                Ok(Event::ErrorReceived { message }) => {
                    tracing::warn!(%message, "received Error event");
                }
                Ok(Event::Disconnected { reason }) => {
                    tracing::warn!(%reason, "peer disconnected during handshake");
                    return ConnectOutcome::Failed;
                }
                Err(_) => {
                    tracing::warn!("event stream closed during handshake");
                    return ConnectOutcome::Failed;
                }
            }
        }
    }

    /// Steady-state: heartbeat `Ping` every 5s, answer inbound `Ping`s, and
    /// end when the peer is gone. A clean `Goodbye` returns `Clean` (terminal);
    /// heartbeat timeouts and socket errors return `Unexpected` so the caller
    /// can start the reconnection loop.
    async fn run_connected(
        &mut self,
        event_tx: &broadcast::Sender<Event>,
        conn: Connection,
    ) -> DisconnectCause {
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
        // Any inbound Pong/Ping proves the peer is alive; if 10s pass with no
        // such proof (heartbeat timeout), the connection is deemed dead.
        let mut last_alive = Instant::now();

        let cause = loop {
            let deadline = last_alive + Duration::from_secs(10);
            match tokio::time::timeout_at(deadline, events.recv()).await {
                Err(_elapsed) => {
                    tracing::warn!("heartbeat timeout: no Pong within 10s");
                    break DisconnectCause::Unexpected;
                }
                Ok(Err(_)) => {
                    tracing::warn!("event stream closed");
                    break DisconnectCause::Unexpected;
                }
                Ok(Ok(event)) => match event {
                    Event::PingReceived => {
                        tracing::info!("received Ping; replying Pong");
                        let _ = conn.send(Packet::Pong);
                        last_alive = Instant::now();
                    }
                    Event::PongReceived => {
                        tracing::info!("heartbeat pong received");
                        last_alive = Instant::now();
                    }
                    // StateChanged is emitted only by the manager's own event
                    // channel, never by a connection's read loop. The pairing
                    // events are likewise emitted only around connect/pairing;
                    // ignore any late copies during steady state.
                    Event::StateChanged { .. }
                    | Event::ReconnectAttempt { .. }
                    | Event::PairingRequired { .. }
                    | Event::PairingConfirmed
                    | Event::PairingRejected
                    | Event::TrustedPeerKeyChanged { .. }
                    | Event::UntrustedPeerRejected { .. } => {}
                    Event::DeviceInfoReceived {
                        device_id,
                        name,
                        platform,
                        capabilities,
                    } => {
                        tracing::info!(%device_id, %name, ?platform, ?capabilities, "received DeviceInfo");
                    }
                    Event::ErrorReceived { message } => {
                        tracing::warn!(%message, "received Error event");
                    }
                    Event::Connected { device_id } => {
                        tracing::info!(%device_id, "peer (re)connected");
                    }
                    Event::Disconnected { reason } => {
                        tracing::info!(%reason, "disconnected");
                        if reason == GOODBYE_REASON {
                            self.transition(
                                event_tx,
                                ConnectionState::Connected,
                                ConnectionState::Disconnected(reason),
                            )
                            .await;
                            break DisconnectCause::Clean;
                        }
                        break DisconnectCause::Unexpected;
                    }
                },
            }
        };

        heartbeat.abort();
        cause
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
