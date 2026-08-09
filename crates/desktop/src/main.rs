mod identity;

use identity::FileIdentityStore;
use protocol::{Capabilities, Packet, Platform, PROTOCOL_VERSION};
use std::path::PathBuf;
use tokio::io::AsyncBufReadExt;
use tracing_subscriber::EnvFilter;
use transport::{
    discovery, manager::ConnectionManager, Connection, Event, IdentityStore, DISCOVERY_PORT,
    TCP_PORT,
};

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    // Stable device identity (Milestone 4): same UUID across restarts, so
    // `DeviceInfo` advertisements identify this device consistently.
    let identity = FileIdentityStore::new(PathBuf::from("echo_device_id"));
    let device_id = identity.get_or_create_device_id();
    tracing::info!(%device_id, "device id loaded");

    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("--simulate-phone") => simulate_phone(&identity).await,
        Some("--help") | Some("-h") => {
            println!("usage: desktop [--simulate-phone]");
            println!("  default: unified lifecycle mode (discover -> connect -> heartbeat)");
        }
        // Unified lifecycle mode (Milestone 6): anything else drives the
        // ConnectionManager through discovery, connect, heartbeat, and the
        // clean-disconnect path.
        _ => run_manager().await,
    }
}

/// Unified desktop mode: drive the [`ConnectionManager`], log every event it
/// emits, and finish when the lifecycle reaches a terminal state.
async fn run_manager() {
    let (event_tx, _) = tokio::sync::broadcast::channel::<Event>(32);
    let mut events = event_tx.subscribe();
    let mut manager = ConnectionManager::new();

    let mut run_task = tokio::spawn(async move { manager.run(event_tx).await });

    loop {
        tokio::select! {
            _ = &mut run_task => {
                tracing::info!("connection manager finished; press Ctrl-C to exit");
                break;
            }
            res = events.recv() => match res {
                Ok(event) => log_event(&event),
                Err(_) => {
                    tracing::warn!("event stream closed");
                    break;
                }
            },
        }
    }
    wait_for_ctrl_c().await;
}

fn log_event(event: &Event) {
    match event {
        Event::StateChanged { from, to } => tracing::info!(?from, ?to, "state change"),
        Event::Connected { device_id } => tracing::info!(%device_id, "connected"),
        Event::Disconnected { reason } => tracing::info!(%reason, "disconnected"),
        Event::PingReceived => tracing::info!("ping received"),
        Event::PongReceived => tracing::info!("pong received"),
        Event::DeviceInfoReceived {
            device_id,
            name,
            platform,
            capabilities,
        } => tracing::info!(%device_id, %name, ?platform, ?capabilities, "device info received"),
        Event::ErrorReceived { message } => tracing::warn!(%message, "error event"),
        Event::ReconnectAttempt {
            attempt,
            next_delay,
        } => tracing::info!(attempt, next_delay = ?next_delay, "reconnect attempt scheduled"),
    }
}

/// Stand-in for a phone (Milestone 6): answers UDP discovery, accepts the TCP
/// connection from the manager, runs the Hello/Pong side of the handshake, and
/// sends a clean `Goodbye` when a line arrives on stdin.
async fn simulate_phone(identity: &dyn IdentityStore) {
    let udp = tokio::net::UdpSocket::bind(("0.0.0.0", DISCOVERY_PORT))
        .await
        .expect("failed to bind discovery port");
    let tcp_listener = tokio::net::TcpListener::bind(("0.0.0.0", TCP_PORT))
        .await
        .expect("failed to bind TCP port");
    tracing::info!(
        "simulated phone ready (discovery udp {DISCOVERY_PORT}, tcp {TCP_PORT}); stdin line = clean shutdown"
    );

    // Clean-shutdown trigger: any non-empty stdin line sends `Goodbye`.
    let (shutdown_tx, mut shutdown_rx) = tokio::sync::mpsc::unbounded_channel::<()>();
    // Keep one sender alive here so stdin EOF (channel close) can never be
    // mistaken for a shutdown request.
    let _keep_alive = shutdown_tx.clone();
    tokio::spawn(async move {
        let mut reader = tokio::io::BufReader::new(tokio::io::stdin());
        loop {
            let mut line = String::new();
            match reader.read_line(&mut line).await {
                Ok(0) => return, // stdin EOF: never triggered
                Ok(_) if line.trim().is_empty() => continue,
                Ok(_) => {
                    let _ = shutdown_tx.send(());
                    return;
                }
                Err(_) => return,
            }
        }
    });

    let mut buf = vec![0u8; 1024];
    loop {
        tokio::select! {
            res = udp.recv_from(&mut buf) => {
                let (n, requester) = res.expect("udp recv failed");
                if buf[..n] == *discovery::DISCOVERY_MAGIC {
                    tracing::info!(%requester, "received discovery request");
                    let device_info = Packet::DeviceInfo {
                        device_id: identity.get_or_create_device_id(),
                        name: "Simulated Phone".to_string(),
                        platform: Platform::Android,
                        protocol_version: PROTOCOL_VERSION,
                        tcp_port: TCP_PORT,
                        capabilities: Capabilities::CLIPBOARD | Capabilities::NOTIFICATIONS,
                    };
                    match discovery::send_device_info(&udp, requester, &device_info).await {
                        Ok(()) => tracing::info!("sent DeviceInfo reply"),
                        Err(e) => tracing::warn!(error = %e, "failed to send DeviceInfo reply"),
                    }
                }
            }
            res = tcp_listener.accept() => {
                let (stream, peer) = res.expect("tcp accept failed");
                tracing::info!(%peer, "accepted TCP connection");
                handle_phone_connection(stream, &mut shutdown_rx).await;
            }
        }
    }
}

/// Serve one manager-initiated TCP connection from the phone side.
async fn handle_phone_connection(
    stream: tokio::net::TcpStream,
    shutdown_rx: &mut tokio::sync::mpsc::UnboundedReceiver<()>,
) {
    let conn = Connection::from_stream(stream)
        .await
        .expect("spawning Connection failed");
    let mut events = conn.subscribe();
    let _ = conn.send(Packet::Hello);
    tracing::info!("sent Hello; awaiting manager handshake and heartbeats");

    loop {
        tokio::select! {
            shutdown = shutdown_rx.recv() => {
                if shutdown.is_some() {
                    tracing::info!("clean shutdown requested; sending Goodbye");
                    let _ = conn.send(Packet::Goodbye);
                }
                return;
            }
            res = events.recv() => match res {
                Ok(Event::Connected { device_id }) => {
                    tracing::info!(%device_id, "manager handshake complete");
                }
                Ok(Event::PingReceived) => {
                    tracing::info!("received Ping; replying Pong");
                    let _ = conn.send(Packet::Pong);
                }
                Ok(Event::PongReceived) => tracing::info!("received Pong"),
                // StateChanged/ReconnectAttempt are emitted only by the
                // manager's own event channel, never by a connection's loop.
                Ok(Event::StateChanged { .. }) | Ok(Event::ReconnectAttempt { .. }) => {}
                Ok(Event::DeviceInfoReceived { device_id, name, .. }) => {
                    tracing::info!(%device_id, %name, "received DeviceInfo");
                }
                Ok(Event::ErrorReceived { message }) => {
                    tracing::warn!(%message, "received Error event");
                }
                Ok(Event::Disconnected { reason }) => {
                    tracing::info!(%reason, "manager disconnected");
                    return;
                }
                Err(_) => {
                    tracing::warn!("event stream closed");
                    return;
                }
            },
        }
    }
}

async fn wait_for_ctrl_c() {
    match tokio::signal::ctrl_c().await {
        Ok(()) => tracing::info!("Ctrl-C received; exiting cleanly"),
        Err(e) => tracing::warn!(error = %e, "failed to wait for Ctrl-C"),
    }
}
