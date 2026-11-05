//! Round-trip and framing safety tests for the Echo wire protocol.
//!
//! The tests live outside the production protocol module so the public wire
//! contract stays easy to scan while retaining coverage for every packet type.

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
        Packet::ShareFileRequest {
            path: "/storage/emulated/0/Download/report.pdf".to_string(),
        },
        Packet::RequestComputerTelemetry,
        Packet::ComputerTelemetryUpdate {
            telemetry: ComputerTelemetry {
                wifi_connected: true,
                wifi_link_mbps: Some(240),
                battery_level: Some(84),
                on_ac_power: true,
            },
        },
        Packet::ShowPhoneNotification {
            id: "desktop-test-1".to_string(),
            app_name: "Echo Desktop".to_string(),
            title: "Test notification".to_string(),
            body: "This notification was sent to the phone".to_string(),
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
    assert_eq!(
        Packet::RequestComputerTelemetry.packet_type_id(),
        Packet::TYPE_REQUEST_COMPUTER_TELEMETRY
    );
    assert_eq!(
        Packet::ComputerTelemetryUpdate {
            telemetry: ComputerTelemetry {
                wifi_connected: false,
                wifi_link_mbps: None,
                battery_level: None,
                on_ac_power: false,
            }
        }
        .packet_type_id(),
        Packet::TYPE_COMPUTER_TELEMETRY_UPDATE
    );
    assert_eq!(
        Packet::ShareFileRequest {
            path: String::new(),
        }
        .packet_type_id(),
        Packet::TYPE_SHARE_FILE_REQUEST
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
