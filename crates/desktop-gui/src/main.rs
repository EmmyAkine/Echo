//! Echo desktop application.
//!
//! Tauri owns the native window and Fluent UI owns presentation. This Rust
//! process remains the sole owner of EchoApp and the phone connection.

mod db;

use db::ProductivityStore;
use desktop_core::identity::{FileIdentityStore, FileKeyStore};
use desktop_core::local_control::{self, ControlCommand};
use desktop_core::EchoApp;
use protocol::{Packet, MAX_CHUNK_SIZE};
use rusqlite::{params, Connection};
use serde::Serialize;
use std::fs::File;
use std::io::{BufRead, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc as std_mpsc, Arc, Mutex};
use std::thread;
use tauri::{Emitter, Manager};
use tauri_plugin_notification::NotificationExt;
use transport::{ConnectionState, Event};
use uuid::Uuid;

#[derive(Clone)]
struct AppState {
    core: Arc<EchoApp>,
    command_tx: tokio::sync::mpsc::UnboundedSender<GuiCommand>,
    status: Arc<Mutex<ConnectionState>>,
    pending_pairing: Arc<Mutex<Option<UiEvent>>>,
    notifications: Arc<NotificationStore>,
    productivity: Arc<ProductivityStore>,
    clipboard_enabled: Arc<AtomicBool>,
    clipboard_configured: Arc<AtomicBool>,
}

fn echo_data_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("Echo")
}

fn clipboard_sync_setting_path() -> PathBuf {
    echo_data_dir().join("clipboard-sync.enabled")
}

fn load_clipboard_sync_setting() -> Option<bool> {
    let path = clipboard_sync_setting_path();
    match std::fs::read_to_string(&path) {
        Ok(value) => match value.trim() {
            "true" => Some(true),
            "false" => Some(false),
            value => {
                tracing::warn!(path = %path.display(), value, "clipboard sync setting is invalid");
                None
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => {
            tracing::warn!(path = %path.display(), %error, "clipboard sync setting could not be loaded");
            None
        }
    }
}

fn persist_clipboard_sync_setting(enabled: bool) -> Result<(), String> {
    let path = clipboard_sync_setting_path();
    let directory = path
        .parent()
        .ok_or_else(|| "clipboard setting path has no parent directory".to_owned())?;
    std::fs::create_dir_all(directory).map_err(|error| error.to_string())?;
    std::fs::write(&path, enabled.to_string()).map_err(|error| error.to_string())
}

struct NotificationStore {
    connection: Mutex<Connection>,
}

impl NotificationStore {
    fn open() -> Result<Self, String> {
        let directory = echo_data_dir();
        std::fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
        let connection = Connection::open(directory.join("notifications.sqlite3"))
            .map_err(|error| error.to_string())?;
        Self::from_connection(connection)
    }

    fn from_connection(connection: Connection) -> Result<Self, String> {
        connection
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS notifications (
                id TEXT PRIMARY KEY,
                package_name TEXT NOT NULL,
                app_name TEXT NOT NULL,
                title TEXT NOT NULL,
                body TEXT NOT NULL,
                timestamp_unix INTEGER NOT NULL,
                icon_base64 TEXT,
                can_reply INTEGER NOT NULL,
                actions_json TEXT NOT NULL,
                created_at INTEGER NOT NULL DEFAULT (unixepoch())
            );",
            )
            .map_err(|error| error.to_string())?;
        Ok(Self {
            connection: Mutex::new(connection),
        })
    }

    fn upsert(&self, notification: &protocol::NotificationPostedData) -> Result<(), String> {
        let actions =
            serde_json::to_string(&notification.actions).map_err(|error| error.to_string())?;
        self.connection.lock().map_err(|_| "notification database lock poisoned".to_owned())?
            .execute(
                "INSERT INTO notifications (id, package_name, app_name, title, body, timestamp_unix, icon_base64, can_reply, actions_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                 ON CONFLICT(id) DO UPDATE SET package_name=excluded.package_name, app_name=excluded.app_name,
                 title=excluded.title, body=excluded.body, timestamp_unix=excluded.timestamp_unix,
                 icon_base64=excluded.icon_base64, can_reply=excluded.can_reply, actions_json=excluded.actions_json",
                params![notification.id, notification.package_name, notification.app_name,
                    notification.title, notification.body, notification.timestamp_unix as i64,
                    notification.app_icon_base64, notification.can_reply, actions],
            ).map_err(|error| error.to_string())?;
        Ok(())
    }

    fn remove(&self, id: &str) -> Result<(), String> {
        self.connection
            .lock()
            .map_err(|_| "notification database lock poisoned".to_owned())?
            .execute("DELETE FROM notifications WHERE id=?1", params![id])
            .map_err(|error| error.to_string())?;
        Ok(())
    }

    fn clear(&self) -> Result<(), String> {
        self.connection
            .lock()
            .map_err(|_| "notification database lock poisoned".to_owned())?
            .execute("DELETE FROM notifications", [])
            .map_err(|error| error.to_string())?;
        Ok(())
    }

    fn replace_snapshot(
        &self,
        notifications: &[protocol::NotificationPostedData],
    ) -> Result<(), String> {
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| "notification database lock poisoned".to_owned())?;
        let transaction = connection
            .transaction()
            .map_err(|error| error.to_string())?;
        transaction
            .execute("DELETE FROM notifications", [])
            .map_err(|error| error.to_string())?;
        for notification in notifications {
            let actions =
                serde_json::to_string(&notification.actions).map_err(|error| error.to_string())?;
            transaction.execute(
                "INSERT INTO notifications (id, package_name, app_name, title, body, timestamp_unix, icon_base64, can_reply, actions_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![notification.id, notification.package_name, notification.app_name,
                    notification.title, notification.body, notification.timestamp_unix as i64,
                    notification.app_icon_base64, notification.can_reply, actions],
            ).map_err(|error| error.to_string())?;
        }
        transaction.commit().map_err(|error| error.to_string())
    }

    fn list(&self) -> Result<Vec<protocol::NotificationPostedData>, String> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| "notification database lock poisoned".to_owned())?;
        let mut statement = connection.prepare(
            "SELECT id, package_name, app_name, title, body, timestamp_unix, icon_base64, can_reply, actions_json
             FROM notifications ORDER BY timestamp_unix DESC",
        ).map_err(|error| error.to_string())?;
        let rows = statement
            .query_map([], |row| {
                let actions_json: String = row.get(8)?;
                Ok(protocol::NotificationPostedData {
                    id: row.get(0)?,
                    package_name: row.get(1)?,
                    app_name: row.get(2)?,
                    title: row.get(3)?,
                    body: row.get(4)?,
                    timestamp_unix: row.get::<_, i64>(5)?.max(0) as u64,
                    app_icon_base64: row.get(6)?,
                    can_reply: row.get(7)?,
                    actions: serde_json::from_str(&actions_json).unwrap_or_default(),
                })
            })
            .map_err(|error| error.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())
    }
}

enum GuiCommand {
    RestartConnection {
        response: std_mpsc::Sender<String>,
    },
    Control {
        command: ControlCommand,
        response: std_mpsc::Sender<String>,
    },
    #[allow(dead_code)]
    PushBytes {
        bytes: Vec<u8>,
        remote_path: String,
        response: std_mpsc::Sender<String>,
    },
    StartPull {
        remote_path: String,
        local_path: Option<PathBuf>,
        response: std_mpsc::Sender<String>,
    },
    TransferControl {
        action: TransferAction,
        response: std_mpsc::Sender<String>,
    },
}

#[derive(Clone, Copy)]
enum TransferAction {
    Pause,
    Resume,
    Cancel,
}

type Subscribers = Arc<Mutex<Vec<std_mpsc::SyncSender<String>>>>;

struct PushState {
    transfer_id: Uuid,
    display_path: String,
    bytes: Option<Vec<u8>>,
    file: Option<File>,
    bytes_total: u64,
    next_sequence: u32,
    acked_sequence: u32,
    bytes_sent: u64,
    accepted: bool,
    complete_sent: bool,
    paused: bool,
    owner_response: Option<std_mpsc::Sender<String>>,
}

struct PullState {
    transfer_id: Uuid,
    local_dir: PathBuf,
    source_path: Option<PathBuf>,
    expected_size: Option<u64>,
    paused: bool,
    owner_response: Option<std_mpsc::Sender<String>>,
}

struct ListState {
    path: String,
    owner_response: Option<std_mpsc::Sender<String>>,
}

#[derive(Debug, Clone, Serialize)]
struct UiEvent {
    kind: String,
    message: String,
    state: Option<String>,
    pairing_code: Option<String>,
    fingerprint: Option<String>,
    path: Option<String>,
    entries: Option<Vec<protocol::DirEntry>>,
    thumbnail_bytes: Option<Vec<u8>>,
    transfer_id: Option<Uuid>,
    bytes_done: Option<u64>,
    bytes_total: Option<u64>,
    notifications: Option<Vec<protocol::NotificationPostedData>>,
    notification_id: Option<String>,
    package_name: Option<String>,
    app_name: Option<String>,
    title: Option<String>,
    body: Option<String>,
    timestamp_unix: Option<u64>,
    app_icon_base64: Option<String>,
    can_reply: Option<bool>,
    notification_actions: Option<Vec<protocol::NotificationAction>>,
    telemetry: Option<protocol::DeviceTelemetry>,
    quick_action: Option<protocol::QuickActionType>,
    action_success: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
struct StatusPayload {
    owner: String,
    control: u32,
    state: String,
    device_id: String,
    fingerprint: String,
}

#[derive(Debug, Clone, Serialize)]
struct DeviceInfo {
    device_id: String,
    fingerprint: String,
}

#[derive(Debug, Clone, Serialize)]
struct SmsMessagesUpdate {
    thread_id: String,
    messages: Vec<protocol::SmsMessage>,
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let heartbeat_mode = if args.iter().any(|arg| arg == "--no-heartbeat-logs") {
        transport::manager::HeartbeatLogMode::None
    } else if args.iter().any(|arg| arg == "--temp-heartbeat-logs") {
        transport::manager::HeartbeatLogMode::Temporary
    } else {
        transport::manager::HeartbeatLogMode::Full
    };
    transport::manager::set_heartbeat_log_mode(heartbeat_mode);
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let core = match EchoApp::new(
        FileIdentityStore::new(PathBuf::from("echo_device_id")),
        FileKeyStore::new(PathBuf::from("echo_device_key")),
        PathBuf::from("echo_trust.json"),
    ) {
        Ok(core) => Arc::new(core),
        Err(error) => {
            tracing::error!(%error, "desktop GUI could not start");
            return;
        }
    };

    let (command_tx, command_rx) = tokio::sync::mpsc::unbounded_channel();
    let status = Arc::new(Mutex::new(ConnectionState::Idle));
    let pending_pairing_state = Arc::new(Mutex::new(None));
    let notifications = match NotificationStore::open() {
        Ok(store) => Arc::new(store),
        Err(error) => {
            tracing::error!(%error, "notification database could not start");
            return;
        }
    };
    let productivity = match ProductivityStore::open() {
        Ok(store) => Arc::new(store),
        Err(error) => {
            tracing::error!(%error, "productivity database could not start");
            return;
        }
    };
    let clipboard_setting = load_clipboard_sync_setting();
    let clipboard_enabled = Arc::new(AtomicBool::new(clipboard_setting.unwrap_or(false)));
    let clipboard_configured = Arc::new(AtomicBool::new(clipboard_setting.is_some()));
    tracing::info!(
        enabled = clipboard_setting.unwrap_or(false),
        configured = clipboard_setting.is_some(),
        "clipboard sync setting loaded"
    );
    let clipboard_suppression = Arc::new(Mutex::new(None));
    let state = AppState {
        core: core.clone(),
        command_tx,
        status: status.clone(),
        pending_pairing: pending_pairing_state.clone(),
        notifications: notifications.clone(),
        productivity: productivity.clone(),
        clipboard_enabled: clipboard_enabled.clone(),
        clipboard_configured,
    };

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            desktop_status,
            device_info,
            pending_pairing,
            request_directory,
            request_thumbnail,
            request_sms_threads,
            request_sms_messages,
            get_sms_threads,
            get_sms_messages,
            request_sms_subscriptions,
            send_sms,
            request_call_log,
            get_call_logs,
            request_device_telemetry,
            trigger_quick_action,
            restart_connection,
            set_clipboard_sync,
            clipboard_sync_enabled,
            cached_notifications,
            dismiss_notification,
            clear_notifications,
            reply_notification,
            execute_notification_action,
            push_file,
            pull_file,
            pause_transfer,
            resume_transfer,
            cancel_transfer,
            confirm_pairing,
            reject_pairing
        ])
        .setup(move |app| {
            let app_handle = app.handle().clone();
            let notification_action_handle = app_handle.clone();
            app.notification().on_action(move |_| {
                if let Some(window) = notification_action_handle.get_webview_window("main") {
                    let _ = window.unminimize();
                    let _ = window.show();
                    let _ = window.set_focus();
                }
            })?;
            let core = core.clone();
            let command_tx = app.state::<AppState>().command_tx.clone();
            let pending_pairing = app.state::<AppState>().pending_pairing.clone();
            start_clipboard_watcher(
                command_tx.clone(),
                status.clone(),
                clipboard_enabled.clone(),
                clipboard_suppression.clone(),
            );
            thread::Builder::new()
                .name("echo-tauri-runtime".to_owned())
                .spawn(move || {
                    let runtime =
                        tokio::runtime::Runtime::new().expect("Echo runtime should be available");
                    runtime.block_on(run_runtime(
                        core,
                        status,
                        pending_pairing,
                        notifications,
                        productivity,
                        clipboard_enabled,
                        clipboard_suppression,
                        command_tx,
                        command_rx,
                        app_handle,
                    ));
                })
                .expect("Echo runtime thread should start");
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running Echo desktop application");
}

#[tauri::command]
fn desktop_status(state: tauri::State<'_, AppState>) -> StatusPayload {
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
fn device_info(state: tauri::State<'_, AppState>) -> DeviceInfo {
    DeviceInfo {
        device_id: state.core.device_id().to_string(),
        fingerprint: fingerprint_text(&state.core.local_fingerprint()),
    }
}

#[tauri::command]
fn pending_pairing(state: tauri::State<'_, AppState>) -> Option<UiEvent> {
    state
        .pending_pairing
        .lock()
        .ok()
        .and_then(|value| value.clone())
}

#[tauri::command]
fn request_directory(path: String, state: tauri::State<'_, AppState>) -> Result<String, String> {
    dispatch_control(&state.command_tx, ControlCommand::List { path })
}

#[tauri::command]
fn request_thumbnail(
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
fn request_sms_threads(state: tauri::State<'_, AppState>) -> Result<String, String> {
    dispatch_control(
        &state.command_tx,
        ControlCommand::SendPacket {
            packet: Packet::RequestSmsThreads,
        },
    )
}

#[tauri::command]
fn request_sms_messages(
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
fn get_sms_threads(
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
fn get_sms_messages(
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
fn send_sms(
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
fn request_sms_subscriptions(state: tauri::State<'_, AppState>) -> Result<String, String> {
    dispatch_control(
        &state.command_tx,
        ControlCommand::SendPacket {
            packet: Packet::RequestSmsSubscriptions,
        },
    )
}

#[tauri::command]
fn request_call_log(state: tauri::State<'_, AppState>) -> Result<String, String> {
    dispatch_control(
        &state.command_tx,
        ControlCommand::SendPacket {
            packet: Packet::RequestCallLog,
        },
    )
}

#[tauri::command]
fn get_call_logs(state: tauri::State<'_, AppState>) -> Result<Vec<protocol::CallLogEntry>, String> {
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
fn request_device_telemetry(state: tauri::State<'_, AppState>) -> Result<(), String> {
    queue_sync_packet(&state, Packet::RequestDeviceTelemetry)
}

#[tauri::command]
fn trigger_quick_action(
    action: protocol::QuickActionType,
    state: tauri::State<'_, AppState>,
) -> Result<(), String> {
    queue_sync_packet(&state, Packet::DeviceActionRequest { action })
}

#[tauri::command]
fn restart_connection(state: tauri::State<'_, AppState>) -> Result<String, String> {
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
fn set_clipboard_sync(enabled: bool, state: tauri::State<'_, AppState>) -> Result<(), String> {
    persist_clipboard_sync_setting(enabled)?;
    state.clipboard_enabled.store(enabled, Ordering::Relaxed);
    state.clipboard_configured.store(true, Ordering::Relaxed);
    tracing::info!(enabled, "clipboard sync setting changed");
    Ok(())
}

#[tauri::command]
fn clipboard_sync_enabled(state: tauri::State<'_, AppState>) -> Option<bool> {
    state
        .clipboard_configured
        .load(Ordering::Relaxed)
        .then(|| state.clipboard_enabled.load(Ordering::Relaxed))
}

fn start_clipboard_watcher(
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

fn overlap_timestamp(timestamp: u64) -> u64 {
    timestamp.saturating_sub(u64::from(timestamp > 0))
}

fn queue_sync_packet(state: &AppState, packet: Packet) -> Result<(), String> {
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
fn cached_notifications(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<protocol::NotificationPostedData>, String> {
    state.notifications.list()
}

fn send_notification_action(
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
fn dismiss_notification(id: String, state: tauri::State<'_, AppState>) -> Result<String, String> {
    let response = send_notification_action(
        id.clone(),
        protocol::NotificationActionType::Dismiss,
        &state,
    )?;
    state.notifications.remove(&id)?;
    Ok(response)
}

#[tauri::command]
fn clear_notifications(state: tauri::State<'_, AppState>) -> Result<String, String> {
    let response = send_notification_action(
        String::new(),
        protocol::NotificationActionType::DismissAll,
        &state,
    )?;
    state.notifications.clear()?;
    Ok(response)
}

#[tauri::command]
fn reply_notification(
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
fn execute_notification_action(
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
async fn push_file(
    path: String,
    remote_path: Option<String>,
    state: tauri::State<'_, AppState>,
) -> Result<String, String> {
    let command_tx = state.command_tx.clone();
    tokio::task::spawn_blocking(move || dispatch_control(
        &command_tx,
        ControlCommand::Push {
            path: PathBuf::from(path),
            remote_path: remote_path.unwrap_or_default(),
            wait_for_completion: true,
        },
    ))
    .await
    .map_err(|error| format!("push command worker failed: {error}"))?
}

#[allow(dead_code)]
#[tauri::command]
async fn push_file_bytes(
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
async fn pull_file(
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
fn pause_transfer(state: tauri::State<'_, AppState>) -> Result<String, String> {
    dispatch_transfer_control(&state.command_tx, TransferAction::Pause)
}

#[tauri::command]
fn resume_transfer(state: tauri::State<'_, AppState>) -> Result<String, String> {
    dispatch_transfer_control(&state.command_tx, TransferAction::Resume)
}

#[tauri::command]
fn cancel_transfer(state: tauri::State<'_, AppState>) -> Result<String, String> {
    dispatch_transfer_control(&state.command_tx, TransferAction::Cancel)
}

fn dispatch_transfer_control(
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
fn confirm_pairing(state: tauri::State<'_, AppState>) -> Result<String, String> {
    dispatch_control(&state.command_tx, ControlCommand::PairConfirm)
}

#[tauri::command]
fn reject_pairing(state: tauri::State<'_, AppState>) -> Result<String, String> {
    dispatch_control(&state.command_tx, ControlCommand::PairReject)
}

fn dispatch_control(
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

async fn run_runtime(
    core: Arc<EchoApp>,
    status: Arc<Mutex<ConnectionState>>,
    pending_pairing: Arc<Mutex<Option<UiEvent>>>,
    notifications: Arc<NotificationStore>,
    productivity: Arc<ProductivityStore>,
    clipboard_enabled: Arc<AtomicBool>,
    clipboard_suppression: Arc<Mutex<Option<String>>>,
    command_tx: tokio::sync::mpsc::UnboundedSender<GuiCommand>,
    mut command_rx: tokio::sync::mpsc::UnboundedReceiver<GuiCommand>,
    app_handle: tauri::AppHandle,
) {
    let subscribers = Subscribers::default();
    if let Err(error) = start_control_server(command_tx, subscribers.clone()) {
        tracing::error!(%error, "GUI local control server could not start");
        emit_log(&app_handle, format!("Local control unavailable: {error}"));
        return;
    }

    // IPC commands and CLI commands share this same runtime command queue.
    let mut events = core.subscribe();
    let mut run_task = core.start_connection();
    let mut current_status = ConnectionState::Idle;
    let mut push_state: Option<PushState> = None;
    let mut pull_state: Option<PullState> = None;
    let mut list_state: Option<ListState> = None;

    loop {
        tokio::select! {
            _ = &mut run_task => break,
            command = command_rx.recv() => {
                let Some(command) = command else { break; };
                if let GuiCommand::RestartConnection { response } = &command {
                    if matches!(current_status, ConnectionState::Connected) {
                        let _ = response.send(local_control::response_ok("already connected"));
                        continue;
                    }
                    core.reject_pairing();
                    run_task.abort();
                    let _ = (&mut run_task).await;
                    if let Ok(mut pairing) = pending_pairing.lock() { *pairing = None; }
                    current_status = ConnectionState::Idle;
                    if let Ok(mut value) = status.lock() { *value = ConnectionState::Idle; }
                    run_task = core.start_connection();
                    let _ = response.send(local_control::response_ok("connection lifecycle restarted"));
                    continue;
                }
                let previous_push_id = push_state.as_ref().map(|state| state.transfer_id);
                let previous_pull_id = pull_state.as_ref().map(|state| state.transfer_id);
                handle_command(&core, command, &mut push_state, &mut pull_state, &mut list_state, &current_status);
                if let Some(state) = &push_state {
                    if Some(state.transfer_id) != previous_push_id {
                        emit_transfer_started(&app_handle, state.transfer_id, &state.display_path, state.bytes_total);
                    }
                } else if let Some(state) = &pull_state {
                    if Some(state.transfer_id) != previous_pull_id {
                        emit_transfer_started(&app_handle, state.transfer_id, "remote file", state.expected_size.unwrap_or(0));
                    }
                }
            }
            event = events.recv() => match event {
                Ok(event) => {
                    match &event {
                        Event::NotificationPosted { id, package_name, app_name, title, body, timestamp_unix, app_icon_base64, can_reply, actions } => {
                            let notification = protocol::NotificationPostedData {
                                id: id.clone(), package_name: package_name.clone(), app_name: app_name.clone(),
                                title: title.clone(), body: body.clone(), timestamp_unix: *timestamp_unix,
                                app_icon_base64: app_icon_base64.clone(), can_reply: *can_reply, actions: actions.clone(),
                            };
                            if let Err(error) = notifications.upsert(&notification) { tracing::warn!(%error, "notification cache update failed"); }
                            show_native_notification(&app_handle, id, app_name, title, body);
                        }
                        Event::NotificationDismissed { id } => {
                            if let Err(error) = notifications.remove(id) { tracing::warn!(%error, "notification cache removal failed"); }
                        }
                        Event::NotificationSyncResponse { notifications: snapshot } => {
                            if let Err(error) = notifications.replace_snapshot(snapshot) { tracing::warn!(%error, "notification cache reconciliation failed"); }
                        }
                        Event::SmsThreadListReceived { threads } => {
                            if let Err(error) = productivity.upsert_sms_threads(threads) {
                                tracing::warn!(%error, "SMS thread cache update failed");
                            } else if !threads.is_empty() {
                                let _ = app_handle.emit("echo://sms-threads-updated", threads);
                            }
                        }
                        Event::SmsMessagesReceived { thread_id, messages } => {
                            if let Err(error) = productivity.upsert_sms_messages(thread_id, messages) {
                                tracing::warn!(%thread_id, %error, "SMS message cache update failed");
                            } else if !messages.is_empty() {
                                let payload = SmsMessagesUpdate {
                                    thread_id: thread_id.clone(),
                                    messages: messages.clone(),
                                };
                                let _ = app_handle.emit("echo://sms-messages-updated", payload);
                                if let Ok(Some(thread)) = productivity.sms_thread(thread_id) {
                                    let _ = app_handle.emit("echo://sms-threads-updated", vec![thread]);
                                }
                            }
                        }
                        Event::SmsReceived { thread_id, message } => {
                            if let Err(error) = productivity.upsert_sms_messages(
                                thread_id,
                                std::slice::from_ref(message),
                            ) {
                                tracing::warn!(%thread_id, %error, "live SMS cache update failed");
                            } else {
                                let payload = SmsMessagesUpdate {
                                    thread_id: thread_id.clone(),
                                    messages: vec![message.clone()],
                                };
                                let _ = app_handle.emit("echo://sms-messages-updated", payload);
                                if let Ok(Some(thread)) = productivity.sms_thread(thread_id) {
                                    let _ = app_handle.emit("echo://sms-threads-updated", vec![thread]);
                                }
                            }
                        }
                        Event::SmsSubscriptionsReceived { subscriptions } => {
                            let _ = app_handle.emit(
                                "echo://sms-subscriptions-updated",
                                subscriptions,
                            );
                        }
                        Event::CallLogEntriesReceived { entries } => {
                            if let Err(error) = productivity.upsert_call_logs(entries) {
                                tracing::warn!(%error, "call-log cache update failed");
                            } else if !entries.is_empty() {
                                let _ = app_handle.emit("echo://call-logs-updated", entries);
                            }
                        }
                        Event::CallLogEntryAdded { entry } => {
                            if let Err(error) = productivity.upsert_call_logs(std::slice::from_ref(entry)) {
                                tracing::warn!(%error, "live call-log cache update failed");
                            } else {
                                let _ = app_handle.emit(
                                    "echo://call-logs-updated",
                                    vec![entry.clone()],
                                );
                            }
                        }
                        Event::DeviceTelemetryReceived { telemetry } => {
                            let _ = app_handle.emit("echo://device-telemetry", telemetry);
                        }
                        Event::DeviceActionResultReceived { action, success, message } => {
                            let _ = app_handle.emit(
                                "echo://quick-action-result",
                                serde_json::json!({
                                    "action": action,
                                    "success": success,
                                    "message": message,
                                }),
                            );
                        }
                        Event::ClipboardUpdateReceived {
                            content_type: protocol::ClipboardType::Text,
                            text: Some(text),
                            ..
                        } => {
                            tracing::info!(characters = text.chars().count(), "phone clipboard packet reached desktop runtime");
                            if !clipboard_enabled.load(Ordering::Relaxed) {
                                tracing::info!("phone clipboard update ignored because sync is disabled");
                                continue;
                            }
                            if let Ok(mut value) = clipboard_suppression.lock() {
                                *value = Some(text.clone());
                            }
                            match arboard::Clipboard::new().and_then(|mut clipboard| clipboard.set_text(text.clone())) {
                                Ok(()) => {
                                    tracing::info!("phone clipboard text written to Windows clipboard");
                                    let _ = app_handle.emit("echo://clipboard-received", ());
                                }
                                Err(error) => {
                                    if let Ok(mut value) = clipboard_suppression.lock() {
                                        *value = None;
                                    }
                                    tracing::warn!(%error, "could not update Windows clipboard");
                                }
                            }
                        }
                        _ => {}
                    }
                    if let Event::StateChanged { to, .. } = &event {
                        current_status = to.clone();
                        if let Ok(mut value) = status.lock() { *value = to.clone(); }
                    } else if let Event::Disconnected { reason } = &event {
                        current_status = ConnectionState::Disconnected(reason.clone());
                        if let Ok(mut value) = status.lock() { *value = current_status.clone(); }
                    }
                    apply_push_event(&core, &event, &mut push_state);
                    if let Some(progress) = push_progress_event(&event, &push_state) {
                        emit_event(&app_handle, &progress, &pending_pairing);
                        broadcast_event(&subscribers, &progress);
                    }
                    apply_pull_event(&event, &mut pull_state);
                    apply_list_event(&event, &mut list_state);
                    emit_event(&app_handle, &event, &pending_pairing);
                    broadcast_event(&subscribers, &event);
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                    emit_log(&app_handle, format!("Event stream lagged; skipped {skipped} events."));
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    }
}

fn start_control_server(
    command_tx: tokio::sync::mpsc::UnboundedSender<GuiCommand>,
    subscribers: Subscribers,
) -> std::io::Result<thread::JoinHandle<()>> {
    let listener = std::net::TcpListener::bind(local_control::CONTROL_ADDR)?;
    let auth_token = local_control::register_owner("desktop-gui")?;
    Ok(thread::Builder::new()
        .name("echo-gui-control".to_owned())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                let command_tx = command_tx.clone();
                let subscribers = subscribers.clone();
                let auth_token = auth_token.clone();
                let _ = thread::spawn(move || {
                    handle_control_stream(stream, command_tx, subscribers, &auth_token)
                });
            }
        })?)
}

fn handle_control_stream(
    mut stream: std::net::TcpStream,
    command_tx: tokio::sync::mpsc::UnboundedSender<GuiCommand>,
    subscribers: Subscribers,
    auth_token: &str,
) {
    let mut line = String::new();
    let response = match stream.try_clone() {
        Ok(clone) => match std::io::BufReader::new(clone)
            .take(local_control::MAX_CONTROL_LINE_BYTES as u64 + 1)
            .read_line(&mut line)
        {
            Ok(0) => local_control::response_err("empty command"),
            Ok(_) if line.len() > local_control::MAX_CONTROL_LINE_BYTES => {
                local_control::response_err("control command exceeds maximum size")
            }
            Ok(_) => match local_control::parse_authenticated_line(&line) {
                Ok((token, _command_line)) if token != auth_token => {
                    local_control::response_err("control authentication failed")
                }
                Ok((_token, command_line)) => match ControlCommand::parse_request(command_line) {
                Ok((_request_id, ControlCommand::Subscribe)) => {
                    handle_subscription(stream, subscribers);
                    return;
                }
                Ok((request_id, command)) => {
                    let response = match command {
                        ControlCommand::Ping => local_control::response_ok("desktop-gui"),
                        command => {
                            let (response_tx, response_rx) = std_mpsc::channel();
                            if command_tx
                                .send(GuiCommand::Control {
                                    command,
                                    response: response_tx,
                                })
                                .is_err()
                            {
                                local_control::response_err(
                                    "desktop GUI command loop is unavailable",
                                )
                            } else {
                                response_rx.recv().unwrap_or_else(|_| {
                                    local_control::response_err(
                                        "desktop GUI command loop is unavailable",
                                    )
                                })
                            }
                        }
                    };
                    request_id.map_or(response.clone(), |id| correlate_response(&response, &id))
                }
                Err(error) => local_control::response_err(&error),
            },
                Err(error) => local_control::response_err(&error),
            },
            Err(error) => local_control::response_err(&format!("read failed: {error}")),
        },
        Err(error) => local_control::response_err(&format!("clone failed: {error}")),
    };
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}

fn correlate_response(response: &str, request_id: &str) -> String {
    let message = local_control::decode_response_message(response)
        .unwrap_or_else(|| "malformed GUI response".to_owned());
    let message = format!("request_id={request_id} {message}");
    if response.starts_with("OK\t") {
        local_control::response_ok(&message)
    } else {
        local_control::response_err(&message)
    }
}

fn handle_subscription(mut stream: std::net::TcpStream, subscribers: Subscribers) {
    // A bounded queue prevents a stalled CLI subscriber from growing memory
    // without limit. A slow subscriber is removed once its queue is full.
    let (event_tx, event_rx) = std_mpsc::sync_channel(256);
    if let Ok(mut values) = subscribers.lock() {
        values.push(event_tx);
    }
    let _ = stream.write_all(local_control::response_ok("subscribed").as_bytes());
    let _ = stream.flush();
    while let Ok(line) = event_rx.recv() {
        if stream
            .write_all(line.as_bytes())
            .and_then(|_| stream.flush())
            .is_err()
        {
            break;
        }
    }
}

fn handle_command(
    core: &EchoApp,
    command: GuiCommand,
    push_state: &mut Option<PushState>,
    pull_state: &mut Option<PullState>,
    list_state: &mut Option<ListState>,
    status: &ConnectionState,
) {
    let requires_phone = match &command {
        GuiCommand::Control { command, .. } => matches!(
            command,
            ControlCommand::List { .. }
                | ControlCommand::Thumbnail { .. }
                | ControlCommand::Push { .. }
                | ControlCommand::Pull { .. }
                | ControlCommand::TransferPause { .. }
                | ControlCommand::TransferResume { .. }
                | ControlCommand::TransferCancel { .. }
                | ControlCommand::SendPacket { .. }
        ),
        GuiCommand::PushBytes { .. } => true,
        GuiCommand::StartPull { .. } => true,
        GuiCommand::TransferControl { .. } => true,
        GuiCommand::RestartConnection { .. } => false,
    };
    if requires_phone && !matches!(status, ConnectionState::Connected) {
        let response = match command {
            GuiCommand::Control { response, .. }
            | GuiCommand::PushBytes { response, .. }
            | GuiCommand::StartPull { response, .. }
            | GuiCommand::TransferControl { response, .. }
            | GuiCommand::RestartConnection { response } => response,
        };
        let _ = response.send(local_control::response_err(&format!(
            "phone is not actively connected; state={}",
            state_text(status)
        )));
        return;
    }
    match command {
        GuiCommand::RestartConnection { response } => {
            let _ = response.send(local_control::response_err(
                "connection restart must be handled by the runtime",
            ));
        }
        GuiCommand::PushBytes {
            bytes,
            remote_path,
            response,
        } => start_push_bytes(core, remote_path, bytes, response, push_state),
        GuiCommand::StartPull {
            remote_path,
            local_path,
            response,
        } => start_pull(core, remote_path, local_path, response, pull_state, false),
        GuiCommand::TransferControl { action, response } => {
            control_transfer(core, action, push_state, pull_state, response)
        }
        GuiCommand::Control { command, response } => match command {
            ControlCommand::Status => {
                let _ = response.send(local_control::response_ok(&format!(
                    "owner=desktop-gui control={} state={}",
                    local_control::CONTROL_PROTOCOL_VERSION,
                    state_text(status)
                )));
            }
            ControlCommand::List { path } => start_list(core, path, response, list_state),
            ControlCommand::Thumbnail {
                path,
                max_dimension,
            } => send_packet_response(
                core,
                Packet::RequestThumbnail {
                    path,
                    max_dimension,
                },
                response,
                "thumbnail requested",
            ),
            ControlCommand::SendPacket { packet } => {
                send_packet_response(core, packet, response, "packet sent")
            }
            ControlCommand::Push {
                path,
                remote_path,
                wait_for_completion,
            } => {
                start_push(
                    core,
                    &path,
                    remote_path,
                    response,
                    push_state,
                    wait_for_completion,
                )
            }
            ControlCommand::Pull {
                remote_path,
                local_path,
                wait_for_completion,
            } => start_pull(
                core,
                remote_path,
                local_path,
                response,
                pull_state,
                wait_for_completion,
            ),
            ControlCommand::TransferStatus { transfer_id } => {
                report_transfer_status(transfer_id, push_state, pull_state, response)
            }
            ControlCommand::TransferPause { transfer_id } => {
                control_transfer_for_id(
                    core,
                    transfer_id,
                    TransferAction::Pause,
                    push_state,
                    pull_state,
                    response,
                )
            }
            ControlCommand::TransferResume { transfer_id } => {
                control_transfer_for_id(
                    core,
                    transfer_id,
                    TransferAction::Resume,
                    push_state,
                    pull_state,
                    response,
                )
            }
            ControlCommand::TransferCancel { transfer_id } => {
                control_transfer_for_id(
                    core,
                    transfer_id,
                    TransferAction::Cancel,
                    push_state,
                    pull_state,
                    response,
                )
            }
            ControlCommand::PairConfirm => {
                core.confirm_pairing();
                let _ = response.send(local_control::response_ok("pairing confirmed"));
            }
            ControlCommand::PairReject => {
                core.reject_pairing();
                let _ = response.send(local_control::response_ok("pairing rejected"));
            }
            ControlCommand::Ping => {
                let _ = response.send(local_control::response_ok("desktop-gui"));
            }
            ControlCommand::Subscribe => {
                let _ = response.send(local_control::response_err(
                    "subscribe is a streaming command",
                ));
            }
            ControlCommand::Shutdown => {
                let _ = response.send(local_control::response_err("close the GUI to stop Echo"));
            }
        },
    }
}

fn send_packet_response(
    core: &EchoApp,
    packet: Packet,
    response: std_mpsc::Sender<String>,
    label: &str,
) {
    let result = core.send_packet(packet);
    let _ = response.send(match result {
        Ok(()) => local_control::response_ok(label),
        Err(error) => local_control::response_err(&format!("command failed: {error}")),
    });
}

fn report_transfer_status(
    transfer_id: Uuid,
    push_state: &Option<PushState>,
    pull_state: &Option<PullState>,
    response: std_mpsc::Sender<String>,
) {
    if let Some(state) = push_state.as_ref().filter(|state| state.transfer_id == transfer_id) {
        let phase = if state.paused { "paused" } else { "active" };
        let _ = response.send(local_control::response_ok(&format!(
            "transfer_id={transfer_id} kind=push state={phase} bytes_done={} bytes_total={}",
            state.bytes_sent,
            state.bytes_total
        )));
    } else if let Some(state) = pull_state.as_ref().filter(|state| state.transfer_id == transfer_id) {
        let phase = if state.paused { "paused" } else { "active" };
        let _ = response.send(local_control::response_ok(&format!(
            "transfer_id={transfer_id} kind=pull state={phase} bytes_total={}",
            state.expected_size.unwrap_or(0)
        )));
    } else {
        let _ = response.send(local_control::response_err("transfer not found or already terminal"));
    }
}

fn control_transfer_for_id(
    core: &EchoApp,
    transfer_id: Uuid,
    action: TransferAction,
    push_state: &mut Option<PushState>,
    pull_state: &mut Option<PullState>,
    response: std_mpsc::Sender<String>,
) {
    let matches_push = push_state.as_ref().is_some_and(|state| state.transfer_id == transfer_id);
    let matches_pull = pull_state.as_ref().is_some_and(|state| state.transfer_id == transfer_id);
    if !matches_push && !matches_pull {
        let _ = response.send(local_control::response_err("transfer not found or already terminal"));
        return;
    }
    control_transfer(core, action, push_state, pull_state, response);
}

fn start_list(
    core: &EchoApp,
    path: String,
    response: std_mpsc::Sender<String>,
    list_state: &mut Option<ListState>,
) {
    if list_state.is_some() {
        let _ = response.send(local_control::response_err(
            "another directory listing is already in progress",
        ));
        return;
    }
    if let Err(error) = core.send_packet(Packet::ListDirectory { path: path.clone() }) {
        let _ = response.send(local_control::response_err(&format!(
            "list request failed: {error}"
        )));
        return;
    }
    *list_state = Some(ListState {
        path,
        owner_response: Some(response),
    });
}

fn apply_list_event(event: &Event, list_state: &mut Option<ListState>) {
    let Some(state) = list_state.as_mut() else {
        return;
    };
    match event {
        Event::DirectoryListingReceived { path, entries } if path == &state.path => {
            let response = match serde_json::to_string(entries) {
                Ok(payload) if payload.len() <= local_control::MAX_CONTROL_LINE_BYTES => {
                    local_control::response_ok(&format!("listing={payload}"))
                }
                Ok(_) => {
                    local_control::response_err("directory listing exceeds control response size")
                }
                Err(error) => {
                    local_control::response_err(&format!("could not encode listing: {error}"))
                }
            };
            if let Some(sender) = state.owner_response.take() {
                let _ = sender.send(response);
            }
            *list_state = None;
        }
        Event::ErrorReceived { message } if message.starts_with("list directory failed for ") => {
            if let Some(sender) = state.owner_response.take() {
                let _ = sender.send(local_control::response_err(message));
            }
            *list_state = None;
        }
        Event::Disconnected { reason } => {
            if let Some(sender) = state.owner_response.take() {
                let _ = sender.send(local_control::response_err(&format!(
                    "list failed: phone disconnected: {reason}"
                )));
            }
            *list_state = None;
        }
        _ => {}
    }
}

fn start_push(
    core: &EchoApp,
    path: &Path,
    remote_path: String,
    response: std_mpsc::Sender<String>,
    push_state: &mut Option<PushState>,
    wait_for_completion: bool,
) {
    let metadata = match std::fs::metadata(path) {
        Ok(metadata) if metadata.is_file() => metadata,
        Ok(_) => {
            let _ = response.send(local_control::response_err(
                "push source is not a file; specify a local file path",
            ));
            return;
        }
        Err(error) => {
            let _ = response.send(local_control::response_err(&format!(
                "push failed to read local file: {error}"
            )));
            return;
        }
    };
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) => {
            let _ = response.send(local_control::response_err(&format!(
                "push failed to open local file: {error}"
            )));
            return;
        }
    };
    let display_path = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "upload.bin".to_owned());
    let remote_path = if remote_path.trim().is_empty() {
        format!("/storage/emulated/0/Download/Echo Phone Files/{display_path}")
    } else {
        remote_path
    };
    start_push_source(
        core,
        remote_path,
        None,
        Some(file),
        metadata.len(),
        response,
        push_state,
        wait_for_completion,
    );
}

fn start_push_bytes(
    core: &EchoApp,
    display_path: String,
    bytes: Vec<u8>,
    response: std_mpsc::Sender<String>,
    push_state: &mut Option<PushState>,
) {
    let bytes_total = bytes.len() as u64;
    start_push_source(
        core,
        display_path,
        Some(bytes),
        None,
        bytes_total,
        response,
        push_state,
        true,
    );
}

fn start_push_source(
    core: &EchoApp,
    display_path: String,
    bytes: Option<Vec<u8>>,
    file: Option<File>,
    bytes_total: u64,
    response: std_mpsc::Sender<String>,
    push_state: &mut Option<PushState>,
    wait_for_completion: bool,
) {
    if push_state.is_some() {
        let _ = response.send(local_control::response_err(
            "another file transfer is already in progress",
        ));
        return;
    }
    let mut response = Some(response);
    let mut state = PushState {
        transfer_id: Uuid::new_v4(),
        display_path,
        bytes,
        file,
        bytes_total,
        next_sequence: 0,
        acked_sequence: 0,
        bytes_sent: 0,
        accepted: false,
        complete_sent: false,
        paused: false,
        owner_response: if wait_for_completion {
            response.take()
        } else {
            None
        },
    };
    match core.send_transfer_packet(Packet::FileOffer {
        transfer_id: state.transfer_id,
        path: state.display_path.clone(),
        size_bytes: state.bytes_total,
    }) {
        Ok(()) => {
            if !wait_for_completion {
                let _ = response.take().expect("background response sender").send(local_control::response_ok(&format!(
                    "transfer_id={} state=running push started",
                    state.transfer_id
                )));
            }
            *push_state = Some(state);
        }
        Err(error) => {
            if let Some(sender) = state.owner_response.take().or_else(|| response.take()) {
                let _ = sender.send(local_control::response_err(&format!(
                    "push offer failed: {error}"
                )));
            }
        }
    }
}

fn default_download_dir() -> PathBuf {
    let downloads = std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Downloads");
    downloads.join("Echo Phone Downloads")
}

fn incoming_receive_dir() -> PathBuf {
    std::env::var_os("ECHO_RECEIVE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::var_os("LOCALAPPDATA")
                .map(|path| PathBuf::from(path).join("Echo").join("received"))
                .unwrap_or_else(|| std::env::temp_dir().join("Echo").join("received"))
        })
}

fn collision_free_destination(directory: &Path, name: &Path) -> PathBuf {
    let stem = name
        .file_stem()
        .map(|value| value.to_string_lossy().into_owned())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "download".to_owned());
    let extension = name
        .extension()
        .map(|value| format!(".{}", value.to_string_lossy()))
        .unwrap_or_default();
    let candidate = directory.join(name);
    if !candidate.exists() {
        return candidate;
    }
    for index in 1..=10_000 {
        let candidate = directory.join(format!("{stem} ({index}){extension}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    directory.join(format!("{stem} ({}){extension}", Uuid::new_v4()))
}

fn start_pull(
    core: &EchoApp,
    remote_path: String,
    local_path: Option<PathBuf>,
    response: std_mpsc::Sender<String>,
    pull_state: &mut Option<PullState>,
    wait_for_completion: bool,
) {
    if remote_path.trim().is_empty() {
        let _ = response.send(local_control::response_err("pull requires a remote path"));
        return;
    }
    if pull_state.is_some() {
        let _ = response.send(local_control::response_err(
            "another pull is already in progress",
        ));
        return;
    }
    let local_dir = local_path.unwrap_or_else(default_download_dir);
    if let Err(error) = std::fs::create_dir_all(&local_dir) {
        let _ = response.send(local_control::response_err(&format!(
            "pull failed to prepare local directory: {error}"
        )));
        return;
    }
    let transfer_id = Uuid::new_v4();
    match core.send_transfer_packet(Packet::FileRequest {
        transfer_id,
        path: remote_path.clone(),
    }) {
        Ok(()) => {
            *pull_state = Some(PullState {
                transfer_id,
                local_dir,
                source_path: None,
                expected_size: None,
                paused: false,
                owner_response: if wait_for_completion {
                    Some(response)
                } else {
                    let _ = response.send(local_control::response_ok(&format!(
                        "transfer_id={transfer_id} state=running pull started"
                    )));
                    None
                },
            });
        }
        Err(error) => {
            let _ = response.send(local_control::response_err(&format!(
                "pull request failed: {error}"
            )));
        }
    }
}

fn control_transfer(
    core: &EchoApp,
    action: TransferAction,
    push_state: &mut Option<PushState>,
    pull_state: &mut Option<PullState>,
    response: std_mpsc::Sender<String>,
) {
    match action {
        TransferAction::Pause => {
            if let Some(state) = push_state.as_mut() {
                state.paused = true;
                let _ = response.send(local_control::response_ok("transfer paused"));
            } else if let Some(state) = pull_state.as_mut() {
                match core.send_transfer_packet(Packet::FilePause {
                    transfer_id: state.transfer_id,
                }) {
                    Ok(()) => {
                        state.paused = true;
                        let _ = response.send(local_control::response_ok("transfer paused"));
                    }
                    Err(error) => {
                        let _ = response.send(local_control::response_err(&format!(
                            "pause failed: {error}"
                        )));
                    }
                }
            } else {
                let _ = response.send(local_control::response_err("no transfer is in progress"));
            }
        }
        TransferAction::Resume => {
            if let Some(state) = push_state.as_mut() {
                state.paused = false;
                match pump_push(core, state) {
                    Ok(()) => {
                        let _ = response.send(local_control::response_ok("transfer resumed"));
                    }
                    Err(error) => {
                        let _ = response.send(local_control::response_err(&error));
                    }
                }
            } else if let Some(state) = pull_state.as_mut() {
                match core.send_transfer_packet(Packet::FileResume {
                    transfer_id: state.transfer_id,
                }) {
                    Ok(()) => {
                        state.paused = false;
                        let _ = response.send(local_control::response_ok("transfer resumed"));
                    }
                    Err(error) => {
                        let _ = response.send(local_control::response_err(&format!(
                            "resume failed: {error}"
                        )));
                    }
                }
            } else {
                let _ = response.send(local_control::response_err("no transfer is in progress"));
            }
        }
        TransferAction::Cancel => {
            if let Some(mut state) = push_state.take() {
                let _ = core.send_transfer_packet(Packet::FileCancel {
                    transfer_id: state.transfer_id,
                    reason: "canceled by desktop user".to_owned(),
                });
                respond_push(&mut state, local_control::response_err("transfer canceled"));
                let _ = response.send(local_control::response_ok("transfer canceled"));
            } else if let Some(mut state) = pull_state.take() {
                let _ = core.send_transfer_packet(Packet::FileCancel {
                    transfer_id: state.transfer_id,
                    reason: "canceled by desktop user".to_owned(),
                });
                if let Some(source_path) = &state.source_path {
                    cleanup_pull_source(source_path);
                }
                respond_pull(&mut state, local_control::response_err("transfer canceled"));
                let _ = response.send(local_control::response_ok("transfer canceled"));
            } else {
                let _ = response.send(local_control::response_err("no transfer is in progress"));
            }
        }
    }
}

fn apply_push_event(core: &EchoApp, event: &Event, push_state: &mut Option<PushState>) {
    let Some(state) = push_state.as_mut() else {
        return;
    };
    match event {
        Event::FileAcceptReceived { transfer_id } if *transfer_id == state.transfer_id => {
            state.accepted = true;
            if let Err(reason) = pump_push(core, state) {
                respond_push(state, local_control::response_err(&reason));
                *push_state = None;
            }
        }
        Event::FileChunkAckReceived {
            transfer_id,
            sequence,
        } if *transfer_id == state.transfer_id => {
            state.acked_sequence = state.acked_sequence.max(sequence + 1);
            if let Err(reason) = pump_push(core, state) {
                respond_push(state, local_control::response_err(&reason));
                *push_state = None;
            }
        }
        Event::FileRejectReceived {
            transfer_id,
            reason,
        }
        | Event::FileCancelReceived {
            transfer_id,
            reason,
        } if *transfer_id == state.transfer_id => {
            respond_push(
                state,
                local_control::response_err(&format!("push rejected: {reason}")),
            );
            *push_state = None;
        }
        Event::TransferComplete { transfer_id } if *transfer_id == state.transfer_id => {
            respond_push(state, local_control::response_ok("push complete"));
            *push_state = None;
        }
        Event::TransferFailed {
            transfer_id,
            reason,
        } if *transfer_id == state.transfer_id => {
            respond_push(
                state,
                local_control::response_err(&format!("push failed: {reason}")),
            );
            *push_state = None;
        }
        Event::Disconnected { reason } => {
            respond_push(
                state,
                local_control::response_err(&format!("push failed: phone disconnected: {reason}")),
            );
            *push_state = None;
        }
        _ => {}
    }
}

fn push_progress_event(event: &Event, push_state: &Option<PushState>) -> Option<Event> {
    let state = push_state.as_ref()?;
    let event_transfer_id = match event {
        Event::FileAcceptReceived { transfer_id }
        | Event::FileChunkAckReceived { transfer_id, .. } => transfer_id,
        _ => return None,
    };
    if *event_transfer_id != state.transfer_id {
        return None;
    }
    Some(Event::TransferProgress {
        transfer_id: state.transfer_id,
        bytes_done: state.bytes_sent,
        bytes_total: state.bytes_total,
    })
}

fn apply_pull_event(event: &Event, pull_state: &mut Option<PullState>) {
    let Some(state) = pull_state.as_mut() else {
        return;
    };
    match event {
        Event::FileOfferReceived {
            transfer_id,
            path,
            size_bytes,
        } if *transfer_id == state.transfer_id => {
            let name = Path::new(path)
                .file_name()
                .map(|value| value.to_string_lossy().into_owned())
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| "download.bin".to_owned());
            state.source_path = Some(incoming_receive_dir().join(name));
            state.expected_size = Some(*size_bytes);
        }
        Event::TransferComplete { transfer_id } if *transfer_id == state.transfer_id => {
            let Some(source_path) = state.source_path.take() else {
                respond_pull(
                    state,
                    local_control::response_err("pull completed without a received file"),
                );
                *pull_state = None;
                return;
            };
            if let Some(expected_size) = state.expected_size {
                match std::fs::metadata(&source_path) {
                    Ok(metadata) if metadata.len() == expected_size => {}
                    Ok(metadata) => {
                        cleanup_pull_source(&source_path);
                        respond_pull(
                            state,
                            local_control::response_err(&format!(
                                "pull received {} bytes, expected {}",
                                metadata.len(),
                                expected_size
                            )),
                        );
                        *pull_state = None;
                        return;
                    }
                    Err(error) => {
                        cleanup_pull_source(&source_path);
                        respond_pull(
                            state,
                            local_control::response_err(&format!(
                                "pull could not verify received file: {error}"
                            )),
                        );
                        *pull_state = None;
                        return;
                    }
                }
            }
            let Some(name) = source_path.file_name().map(|value| value.to_owned()) else {
                cleanup_pull_source(&source_path);
                respond_pull(
                    state,
                    local_control::response_err("pull received an invalid filename"),
                );
                *pull_state = None;
                return;
            };
            let destination = collision_free_destination(&state.local_dir, Path::new(&name));
            match std::fs::rename(&source_path, &destination) {
                Ok(()) => match std::fs::metadata(&destination) {
                    Ok(metadata)
                        if state
                            .expected_size
                            .map_or(true, |size| metadata.len() == size) =>
                    {
                        let _ = std::fs::remove_dir(incoming_receive_dir());
                        respond_pull(
                            state,
                            local_control::response_ok(&format!(
                                "pull complete: {}",
                                destination.display()
                            )),
                        );
                    }
                    Ok(metadata) => {
                        let _ = std::fs::remove_file(&destination);
                        respond_pull(
                            state,
                            local_control::response_err(&format!(
                                "pull destination verification failed: {} bytes",
                                metadata.len()
                            )),
                        );
                    }
                    Err(error) => respond_pull(
                        state,
                        local_control::response_err(&format!(
                            "pull destination verification failed: {error}"
                        )),
                    ),
                },
                Err(error) => {
                    cleanup_pull_source(&source_path);
                    respond_pull(
                        state,
                        local_control::response_err(&format!(
                            "pull failed to save {}: {error}",
                            destination.display()
                        )),
                    );
                }
            }
            *pull_state = None;
        }
        Event::FileRejectReceived {
            transfer_id,
            reason,
        }
        | Event::FileCancelReceived {
            transfer_id,
            reason,
        } if *transfer_id == state.transfer_id => {
            if let Some(source_path) = &state.source_path {
                cleanup_pull_source(source_path);
            }
            respond_pull(
                state,
                local_control::response_err(&format!("pull failed: {reason}")),
            );
            *pull_state = None;
        }
        Event::TransferFailed {
            transfer_id,
            reason,
        } if *transfer_id == state.transfer_id => {
            if let Some(source_path) = &state.source_path {
                cleanup_pull_source(source_path);
            }
            respond_pull(
                state,
                local_control::response_err(&format!("pull failed: {reason}")),
            );
            *pull_state = None;
        }
        Event::Disconnected { reason } => {
            if let Some(source_path) = &state.source_path {
                cleanup_pull_source(source_path);
            }
            respond_pull(
                state,
                local_control::response_err(&format!("pull failed: phone disconnected: {reason}")),
            );
            *pull_state = None;
        }
        _ => {}
    }
}

fn respond_pull(state: &mut PullState, response: String) {
    if let Some(sender) = state.owner_response.take() {
        let _ = sender.send(augment_transfer_response(state.transfer_id, response));
    }
}

fn cleanup_pull_source(source_path: &Path) {
    let _ = std::fs::remove_file(source_path);
    let _ = std::fs::remove_file(source_path.with_extension("echo-part"));
    if let Some(parent) = source_path.parent() {
        let _ = std::fs::remove_dir(parent);
    }
}

fn pump_push(core: &EchoApp, state: &mut PushState) -> Result<(), String> {
    if !state.accepted || state.complete_sent || state.paused {
        return Ok(());
    }
    let total = state.bytes_total.div_ceil(MAX_CHUNK_SIZE as u64) as u32;
    while state.next_sequence < total
        && state.next_sequence.saturating_sub(state.acked_sequence) < 8
    {
        let start = state.next_sequence as usize * MAX_CHUNK_SIZE;
        let remaining = state.bytes_total.saturating_sub(start as u64) as usize;
        let chunk_len = remaining.min(MAX_CHUNK_SIZE);
        let data = if let Some(bytes) = &state.bytes {
            bytes[start..start + chunk_len].to_vec()
        } else if let Some(file) = state.file.as_mut() {
            let mut data = vec![0u8; chunk_len];
            file.seek(SeekFrom::Start(start as u64))
                .and_then(|_| file.read_exact(&mut data))
                .map_err(|error| format!("push failed while reading local file: {error}"))?;
            data
        } else {
            return Err("push has no local file source".to_owned());
        };
        if core
            .send_transfer_packet(Packet::FileChunk {
                transfer_id: state.transfer_id,
                sequence: state.next_sequence,
                data,
            })
            .is_err()
        {
            return Err("push failed while sending a file chunk".to_owned());
        }
        state.bytes_sent = (state.bytes_sent + chunk_len as u64).min(state.bytes_total);
        state.next_sequence += 1;
    }
    if state.acked_sequence == total && !state.complete_sent {
        core.send_transfer_packet(Packet::FileComplete {
            transfer_id: state.transfer_id,
        })
        .map_err(|error| format!("push failed while completing transfer: {error}"))?;
        state.complete_sent = true;
    }
    Ok(())
}

fn respond_push(state: &mut PushState, response: String) {
    if let Some(sender) = state.owner_response.take() {
        let _ = sender.send(augment_transfer_response(state.transfer_id, response));
    }
}

fn augment_transfer_response(transfer_id: Uuid, response: String) -> String {
    let message = local_control::decode_response_message(&response).unwrap_or_else(|| response.clone());
    let state = if response.starts_with("OK\t") {
        "completed"
    } else if message.to_ascii_lowercase().contains("cancel") {
        "canceled"
    } else {
        "failed"
    };
    let message = format!("transfer_id={transfer_id} state={state} {message}");
    if response.starts_with("OK\t") {
        local_control::response_ok(&message)
    } else {
        local_control::response_err(&message)
    }
}

fn native_notification_id(id: &str) -> i32 {
    let hash = id.bytes().fold(2_166_136_261_u32, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(16_777_619)
    });
    (hash & i32::MAX as u32) as i32
}

fn native_notification_title(app_name: &str, title: &str) -> String {
    match (app_name.trim(), title.trim()) {
        ("", "") => "Echo Phone".to_owned(),
        ("", title) => title.to_owned(),
        (app_name, "") => app_name.to_owned(),
        (app_name, title) => format!("{app_name} \u{2022} {title}"),
    }
}

fn show_native_notification(
    app: &tauri::AppHandle,
    id: &str,
    app_name: &str,
    title: &str,
    body: &str,
) {
    let mut notification = app
        .notification()
        .builder()
        .id(native_notification_id(id))
        .title(native_notification_title(app_name, title))
        .sound("Default");
    if !body.trim().is_empty() {
        notification = notification.body(body.trim());
    }
    if let Err(error) = notification.show() {
        tracing::warn!(%error, notification_id = %id, "native desktop notification failed");
    }
}

fn emit_transfer_started(app: &tauri::AppHandle, transfer_id: Uuid, path: &str, bytes_total: u64) {
    let _ = app.emit(
        "echo://event",
        UiEvent {
            kind: "transfer-started".to_owned(),
            message: "Transfer negotiation started".to_owned(),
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

fn emit_event(
    app: &tauri::AppHandle,
    event: &Event,
    pending_pairing: &Arc<Mutex<Option<UiEvent>>>,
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
        Event::StateChanged { .. } => ("state-changed".to_owned(), None, None),
        Event::Connected { .. } => ("connected".to_owned(), None, None),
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
    tracing::info!(event_kind = %kind, "desktop received transport event");
    let state = match event {
        Event::StateChanged { to, .. } => Some(state_text(to)),
        Event::Disconnected { reason } => Some(format!("Disconnected: {reason}")),
        _ => None,
    };
    let message = event_message(event);
    let payload = UiEvent {
        kind,
        message,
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

fn emit_log(app: &tauri::AppHandle, message: String) {
    let _ = app.emit(
        "echo://event",
        UiEvent {
            kind: "log".to_owned(),
            message,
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

fn broadcast_event(subscribers: &Subscribers, event: &Event) {
    let line = control_event_line(event);
    if let Ok(mut values) = subscribers.lock() {
        values.retain(|subscriber| subscriber.try_send(line.clone()).is_ok());
    }
}

fn control_event_line(event: &Event) -> String {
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

fn event_message(event: &Event) -> String {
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

fn state_text(state: &ConnectionState) -> String {
    match state {
        ConnectionState::Idle => "Idle".to_owned(),
        ConnectionState::Discovering => "Discovering".to_owned(),
        ConnectionState::Connecting => "Connecting".to_owned(),
        ConnectionState::Connected => "Connected".to_owned(),
        ConnectionState::Reconnecting => "Reconnecting".to_owned(),
        ConnectionState::Disconnected(reason) => format!("Disconnected: {reason}"),
    }
}

fn fingerprint_text(fingerprint: &[u8; 32]) -> String {
    transport::keys::fingerprint_hex(fingerprint)
}

fn error_path(message: &str) -> Option<String> {
    ["list directory failed for ", "thumbnail failed for "]
        .iter()
        .find_map(|prefix| {
            message
                .strip_prefix(prefix)
                .and_then(|rest| rest.split_once(": ").map(|(path, _)| path.to_owned()))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notification(id: &str, timestamp_unix: u64) -> protocol::NotificationPostedData {
        protocol::NotificationPostedData {
            id: id.to_owned(),
            package_name: "com.example.messages".to_owned(),
            app_name: "Messages".to_owned(),
            title: "Ada".to_owned(),
            body: "Lunch?".to_owned(),
            timestamp_unix,
            app_icon_base64: Some("aWNvbg==".to_owned()),
            can_reply: true,
            actions: vec![protocol::NotificationAction {
                action_id: "like".to_owned(),
                title: "Like".to_owned(),
            }],
        }
    }

    #[test]
    fn notification_store_upserts_reconciles_and_clears() {
        let store =
            NotificationStore::from_connection(Connection::open_in_memory().unwrap()).unwrap();
        let mut first = notification("one", 10);
        store.upsert(&first).unwrap();
        first.body = "Updated".to_owned();
        store.upsert(&first).unwrap();
        assert_eq!(store.list().unwrap(), vec![first.clone()]);

        let second = notification("two", 20);
        store
            .replace_snapshot(std::slice::from_ref(&second))
            .unwrap();
        assert_eq!(store.list().unwrap(), vec![second.clone()]);

        store.remove(&second.id).unwrap();
        assert!(store.list().unwrap().is_empty());
        store.upsert(&first).unwrap();
        store.clear().unwrap();
        assert!(store.list().unwrap().is_empty());
    }

    #[test]
    fn native_notification_metadata_is_stable_and_readable() {
        assert_eq!(
            native_notification_id("android-key"),
            native_notification_id("android-key")
        );
        assert_ne!(
            native_notification_id("android-key"),
            native_notification_id("other-key")
        );
        assert_eq!(
            native_notification_title("WhatsApp", "Ada"),
            "WhatsApp \u{2022} Ada"
        );
        assert_eq!(native_notification_title("", ""), "Echo Phone");
    }

    #[test]
    fn download_collision_gets_numbered_name() {
        let directory = std::env::temp_dir().join(format!("echo-cli-test-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join("photo.jpg"), b"existing").unwrap();
        std::fs::write(directory.join("photo (1).jpg"), b"existing").unwrap();

        assert_eq!(
            collision_free_destination(&directory, Path::new("photo.jpg")),
            directory.join("photo (2).jpg")
        );
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn push_progress_reports_queued_bytes_for_matching_transfer() {
        let transfer_id = Uuid::new_v4();
        let state = PushState {
            transfer_id,
            display_path: "photo.jpg".to_owned(),
            bytes: None,
            file: None,
            bytes_total: 150_000,
            next_sequence: 2,
            acked_sequence: 1,
            bytes_sent: 131_072,
            accepted: true,
            complete_sent: false,
            paused: false,
            owner_response: None,
        };

        let progress = push_progress_event(
            &Event::FileChunkAckReceived {
                transfer_id,
                sequence: 0,
            },
            &Some(state),
        )
        .expect("matching ACK should produce push progress");
        match progress {
            Event::TransferProgress {
                transfer_id: actual_id,
                bytes_done,
                bytes_total,
            } => {
                assert_eq!(actual_id, transfer_id);
                assert_eq!(bytes_done, 131_072);
                assert_eq!(bytes_total, 150_000);
            }
            other => panic!("expected transfer progress, got {other:?}"),
        }
    }

    #[test]
    fn push_progress_ignores_other_transfer_ack() {
        let transfer_id = Uuid::new_v4();
        let state = PushState {
            transfer_id,
            display_path: "photo.jpg".to_owned(),
            bytes: None,
            file: None,
            bytes_total: 1,
            next_sequence: 1,
            acked_sequence: 0,
            bytes_sent: 1,
            accepted: true,
            complete_sent: false,
            paused: false,
            owner_response: None,
        };

        assert!(push_progress_event(
            &Event::FileChunkAckReceived {
                transfer_id: Uuid::new_v4(),
                sequence: 0,
            },
            &Some(state),
        )
        .is_none());
    }
}
