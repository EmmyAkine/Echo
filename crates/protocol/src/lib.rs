//! Echo wire protocol.
//!
//! This crate is the contract every other Echo crate depends on: the
//! [`Packet`] types, the [`encode_frame`] / [`decode_frame`] framing codec,
//! and the capability advertisement types. It contains no sockets and no I/O
//! — a device's ability to speak this protocol is proven entirely by these
//! types and their round-trip tests.

use bitflags::bitflags;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Version of the wire protocol spoken by this build. Bump whenever the wire
/// format changes in an incompatible way.
pub const PROTOCOL_VERSION: u8 = 2;

/// Upper bound on a frame's declared length. Frames declaring more than this
/// are rejected *before* any payload is read or allocated.
pub const MAX_FRAME_SIZE: u32 = 16 * 1024 * 1024;

/// Maximum payload carried by one file-transfer chunk.
pub const MAX_CHUNK_SIZE: usize = 64 * 1024;

/// Maximum JPEG payload carried by one thumbnail packet.
pub const MAX_THUMBNAIL_SIZE: usize = 64 * 1024;

/// Operating platform of a device.
///
/// More platforms will be added later — never assume only these two exist
/// (this is why it is an enum, not a bool).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Platform {
    Windows,
    Android,
}

/// One entry in a directory listing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirEntry {
    pub name: String,
    pub is_dir: bool,
    pub size_bytes: u64,
    pub modified_unix: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmsThreadSummary {
    pub thread_id: String,
    pub display_name: String,
    pub last_body: String,
    pub timestamp_unix: u64,
    pub unread_count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmsMessage {
    pub id: String,
    pub address: String,
    pub body: String,
    pub timestamp_unix: u64,
    pub outgoing: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmsSubscription {
    pub subscription_id: i32,
    pub slot_index: i32,
    pub display_name: String,
    pub carrier_name: String,
    pub is_default: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SimSignal {
    pub subscription_id: i32,
    pub slot_index: i32,
    pub carrier_name: String,
    pub signal_level: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SoundProfile {
    Normal,
    Vibrate,
    Silent,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceTelemetry {
    pub battery_level: u8,
    pub is_charging: bool,
    pub wifi_connected: bool,
    pub bluetooth_enabled: bool,
    pub sim_signals: Vec<SimSignal>,
    pub do_not_disturb_enabled: bool,
    pub sound_profile: SoundProfile,
    pub media_playing: bool,
    pub find_phone_active: bool,
}

/// Live system information collected by the Windows desktop and displayed on
/// the connected Android device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComputerTelemetry {
    pub wifi_connected: bool,
    pub wifi_link_mbps: Option<u32>,
    pub battery_level: Option<u8>,
    pub on_ac_power: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuickActionType {
    ToggleDoNotDisturb,
    CycleSoundProfile,
    ToggleMediaControls,
    FindMyPhone,
    LockPc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CallDirection {
    Incoming,
    Outgoing,
    Missed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallLogEntry {
    pub number: String,
    pub contact_name: Option<String>,
    pub timestamp_unix: u64,
    pub duration_seconds: u32,
    pub direction: CallDirection,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationAction {
    pub action_id: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationPostedData {
    pub id: String,
    pub package_name: String,
    pub app_name: String,
    pub title: String,
    pub body: String,
    pub timestamp_unix: u64,
    pub app_icon_base64: Option<String>,
    pub can_reply: bool,
    pub actions: Vec<NotificationAction>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum NotificationActionType {
    Dismiss,
    DismissAll,
    Reply { text: String },
    ExecuteAction { action_id: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClipboardType {
    Text,
    Image,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MediaAction {
    PlayPause,
    Next,
    Previous,
}

bitflags! {
    /// Capabilities a device can advertise. None of these features are
    /// implemented yet — this type only lets a device declare which it
    /// *would* support.
    ///
    /// bitflags 2.x provides serde support via its `serde` feature, which
    /// makes the generated flags types (including the internal bit wrapper)
    /// implement `Serialize`/`Deserialize` when the macros derive them.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Capabilities: u32 {
        const CLIPBOARD     = 1 << 0;
        const FILE_TRANSFER = 1 << 1;
        const NOTIFICATIONS = 1 << 2;
        const SMS           = 1 << 3;
        const BATTERY       = 1 << 4;
        const CAMERA        = 1 << 5;
        const SCREEN_SHARE  = 1 << 6;
        const CALL_LOG      = 1 << 7;
        const AUDIO_CONTROL = 1 << 8;
    }
}

/// Every message carried over an Echo connection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Packet {
    Hello,
    Goodbye,
    Ping,
    Pong,
    DeviceInfo {
        device_id: Uuid,
        name: String,
        platform: Platform,
        protocol_version: u8,
        tcp_port: u16,
        capabilities: Capabilities,
    },
    Error {
        message: String,
    },
    ListDirectory {
        path: String,
    },
    DirectoryListing {
        path: String,
        entries: Vec<DirEntry>,
    },
    FileOffer {
        transfer_id: Uuid,
        path: String,
        size_bytes: u64,
    },
    FileAccept {
        transfer_id: Uuid,
    },
    FileReject {
        transfer_id: Uuid,
        reason: String,
    },
    FileChunk {
        transfer_id: Uuid,
        sequence: u32,
        data: Vec<u8>,
    },
    FileChunkAck {
        transfer_id: Uuid,
        sequence: u32,
    },
    FileComplete {
        transfer_id: Uuid,
    },
    FileCancel {
        transfer_id: Uuid,
        reason: String,
    },
    FilePause {
        transfer_id: Uuid,
    },
    FileResume {
        transfer_id: Uuid,
    },
    RequestThumbnail {
        path: String,
        max_dimension: u32,
    },
    ThumbnailData {
        path: String,
        jpeg_bytes: Vec<u8>,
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
        actions: Vec<NotificationAction>,
    },
    NotificationDismissed {
        id: String,
    },
    NotificationSyncRequest,
    NotificationSyncResponse {
        notifications: Vec<NotificationPostedData>,
    },
    NotificationActionRequest {
        id: String,
        action_type: NotificationActionType,
    },
    RequestSmsThreads,
    SmsThreadList {
        threads: Vec<SmsThreadSummary>,
    },
    RequestSmsMessages {
        thread_id: String,
    },
    SmsMessages {
        thread_id: String,
        messages: Vec<SmsMessage>,
    },
    SendSms {
        to: String,
        body: String,
    },
    SmsReceived {
        thread_id: String,
        message: SmsMessage,
    },
    RequestCallLog,
    CallLogEntries {
        entries: Vec<CallLogEntry>,
    },
    CallLogEntryAdded {
        entry: CallLogEntry,
    },
    ClipboardUpdate {
        content_type: ClipboardType,
        text: Option<String>,
        image_jpeg: Option<Vec<u8>>,
    },
    MediaStateChanged {
        app_name: String,
        title: String,
        artist: String,
        is_playing: bool,
    },
    MediaCommand {
        action: MediaAction,
    },
    /// Request a remote endpoint to stream one file back using the transfer
    /// packets above.
    FileRequest {
        transfer_id: Uuid,
        path: String,
    },
    SyncSmsThreadsRequest {
        since_timestamp_unix: u64,
    },
    SmsThreadsSyncResponse {
        threads: Vec<SmsThreadSummary>,
    },
    SyncSmsMessagesRequest {
        thread_id: String,
        since_timestamp_unix: u64,
    },
    SmsMessagesSyncResponse {
        thread_id: String,
        messages: Vec<SmsMessage>,
    },
    SyncCallLogRequest {
        since_timestamp_unix: u64,
    },
    CallLogSyncResponse {
        entries: Vec<CallLogEntry>,
    },
    RequestSmsSubscriptions,
    SmsSubscriptions {
        subscriptions: Vec<SmsSubscription>,
    },
    SendSmsViaSubscription {
        to: String,
        body: String,
        subscription_id: Option<i32>,
    },
    RequestDeviceTelemetry,
    DeviceTelemetryUpdate {
        telemetry: DeviceTelemetry,
    },
    DeviceActionRequest {
        action: QuickActionType,
    },
    DeviceActionResult {
        action: QuickActionType,
        success: bool,
        message: String,
    },
    /// Phone-originated request for the desktop to run its normal pull flow.
    /// This is a control-plane trigger; file bytes still use FileRequest/
    /// FileOffer on the existing transfer channel.
    ShareFileRequest {
        path: String,
    },
    RequestComputerTelemetry,
    ComputerTelemetryUpdate {
        telemetry: ComputerTelemetry,
    },
    /// Desktop-originated request to show a notification locally on the phone.
    /// This is distinct from `NotificationPosted`, which mirrors phone
    /// notifications to the desktop.
    ShowPhoneNotification {
        id: String,
        app_name: String,
        title: String,
        body: String,
    },
}

/// Error raised while decoding a frame from raw bytes.
#[derive(Debug)]
pub enum FrameError {
    /// Not enough bytes were present — either for the length field itself or
    /// for the full frame the length declared.
    Truncated { expected: usize, got: usize },
    /// The declared frame length exceeds [`MAX_FRAME_SIZE`].
    TooLarge { declared: u32 },
    /// The `protocol_version` byte is not a version we speak.
    BadProtocolVersion { got: u8, expected: u8 },
    /// The packet-type byte does not correspond to any known variant.
    UnknownPacketType(u8),
    /// The packet-type byte disagrees with the variant decoded from the payload.
    TypeMismatch { declared: u8, actual: u8 },
    /// The payload failed to deserialize as a [`Packet`].
    Deserialize(bincode::Error),
    /// A packet payload exceeded its packet-specific bound.
    PayloadTooLarge {
        packet: &'static str,
        limit: usize,
        actual: usize,
    },
}

impl std::fmt::Display for FrameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FrameError::Truncated { expected, got } => {
                write!(f, "truncated frame: expected {expected} bytes, got {got}")
            }
            FrameError::TooLarge { declared } => write!(
                f,
                "frame declares {declared} bytes, exceeding MAX_FRAME_SIZE ({MAX_FRAME_SIZE})"
            ),
            FrameError::BadProtocolVersion { got, expected } => {
                write!(
                    f,
                    "unsupported protocol version {got} (this build speaks {expected})"
                )
            }
            FrameError::UnknownPacketType(t) => {
                write!(f, "unknown packet type byte 0x{t:02x}")
            }
            FrameError::TypeMismatch { declared, actual } => write!(
                f,
                "type byte 0x{declared:02x} disagrees with decoded variant 0x{actual:02x}"
            ),
            FrameError::Deserialize(e) => write!(f, "payload deserialization failed: {e}"),
            FrameError::PayloadTooLarge {
                packet,
                limit,
                actual,
            } => write!(
                f,
                "{packet} payload is {actual} bytes, exceeding its {limit}-byte limit"
            ),
        }
    }
}

impl std::error::Error for FrameError {}

impl Packet {
    // Stable, hand-assigned wire discriminants for each variant. Do *not*
    // rely on `as u8` over the enum: source-level variant order is incidental
    // and reordering variants would silently corrupt the wire format.
    pub const TYPE_HELLO: u8 = 0x01;
    pub const TYPE_GOODBYE: u8 = 0x02;
    pub const TYPE_PING: u8 = 0x03;
    pub const TYPE_PONG: u8 = 0x04;
    pub const TYPE_DEVICE_INFO: u8 = 0x05;
    pub const TYPE_ERROR: u8 = 0x06;
    pub const TYPE_LIST_DIRECTORY: u8 = 0x07;
    pub const TYPE_DIRECTORY_LISTING: u8 = 0x08;
    pub const TYPE_FILE_OFFER: u8 = 0x09;
    pub const TYPE_FILE_ACCEPT: u8 = 0x0A;
    pub const TYPE_FILE_REJECT: u8 = 0x0B;
    pub const TYPE_FILE_CHUNK: u8 = 0x0C;
    pub const TYPE_FILE_CHUNK_ACK: u8 = 0x0D;
    pub const TYPE_FILE_COMPLETE: u8 = 0x0E;
    pub const TYPE_FILE_CANCEL: u8 = 0x0F;
    pub const TYPE_REQUEST_THUMBNAIL: u8 = 0x10;
    pub const TYPE_THUMBNAIL_DATA: u8 = 0x11;
    pub const TYPE_NOTIFICATION_POSTED: u8 = 0x12;
    pub const TYPE_NOTIFICATION_DISMISSED: u8 = 0x13;
    pub const TYPE_REQUEST_SMS_THREADS: u8 = 0x14;
    pub const TYPE_SMS_THREAD_LIST: u8 = 0x15;
    pub const TYPE_REQUEST_SMS_MESSAGES: u8 = 0x16;
    pub const TYPE_SMS_MESSAGES: u8 = 0x17;
    pub const TYPE_SEND_SMS: u8 = 0x18;
    pub const TYPE_SMS_RECEIVED: u8 = 0x19;
    pub const TYPE_REQUEST_CALL_LOG: u8 = 0x1A;
    pub const TYPE_CALL_LOG_ENTRIES: u8 = 0x1B;
    pub const TYPE_CALL_LOG_ENTRY_ADDED: u8 = 0x1C;
    pub const TYPE_CLIPBOARD_UPDATE: u8 = 0x1D;
    pub const TYPE_MEDIA_STATE_CHANGED: u8 = 0x1E;
    pub const TYPE_MEDIA_COMMAND: u8 = 0x1F;
    pub const TYPE_FILE_REQUEST: u8 = 0x20;
    pub const TYPE_FILE_PAUSE: u8 = 0x21;
    pub const TYPE_FILE_RESUME: u8 = 0x22;
    pub const TYPE_SHARE_FILE_REQUEST: u8 = 0x33;
    // 0x14-0x20 are already assigned to SMS, calls, clipboard, and media.
    pub const TYPE_NOTIFICATION_SYNC_REQUEST: u8 = 0x23;
    pub const TYPE_NOTIFICATION_SYNC_RESPONSE: u8 = 0x24;
    pub const TYPE_NOTIFICATION_ACTION_REQUEST: u8 = 0x25;
    pub const TYPE_SYNC_SMS_THREADS_REQUEST: u8 = 0x26;
    pub const TYPE_SMS_THREADS_SYNC_RESPONSE: u8 = 0x27;
    pub const TYPE_SYNC_SMS_MESSAGES_REQUEST: u8 = 0x28;
    pub const TYPE_SMS_MESSAGES_SYNC_RESPONSE: u8 = 0x29;
    pub const TYPE_SYNC_CALL_LOG_REQUEST: u8 = 0x2A;
    pub const TYPE_CALL_LOG_SYNC_RESPONSE: u8 = 0x2B;
    pub const TYPE_REQUEST_SMS_SUBSCRIPTIONS: u8 = 0x2C;
    pub const TYPE_SMS_SUBSCRIPTIONS: u8 = 0x2D;
    pub const TYPE_SEND_SMS_VIA_SUBSCRIPTION: u8 = 0x2E;
    pub const TYPE_REQUEST_DEVICE_TELEMETRY: u8 = 0x2F;
    pub const TYPE_DEVICE_TELEMETRY_UPDATE: u8 = 0x30;
    pub const TYPE_DEVICE_ACTION_REQUEST: u8 = 0x31;
    pub const TYPE_DEVICE_ACTION_RESULT: u8 = 0x32;
    pub const TYPE_REQUEST_COMPUTER_TELEMETRY: u8 = 0x34;
    pub const TYPE_COMPUTER_TELEMETRY_UPDATE: u8 = 0x35;
    pub const TYPE_SHOW_PHONE_NOTIFICATION: u8 = 0x36;

    /// The stable [`u8`] discriminant this variant is serialized with.
    pub fn packet_type_id(&self) -> u8 {
        match self {
            Packet::Hello => Self::TYPE_HELLO,
            Packet::Goodbye => Self::TYPE_GOODBYE,
            Packet::Ping => Self::TYPE_PING,
            Packet::Pong => Self::TYPE_PONG,
            Packet::DeviceInfo { .. } => Self::TYPE_DEVICE_INFO,
            Packet::Error { .. } => Self::TYPE_ERROR,
            Packet::ListDirectory { .. } => Self::TYPE_LIST_DIRECTORY,
            Packet::DirectoryListing { .. } => Self::TYPE_DIRECTORY_LISTING,
            Packet::FileOffer { .. } => Self::TYPE_FILE_OFFER,
            Packet::FileAccept { .. } => Self::TYPE_FILE_ACCEPT,
            Packet::FileReject { .. } => Self::TYPE_FILE_REJECT,
            Packet::FileChunk { .. } => Self::TYPE_FILE_CHUNK,
            Packet::FileChunkAck { .. } => Self::TYPE_FILE_CHUNK_ACK,
            Packet::FileComplete { .. } => Self::TYPE_FILE_COMPLETE,
            Packet::FileCancel { .. } => Self::TYPE_FILE_CANCEL,
            Packet::RequestThumbnail { .. } => Self::TYPE_REQUEST_THUMBNAIL,
            Packet::ThumbnailData { .. } => Self::TYPE_THUMBNAIL_DATA,
            Packet::NotificationPosted { .. } => Self::TYPE_NOTIFICATION_POSTED,
            Packet::NotificationDismissed { .. } => Self::TYPE_NOTIFICATION_DISMISSED,
            Packet::NotificationSyncRequest => Self::TYPE_NOTIFICATION_SYNC_REQUEST,
            Packet::NotificationSyncResponse { .. } => Self::TYPE_NOTIFICATION_SYNC_RESPONSE,
            Packet::NotificationActionRequest { .. } => Self::TYPE_NOTIFICATION_ACTION_REQUEST,
            Packet::RequestSmsThreads => Self::TYPE_REQUEST_SMS_THREADS,
            Packet::SmsThreadList { .. } => Self::TYPE_SMS_THREAD_LIST,
            Packet::RequestSmsMessages { .. } => Self::TYPE_REQUEST_SMS_MESSAGES,
            Packet::SmsMessages { .. } => Self::TYPE_SMS_MESSAGES,
            Packet::SendSms { .. } => Self::TYPE_SEND_SMS,
            Packet::SmsReceived { .. } => Self::TYPE_SMS_RECEIVED,
            Packet::RequestCallLog => Self::TYPE_REQUEST_CALL_LOG,
            Packet::CallLogEntries { .. } => Self::TYPE_CALL_LOG_ENTRIES,
            Packet::CallLogEntryAdded { .. } => Self::TYPE_CALL_LOG_ENTRY_ADDED,
            Packet::ClipboardUpdate { .. } => Self::TYPE_CLIPBOARD_UPDATE,
            Packet::MediaStateChanged { .. } => Self::TYPE_MEDIA_STATE_CHANGED,
            Packet::MediaCommand { .. } => Self::TYPE_MEDIA_COMMAND,
            Packet::FileRequest { .. } => Self::TYPE_FILE_REQUEST,
            Packet::FilePause { .. } => Self::TYPE_FILE_PAUSE,
            Packet::FileResume { .. } => Self::TYPE_FILE_RESUME,
            Packet::ShareFileRequest { .. } => Self::TYPE_SHARE_FILE_REQUEST,
            Packet::SyncSmsThreadsRequest { .. } => Self::TYPE_SYNC_SMS_THREADS_REQUEST,
            Packet::SmsThreadsSyncResponse { .. } => Self::TYPE_SMS_THREADS_SYNC_RESPONSE,
            Packet::SyncSmsMessagesRequest { .. } => Self::TYPE_SYNC_SMS_MESSAGES_REQUEST,
            Packet::SmsMessagesSyncResponse { .. } => Self::TYPE_SMS_MESSAGES_SYNC_RESPONSE,
            Packet::SyncCallLogRequest { .. } => Self::TYPE_SYNC_CALL_LOG_REQUEST,
            Packet::CallLogSyncResponse { .. } => Self::TYPE_CALL_LOG_SYNC_RESPONSE,
            Packet::RequestSmsSubscriptions => Self::TYPE_REQUEST_SMS_SUBSCRIPTIONS,
            Packet::SmsSubscriptions { .. } => Self::TYPE_SMS_SUBSCRIPTIONS,
            Packet::SendSmsViaSubscription { .. } => Self::TYPE_SEND_SMS_VIA_SUBSCRIPTION,
            Packet::RequestDeviceTelemetry => Self::TYPE_REQUEST_DEVICE_TELEMETRY,
            Packet::DeviceTelemetryUpdate { .. } => Self::TYPE_DEVICE_TELEMETRY_UPDATE,
            Packet::DeviceActionRequest { .. } => Self::TYPE_DEVICE_ACTION_REQUEST,
            Packet::DeviceActionResult { .. } => Self::TYPE_DEVICE_ACTION_RESULT,
            Packet::RequestComputerTelemetry => Self::TYPE_REQUEST_COMPUTER_TELEMETRY,
            Packet::ComputerTelemetryUpdate { .. } => Self::TYPE_COMPUTER_TELEMETRY_UPDATE,
            Packet::ShowPhoneNotification { .. } => Self::TYPE_SHOW_PHONE_NOTIFICATION,
        }
    }

    fn is_known_type(t: u8) -> bool {
        matches!(
            t,
            Self::TYPE_HELLO
                | Self::TYPE_GOODBYE
                | Self::TYPE_PING
                | Self::TYPE_PONG
                | Self::TYPE_DEVICE_INFO
                | Self::TYPE_ERROR
                | Self::TYPE_LIST_DIRECTORY
                | Self::TYPE_DIRECTORY_LISTING
                | Self::TYPE_FILE_OFFER
                | Self::TYPE_FILE_ACCEPT
                | Self::TYPE_FILE_REJECT
                | Self::TYPE_FILE_CHUNK
                | Self::TYPE_FILE_CHUNK_ACK
                | Self::TYPE_FILE_COMPLETE
                | Self::TYPE_FILE_CANCEL
                | Self::TYPE_REQUEST_THUMBNAIL
                | Self::TYPE_THUMBNAIL_DATA
                | Self::TYPE_NOTIFICATION_POSTED
                | Self::TYPE_NOTIFICATION_DISMISSED
                | Self::TYPE_NOTIFICATION_SYNC_REQUEST
                | Self::TYPE_NOTIFICATION_SYNC_RESPONSE
                | Self::TYPE_NOTIFICATION_ACTION_REQUEST
                | Self::TYPE_REQUEST_SMS_THREADS
                | Self::TYPE_SMS_THREAD_LIST
                | Self::TYPE_REQUEST_SMS_MESSAGES
                | Self::TYPE_SMS_MESSAGES
                | Self::TYPE_SEND_SMS
                | Self::TYPE_SMS_RECEIVED
                | Self::TYPE_REQUEST_CALL_LOG
                | Self::TYPE_CALL_LOG_ENTRIES
                | Self::TYPE_CALL_LOG_ENTRY_ADDED
                | Self::TYPE_CLIPBOARD_UPDATE
                | Self::TYPE_MEDIA_STATE_CHANGED
                | Self::TYPE_MEDIA_COMMAND
                | Self::TYPE_FILE_REQUEST
                | Self::TYPE_FILE_PAUSE
                | Self::TYPE_FILE_RESUME
                | Self::TYPE_SHARE_FILE_REQUEST
                | Self::TYPE_SYNC_SMS_THREADS_REQUEST
                | Self::TYPE_SMS_THREADS_SYNC_RESPONSE
                | Self::TYPE_SYNC_SMS_MESSAGES_REQUEST
                | Self::TYPE_SMS_MESSAGES_SYNC_RESPONSE
                | Self::TYPE_SYNC_CALL_LOG_REQUEST
                | Self::TYPE_CALL_LOG_SYNC_RESPONSE
                | Self::TYPE_REQUEST_SMS_SUBSCRIPTIONS
                | Self::TYPE_SMS_SUBSCRIPTIONS
                | Self::TYPE_SEND_SMS_VIA_SUBSCRIPTION
                | Self::TYPE_REQUEST_DEVICE_TELEMETRY
                | Self::TYPE_DEVICE_TELEMETRY_UPDATE
                | Self::TYPE_DEVICE_ACTION_REQUEST
                | Self::TYPE_DEVICE_ACTION_RESULT
                | Self::TYPE_REQUEST_COMPUTER_TELEMETRY
                | Self::TYPE_COMPUTER_TELEMETRY_UPDATE
                | Self::TYPE_SHOW_PHONE_NOTIFICATION
        )
    }
}

/// Serialize a packet into a frame:
/// `[u32 LE length][u8 protocol_version][u8 packet_type][bincode payload]`.
/// The `length` field covers everything after itself (version + type + payload).
pub fn encode_frame(packet: &Packet) -> Vec<u8> {
    let payload = bincode::serialize(packet).expect("serializing an in-memory Packet cannot fail");
    let content_len = 1 + 1 + payload.len() as u32; // version + type + payload
    let mut out = Vec::with_capacity(4 + content_len as usize);
    out.extend_from_slice(&content_len.to_le_bytes());
    out.push(PROTOCOL_VERSION);
    out.push(packet.packet_type_id());
    out.extend_from_slice(&payload);
    out
}

/// Decode one frame from `bytes`, which must start at a frame boundary.
pub fn decode_frame(bytes: &[u8]) -> Result<Packet, FrameError> {
    const LENGTH_FIELD: usize = 4;
    const PAYLOAD_OFFSET: usize = LENGTH_FIELD + 1 + 1; // length + version + type

    if bytes.len() < LENGTH_FIELD {
        return Err(FrameError::Truncated {
            expected: LENGTH_FIELD,
            got: bytes.len(),
        });
    }

    let declared = u32::from_le_bytes(
        bytes[..LENGTH_FIELD]
            .try_into()
            .expect("slice is exactly 4 bytes"),
    );

    // Reject oversized declarations *before* reading or allocating the payload.
    if declared > MAX_FRAME_SIZE {
        return Err(FrameError::TooLarge { declared });
    }

    // `declared` covers version + type + payload, so the whole frame
    // (including the 4-byte length prefix) is LENGTH_FIELD + declared.
    let total = LENGTH_FIELD + declared as usize;
    if bytes.len() < total {
        return Err(FrameError::Truncated {
            expected: total,
            got: bytes.len(),
        });
    }

    let version = bytes[LENGTH_FIELD];
    if version != PROTOCOL_VERSION {
        return Err(FrameError::BadProtocolVersion {
            got: version,
            expected: PROTOCOL_VERSION,
        });
    }

    let packet_type = bytes[LENGTH_FIELD + 1];
    if !Packet::is_known_type(packet_type) {
        return Err(FrameError::UnknownPacketType(packet_type));
    }

    let payload = &bytes[PAYLOAD_OFFSET..total];
    let packet: Packet = bincode::deserialize(payload).map_err(FrameError::Deserialize)?;
    validate_packet_limits(&packet)?;

    // The wire-level type byte is authoritative; confirm it agrees with the
    // variant bincode decoded from the payload.
    let actual = packet.packet_type_id();
    if actual != packet_type {
        return Err(FrameError::TypeMismatch {
            declared: packet_type,
            actual,
        });
    }

    Ok(packet)
}

fn validate_packet_limits(packet: &Packet) -> Result<(), FrameError> {
    match packet {
        Packet::FileChunk { data, .. } if data.len() > MAX_CHUNK_SIZE => {
            Err(FrameError::PayloadTooLarge {
                packet: "FileChunk",
                limit: MAX_CHUNK_SIZE,
                actual: data.len(),
            })
        }
        Packet::ThumbnailData { jpeg_bytes, .. } if jpeg_bytes.len() > MAX_THUMBNAIL_SIZE => {
            Err(FrameError::PayloadTooLarge {
                packet: "ThumbnailData",
                limit: MAX_THUMBNAIL_SIZE,
                actual: jpeg_bytes.len(),
            })
        }
        Packet::ClipboardUpdate {
            image_jpeg: Some(image_jpeg),
            ..
        } if image_jpeg.len() > MAX_THUMBNAIL_SIZE => Err(FrameError::PayloadTooLarge {
            packet: "ClipboardUpdate",
            limit: MAX_THUMBNAIL_SIZE,
            actual: image_jpeg.len(),
        }),
        _ => Ok(()),
    }
}

#[cfg(test)]
#[path = "tests/protocol.rs"]
mod tests;
