//! Echo transport layer — the actor that owns the socket.
//!
//! Milestone 2 scope: a [`Connection`] actor that owns a `TcpStream`, spawns
//! dedicated read/write tasks, and exposes `send` / `recv` so callers drive a
//! manual handshake over loopback TCP. Packets are logged by variant name as
//! they arrive; the Packet → Event translation lands in Milestone 3.

use std::sync::Arc;

use protocol::Packet;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::sync::{mpsc, RwLock};

/// Observable state of a [`Connection`].
///
/// `Discovering` and `Reconnecting` join in later milestones; adding unused
/// states invites unused-transition bugs, so they are deliberately absent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectionState {
    Idle,
    Connecting,
    Connected,
    Disconnected(String),
}

/// An actor that owns one [`TcpStream`] and pumps [`Packet`]s over it.
///
/// `from_stream` splits the socket, spawns a read task and a write task, and
/// returns `Self`. Outbound packets go through [`Connection::send`]; inbound
/// packets are surfaced one at a time through [`Connection::recv`].
pub struct Connection {
    outgoing: mpsc::UnboundedSender<Packet>,
    incoming: mpsc::UnboundedReceiver<Packet>,
    state: Arc<RwLock<ConnectionState>>,
}

impl Connection {
    /// Wrap a connected stream and spawn its read/write tasks.
    ///
    /// The shared state is set to [`ConnectionState::Connected`] as soon as
    /// both tasks have been spawned.
    pub async fn from_stream(stream: tokio::net::TcpStream) -> std::io::Result<Self> {
        let (read_half, write_half) = stream.into_split();
        let (outgoing_tx, outgoing_rx) = mpsc::unbounded_channel::<Packet>();
        let (incoming_tx, incoming_rx) = mpsc::unbounded_channel::<Packet>();
        let state = Arc::new(RwLock::new(ConnectionState::Idle));

        tokio::spawn(read_loop(read_half, incoming_tx, state.clone()));
        tokio::spawn(write_loop(write_half, outgoing_rx, state.clone()));
        set_state(&state, ConnectionState::Connected).await;

        Ok(Connection {
            outgoing: outgoing_tx,
            incoming: incoming_rx,
            state,
        })
    }

    /// Queue a packet to be written to the socket.
    ///
    /// Returns the packet back on error (e.g. the write task already
    /// terminated and drained the channel).
    pub fn send(&self, packet: Packet) -> Result<(), Packet> {
        self.outgoing.send(packet).map_err(|err| err.0)
    }

    /// Wait for the next packet decoded from the socket.
    ///
    /// Returns `None` once the peer has closed the connection cleanly or the
    /// read task has terminated.
    pub async fn recv(&mut self) -> Option<Packet> {
        self.incoming.recv().await
    }

    /// Snapshot of the current connection state.
    pub async fn state(&self) -> ConnectionState {
        self.state.read().await.clone()
    }
}

async fn set_state(state: &Arc<RwLock<ConnectionState>>, to: ConnectionState) {
    let mut guard = state.write().await;
    *guard = to;
    tracing::debug!(new_state = ?*guard, "connection state changed");
}

/// Read one frame from the socket and decode it.
///
/// `Ok(None)` means a clean close at a frame boundary. A mid-frame EOF is a
/// truncation error, not a clean close.
async fn read_frame(read_half: &mut OwnedReadHalf) -> std::io::Result<Option<Packet>> {
    let mut len_buf = [0u8; 4];
    match read_half.read_exact(&mut len_buf).await {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }

    let declared = u32::from_le_bytes(len_buf);
    if declared > protocol::MAX_FRAME_SIZE {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "peer declared a frame larger than MAX_FRAME_SIZE",
        ));
    }

    let mut content = vec![0u8; declared as usize];
    if let Err(e) = read_half.read_exact(&mut content).await {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("truncated frame body: {e}"),
        ));
    }

    let mut frame = Vec::with_capacity(4 + declared as usize);
    frame.extend_from_slice(&len_buf);
    frame.extend_from_slice(&content);

    protocol::decode_frame(&frame)
        .map(Some)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()))
}

/// Read loop: decode frames, log the variant name, and hand each packet to the
/// consumer. Any fatal read condition transitions state and ends the task.
async fn read_loop(
    mut read_half: OwnedReadHalf,
    incoming: mpsc::UnboundedSender<Packet>,
    state: Arc<RwLock<ConnectionState>>,
) {
    loop {
        match read_frame(&mut read_half).await {
            Ok(Some(packet)) => {
                tracing::info!(packet_type = packet_name(&packet), "received packet");
                if incoming.send(packet).is_err() {
                    set_state(
                        &state,
                        ConnectionState::Disconnected("consumer dropped".to_string()),
                    )
                    .await;
                    break;
                }
            }
            Ok(None) => {
                tracing::info!("peer closed the connection");
                set_state(
                    &state,
                    ConnectionState::Disconnected("connection closed by peer".to_string()),
                )
                .await;
                break;
            }
            Err(e) => {
                tracing::warn!(error = %e, "read loop failed");
                set_state(&state, ConnectionState::Disconnected(e.to_string())).await;
                break;
            }
        }
    }
}

/// Write loop: encode queued packets and write them to the socket in order.
async fn write_loop(
    mut write_half: OwnedWriteHalf,
    mut outgoing: mpsc::UnboundedReceiver<Packet>,
    state: Arc<RwLock<ConnectionState>>,
) {
    while let Some(packet) = outgoing.recv().await {
        let frame = protocol::encode_frame(&packet);
        if let Err(e) = write_half.write_all(&frame).await {
            tracing::warn!(error = %e, "write loop failed");
            set_state(&state, ConnectionState::Disconnected(e.to_string())).await;
            break;
        }
    }
}

/// Stable, scannable packet type names used in logs.
fn packet_name(packet: &Packet) -> &'static str {
    match packet {
        Packet::Hello => "Hello",
        Packet::Goodbye => "Goodbye",
        Packet::Ping => "Ping",
        Packet::Pong => "Pong",
        Packet::DeviceInfo { .. } => "DeviceInfo",
        Packet::Error { .. } => "Error",
    }
}
