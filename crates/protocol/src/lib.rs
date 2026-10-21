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
pub const PROTOCOL_VERSION: u8 = 1;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuickActionType {
    ToggleDoNotDisturb,
    CycleSoundProfile,
    ToggleMediaControls,
    FindMyPhone,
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
mod tests {
    use super::*;

    fn sample_device_info() -> Packet {
        Packet::DeviceInfo {
            device_id: Uuid::new_v4(),
            name: "Test Device".to_string(),
            platform: Platform::Android,
            protocol_version: PROTOCOL_VERSION,
            tcp_port: 7420,
            capabilities: Capabilities::CLIPBOARD | Capabilities::NOTIFICATIONS,
        }
    }

    fn sample_dir_entry() -> DirEntry {
        DirEntry {
            name: "photo.jpg".to_string(),
            is_dir: false,
            size_bytes: 12_345,
            modified_unix: 1_725_000_000,
        }
    }

    fn sample_transfer_id() -> Uuid {
        Uuid::from_u128(0x12345678_90ab_cdef_1234_567890abcdef)
    }

    fn sample_sms_thread() -> SmsThreadSummary {
        SmsThreadSummary {
            thread_id: "thread-1".to_string(),
            display_name: "Ada".to_string(),
            last_body: "see you soon".to_string(),
            timestamp_unix: 1_725_000_100,
            unread_count: 1,
        }
    }

    fn sample_sms_message() -> SmsMessage {
        SmsMessage {
            id: "sms-1".to_string(),
            address: "+15551234567".to_string(),
            body: "hello".to_string(),
            timestamp_unix: 1_725_000_200,
            outgoing: false,
        }
    }

    fn sample_call_log_entry() -> CallLogEntry {
        CallLogEntry {
            number: "+15557654321".to_string(),
            contact_name: Some("Grace".to_string()),
            timestamp_unix: 1_725_000_300,
            duration_seconds: 12,
            direction: CallDirection::Incoming,
        }
    }

    fn all_variants() -> Vec<Packet> {
        vec![
            Packet::Hello,
            Packet::Goodbye,
            Packet::Ping,
            Packet::Pong,
            sample_device_info(),
            Packet::Error {
                message: "something went wrong".to_string(),
            },
            Packet::ListDirectory {
                path: "/DCIM/Camera".to_string(),
            },
            Packet::DirectoryListing {
                path: "/DCIM/Camera".to_string(),
                entries: vec![sample_dir_entry()],
            },
            Packet::FileOffer {
                transfer_id: sample_transfer_id(),
                path: "/Download/archive.zip".to_string(),
                size_bytes: 98_765,
            },
            Packet::FileRequest {
                transfer_id: sample_transfer_id(),
                path: "/Download/archive.zip".to_string(),
            },
            Packet::FileAccept {
                transfer_id: sample_transfer_id(),
            },
            Packet::FileReject {
                transfer_id: sample_transfer_id(),
                reason: "user rejected".to_string(),
            },
            Packet::FileChunk {
                transfer_id: sample_transfer_id(),
                sequence: 7,
                data: vec![1, 2, 3, 4],
            },
            Packet::FileChunkAck {
                transfer_id: sample_transfer_id(),
                sequence: 7,
            },
            Packet::FileComplete {
                transfer_id: sample_transfer_id(),
            },
            Packet::FileCancel {
                transfer_id: sample_transfer_id(),
                reason: "connection closed".to_string(),
            },
            Packet::FilePause {
                transfer_id: sample_transfer_id(),
            },
            Packet::FileResume {
                transfer_id: sample_transfer_id(),
            },
            Packet::RequestThumbnail {
                path: "/DCIM/Camera/photo.jpg".to_string(),
                max_dimension: 256,
            },
            Packet::ThumbnailData {
                path: "/DCIM/Camera/photo.jpg".to_string(),
                jpeg_bytes: vec![0xff, 0xd8, 0xff, 0xd9],
            },
            Packet::NotificationPosted {
                id: "notif-1".to_string(),
                package_name: "com.example.messages".to_string(),
                app_name: "Messages".to_string(),
                title: "Ada".to_string(),
                body: "Lunch?".to_string(),
                timestamp_unix: 1_725_000_400,
                app_icon_base64: None,
                can_reply: true,
                actions: vec![NotificationAction {
                    action_id: "like".to_string(),
                    title: "Like".to_string(),
                }],
            },
            Packet::NotificationDismissed {
                id: "notif-1".to_string(),
            },
            Packet::NotificationSyncRequest,
            Packet::NotificationSyncResponse {
                notifications: vec![NotificationPostedData {
                    id: "notif-1".to_string(),
                    package_name: "com.example.messages".to_string(),
                    app_name: "Messages".to_string(),
                    title: "Ada".to_string(),
                    body: "Lunch?".to_string(),
                    timestamp_unix: 1_725_000_400,
                    app_icon_base64: Some("aWNvbg==".to_string()),
                    can_reply: true,
                    actions: vec![NotificationAction {
                        action_id: "like".to_string(),
                        title: "Like".to_string(),
                    }],
                }],
            },
            Packet::NotificationActionRequest {
                id: "notif-1".to_string(),
                action_type: NotificationActionType::Reply {
                    text: "See you there".to_string(),
                },
            },
            Packet::RequestSmsThreads,
            Packet::SmsThreadList {
                threads: vec![sample_sms_thread()],
            },
            Packet::RequestSmsMessages {
                thread_id: "thread-1".to_string(),
            },
            Packet::SmsMessages {
                thread_id: "thread-1".to_string(),
                messages: vec![sample_sms_message()],
            },
            Packet::SendSms {
                to: "+15551234567".to_string(),
                body: "on my way".to_string(),
            },
            Packet::SmsReceived {
                thread_id: "thread-1".to_string(),
                message: sample_sms_message(),
            },
            Packet::RequestCallLog,
            Packet::CallLogEntries {
                entries: vec![sample_call_log_entry()],
            },
            Packet::CallLogEntryAdded {
                entry: sample_call_log_entry(),
            },
            Packet::ClipboardUpdate {
                content_type: ClipboardType::Text,
                text: Some("copied text".to_string()),
                image_jpeg: None,
            },
            Packet::MediaStateChanged {
                app_name: "Music".to_string(),
                title: "Track".to_string(),
                artist: "Artist".to_string(),
                is_playing: true,
            },
            Packet::MediaCommand {
                action: MediaAction::PlayPause,
            },
            Packet::SyncSmsThreadsRequest {
                since_timestamp_unix: 1_725_000_000,
            },
            Packet::SmsThreadsSyncResponse {
                threads: vec![sample_sms_thread()],
            },
            Packet::SyncSmsMessagesRequest {
                thread_id: "thread-1".to_string(),
                since_timestamp_unix: 1_725_000_000,
            },
            Packet::SmsMessagesSyncResponse {
                thread_id: "thread-1".to_string(),
                messages: vec![sample_sms_message()],
            },
            Packet::SyncCallLogRequest {
                since_timestamp_unix: 1_725_000_000,
            },
            Packet::CallLogSyncResponse {
                entries: vec![sample_call_log_entry()],
            },
            Packet::RequestSmsSubscriptions,
            Packet::SmsSubscriptions {
                subscriptions: vec![SmsSubscription {
                    subscription_id: 7,
                    slot_index: 0,
                    display_name: "Personal".to_string(),
                    carrier_name: "Carrier".to_string(),
                    is_default: true,
                }],
            },
            Packet::SendSmsViaSubscription {
                to: "+15551234567".to_string(),
                body: "on my way".to_string(),
                subscription_id: Some(7),
            },
            Packet::RequestDeviceTelemetry,
            Packet::DeviceTelemetryUpdate {
                telemetry: DeviceTelemetry {
                    battery_level: 73,
                    is_charging: true,
                    wifi_connected: true,
                    bluetooth_enabled: false,
                    sim_signals: vec![SimSignal {
                        subscription_id: 7,
                        slot_index: 0,
                        carrier_name: "Carrier".to_string(),
                        signal_level: 3,
                    }],
                    do_not_disturb_enabled: true,
                    sound_profile: SoundProfile::Vibrate,
                    media_playing: true,
                    find_phone_active: false,
                },
            },
            Packet::DeviceActionRequest {
                action: QuickActionType::FindMyPhone,
            },
            Packet::DeviceActionResult {
                action: QuickActionType::FindMyPhone,
                success: true,
                message: "Phone is ringing".to_string(),
            },
        ]
    }

    #[test]
    fn round_trip_every_packet_variant() {
        for packet in all_variants() {
            let bytes = encode_frame(&packet);
            let decoded =
                decode_frame(&bytes).unwrap_or_else(|e| panic!("decoding {packet:?} failed: {e}"));
            assert_eq!(packet, decoded, "round trip changed the packet");
        }
    }

    #[test]
    fn device_info_fields_survive_round_trip() {
        let packet = sample_device_info();
        let decoded = decode_frame(&encode_frame(&packet)).expect("decode");

        let Packet::DeviceInfo {
            device_id,
            name,
            platform,
            protocol_version,
            tcp_port,
            capabilities,
        } = &packet
        else {
            unreachable!("sample_device_info always builds DeviceInfo");
        };
        let Packet::DeviceInfo {
            device_id: d2,
            name: n2,
            platform: p2,
            protocol_version: v2,
            tcp_port: t2,
            capabilities: c2,
        } = decoded
        else {
            panic!("expected DeviceInfo, got {decoded:?}");
        };

        assert_eq!(&d2, device_id);
        assert_eq!(&n2, name);
        assert_eq!(&p2, platform);
        assert_eq!(&v2, protocol_version);
        assert_eq!(&t2, tcp_port);
        assert_eq!(&c2, capabilities);
    }

    #[test]
    fn packet_type_ids_are_stable() {
        assert_eq!(Packet::Hello.packet_type_id(), Packet::TYPE_HELLO);
        assert_eq!(Packet::Goodbye.packet_type_id(), Packet::TYPE_GOODBYE);
        assert_eq!(Packet::Ping.packet_type_id(), Packet::TYPE_PING);
        assert_eq!(Packet::Pong.packet_type_id(), Packet::TYPE_PONG);
        assert_eq!(
            sample_device_info().packet_type_id(),
            Packet::TYPE_DEVICE_INFO
        );
        assert_eq!(
            Packet::Error {
                message: String::new()
            }
            .packet_type_id(),
            Packet::TYPE_ERROR
        );
        assert_eq!(
            Packet::ListDirectory {
                path: String::new()
            }
            .packet_type_id(),
            Packet::TYPE_LIST_DIRECTORY
        );
        assert_eq!(
            Packet::DirectoryListing {
                path: String::new(),
                entries: Vec::new()
            }
            .packet_type_id(),
            Packet::TYPE_DIRECTORY_LISTING
        );
        assert_eq!(
            Packet::FileOffer {
                transfer_id: sample_transfer_id(),
                path: String::new(),
                size_bytes: 0
            }
            .packet_type_id(),
            Packet::TYPE_FILE_OFFER
        );
        assert_eq!(
            Packet::FileAccept {
                transfer_id: sample_transfer_id()
            }
            .packet_type_id(),
            Packet::TYPE_FILE_ACCEPT
        );
        assert_eq!(
            Packet::FileReject {
                transfer_id: sample_transfer_id(),
                reason: String::new()
            }
            .packet_type_id(),
            Packet::TYPE_FILE_REJECT
        );
        assert_eq!(
            Packet::FileChunk {
                transfer_id: sample_transfer_id(),
                sequence: 0,
                data: Vec::new()
            }
            .packet_type_id(),
            Packet::TYPE_FILE_CHUNK
        );
        assert_eq!(
            Packet::FileChunkAck {
                transfer_id: sample_transfer_id(),
                sequence: 0
            }
            .packet_type_id(),
            Packet::TYPE_FILE_CHUNK_ACK
        );
        assert_eq!(
            Packet::FileComplete {
                transfer_id: sample_transfer_id()
            }
            .packet_type_id(),
            Packet::TYPE_FILE_COMPLETE
        );
        assert_eq!(
            Packet::FileCancel {
                transfer_id: sample_transfer_id(),
                reason: String::new()
            }
            .packet_type_id(),
            Packet::TYPE_FILE_CANCEL
        );
        assert_eq!(
            Packet::RequestThumbnail {
                path: String::new(),
                max_dimension: 0
            }
            .packet_type_id(),
            Packet::TYPE_REQUEST_THUMBNAIL
        );
        assert_eq!(
            Packet::ThumbnailData {
                path: String::new(),
                jpeg_bytes: Vec::new()
            }
            .packet_type_id(),
            Packet::TYPE_THUMBNAIL_DATA
        );
        assert_eq!(
            Packet::NotificationPosted {
                id: String::new(),
                package_name: String::new(),
                app_name: String::new(),
                title: String::new(),
                body: String::new(),
                timestamp_unix: 0,
                app_icon_base64: None,
                can_reply: false,
                actions: Vec::new()
            }
            .packet_type_id(),
            Packet::TYPE_NOTIFICATION_POSTED
        );
        assert_eq!(
            Packet::NotificationDismissed { id: String::new() }.packet_type_id(),
            Packet::TYPE_NOTIFICATION_DISMISSED
        );
        assert_eq!(
            Packet::NotificationSyncRequest.packet_type_id(),
            Packet::TYPE_NOTIFICATION_SYNC_REQUEST
        );
        assert_eq!(
            Packet::NotificationSyncResponse {
                notifications: Vec::new()
            }
            .packet_type_id(),
            Packet::TYPE_NOTIFICATION_SYNC_RESPONSE
        );
        assert_eq!(
            Packet::NotificationActionRequest {
                id: String::new(),
                action_type: NotificationActionType::Dismiss
            }
            .packet_type_id(),
            Packet::TYPE_NOTIFICATION_ACTION_REQUEST
        );
        assert_eq!(
            Packet::RequestSmsThreads.packet_type_id(),
            Packet::TYPE_REQUEST_SMS_THREADS
        );
        assert_eq!(
            Packet::SmsThreadList {
                threads: Vec::new()
            }
            .packet_type_id(),
            Packet::TYPE_SMS_THREAD_LIST
        );
        assert_eq!(
            Packet::RequestSmsMessages {
                thread_id: String::new()
            }
            .packet_type_id(),
            Packet::TYPE_REQUEST_SMS_MESSAGES
        );
        assert_eq!(
            Packet::SmsMessages {
                thread_id: String::new(),
                messages: Vec::new()
            }
            .packet_type_id(),
            Packet::TYPE_SMS_MESSAGES
        );
        assert_eq!(
            Packet::SendSms {
                to: String::new(),
                body: String::new()
            }
            .packet_type_id(),
            Packet::TYPE_SEND_SMS
        );
        assert_eq!(
            Packet::SmsReceived {
                thread_id: String::new(),
                message: sample_sms_message()
            }
            .packet_type_id(),
            Packet::TYPE_SMS_RECEIVED
        );
        assert_eq!(
            Packet::RequestCallLog.packet_type_id(),
            Packet::TYPE_REQUEST_CALL_LOG
        );
        assert_eq!(
            Packet::CallLogEntries {
                entries: Vec::new()
            }
            .packet_type_id(),
            Packet::TYPE_CALL_LOG_ENTRIES
        );
        assert_eq!(
            Packet::CallLogEntryAdded {
                entry: sample_call_log_entry()
            }
            .packet_type_id(),
            Packet::TYPE_CALL_LOG_ENTRY_ADDED
        );
        assert_eq!(
            Packet::ClipboardUpdate {
                content_type: ClipboardType::Text,
                text: None,
                image_jpeg: None
            }
            .packet_type_id(),
            Packet::TYPE_CLIPBOARD_UPDATE
        );
        assert_eq!(
            Packet::MediaStateChanged {
                app_name: String::new(),
                title: String::new(),
                artist: String::new(),
                is_playing: false
            }
            .packet_type_id(),
            Packet::TYPE_MEDIA_STATE_CHANGED
        );
        assert_eq!(
            Packet::MediaCommand {
                action: MediaAction::Next
            }
            .packet_type_id(),
            Packet::TYPE_MEDIA_COMMAND
        );
        assert_eq!(
            Packet::SyncSmsThreadsRequest {
                since_timestamp_unix: 0
            }
            .packet_type_id(),
            Packet::TYPE_SYNC_SMS_THREADS_REQUEST
        );
        assert_eq!(
            Packet::SmsThreadsSyncResponse {
                threads: Vec::new()
            }
            .packet_type_id(),
            Packet::TYPE_SMS_THREADS_SYNC_RESPONSE
        );
        assert_eq!(
            Packet::SyncSmsMessagesRequest {
                thread_id: String::new(),
                since_timestamp_unix: 0
            }
            .packet_type_id(),
            Packet::TYPE_SYNC_SMS_MESSAGES_REQUEST
        );
        assert_eq!(
            Packet::SmsMessagesSyncResponse {
                thread_id: String::new(),
                messages: Vec::new()
            }
            .packet_type_id(),
            Packet::TYPE_SMS_MESSAGES_SYNC_RESPONSE
        );
        assert_eq!(
            Packet::SyncCallLogRequest {
                since_timestamp_unix: 0
            }
            .packet_type_id(),
            Packet::TYPE_SYNC_CALL_LOG_REQUEST
        );
        assert_eq!(
            Packet::CallLogSyncResponse {
                entries: Vec::new()
            }
            .packet_type_id(),
            Packet::TYPE_CALL_LOG_SYNC_RESPONSE
        );
        assert_eq!(
            Packet::RequestSmsSubscriptions.packet_type_id(),
            Packet::TYPE_REQUEST_SMS_SUBSCRIPTIONS
        );
        assert_eq!(
            Packet::SmsSubscriptions {
                subscriptions: Vec::new()
            }
            .packet_type_id(),
            Packet::TYPE_SMS_SUBSCRIPTIONS
        );
        assert_eq!(
            Packet::SendSmsViaSubscription {
                to: String::new(),
                body: String::new(),
                subscription_id: None
            }
            .packet_type_id(),
            Packet::TYPE_SEND_SMS_VIA_SUBSCRIPTION
        );
        assert_eq!(
            Packet::RequestDeviceTelemetry.packet_type_id(),
            Packet::TYPE_REQUEST_DEVICE_TELEMETRY
        );
        assert_eq!(
            Packet::DeviceTelemetryUpdate {
                telemetry: DeviceTelemetry {
                    battery_level: 0,
                    is_charging: false,
                    wifi_connected: false,
                    bluetooth_enabled: false,
                    sim_signals: Vec::new(),
                    do_not_disturb_enabled: false,
                    sound_profile: SoundProfile::Normal,
                    media_playing: false,
                    find_phone_active: false,
                }
            }
            .packet_type_id(),
            Packet::TYPE_DEVICE_TELEMETRY_UPDATE
        );
        assert_eq!(
            Packet::DeviceActionRequest {
                action: QuickActionType::ToggleDoNotDisturb
            }
            .packet_type_id(),
            Packet::TYPE_DEVICE_ACTION_REQUEST
        );
        assert_eq!(
            Packet::DeviceActionResult {
                action: QuickActionType::ToggleDoNotDisturb,
                success: false,
                message: String::new()
            }
            .packet_type_id(),
            Packet::TYPE_DEVICE_ACTION_RESULT
        );
    }

    #[test]
    fn capabilities_flag_combination_and_checking() {
        let caps = Capabilities::CLIPBOARD | Capabilities::FILE_TRANSFER;
        assert!(caps.contains(Capabilities::CLIPBOARD));
        assert!(caps.contains(Capabilities::FILE_TRANSFER));
        assert!(!caps.contains(Capabilities::NOTIFICATIONS));
        assert!(!caps.contains(Capabilities::SMS));
        assert!(!caps.contains(Capabilities::BATTERY));
        assert!(!caps.contains(Capabilities::CAMERA));
        assert!(!caps.contains(Capabilities::SCREEN_SHARE));
        assert!(!caps.contains(Capabilities::CALL_LOG));
        assert!(!caps.contains(Capabilities::AUDIO_CONTROL));

        // Every advertised flag is a distinct, non-overlapping bit.
        let all = Capabilities::all().bits();
        let sum = Capabilities::CLIPBOARD.bits()
            | Capabilities::FILE_TRANSFER.bits()
            | Capabilities::NOTIFICATIONS.bits()
            | Capabilities::SMS.bits()
            | Capabilities::BATTERY.bits()
            | Capabilities::CAMERA.bits()
            | Capabilities::SCREEN_SHARE.bits()
            | Capabilities::CALL_LOG.bits()
            | Capabilities::AUDIO_CONTROL.bits();
        assert_eq!(all, sum, "capability bits must not overlap");
        assert_eq!(sum.count_ones(), 9, "expected exactly 9 distinct flags");
    }

    #[test]
    fn capabilities_round_trip_through_device_info() {
        let packet = Packet::DeviceInfo {
            device_id: Uuid::new_v4(),
            name: "Cap Test".to_string(),
            platform: Platform::Windows,
            protocol_version: PROTOCOL_VERSION,
            tcp_port: 4555,
            capabilities: Capabilities::CLIPBOARD | Capabilities::NOTIFICATIONS,
        };
        let decoded = decode_frame(&encode_frame(&packet)).expect("decode");
        let Packet::DeviceInfo { capabilities, .. } = decoded else {
            panic!("expected DeviceInfo, got {decoded:?}");
        };
        assert!(capabilities.contains(Capabilities::CLIPBOARD));
        assert!(capabilities.contains(Capabilities::NOTIFICATIONS));
        assert!(!capabilities.contains(Capabilities::FILE_TRANSFER));
    }

    #[test]
    fn frame_layout_is_length_version_type_payload() {
        let bytes = encode_frame(&Packet::Ping);
        let declared = u32::from_le_bytes(bytes[..4].try_into().unwrap());
        assert_eq!(
            declared as usize,
            bytes.len() - 4,
            "length covers version+type+payload"
        );
        assert_eq!(bytes[4], PROTOCOL_VERSION);
        assert_eq!(bytes[5], Packet::TYPE_PING);
    }

    #[test]
    fn rejects_frame_declaring_more_than_max_frame_size() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&(MAX_FRAME_SIZE + 1).to_le_bytes());
        // The version/type/payload bytes are irrelevant — the length check
        // must fire before anything reads them.
        bytes.push(PROTOCOL_VERSION);
        bytes.push(Packet::TYPE_PING);

        match decode_frame(&bytes) {
            Err(FrameError::TooLarge { declared }) => {
                assert_eq!(declared, MAX_FRAME_SIZE + 1);
            }
            other => panic!("expected TooLarge, got {other:?}"),
        }
    }

    #[test]
    fn rejects_truncated_frame() {
        // Head truncated: not even the 4-byte length field is present.
        assert!(matches!(
            decode_frame(&[0x00, 0x01]),
            Err(FrameError::Truncated {
                expected: 4,
                got: 2
            })
        ));

        // Tail truncated: the length field claims more bytes than are present.
        let encoded = encode_frame(&Packet::Ping);
        let cut = &encoded[..encoded.len() - 2];
        assert!(matches!(
            decode_frame(cut),
            Err(FrameError::Truncated { .. })
        ));
    }

    #[test]
    fn rejects_unsupported_protocol_version() {
        let mut bytes = encode_frame(&Packet::Ping);
        bytes[4] = PROTOCOL_VERSION + 1;
        match decode_frame(&bytes) {
            Err(FrameError::BadProtocolVersion { got, expected }) => {
                assert_eq!(got, PROTOCOL_VERSION + 1);
                assert_eq!(expected, PROTOCOL_VERSION);
            }
            other => panic!("expected BadProtocolVersion, got {other:?}"),
        }
    }

    #[test]
    fn rejects_unknown_packet_type() {
        let ping = encode_frame(&Packet::Ping);
        let content_len = (ping.len() - 4) as u32;

        let mut bytes = Vec::new();
        bytes.extend_from_slice(&content_len.to_le_bytes());
        bytes.push(PROTOCOL_VERSION);
        bytes.push(0x7F); // no such packet type
        bytes.extend_from_slice(&ping[6..]); // bincode payload of Ping

        assert!(matches!(
            decode_frame(&bytes),
            Err(FrameError::UnknownPacketType(0x7F))
        ));
    }

    #[test]
    fn rejects_type_byte_mismatching_variant() {
        let pong = encode_frame(&Packet::Pong);
        let content_len = (pong.len() - 4) as u32;

        let mut bytes = Vec::new();
        bytes.extend_from_slice(&content_len.to_le_bytes());
        bytes.push(PROTOCOL_VERSION);
        bytes.push(Packet::TYPE_PING); // lies: the payload is really a Pong
        bytes.extend_from_slice(&pong[6..]);

        assert!(matches!(
            decode_frame(&bytes),
            Err(FrameError::TypeMismatch {
                declared: 0x03,
                actual: 0x04
            })
        ));
    }

    #[test]
    fn file_chunk_at_max_chunk_size_round_trips() {
        let packet = Packet::FileChunk {
            transfer_id: sample_transfer_id(),
            sequence: 42,
            data: vec![0xAB; MAX_CHUNK_SIZE],
        };

        let decoded = decode_frame(&encode_frame(&packet)).expect("decode max-size file chunk");
        assert_eq!(packet, decoded);
    }

    #[test]
    fn rejects_file_chunk_over_max_chunk_size() {
        let packet = Packet::FileChunk {
            transfer_id: sample_transfer_id(),
            sequence: 42,
            data: vec![0xAB; MAX_CHUNK_SIZE + 1],
        };

        match decode_frame(&encode_frame(&packet)) {
            Err(FrameError::PayloadTooLarge {
                packet,
                limit,
                actual,
            }) => {
                assert_eq!(packet, "FileChunk");
                assert_eq!(limit, MAX_CHUNK_SIZE);
                assert_eq!(actual, MAX_CHUNK_SIZE + 1);
            }
            other => panic!("expected PayloadTooLarge for FileChunk, got {other:?}"),
        }
    }

    #[test]
    fn rejects_thumbnail_data_over_max_thumbnail_size() {
        let packet = Packet::ThumbnailData {
            path: "/DCIM/Camera/photo.jpg".to_string(),
            jpeg_bytes: vec![0xEE; MAX_THUMBNAIL_SIZE + 1],
        };

        match decode_frame(&encode_frame(&packet)) {
            Err(FrameError::PayloadTooLarge {
                packet,
                limit,
                actual,
            }) => {
                assert_eq!(packet, "ThumbnailData");
                assert_eq!(limit, MAX_THUMBNAIL_SIZE);
                assert_eq!(actual, MAX_THUMBNAIL_SIZE + 1);
            }
            other => panic!("expected PayloadTooLarge for ThumbnailData, got {other:?}"),
        }
    }

    #[test]
    fn rejects_clipboard_image_over_max_thumbnail_size() {
        let packet = Packet::ClipboardUpdate {
            content_type: ClipboardType::Image,
            text: None,
            image_jpeg: Some(vec![0xEE; MAX_THUMBNAIL_SIZE + 1]),
        };

        match decode_frame(&encode_frame(&packet)) {
            Err(FrameError::PayloadTooLarge {
                packet,
                limit,
                actual,
            }) => {
                assert_eq!(packet, "ClipboardUpdate");
                assert_eq!(limit, MAX_THUMBNAIL_SIZE);
                assert_eq!(actual, MAX_THUMBNAIL_SIZE + 1);
            }
            other => panic!("expected PayloadTooLarge for ClipboardUpdate, got {other:?}"),
        }
    }
}
