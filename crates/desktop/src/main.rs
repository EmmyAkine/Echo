mod identity;

use identity::FileIdentityStore;
use protocol::Packet;
use std::path::PathBuf;
use tracing_subscriber::EnvFilter;
use transport::{Connection, Event, IdentityStore};

/// Loopback address the desktop binds and dials for Milestone 2.
const TCP_ADDR: &str = "127.0.0.1:7420";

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

    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("--listen") => listen().await,
        Some("--connect") => connect().await,
        _ => {
            eprintln!("usage: desktop --listen | --connect");
            std::process::exit(2);
        }
    }
}

async fn listen() {
    let listener = tokio::net::TcpListener::bind(TCP_ADDR)
        .await
        .unwrap_or_else(|e| panic!("failed to bind {TCP_ADDR}: {e}"));
    tracing::info!(addr = TCP_ADDR, "listening");

    let (stream, peer) = listener.accept().await.expect("accept failed");
    tracing::info!(%peer, "accepted one connection");

    let conn = Connection::from_stream(stream)
        .await
        .expect("spawning Connection failed");
    let mut events = conn.subscribe();
    tracing::info!(state = ?conn.state().await, "connection ready");

    // Event-driven since Milestone 3: no branch below inspects a raw
    // `protocol::Packet`; every network reaction happens on an `Event`.
    loop {
        match events.recv().await {
            Ok(Event::Connected { device_id }) => {
                tracing::info!(%device_id, "peer connected; replying Hello");
                let _ = conn.send(Packet::Hello);
            }
            Ok(Event::PingReceived) => {
                tracing::info!("received Ping; replying Pong");
                let _ = conn.send(Packet::Pong);
            }
            Ok(Event::PongReceived) => tracing::info!("received Pong"),
            Ok(Event::DeviceInfoReceived {
                device_id,
                name,
                platform,
                capabilities,
            }) => {
                tracing::info!(%device_id, %name, ?platform, ?capabilities, "received DeviceInfo");
            }
            Ok(Event::ErrorReceived { message }) => {
                tracing::warn!(%message, "received Error event")
            }
            Ok(Event::Disconnected { reason }) => {
                tracing::info!(%reason, "disconnected; closing");
                break;
            }
            Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                tracing::warn!(skipped, "event lag; skipping missed events");
            }
            Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                tracing::warn!("event stream closed");
                break;
            }
        }
    }

    tracing::info!("listen loop ended; press Ctrl-C to exit");
    wait_for_ctrl_c().await;
}

async fn connect() {
    let stream = tokio::net::TcpStream::connect(TCP_ADDR)
        .await
        .expect("connect failed");
    let conn = Connection::from_stream(stream)
        .await
        .expect("spawning Connection failed");
    let mut events = conn.subscribe();
    tracing::info!(state = ?conn.state().await, "connection ready");

    tracing::info!("sending Hello then Ping");
    let _ = conn.send(Packet::Hello);
    let _ = conn.send(Packet::Ping);

    loop {
        match events.recv().await {
            Ok(Event::PongReceived) => {
                tracing::info!("Pong received — Ping/Pong round trip complete");
                break;
            }
            Ok(Event::Connected { device_id }) => tracing::info!(%device_id, "peer connected"),
            Ok(Event::PingReceived) => tracing::info!("received Ping"),
            Ok(Event::DeviceInfoReceived {
                device_id,
                name,
                platform,
                capabilities,
            }) => {
                tracing::info!(%device_id, %name, ?platform, ?capabilities, "received DeviceInfo");
            }
            Ok(Event::ErrorReceived { message }) => {
                tracing::warn!(%message, "received Error event")
            }
            Ok(Event::Disconnected { reason }) => {
                tracing::info!(%reason, "disconnected");
                break;
            }
            Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                tracing::warn!(skipped, "event lag; skipping missed events");
            }
            Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                tracing::warn!("event stream closed");
                break;
            }
        }
    }

    tracing::info!("connect loop ended; press Ctrl-C to exit");
    wait_for_ctrl_c().await;
}

async fn wait_for_ctrl_c() {
    match tokio::signal::ctrl_c().await {
        Ok(()) => tracing::info!("Ctrl-C received; exiting cleanly"),
        Err(e) => tracing::warn!(error = %e, "failed to wait for Ctrl-C"),
    }
}
