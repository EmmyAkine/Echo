use protocol::Packet;
use tracing_subscriber::EnvFilter;
use transport::Connection;

/// Loopback address the desktop binds and dials for Milestone 2.
const TCP_ADDR: &str = "127.0.0.1:7420";

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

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

    let mut conn = Connection::from_stream(stream)
        .await
        .expect("spawning Connection failed");
    tracing::info!(state = ?conn.state().await, "connection ready");

    // Manual send-on-receive logic. The event layer (Milestone 3) replaces
    // this direct packet matching.
    while let Some(packet) = conn.recv().await {
        match packet {
            Packet::Hello => {
                tracing::info!("received Hello; replying Hello");
                if let Err(rejected) = conn.send(Packet::Hello) {
                    tracing::warn!(?rejected, "failed to send Hello");
                }
            }
            Packet::Ping => {
                tracing::info!("received Ping; replying Pong");
                if let Err(rejected) = conn.send(Packet::Pong) {
                    tracing::warn!(?rejected, "failed to send Pong");
                }
            }
            Packet::Pong => tracing::info!("received Pong"),
            Packet::DeviceInfo {
                device_id,
                name,
                platform,
                ..
            } => {
                tracing::info!(%device_id, %name, ?platform, "received DeviceInfo");
            }
            Packet::Error { message } => tracing::warn!(%message, "received Error packet"),
            Packet::Goodbye => {
                tracing::info!("received Goodbye; closing");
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
    let mut conn = Connection::from_stream(stream)
        .await
        .expect("spawning Connection failed");
    tracing::info!(state = ?conn.state().await, "connection ready");

    tracing::info!("sending Hello then Ping");
    if let Err(rejected) = conn.send(Packet::Hello) {
        tracing::warn!(?rejected, "failed to send Hello");
    }
    if let Err(rejected) = conn.send(Packet::Ping) {
        tracing::warn!(?rejected, "failed to send Ping");
    }

    while let Some(packet) = conn.recv().await {
        match packet {
            Packet::Pong => {
                tracing::info!("Pong received — Ping/Pong round trip complete");
                break;
            }
            Packet::Hello => tracing::info!("received Hello"),
            Packet::Ping => tracing::info!("received Ping"),
            Packet::DeviceInfo {
                device_id,
                name,
                platform,
                ..
            } => {
                tracing::info!(%device_id, %name, ?platform, "received DeviceInfo");
            }
            Packet::Error { message } => tracing::warn!(%message, "received Error packet"),
            Packet::Goodbye => {
                tracing::info!("received Goodbye; closing");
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
