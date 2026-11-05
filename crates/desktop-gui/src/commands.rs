//! Tauri commands exposed to the desktop frontend.
//!
//! These functions are kept together so their responsibility is visible to
//! contributors without requiring them to read the application bootstrap.

use super::*;
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub(crate) struct PairingQrPayload {
    pub(crate) payload: String,
    pub(crate) fingerprint: String,
}

#[tauri::command]
pub(crate) fn desktop_status(state: tauri::State<'_, AppState>) -> StatusPayload {
    let connection = state
        .status
        .lock()
        .map(|value| value.clone())
        .unwrap_or(ConnectionState::Idle);
    StatusPayload {
        owner: "desktop-gui".to_owned(),
        control: local_control::CONTROL_PROTOCOL_VERSION,
        state: state_text(&connection),
        device_id: state.core.device_id().to_string(),
        fingerprint: fingerprint_text(&state.core.local_fingerprint()),
    }
}

#[tauri::command]
pub(crate) fn device_info(state: tauri::State<'_, AppState>) -> DeviceInfo {
    DeviceInfo {
        device_id: state.core.device_id().to_string(),
        fingerprint: fingerprint_text(&state.core.local_fingerprint()),
    }
}

#[tauri::command]
pub(crate) fn pairing_qr(state: tauri::State<'_, AppState>) -> Result<PairingQrPayload, String> {
    let fingerprint = fingerprint_text(&state.core.local_fingerprint());
    let payload = serde_json::json!({
        "v": 1,
        "fingerprint": fingerprint,
        "name": "Echo Desktop",
    })
    .to_string();
    Ok(PairingQrPayload {
        payload,
        fingerprint,
    })
}

#[tauri::command]
pub(crate) fn pending_pairing(state: tauri::State<'_, AppState>) -> Option<UiEvent> {
    state
        .pending_pairing
        .lock()
        .ok()
        .and_then(|value| value.clone())
}

#[tauri::command]
pub(crate) fn request_directory(
    path: String,
    state: tauri::State<'_, AppState>,
) -> Result<String, String> {
    dispatch_control(&state.command_tx, ControlCommand::List { path })
}

#[tauri::command]
pub(crate) fn request_thumbnail(
    path: String,
    max_dimension: u32,
    state: tauri::State<'_, AppState>,
) -> Result<String, String> {
    dispatch_control(
        &state.command_tx,
        ControlCommand::Thumbnail {
            path,
            max_dimension,
        },
    )
}

#[tauri::command]
pub(crate) fn request_sms_threads(state: tauri::State<'_, AppState>) -> Result<String, String> {
    dispatch_control(
        &state.command_tx,
        ControlCommand::SendPacket {
            packet: Packet::RequestSmsThreads,
        },
    )
}

#[tauri::command]
pub(crate) fn request_sms_messages(
    thread_id: String,
    state: tauri::State<'_, AppState>,
) -> Result<String, String> {
    dispatch_control(
        &state.command_tx,
        ControlCommand::SendPacket {
            packet: Packet::RequestSmsMessages { thread_id },
        },
    )
}

#[tauri::command]
pub(crate) fn get_sms_threads(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<protocol::SmsThreadSummary>, String> {
    let threads = state.productivity.sms_threads()?;
    let latest = state.productivity.latest_sms_thread_timestamp()?;
    queue_sync_packet(
        &state,
        Packet::SyncSmsThreadsRequest {
            since_timestamp_unix: overlap_timestamp(latest),
        },
    )?;
    Ok(threads)
}

#[tauri::command]
pub(crate) fn get_sms_messages(
    thread_id: String,
    state: tauri::State<'_, AppState>,
) -> Result<Vec<protocol::SmsMessage>, String> {
    let thread_id = thread_id.trim();
    if thread_id.is_empty() {
        return Err("SMS thread is required".to_owned());
    }
    let messages = state.productivity.sms_messages(thread_id)?;
    let latest = state.productivity.latest_sms_message_timestamp(thread_id)?;
    queue_sync_packet(
        &state,
        Packet::SyncSmsMessagesRequest {
            thread_id: thread_id.to_owned(),
            since_timestamp_unix: overlap_timestamp(latest),
        },
    )?;
    Ok(messages)
}

#[tauri::command]
pub(crate) fn send_sms(
    thread_id: String,
    phone_number: String,
    message: String,
    subscription_id: Option<i32>,
    state: tauri::State<'_, AppState>,
) -> Result<String, String> {
    let _thread_id = thread_id.trim();
    let phone_number = phone_number.trim();
    let message = message.trim();
    if phone_number.is_empty() {
        return Err("SMS phone number is required".to_owned());
    }
    if message.is_empty() {
        return Err("SMS message must not be empty".to_owned());
    }
    dispatch_control(
        &state.command_tx,
        ControlCommand::SendPacket {
            packet: Packet::SendSmsViaSubscription {
                to: phone_number.to_owned(),
                body: message.to_owned(),
                subscription_id,
            },
        },
    )
}

#[tauri::command]
pub(crate) fn request_sms_subscriptions(
    state: tauri::State<'_, AppState>,
) -> Result<String, String> {
    dispatch_control(
        &state.command_tx,
        ControlCommand::SendPacket {
            packet: Packet::RequestSmsSubscriptions,
        },
    )
}

#[tauri::command]
pub(crate) fn request_call_log(state: tauri::State<'_, AppState>) -> Result<String, String> {
    dispatch_control(
        &state.command_tx,
        ControlCommand::SendPacket {
            packet: Packet::RequestCallLog,
        },
    )
}

#[tauri::command]
pub(crate) fn get_call_logs(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<protocol::CallLogEntry>, String> {
    let entries = state.productivity.call_logs()?;
    let latest = state.productivity.latest_call_timestamp()?;
    queue_sync_packet(
        &state,
        Packet::SyncCallLogRequest {
            since_timestamp_unix: overlap_timestamp(latest),
        },
    )?;
    Ok(entries)
}

#[tauri::command]
pub(crate) fn request_device_telemetry(state: tauri::State<'_, AppState>) -> Result<(), String> {
    queue_sync_packet(&state, Packet::RequestDeviceTelemetry)
}

#[tauri::command]
pub(crate) fn trigger_quick_action(
    action: protocol::QuickActionType,
    state: tauri::State<'_, AppState>,
) -> Result<(), String> {
    queue_sync_packet(&state, Packet::DeviceActionRequest { action })
}

#[tauri::command]
pub(crate) fn restart_connection(state: tauri::State<'_, AppState>) -> Result<String, String> {
    let (response_tx, response_rx) = std_mpsc::channel();
    state
        .command_tx
        .send(GuiCommand::RestartConnection {
            response: response_tx,
        })
        .map_err(|_| "desktop GUI command loop is unavailable".to_owned())?;
    response_rx
        .recv_timeout(std::time::Duration::from_secs(5))
        .map_err(|_| "connection restart timed out".to_owned())
        .and_then(|response| {
            if response.starts_with("OK\t") {
                Ok(local_control::decode_response_message(&response).unwrap_or(response))
            } else {
                Err(local_control::decode_response_message(&response).unwrap_or(response))
            }
        })
}

#[tauri::command]
pub(crate) fn set_clipboard_sync(
    enabled: bool,
    state: tauri::State<'_, AppState>,
) -> Result<(), String> {
    persist_clipboard_sync_setting(enabled)?;
    state.clipboard_enabled.store(enabled, Ordering::Relaxed);
    state.clipboard_configured.store(true, Ordering::Relaxed);
    tracing::info!(enabled, "clipboard sync setting changed");
    Ok(())
}

#[tauri::command]
pub(crate) fn clipboard_sync_enabled(state: tauri::State<'_, AppState>) -> Option<bool> {
    state
        .clipboard_configured
        .load(Ordering::Relaxed)
        .then(|| state.clipboard_enabled.load(Ordering::Relaxed))
}

pub(crate) fn start_clipboard_watcher(
    command_tx: tokio::sync::mpsc::UnboundedSender<GuiCommand>,
    status: Arc<Mutex<ConnectionState>>,
    enabled: Arc<AtomicBool>,
    suppression: Arc<Mutex<Option<String>>>,
) {
    let _ = thread::Builder::new()
        .name("echo-clipboard".to_owned())
        .spawn(move || {
            let Ok(mut clipboard) = arboard::Clipboard::new() else {
                tracing::warn!("Windows clipboard integration is unavailable");
                return;
            };
            tracing::info!("Windows clipboard watcher started");
            let mut last_seen: Option<String> = None;
            let mut was_enabled = false;
            let mut was_connected = false;
            loop {
                let is_enabled = enabled.load(Ordering::Relaxed);
                if !is_enabled {
                    if was_enabled {
                        tracing::info!("clipboard watcher paused because sync is disabled");
                    }
                    was_enabled = false;
                    was_connected = false;
                    last_seen = None;
                    thread::sleep(std::time::Duration::from_millis(500));
                    continue;
                }
                let connected = status
                    .lock()
                    .map(|value| matches!(*value, ConnectionState::Connected))
                    .unwrap_or(false);
                if !connected {
                    if was_connected {
                        tracing::info!("clipboard watcher paused because the phone disconnected");
                    }
                    was_connected = false;
                    thread::sleep(std::time::Duration::from_millis(500));
                    continue;
                }
                if let Ok(text) = clipboard.get_text() {
                    let should_send = !was_enabled
                        || !was_connected
                        || last_seen.as_deref() != Some(text.as_str());
                    was_enabled = true;
                    was_connected = true;
                    if should_send {
                        let suppressed = suppression
                            .lock()
                            .ok()
                            .and_then(|mut value| value.take())
                            .as_deref()
                            == Some(text.as_str());
                        last_seen = Some(text.clone());
                        if !suppressed {
                            tracing::info!(characters = text.chars().count(), "desktop clipboard change detected; queueing for phone");
                            let (response, result) = std_mpsc::channel();
                            if command_tx.send(GuiCommand::Control {
                                command: ControlCommand::SendPacket {
                                    packet: Packet::ClipboardUpdate {
                                        content_type: protocol::ClipboardType::Text,
                                        text: Some(text),
                                        image_jpeg: None,
                                    },
                                },
                                response,
                            }).is_ok() {
                                match result.recv_timeout(std::time::Duration::from_secs(2)) {
                                    Ok(value) if value.starts_with("OK\t") => {
                                        tracing::info!("desktop clipboard packet sent to phone");
                                    }
                                    Ok(value) => tracing::warn!(response = %value.trim(), "desktop clipboard sync failed"),
                                    Err(error) => tracing::warn!(%error, "desktop clipboard sync response timed out"),
                                }
                        } else {
                            tracing::info!("desktop clipboard echo suppressed after phone update");
                        }
                        }
                    }
                }
                thread::sleep(std::time::Duration::from_millis(500));
            }
        });
}

pub(crate) fn overlap_timestamp(timestamp: u64) -> u64 {
    timestamp.saturating_sub(u64::from(timestamp > 0))
}

pub(crate) fn queue_sync_packet(state: &AppState, packet: Packet) -> Result<(), String> {
    let connected = state
        .status
        .lock()
        .map(|status| matches!(*status, ConnectionState::Connected))
        .unwrap_or(false);
    if !connected {
        return Ok(());
    }
    let (response, _ignored) = std_mpsc::channel();
    state
        .command_tx
        .send(GuiCommand::Control {
            command: ControlCommand::SendPacket { packet },
            response,
        })
        .map_err(|_| "desktop GUI command loop is unavailable".to_owned())
}

#[tauri::command]
pub(crate) fn cached_notifications(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<protocol::NotificationPostedData>, String> {
    state.notifications.list()
}

pub(crate) fn send_notification_action(
    id: String,
    action_type: protocol::NotificationActionType,
    state: &tauri::State<'_, AppState>,
) -> Result<String, String> {
    dispatch_control(
        &state.command_tx,
        ControlCommand::SendPacket {
            packet: Packet::NotificationActionRequest { id, action_type },
        },
    )
}

#[tauri::command]
pub(crate) fn dismiss_notification(
    id: String,
    state: tauri::State<'_, AppState>,
) -> Result<String, String> {
    let response = send_notification_action(
        id.clone(),
        protocol::NotificationActionType::Dismiss,
        &state,
    )?;
    state.notifications.remove(&id)?;
    Ok(response)
}

#[tauri::command]
pub(crate) fn clear_notifications(state: tauri::State<'_, AppState>) -> Result<String, String> {
    let response = send_notification_action(
        String::new(),
        protocol::NotificationActionType::DismissAll,
        &state,
    )?;
    state.notifications.clear()?;
    Ok(response)
}

#[tauri::command]
pub(crate) fn reply_notification(
    id: String,
    text: String,
    state: tauri::State<'_, AppState>,
) -> Result<String, String> {
    if text.trim().is_empty() {
        return Err("reply cannot be empty".to_owned());
    }
    send_notification_action(id, protocol::NotificationActionType::Reply { text }, &state)
}

#[tauri::command]
pub(crate) fn execute_notification_action(
    id: String,
    action_id: String,
    state: tauri::State<'_, AppState>,
) -> Result<String, String> {
    send_notification_action(
        id,
        protocol::NotificationActionType::ExecuteAction { action_id },
        &state,
    )
}

#[tauri::command]
pub(crate) async fn push_file(
    path: String,
    remote_path: Option<String>,
    state: tauri::State<'_, AppState>,
) -> Result<String, String> {
    let command_tx = state.command_tx.clone();
    tokio::task::spawn_blocking(move || {
        dispatch_control(
            &command_tx,
            ControlCommand::Push {
                path: PathBuf::from(path),
                remote_path: remote_path.unwrap_or_default(),
                wait_for_completion: true,
            },
        )
    })
    .await
    .map_err(|error| format!("push command worker failed: {error}"))?
}

#[allow(dead_code)]
#[tauri::command]
pub(crate) async fn push_file_bytes(
    _name: String,
    bytes: Vec<u8>,
    remote_path: String,
    state: tauri::State<'_, AppState>,
) -> Result<String, String> {
    let command_tx = state.command_tx.clone();
    let (response_tx, response_rx) = std_mpsc::channel();
    tokio::task::spawn_blocking(move || {
        command_tx
            .send(GuiCommand::PushBytes {
                bytes,
                remote_path,
                response: response_tx,
            })
            .map_err(|_| "desktop GUI command loop is unavailable".to_owned())?;
        response_rx
            .recv_timeout(std::time::Duration::from_secs(35))
            .map_err(|_| "desktop GUI command timed out".to_owned())
            .and_then(|response| {
                if response.starts_with("OK\t") {
                    Ok(response)
                } else {
                    Err(local_control::decode_response_message(&response).unwrap_or(response))
                }
            })
    })
    .await
    .map_err(|error| format!("push command worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn pull_file(
    remote_path: String,
    local_path: Option<String>,
    state: tauri::State<'_, AppState>,
) -> Result<String, String> {
    let command_tx = state.command_tx.clone();
    let (response_tx, response_rx) = std_mpsc::channel();
    tokio::task::spawn_blocking(move || {
        command_tx
            .send(GuiCommand::StartPull {
                remote_path,
                local_path: local_path
                    .filter(|path| !path.trim().is_empty())
                    .map(PathBuf::from),
                response: response_tx,
            })
            .map_err(|_| "desktop GUI command loop is unavailable".to_owned())?;
        response_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .map_err(|_| "desktop GUI command timed out while starting transfer".to_owned())
            .and_then(|response| {
                if response.starts_with("OK\t") {
                    Ok(response)
                } else {
                    Err(local_control::decode_response_message(&response).unwrap_or(response))
                }
            })
    })
    .await
    .map_err(|error| format!("pull command worker failed: {error}"))?
}

#[tauri::command]
pub(crate) fn pause_transfer(state: tauri::State<'_, AppState>) -> Result<String, String> {
    dispatch_transfer_control(&state.command_tx, TransferAction::Pause)
}

#[tauri::command]
pub(crate) fn resume_transfer(state: tauri::State<'_, AppState>) -> Result<String, String> {
    dispatch_transfer_control(&state.command_tx, TransferAction::Resume)
}

#[tauri::command]
pub(crate) fn cancel_transfer(state: tauri::State<'_, AppState>) -> Result<String, String> {
    dispatch_transfer_control(&state.command_tx, TransferAction::Cancel)
}

pub(crate) fn dispatch_transfer_control(
    command_tx: &tokio::sync::mpsc::UnboundedSender<GuiCommand>,
    action: TransferAction,
) -> Result<String, String> {
    let (response_tx, response_rx) = std_mpsc::channel();
    command_tx
        .send(GuiCommand::TransferControl {
            action,
            response: response_tx,
        })
        .map_err(|_| "desktop GUI command loop is unavailable".to_owned())?;
    response_rx
        .recv_timeout(std::time::Duration::from_secs(5))
        .map_err(|_| "desktop GUI transfer command timed out".to_owned())
        .and_then(|response| {
            if response.starts_with("OK\t") {
                Ok(response)
            } else {
                Err(local_control::decode_response_message(&response).unwrap_or(response))
            }
        })
}

#[tauri::command]
pub(crate) fn confirm_pairing(state: tauri::State<'_, AppState>) -> Result<String, String> {
    dispatch_control(&state.command_tx, ControlCommand::PairConfirm)
}

#[tauri::command]
pub(crate) fn reject_pairing(state: tauri::State<'_, AppState>) -> Result<String, String> {
    dispatch_control(&state.command_tx, ControlCommand::PairReject)
}

pub(crate) fn dispatch_control(
    command_tx: &tokio::sync::mpsc::UnboundedSender<GuiCommand>,
    command: ControlCommand,
) -> Result<String, String> {
    let (response_tx, response_rx) = std_mpsc::channel();
    command_tx
        .send(GuiCommand::Control {
            command,
            response: response_tx,
        })
        .map_err(|_| "desktop GUI command loop is unavailable".to_owned())?;
    response_rx
        .recv_timeout(std::time::Duration::from_secs(35))
        .map_err(|_| "desktop GUI command timed out".to_owned())
        .and_then(|response| {
            if response.starts_with("OK\t") {
                Ok(response)
            } else {
                Err(local_control::decode_response_message(&response).unwrap_or(response))
            }
        })
}
