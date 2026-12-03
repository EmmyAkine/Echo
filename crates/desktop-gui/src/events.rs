//! Translation of transport events into frontend and CLI events.
//!
//! These functions are kept together so their responsibility is visible to
//! contributors without requiring them to read the application bootstrap.

use super::*;
use crate::storage::DesktopSettings;

pub(crate) fn native_notification_id(id: &str) -> i32 {
    let hash = id.bytes().fold(2_166_136_261_u32, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(16_777_619)
    });
    (hash & i32::MAX as u32) as i32
}

pub(crate) fn native_notification_title(app_name: &str, title: &str) -> String {
    match (app_name.trim(), title.trim()) {
        ("", "") => "Echo Phone".to_owned(),
        ("", title) => title.to_owned(),
        (app_name, "") => app_name.to_owned(),
        (app_name, title) => format!("{app_name} \u{2022} {title}"),
    }
}

pub(crate) fn show_native_notification(
    app: &tauri::AppHandle,
    id: &str,
    app_name: &str,
    title: &str,
    body: &str,
    settings: &DesktopSettings,
) {
    if !settings.desktop_notifications || !settings.notifications_sync {
        return;
    }
    let hide_contents = settings.privacy_mode;
    let mut notification = app
        .notification()
        .builder()
        .id(native_notification_id(id))
        .title(if hide_contents { "New notification from Echo Phone".to_owned() } else { native_notification_title(app_name, title) });
    if let Some(sound) = match settings.notification_sound.as_str() {
        "Windows Default / Subdued Chime" => Some("Default"),
        // These use separate Windows system sound identities.  The former
        // IM/SMS pairing can resolve to the same OEM sound scheme, making the
        // choices indistinguishable on some machines.
        "Soft Echo Pulse" => Some("Reminder"),
        "Minimalist Click" => Some("IM"),
        "None (Mute)" => None,
        _ => Some("Default"),
    } {
        notification = notification.sound(sound);
    }
    if !hide_contents && !body.trim().is_empty() {
        notification = notification.body(body.trim());
    }
    if let Err(error) = notification.show() {
        tracing::warn!(%error, notification_id = %id, "native desktop notification failed");
    }
}

pub(crate) fn emit_transfer_started(
    app: &tauri::AppHandle,
    transfer_id: Uuid,
    path: &str,
    bytes_total: u64,
) {
    let _ = app.emit(
        "echo://event",
        UiEvent {
            kind: "transfer-started".to_owned(),
            message: "Transfer negotiation started".to_owned(),
            device_name: None,
            state: None,
            pairing_code: None,
            fingerprint: None,
            path: Some(path.to_owned()),
            entries: None,
            thumbnail_bytes: None,
            transfer_id: Some(transfer_id),
            bytes_done: Some(0),
            bytes_total: Some(bytes_total),
            notifications: None,
            notification_id: None,
            package_name: None,
            app_name: None,
            title: None,
            body: None,
            timestamp_unix: None,
            app_icon_base64: None,
            can_reply: None,
            notification_actions: None,
            telemetry: None,
            quick_action: None,
            action_success: None,
        },
    );
}

pub(crate) fn emit_event(
    app: &tauri::AppHandle,
    event: &Event,
    pending_pairing: &Arc<Mutex<Option<UiEvent>>>,
    telemetry_logs_enabled: bool,
) {
    let (kind, pairing_code, fingerprint) = match event {
        Event::PairingRequired {
            code,
            peer_fingerprint,
        } => (
            "pairing-required".to_owned(),
            Some(code.clone()),
            Some(fingerprint_text(peer_fingerprint)),
        ),
        Event::PairingConfirmed => ("pairing-confirmed".to_owned(), None, None),
        Event::PairingRejected => ("pairing-rejected".to_owned(), None, None),
        Event::StateChanged { .. } => ("state-changed".to_owned(), None, None),
        Event::Connected { .. } => ("connected".to_owned(), None, None),
        Event::DeviceInfoReceived { .. } => ("device-info".to_owned(), None, None),
        Event::Disconnected { .. } => ("disconnected".to_owned(), None, None),
        Event::DirectoryListingReceived { .. } => ("directory-listing".to_owned(), None, None),
        Event::ThumbnailDataReceived { .. } => ("thumbnail-data".to_owned(), None, None),
        Event::TransferProgress { .. } => ("transfer-progress".to_owned(), None, None),
        Event::TransferComplete { .. } => ("transfer-complete".to_owned(), None, None),
        Event::TransferFailed { .. } => ("transfer-failed".to_owned(), None, None),
        Event::SmsThreadListReceived { .. } => ("sms-threads".to_owned(), None, None),
        Event::SmsMessagesReceived { .. } => ("sms-messages".to_owned(), None, None),
        Event::SmsReceived { .. } => ("sms-received".to_owned(), None, None),
        Event::SmsSubscriptionsReceived { .. } => ("sms-subscriptions".to_owned(), None, None),
        Event::CallLogEntriesReceived { .. } => ("call-log".to_owned(), None, None),
        Event::CallLogEntryAdded { .. } => ("call-log-entry".to_owned(), None, None),
        Event::NotificationPosted { .. } => ("notification-posted".to_owned(), None, None),
        Event::NotificationDismissed { .. } => ("notification-dismissed".to_owned(), None, None),
        Event::NotificationSyncResponse { .. } => ("notification-sync".to_owned(), None, None),
        Event::DeviceTelemetryReceived { .. } => ("device-telemetry".to_owned(), None, None),
        Event::DeviceActionResultReceived { .. } => ("quick-action-result".to_owned(), None, None),
        Event::ClipboardUpdateReceived { .. } => ("clipboard-updated".to_owned(), None, None),
        Event::ErrorReceived { .. } => ("error".to_owned(), None, None),
        _ => ("event".to_owned(), None, None),
    };
    if telemetry_logs_enabled || !matches!(event, Event::DeviceTelemetryReceived { .. }) {
        tracing::info!(event_kind = %kind, "desktop received transport event");
    }
    let state = match event {
        Event::StateChanged { to, .. } => Some(state_text(to)),
        Event::Disconnected { reason } => Some(format!("Disconnected: {reason}")),
        _ => None,
    };
    let message = event_message(event);
    let payload = UiEvent {
        kind,
        message,
        device_name: match event {
            Event::DeviceInfoReceived { name, .. } => Some(name.clone()),
            _ => None,
        },
        state,
        pairing_code,
        fingerprint,
        path: match event {
            Event::DirectoryListingReceived { path, .. }
            | Event::ThumbnailDataReceived { path, .. }
            | Event::ListDirectoryRequested { path }
            | Event::ThumbnailRequested { path, .. } => Some(path.clone()),
            Event::ErrorReceived { message } => error_path(message),
            _ => None,
        },
        entries: match event {
            Event::DirectoryListingReceived { entries, .. } => Some(entries.clone()),
            _ => None,
        },
        thumbnail_bytes: match event {
            Event::ThumbnailDataReceived { jpeg_bytes, .. } => Some(jpeg_bytes.clone()),
            _ => None,
        },
        transfer_id: match event {
            Event::TransferProgress { transfer_id, .. }
            | Event::TransferComplete { transfer_id }
            | Event::TransferFailed { transfer_id, .. } => Some(*transfer_id),
            _ => None,
        },
        bytes_done: match event {
            Event::TransferProgress { bytes_done, .. } => Some(*bytes_done),
            _ => None,
        },
        bytes_total: match event {
            Event::TransferProgress { bytes_total, .. } => Some(*bytes_total),
            _ => None,
        },
        notification_id: match event {
            Event::NotificationPosted { id, .. } | Event::NotificationDismissed { id } => {
                Some(id.clone())
            }
            _ => None,
        },
        package_name: match event {
            Event::NotificationPosted { package_name, .. } => Some(package_name.clone()),
            _ => None,
        },
        app_name: match event {
            Event::NotificationPosted { app_name, .. } => Some(app_name.clone()),
            _ => None,
        },
        title: match event {
            Event::NotificationPosted { title, .. } => Some(title.clone()),
            _ => None,
        },
        body: match event {
            Event::NotificationPosted { body, .. } => Some(body.clone()),
            _ => None,
        },
        timestamp_unix: match event {
            Event::NotificationPosted { timestamp_unix, .. } => Some(*timestamp_unix),
            _ => None,
        },
        app_icon_base64: match event {
            Event::NotificationPosted {
                app_icon_base64, ..
            } => app_icon_base64.clone(),
            _ => None,
        },
        can_reply: match event {
            Event::NotificationPosted { can_reply, .. } => Some(*can_reply),
            _ => None,
        },
        notification_actions: match event {
            Event::NotificationPosted { actions, .. } => Some(actions.clone()),
            _ => None,
        },
        notifications: match event {
            Event::NotificationSyncResponse { notifications } => Some(notifications.clone()),
            _ => None,
        },
        telemetry: match event {
            Event::DeviceTelemetryReceived { telemetry } => Some(telemetry.clone()),
            _ => None,
        },
        quick_action: match event {
            Event::DeviceActionResultReceived { action, .. } => Some(*action),
            _ => None,
        },
        action_success: match event {
            Event::DeviceActionResultReceived { success, .. } => Some(*success),
            _ => None,
        },
    };
    if let Ok(mut pending) = pending_pairing.lock() {
        match event {
            Event::PairingRequired { .. } => *pending = Some(payload.clone()),
            Event::PairingConfirmed | Event::PairingRejected => *pending = None,
            _ => {}
        }
    }
    let _ = app.emit("echo://event", payload);
}

pub(crate) fn emit_log(app: &tauri::AppHandle, message: String) {
    let _ = app.emit(
        "echo://event",
        UiEvent {
            kind: "log".to_owned(),
            message,
            device_name: None,
            state: None,
            pairing_code: None,
            fingerprint: None,
            path: None,
            entries: None,
            thumbnail_bytes: None,
            transfer_id: None,
            bytes_done: None,
            bytes_total: None,
            notifications: None,
            notification_id: None,
            package_name: None,
            app_name: None,
            title: None,
            body: None,
            timestamp_unix: None,
            app_icon_base64: None,
            can_reply: None,
            notification_actions: None,
            telemetry: None,
            quick_action: None,
            action_success: None,
        },
    );
}

pub(crate) fn broadcast_event(subscribers: &Subscribers, event: &Event) {
    let line = control_event_line(event);
    if let Ok(mut values) = subscribers.lock() {
        values.retain(|subscriber| subscriber.try_send(line.clone()).is_ok());
    }
}

pub(crate) fn control_event_line(event: &Event) -> String {
    match event {
        Event::StateChanged { to, .. } => {
            local_control::response_event_fields("STATE_CHANGED", &[state_text(to)])
        }
        Event::DirectoryListingReceived { path, entries } => {
            let entries = serde_json::to_string(entries).unwrap_or_else(|_| "[]".to_owned());
            local_control::response_event_fields("DIRECTORY_LISTING", &[path.clone(), entries])
        }
        Event::TransferProgress {
            transfer_id,
            bytes_done,
            bytes_total,
        } => local_control::response_event_fields(
            "TRANSFER_PROGRESS",
            &[
                transfer_id.to_string(),
                bytes_done.to_string(),
                bytes_total.to_string(),
            ],
        ),
        Event::TransferComplete { transfer_id } => {
            local_control::response_event_fields("TRANSFER_COMPLETE", &[transfer_id.to_string()])
        }
        Event::TransferFailed {
            transfer_id,
            reason,
        } => local_control::response_event_fields(
            "TRANSFER_FAILED",
            &[transfer_id.to_string(), reason.clone()],
        ),
        _ => local_control::response_event(&event_message(event)),
    }
}

pub(crate) fn event_message(event: &Event) -> String {
    match event {
        Event::ErrorReceived { message } => message.clone(),
        Event::NotificationPosted {
            app_name, title, ..
        } => {
            let summary = if title.is_empty() {
                "New notification"
            } else {
                title
            };
            format!("Notification from {app_name}: {summary}")
        }
        Event::NotificationDismissed { .. } => "Notification dismissed".to_owned(),
        Event::NotificationSyncResponse { notifications } => {
            format!("{} active notifications synchronized", notifications.len())
        }
        Event::SmsThreadListReceived { threads } => {
            format!("{} SMS conversations synchronized", threads.len())
        }
        Event::SmsMessagesReceived {
            thread_id,
            messages,
        } => format!(
            "{} SMS messages synchronized for thread {thread_id}",
            messages.len()
        ),
        Event::SmsReceived { thread_id, .. } => {
            format!("New SMS cached for thread {thread_id}")
        }
        Event::SmsSubscriptionsReceived { subscriptions } => {
            format!("{} active SMS subscriptions available", subscriptions.len())
        }
        Event::CallLogEntriesReceived { entries } => {
            format!("{} call-log entries synchronized", entries.len())
        }
        Event::CallLogEntryAdded { .. } => "New call-log entry cached".to_owned(),
        Event::SmsThreadsSyncRequested {
            since_timestamp_unix,
        } => format!("SMS conversation sync requested since {since_timestamp_unix}"),
        Event::SmsMessagesSyncRequested {
            thread_id,
            since_timestamp_unix,
        } => format!(
            "SMS message sync requested for thread {thread_id} since {since_timestamp_unix}"
        ),
        Event::CallLogSyncRequested {
            since_timestamp_unix,
        } => format!("Call-log sync requested since {since_timestamp_unix}"),
        Event::DeviceTelemetryReceived { telemetry } => format!(
            "Device telemetry updated: battery {}%, {} SIM{}",
            telemetry.battery_level,
            telemetry.sim_signals.len(),
            if telemetry.sim_signals.len() == 1 {
                ""
            } else {
                "s"
            }
        ),
        Event::DeviceActionResultReceived { message, .. } => message.clone(),
        Event::ClipboardUpdateReceived { .. } => "Cross-device clipboard updated".to_owned(),
        _ => format!("{event:?}"),
    }
}

pub(crate) fn state_text(state: &ConnectionState) -> String {
    match state {
        ConnectionState::Idle => "Idle".to_owned(),
        ConnectionState::Discovering => "Discovering".to_owned(),
        ConnectionState::Connecting => "Connecting".to_owned(),
        ConnectionState::Connected => "Connected".to_owned(),
        ConnectionState::Reconnecting => "Reconnecting".to_owned(),
        ConnectionState::Disconnected(reason) => format!("Disconnected: {reason}"),
    }
}

pub(crate) fn fingerprint_text(fingerprint: &[u8; 32]) -> String {
    transport::keys::fingerprint_hex(fingerprint)
}

pub(crate) fn error_path(message: &str) -> Option<String> {
    ["list directory failed for ", "thumbnail failed for "]
        .iter()
        .find_map(|prefix| {
            message
                .strip_prefix(prefix)
                .and_then(|rest| rest.split_once(": ").map(|(path, _)| path.to_owned()))
        })
}
