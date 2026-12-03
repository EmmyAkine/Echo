//! Echo transport layer — the actor that owns the socket.
//!
//! Milestone 3 introduces the event architecture seam: [`Connection`]
//! translates every received [`Packet`] into an [`Event`] and fans it out over
//! a broadcast channel. Application code consumes `Event`s, never raw packets.

use std::sync::Arc;

use protocol::Packet;
use tokio::io::{split, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadHalf, WriteHalf};
use tokio::sync::{broadcast, mpsc, RwLock};
use uuid::Uuid;

pub mod discovery;
pub mod keys;
pub mod manager;
pub mod pairing_mode;
pub mod phone;
pub mod tls;
pub mod trust;

/// TCP port used for Echo connections (advertised in `DeviceInfo`).
pub const TCP_PORT: u16 = 7420;

/// TCP port reserved for bulk file transfers.
pub const FILE_TRANSFER_PORT: u16 = 7422;

/// UDP port used for discovery broadcasts and replies.
pub const DISCOVERY_PORT: u16 = 7421;

/// Observable state of a [`Connection`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectionState {
    Idle,
    Discovering,
    Connecting,
    Connected,
    Reconnecting,
    Disconnected(String),
}

/// Application-facing events derived from received packets.
///
/// This is the architectural seam of Echo: features react to `Event`s, never
/// to `Packet`s or sockets.
#[derive(Debug, Clone)]
pub enum Event {
    /// The peer's `Hello` completed the handshake.
    ///
    /// `device_id` becomes meaningful once a `DeviceInfo` has been seen;
    /// before the Milestone 6 handshake it is a placeholder (`Uuid::nil()`).
    Connected {
        device_id: Uuid,
    },
    Disconnected {
        reason: String,
    },
    PingReceived,
    PongReceived,
    DeviceInfoReceived {
        device_id: Uuid,
        name: String,
        platform: protocol::Platform,
        capabilities: protocol::Capabilities,
    },
    /// The peer completed the trust gate and the transport handshake. The
    /// certificate fingerprint is included so device-scoped desktop caches
    /// can be invalidated when a trusted device is re-keyed or replaced.
    PeerIdentityValidated {
        device_id: Uuid,
        fingerprint: [u8; 32],
    },
    ErrorReceived {
        message: String,
    },
    /// A lifecycle transition emitted by the [`ConnectionManager`].
    StateChanged {
        from: ConnectionState,
        to: ConnectionState,
    },
    /// Scheduled before each backoff wait in the reconnection loop.
    ReconnectAttempt {
        attempt: u32,
        next_delay: std::time::Duration,
    },
    /// A connecting peer is not in the `TrustStore`; the human must confirm
    /// the SAS pairing `code` (shown on both screens) before the connection
    /// proceeds to `Hello`. `peer_fingerprint` is the peer's cert fingerprint
    /// (Milestone 13).
    PairingRequired {
        code: String,
        peer_fingerprint: [u8; 32],
    },
    /// The human confirmed the pending pairing; the connection is trusted and
    /// proceeds to the normal `Hello` handshake.
    PairingConfirmed,
    /// The human rejected the pending pairing; the connection was torn down
    /// and is never retried (a deliberate refusal, not an M7-class drop).
    PairingRejected,
    /// Milestone 14: a previously-trusted device (matched by its stable
    /// `device_id`) presented a *different* certificate fingerprint than the
    /// one persisted for it. This is a signal of either a MITM or a replaced /
    /// reset device, and must be surfaced as a more serious re-approval than
    /// first-time pairing — never silently re-trusted.
    TrustedPeerKeyChanged {
        device_id: Uuid,
        old_fingerprint: [u8; 32],
        new_fingerprint: [u8; 32],
    },
    /// Milestone 14: an unrecognized / untrusted peer was not admitted — its
    /// pairing prompt was rejected, or the 60-second pairing timeout elapsed
    /// with no answer. Logged clearly on both sides.
    UntrustedPeerRejected {
        fingerprint: [u8; 32],
    },
    /// Milestone 16: this device's pairing window was opened. `seconds_remaining`
    /// is the length of the window (the countdown a UI can show). The listener
    /// will answer unknown peers / prompts until the window closes.
    PairingModeOpened {
        seconds_remaining: u32,
    },
    /// Milestone 16: the pairing window closed (by timeout or explicitly); the
    /// listener again ignores / rejects unknown peers without prompting.
    PairingModeClosed,
    DirectoryListingReceived {
        path: String,
        entries: Vec<protocol::DirEntry>,
    },
    ListDirectoryRequested {
        path: String,
    },
    FileRequestReceived {
        transfer_id: Uuid,
        path: String,
    },
    ShareFileRequested {
        path: String,
    },
    FileOfferReceived {
        transfer_id: Uuid,
        path: String,
        size_bytes: u64,
    },
    FileAcceptReceived {
        transfer_id: Uuid,
    },
    FileRejectReceived {
        transfer_id: Uuid,
        reason: String,
    },
    FileChunkReceived {
        transfer_id: Uuid,
        sequence: u32,
        data: Vec<u8>,
    },
    FileChunkAckReceived {
        transfer_id: Uuid,
        sequence: u32,
    },
    FileCompleteReceived {
        transfer_id: Uuid,
    },
    FileCancelReceived {
        transfer_id: Uuid,
        reason: String,
    },
    FilePauseReceived {
        transfer_id: Uuid,
    },
    FileResumeReceived {
        transfer_id: Uuid,
    },
    ThumbnailDataReceived {
        path: String,
        jpeg_bytes: Vec<u8>,
    },
    ThumbnailRequested {
        path: String,
        max_dimension: u32,
    },
    TransferProgress {
        transfer_id: Uuid,
        bytes_done: u64,
        bytes_total: u64,
    },
    TransferComplete {
        transfer_id: Uuid,
    },
    TransferFailed {
        transfer_id: Uuid,
        reason: String,
    },
    NotificationPosted {
        id: String,
        package_name: String,
        app_name: String,
        title: String,
        body: String,
        timestamp_unix: u64,
        app_icon_base64: Option<String>,
        can_reply: bool,
        actions: Vec<protocol::NotificationAction>,
    },
    NotificationDismissed {
        id: String,
    },
    NotificationSyncRequested,
    NotificationSyncResponse {
        notifications: Vec<protocol::NotificationPostedData>,
    },
    NotificationActionRequested {
        id: String,
        action_type: protocol::NotificationActionType,
    },
    SmsThreadsRequested,
    SmsThreadListReceived {
        threads: Vec<protocol::SmsThreadSummary>,
    },
    SmsMessagesRequested {
        thread_id: String,
    },
    SmsMessagesReceived {
        thread_id: String,
        messages: Vec<protocol::SmsMessage>,
    },
    SendSmsRequested {
        to: String,
        body: String,
    },
    SmsSubscriptionsRequested,
    SmsSubscriptionsReceived {
        subscriptions: Vec<protocol::SmsSubscription>,
    },
    SendSmsViaSubscriptionRequested {
        to: String,
        body: String,
        subscription_id: Option<i32>,
    },
    DeviceTelemetryRequested,
    DeviceTelemetryReceived {
        telemetry: protocol::DeviceTelemetry,
    },
    ComputerTelemetryRequested,
    ComputerTelemetryReceived {
        telemetry: protocol::ComputerTelemetry,
    },
    /// Desktop-originated request for the phone to display a local
    /// notification. The phone handles this locally; it is never mirrored
    /// back as a desktop notification.
    ShowPhoneNotificationRequested {
        id: String,
        app_name: String,
        title: String,
        body: String,
    },
    DeviceActionRequested {
        action: protocol::QuickActionType,
    },
    DeviceActionResultReceived {
        action: protocol::QuickActionType,
        success: bool,
        message: String,
    },
    SmsReceived {
        thread_id: String,
        message: protocol::SmsMessage,
    },
    CallLogRequested,
    CallLogEntriesReceived {
        entries: Vec<protocol::CallLogEntry>,
    },
    CallLogEntryAdded {
        entry: protocol::CallLogEntry,
    },
    SmsThreadsSyncRequested {
        since_timestamp_unix: u64,
    },
    SmsMessagesSyncRequested {
        thread_id: String,
        since_timestamp_unix: u64,
    },
    CallLogSyncRequested {
        since_timestamp_unix: u64,
    },
    ClipboardUpdateReceived {
        content_type: protocol::ClipboardType,
        text: Option<String>,
        image_jpeg: Option<Vec<u8>>,
    },
    MediaStateChanged {
        app_name: String,
        title: String,
        artist: String,
        is_playing: bool,
    },
    MediaCommandReceived {
        action: protocol::MediaAction,
    },
}

/// Reason recorded when a clean `Goodbye` closes a connection. Used later to
/// distinguish clean disconnects from unexpected ones.
pub const GOODBYE_REASON: &str = "peer sent Goodbye";

/// An actor that owns one asynchronous byte stream and pumps [`Packet`]s over
/// it.
///
/// `from_stream` splits the stream and spawns a read task and a write task.
/// Outbound packets go through [`Connection::send`]; inbound packets are
/// translated to [`Event`]s and fanned out through [`Connection::subscribe`].
///
/// The stream is generic over `S: AsyncRead + AsyncWrite` (e.g. `TcpStream`
/// today, `TlsStream<TcpStream>` from Milestone 12) — framing, the read loop,
/// and the write loop only ever touch the stream through the tokio async I/O
/// traits, so the transport does not care whether the bytes are encrypted.
pub struct Connection {
    outgoing: mpsc::UnboundedSender<Packet>,
    event_tx: broadcast::Sender<Event>,
    state: Arc<RwLock<ConnectionState>>,
    /// Peer device id, learned from a received `DeviceInfo` when one is seen.
    peer_device_id: Arc<RwLock<Option<Uuid>>>,
}

impl Connection {
    /// Wrap a connected stream and spawn its read/write tasks.
    ///
    /// The shared state is set to [`ConnectionState::Connected`] as soon as
    /// both tasks have been spawned.
    pub async fn from_stream<S>(stream: S) -> std::io::Result<Self>
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let (read_half, write_half) = split(stream);
        let (outgoing_tx, outgoing_rx) = mpsc::unbounded_channel::<Packet>();
        let (event_tx, _) = broadcast::channel::<Event>(32);
        let state = Arc::new(RwLock::new(ConnectionState::Idle));
        let peer_device_id = Arc::new(RwLock::new(None));

        tokio::spawn(read_loop(
            read_half,
            event_tx.clone(),
            state.clone(),
            peer_device_id.clone(),
        ));
        tokio::spawn(write_loop(
            write_half,
            outgoing_rx,
            state.clone(),
            event_tx.clone(),
        ));
        set_state(&state, ConnectionState::Connected).await;

        Ok(Connection {
            outgoing: outgoing_tx,
            event_tx,
            state,
            peer_device_id,
        })
    }

    /// Queue a packet to be written to the socket.
    ///
    /// Returns the packet back on error (e.g. the write task already
    /// terminated and drained the channel).
    pub fn send(&self, packet: Packet) -> Result<(), Packet> {
        self.outgoing.send(packet).map_err(|err| err.0)
    }

    /// Clone of the outbound packet channel, for tasks that send on the
    /// caller's behalf (e.g. the connection manager's heartbeat).
    pub fn outgoing_sender(&self) -> mpsc::UnboundedSender<Packet> {
        self.outgoing.clone()
    }

    /// Subscribe to the stream of events derived from inbound packets.
    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.event_tx.subscribe()
    }

    /// Snapshot of the current connection state.
    pub async fn state(&self) -> ConnectionState {
        self.state.read().await.clone()
    }

    /// The peer's device id, once a `DeviceInfo` has been received.
    pub async fn peer_device_id(&self) -> Option<Uuid> {
        *self.peer_device_id.read().await
    }
}

/// Source of a stable device identity that survives restarts.
///
/// Kept a trait so each platform can supply its own storage without
/// `transport` knowing anything about filesystems or Android app-private
/// storage — the dependency-injection principle applied concretely.
pub trait IdentityStore: Send + Sync {
    /// Return the persisted device UUID, creating and persisting a new one if
    /// none exists yet.
    fn get_or_create_device_id(&self) -> Uuid;
}

async fn set_state(state: &Arc<RwLock<ConnectionState>>, to: ConnectionState) {
    let mut guard = state.write().await;
    *guard = to;
    tracing::debug!(new_state = ?*guard, "connection state changed");
}

/// Read one frame from the stream and decode it.
///
/// `Ok(None)` means a clean close at a frame boundary. A mid-frame EOF is a
/// truncation error, not a clean close.
async fn read_frame<S>(read_half: &mut ReadHalf<S>) -> std::io::Result<Option<Packet>>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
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

/// Read loop: decode frames, translate each packet to an [`Event`], and fan it
/// out to subscribers. Any fatal read condition transitions state, emits a
/// `Disconnected` event, and ends the task.
async fn read_loop<S>(
    mut read_half: ReadHalf<S>,
    event_tx: broadcast::Sender<Event>,
    state: Arc<RwLock<ConnectionState>>,
    peer_device_id: Arc<RwLock<Option<Uuid>>>,
) where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    loop {
        match read_frame(&mut read_half).await {
            Ok(Some(packet)) => {
                if let Packet::DeviceInfo { device_id, name, .. } = &packet {
                    tracing::info!(%device_id, %name, "TEMP: deserialized peer DeviceInfo packet");
                    *peer_device_id.write().await = Some(*device_id);
                }
                if let Some(event) = translate(packet, *peer_device_id.read().await) {
                    tracing::debug!(event = ?event, "emitting event");
                    // A broadcast with no live subscribers is not an error.
                    let _ = event_tx.send(event);
                }
            }
            Ok(None) => {
                tracing::info!("peer closed the connection");
                let reason = "connection closed by peer".to_string();
                set_state(&state, ConnectionState::Disconnected(reason.clone())).await;
                let _ = event_tx.send(Event::Disconnected { reason });
                break;
            }
            Err(e) => {
                tracing::warn!(error = %e, "read loop failed");
                let reason = e.to_string();
                set_state(&state, ConnectionState::Disconnected(reason.clone())).await;
                let _ = event_tx.send(Event::Disconnected { reason });
                break;
            }
        }
    }
}

/// Write loop: encode queued packets and write them to the stream in order.
async fn write_loop<S>(
    mut write_half: WriteHalf<S>,
    mut outgoing: mpsc::UnboundedReceiver<Packet>,
    state: Arc<RwLock<ConnectionState>>,
    event_tx: broadcast::Sender<Event>,
) where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    while let Some(packet) = outgoing.recv().await {
        let frame = protocol::encode_frame(&packet);
        if let Err(e) = write_half.write_all(&frame).await {
            tracing::warn!(error = %e, "write loop failed");
            let reason = e.to_string();
            set_state(&state, ConnectionState::Disconnected(reason.clone())).await;
            // Surface the socket error as an "unexpectedly dead" signal so a
            // connection manager can trigger reconnection (Milestone 7).
            let _ = event_tx.send(Event::Disconnected { reason });
            break;
        }
    }
}

/// Translate a decoded packet into its application-facing [`Event`].
///
/// A `Hello` completes the handshake, so it becomes `Connected`. Because the
/// pre-Milestone-6 flow has no `DeviceInfo` yet, the peer id is a placeholder
/// (`Uuid::nil()`) until the real handshake supplies one.
fn translate(packet: Packet, peer_device_id: Option<Uuid>) -> Option<Event> {
    match packet {
        Packet::Hello => Some(Event::Connected {
            device_id: peer_device_id.unwrap_or_else(Uuid::nil),
        }),
        Packet::Goodbye => Some(Event::Disconnected {
            reason: GOODBYE_REASON.to_string(),
        }),
        Packet::Ping => Some(Event::PingReceived),
        Packet::Pong => Some(Event::PongReceived),
        Packet::DeviceInfo {
            device_id,
            name,
            platform,
            capabilities,
            ..
        } => Some(Event::DeviceInfoReceived {
            device_id,
            name,
            platform,
            capabilities,
        }),
        Packet::Error { message } => Some(Event::ErrorReceived { message }),
        Packet::ListDirectory { path } => Some(Event::ListDirectoryRequested { path }),
        Packet::FileRequest { transfer_id, path } => {
            Some(Event::FileRequestReceived { transfer_id, path })
        }
        Packet::ShareFileRequest { path } => Some(Event::ShareFileRequested { path }),
        Packet::DirectoryListing { path, entries } => {
            Some(Event::DirectoryListingReceived { path, entries })
        }
        Packet::FileOffer {
            transfer_id,
            path,
            size_bytes,
        } => Some(Event::FileOfferReceived {
            transfer_id,
            path,
            size_bytes,
        }),
        Packet::FileAccept { transfer_id } => Some(Event::FileAcceptReceived { transfer_id }),
        Packet::FileReject {
            transfer_id,
            reason,
        } => Some(Event::FileRejectReceived {
            transfer_id,
            reason,
        }),
        Packet::FileChunk {
            transfer_id,
            sequence,
            data,
        } => Some(Event::FileChunkReceived {
            transfer_id,
            sequence,
            data,
        }),
        Packet::FileChunkAck {
            transfer_id,
            sequence,
        } => Some(Event::FileChunkAckReceived {
            transfer_id,
            sequence,
        }),
        Packet::FileComplete { transfer_id } => Some(Event::FileCompleteReceived { transfer_id }),
        Packet::FileCancel {
            transfer_id,
            reason,
        } => Some(Event::FileCancelReceived {
            transfer_id,
            reason,
        }),
        Packet::FilePause { transfer_id } => Some(Event::FilePauseReceived { transfer_id }),
        Packet::FileResume { transfer_id } => Some(Event::FileResumeReceived { transfer_id }),
        Packet::ThumbnailData { path, jpeg_bytes } => {
            Some(Event::ThumbnailDataReceived { path, jpeg_bytes })
        }
        Packet::RequestThumbnail {
            path,
            max_dimension,
        } => Some(Event::ThumbnailRequested {
            path,
            max_dimension,
        }),
        Packet::NotificationPosted {
            id,
            package_name,
            app_name,
            title,
            body,
            timestamp_unix,
            app_icon_base64,
            can_reply,
            actions,
        } => Some(Event::NotificationPosted {
            id,
            package_name,
            app_name,
            title,
            body,
            timestamp_unix,
            app_icon_base64,
            can_reply,
            actions,
        }),
        Packet::NotificationDismissed { id } => Some(Event::NotificationDismissed { id }),
        Packet::NotificationSyncRequest => Some(Event::NotificationSyncRequested),
        Packet::NotificationSyncResponse { notifications } => {
            Some(Event::NotificationSyncResponse { notifications })
        }
        Packet::NotificationActionRequest { id, action_type } => {
            Some(Event::NotificationActionRequested { id, action_type })
        }
        Packet::RequestSmsThreads => Some(Event::SmsThreadsRequested),
        Packet::SmsThreadList { threads } => Some(Event::SmsThreadListReceived { threads }),
        Packet::RequestSmsMessages { thread_id } => Some(Event::SmsMessagesRequested { thread_id }),
        Packet::SmsMessages {
            thread_id,
            messages,
        } => Some(Event::SmsMessagesReceived {
            thread_id,
            messages,
        }),
        Packet::SendSms { to, body } => Some(Event::SendSmsRequested { to, body }),
        Packet::SmsReceived { thread_id, message } => {
            Some(Event::SmsReceived { thread_id, message })
        }
        Packet::RequestCallLog => Some(Event::CallLogRequested),
        Packet::CallLogEntries { entries } => Some(Event::CallLogEntriesReceived { entries }),
        Packet::CallLogEntryAdded { entry } => Some(Event::CallLogEntryAdded { entry }),
        Packet::SyncSmsThreadsRequest {
            since_timestamp_unix,
        } => Some(Event::SmsThreadsSyncRequested {
            since_timestamp_unix,
        }),
        Packet::SmsThreadsSyncResponse { threads } => {
            Some(Event::SmsThreadListReceived { threads })
        }
        Packet::SyncSmsMessagesRequest {
            thread_id,
            since_timestamp_unix,
        } => Some(Event::SmsMessagesSyncRequested {
            thread_id,
            since_timestamp_unix,
        }),
        Packet::SmsMessagesSyncResponse {
            thread_id,
            messages,
        } => Some(Event::SmsMessagesReceived {
            thread_id,
            messages,
        }),
        Packet::SyncCallLogRequest {
            since_timestamp_unix,
        } => Some(Event::CallLogSyncRequested {
            since_timestamp_unix,
        }),
        Packet::CallLogSyncResponse { entries } => Some(Event::CallLogEntriesReceived { entries }),
        Packet::RequestSmsSubscriptions => Some(Event::SmsSubscriptionsRequested),
        Packet::SmsSubscriptions { subscriptions } => {
            Some(Event::SmsSubscriptionsReceived { subscriptions })
        }
        Packet::SendSmsViaSubscription {
            to,
            body,
            subscription_id,
        } => Some(Event::SendSmsViaSubscriptionRequested {
            to,
            body,
            subscription_id,
        }),
        Packet::RequestDeviceTelemetry => Some(Event::DeviceTelemetryRequested),
        Packet::DeviceTelemetryUpdate { telemetry } => {
            Some(Event::DeviceTelemetryReceived { telemetry })
        }
        Packet::RequestComputerTelemetry => Some(Event::ComputerTelemetryRequested),
        Packet::ComputerTelemetryUpdate { telemetry } => {
            Some(Event::ComputerTelemetryReceived { telemetry })
        }
        Packet::ShowPhoneNotification {
            id,
            app_name,
            title,
            body,
        } => Some(Event::ShowPhoneNotificationRequested {
            id,
            app_name,
            title,
            body,
        }),
        Packet::DeviceActionRequest { action } => Some(Event::DeviceActionRequested { action }),
        Packet::DeviceActionResult {
            action,
            success,
            message,
        } => Some(Event::DeviceActionResultReceived {
            action,
            success,
            message,
        }),
        Packet::ClipboardUpdate {
            content_type,
            text,
            image_jpeg,
        } => Some(Event::ClipboardUpdateReceived {
            content_type,
            text,
            image_jpeg,
        }),
        Packet::MediaStateChanged {
            app_name,
            title,
            artist,
            is_playing,
        } => Some(Event::MediaStateChanged {
            app_name,
            title,
            artist,
            is_playing,
        }),
        Packet::MediaCommand { action } => Some(Event::MediaCommandReceived { action }),
    }
}
