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
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket as StdUdpSocket};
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

/// Directed broadcast for the IPv4 interface the OS would use for normal
/// outbound traffic. On Windows this avoids `255.255.255.255` being swallowed
/// by Hyper-V/VPN/virtual adapters instead of the Wi-Fi interface.
fn default_route_directed_broadcast() -> Option<SocketAddr> {
    let socket = StdUdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    // UDP connect only selects a route/local address; it does not send data.
    socket.connect((Ipv4Addr::new(8, 8, 8, 8), 80)).ok()?;
    let SocketAddr::V4(local) = socket.local_addr().ok()? else {
        return None;
    };
    let octets = local.ip().octets();
    if octets[0] == 127 || octets[0] == 0 {
        return None;
    }
    Some(SocketAddr::V4(SocketAddrV4::new(
        Ipv4Addr::new(octets[0], octets[1], octets[2], 255),
        DISCOVERY_PORT,
    )))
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

    /// Run the lifecycle as a system loop until the process exits.
    ///
    /// Transitions: `Idle → Discovering → Connecting → Connected`, then stays
    /// connected with a 5s heartbeat. A clean `Goodbye`, a heartbeat/socket
    /// failure, a refused pairing, or a failed connect all fall back to
    /// `Discovering` and the loop re-probes — repeated non-clean attempts use
    /// the exponential backoff from [`backoff_delay`]. This is what keeps a
    /// phone link alive when a negotiation attempt is refused or a connection
    /// silently stalls: neither side treats "it didn't work this time" as
    /// terminal; both go back to discovery.
    pub async fn run(&mut self, event_tx: broadcast::Sender<Event>) {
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

        let mut attempt: u32 = 0;
        // Whether the previous phase reached `Connected`; decides which
        // transition we emit when steering back into `Discovering`.
        let mut prev_connected = false;

        loop {
            // Steer into `Discovering`, from the state the previous phase left.
            if prev_connected {
                self.transition(
                    &event_tx,
                    ConnectionState::Reconnecting,
                    ConnectionState::Discovering,
                )
                .await;
                prev_connected = false;
            } else if attempt == 0 {
                self.transition(
                    &event_tx,
                    ConnectionState::Idle,
                    ConnectionState::Discovering,
                )
                .await;
            } else {
                self.transition(
                    &event_tx,
                    ConnectionState::Connecting,
                    ConnectionState::Discovering,
                )
                .await;
            }

            // Back off before re-probing (except the very first pass). Any
            // non-clean return from connect/run_connected bumps `attempt`, so a
            // stubborn peer is re-probed with exponential backoff rather than
            // being hammered.
            if attempt > 0 {
                let delay = backoff_delay(attempt - 1);
                let _ = event_tx.send(Event::ReconnectAttempt {
                    attempt,
                    next_delay: delay,
                });
                tracing::info!(attempt, ?delay, "returning to discovery with backoff");
                tokio::time::sleep(delay).await;
            }

            let (requester, info) = match self.discover(&socket).await {
                Some(found) => found,
                // Unreachable in practice: `discover` probes until a reply
                // arrives. Kept for type-safety; re-probe if it ever fires.
                None => {
                    tracing::error!("discovery unexpectedly returned nothing; re-probing");
                    attempt += 1;
                    continue;
                }
            };
            self.transition(
                &event_tx,
                ConnectionState::Discovering,
                ConnectionState::Connecting,
            )
            .await;

            match self.connect(&event_tx, requester, info).await {
                ConnectOutcome::Connected(conn) => {
                    self.transition(
                        &event_tx,
                        ConnectionState::Connecting,
                        ConnectionState::Connected,
                    )
                    .await;

                    let cause = self.run_connected(&event_tx, conn).await;
                    match cause {
                        // Heartbeat timeout or socket error: reconnect with backoff.
                        DisconnectCause::Unexpected => {
                            self.transition(
                                &event_tx,
                                ConnectionState::Connected,
                                ConnectionState::Reconnecting,
                            )
                            .await;
                            attempt += 1;
                            prev_connected = true;
                        }
                        // Clean `Goodbye`: an intentional close, but still return
                        // to discovery so the link re-forms if the peer is back.
                        DisconnectCause::Clean => {
                            tracing::info!("clean goodbye; returning to discovery");
                            attempt = 0;
                            prev_connected = true;
                        }
                    }
                }
                // A refused pairing is not terminal: both peers fall back to
                // discovery and the desktop keeps probing (with backoff).
                ConnectOutcome::Rejected => {
                    tracing::warn!("pairing rejected; returning to discovery and re-probing");
                    attempt += 1;
                }
                ConnectOutcome::Failed => {
                    tracing::warn!("connect failed; returning to discovery and re-probing");
                    attempt += 1;
                }
            }
        }
    }

    /// Broadcast one discovery probe and wait up to `window` for a
    /// `DeviceInfo` reply. Returns the requester and parsed peer info on a
    /// valid reply, or `None` if the window elapses, the recv errors, or the
    /// datagram doesn't decode as a `DeviceInfo`. Shared by
    /// [`ConnectionManager::discover`] (unbounded) and
    /// [`ConnectionManager::discover_bounded`] (reconnection window) so the
    /// probe/reply handling lives in exactly one place.
    fn discover_targets() -> Vec<SocketAddr> {
        let mut targets = vec![SocketAddr::V4(SocketAddrV4::new(
            Ipv4Addr::BROADCAST,
            DISCOVERY_PORT,
        ))];
        if let Some(addr) = default_route_directed_broadcast() {
            targets.push(addr);
        }
        match std::env::var("ECHO_DISCOVER_PEERS") {
            Ok(s) => {
                for peer in s.split(',') {
                    let t = peer.trim();
                    if t.is_empty() {
                        continue;
                    }
                    match format!("{}:{DISCOVERY_PORT}", t).parse::<SocketAddr>() {
                        Ok(a) => targets.push(a),
                        Err(e) => {
                            tracing::warn!(
                                addr = ?t,
                                error = %e,
                                "ECHO_DISCOVER_PEERS entry ignored"
                            );
                        }
                    }
                }
            }
            Err(_) => {}
        }
        targets.sort_unstable();
        targets.dedup();
        tracing::info!(?targets, "discovery targets");
        targets
    }

    async fn probe_once(
        socket: &UdpSocket,
        targets: &[SocketAddr],
        window: Duration,
        local_fp: &[u8; 32],
    ) -> Option<(SocketAddr, PeerInfo)> {
        for target in targets {
            if let Err(e) = discovery::broadcast_discovery(socket, *target, local_fp).await {
                tracing::warn!(error = %e, "discovery probe failed");
            }
        }

        let mut buf = vec![0u8; 2048];
        match tokio::time::timeout(window, socket.recv_from(&mut buf)).await {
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
                    Some((
                        from,
                        PeerInfo {
                            device_id,
                            name,
                            tcp_port,
                        },
                    ))
                } else {
                    None
                }
            }
            Ok(Err(e)) => {
                tracing::warn!(error = %e, "discovery recv failed");
                None
            }
            Err(_) => None, // window elapsed while waiting
        }
    }

    /// Broadcast a discovery probe every 2s until a `DeviceInfo` reply arrives.
    async fn discover(&self, socket: &UdpSocket) -> Option<(SocketAddr, PeerInfo)> {
        let targets = Self::discover_targets();
        loop {
            if let Some(found) = Self::probe_once(
                socket,
                &targets,
                Duration::from_secs(2),
                &self.pairing.local_fp,
            )
            .await
            {
                return Some(found);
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
        // the meantime. A peer that connects but goes silent must not block the
        // manager forever: after a handshake timeout we return `Failed` so the
        // caller falls back to discovery instead of freezing.
        let handshake_deadline = Instant::now() + Duration::from_secs(10);
        loop {
            match tokio::time::timeout_at(handshake_deadline, events.recv()).await {
                Ok(Ok(Event::Connected { device_id })) => {
                    tracing::info!(%device_id, "peer Hello received; handshake complete");
                    return ConnectOutcome::Connected(conn);
                }
                Ok(Ok(Event::PingReceived)) => {
                    let _ = conn.send(Packet::Pong);
                }
                Ok(Ok(Event::PongReceived)) => {}
                Ok(Ok(Event::DeviceInfoReceived { .. })) => {}
                // StateChanged, ReconnectAttempt, and the pairing events are
                // emitted only around connect/pairing, never by a connection's
                // read loop — ignore any stale copies during the handshake.
                Ok(Ok(Event::StateChanged { .. }))
                | Ok(Ok(Event::ReconnectAttempt { .. }))
                | Ok(Ok(Event::PairingRequired { .. }))
                | Ok(Ok(Event::PairingConfirmed))
                | Ok(Ok(Event::PairingRejected))
                | Ok(Ok(Event::TrustedPeerKeyChanged { .. }))
                | Ok(Ok(Event::UntrustedPeerRejected { .. }))
                | Ok(Ok(Event::PairingModeOpened { .. }))
                | Ok(Ok(Event::PairingModeClosed)) => {}
                Ok(Ok(Event::ErrorReceived { message })) => {
                    tracing::warn!(%message, "received Error event");
                }
                Ok(Ok(Event::Disconnected { reason })) => {
                    tracing::warn!(%reason, "peer disconnected during handshake");
                    return ConnectOutcome::Failed;
                }
                Ok(Err(_)) => {
                    tracing::warn!("event stream closed during handshake");
                    return ConnectOutcome::Failed;
                }
                Err(_elapsed) => {
                    tracing::warn!("handshake timed out; peer did not complete Hello");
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
                    | Event::UntrustedPeerRejected { .. }
                    | Event::PairingModeOpened { .. }
                    | Event::PairingModeClosed => {}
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
