#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! Echo desktop application.
//!
//! Tauri owns the native window and Fluent UI owns presentation. This Rust
//! process remains the sole owner of EchoApp and the phone connection.

mod commands;
mod db;
mod events;
mod runtime;
mod state;
mod storage;
mod transfers;

use commands::*;
use events::*;
use runtime::*;
use transfers::*;

use db::ProductivityStore;
use desktop_core::identity::{FileIdentityStore, FileKeyStore};
use desktop_core::local_control::{self, ControlCommand};
use desktop_core::EchoApp;
use protocol::{Packet, MAX_CHUNK_SIZE};
use state::{
    AppState, DeviceInfo, GuiCommand, ListState, PullState, PushState, SmsMessagesUpdate,
    StatusPayload, Subscribers, TransferAction, UiEvent,
};
use std::fs::File;
use std::io::{BufRead, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc as std_mpsc, Arc, Mutex};
use std::thread;
use storage::{load_clipboard_sync_setting, load_desktop_settings, persist_clipboard_sync_setting, NotificationStore};
use tauri::{Emitter, Manager};
use tauri_plugin_notification::NotificationExt;
use transport::{manager::set_receive_directory, ConnectionState, Event};
use uuid::Uuid;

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
    let telemetry_logs_enabled = !args.iter().any(|arg| arg == "--no-telemetry-logs");
    let log_directory = storage::echo_data_dir().join("logs");
    if let Err(error) = std::fs::create_dir_all(&log_directory) {
        eprintln!("Echo diagnostic log directory could not be created: {error}");
    }
    let log_appender = tracing_appender::rolling::daily(&log_directory, "echo.log");
    let (log_writer, _log_guard) = tracing_appender::non_blocking(log_appender);
    tracing_subscriber::fmt()
        .with_writer(log_writer)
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
    let connected_phone_name = Arc::new(Mutex::new(None));
    let connected_phone_id = Arc::new(Mutex::new(None));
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
    let loaded_settings = load_desktop_settings();
    set_receive_directory(
        loaded_settings
            .received_files_location
            .as_deref()
            .map(PathBuf::from),
    );
    let settings = Arc::new(Mutex::new(loaded_settings));
    let cli_control_enabled = Arc::new(AtomicBool::new(
        settings.lock().map(|value| value.cli_control_enabled).unwrap_or(true),
    ));
    let state = AppState {
        core: core.clone(),
        command_tx,
        status: status.clone(),
        connected_device_name: connected_phone_name.clone(),
        connected_device_id: connected_phone_id.clone(),
        pending_pairing: pending_pairing_state.clone(),
        notifications: notifications.clone(),
        productivity: productivity.clone(),
        clipboard_enabled: clipboard_enabled.clone(),
        clipboard_configured: clipboard_configured.clone(),
        cli_control_enabled: cli_control_enabled.clone(),
        settings: settings.clone(),
    };

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            desktop_status,
            device_info,
            connected_device_name,
            pairing_qr,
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
            set_connection_enabled,
            connect_device,
            remove_connected_device,
            set_clipboard_sync,
            clipboard_sync_enabled,
            desktop_settings,
            paired_devices,
            update_desktop_settings,
            cli_status,
            repair_cli_path,
            open_cli_docs,
            open_third_party_notices,
            prepare_feedback_report,
            open_discord_invite,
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
            if let Err(error) = sync_third_party_notices(&app_handle) {
                tracing::warn!(%error, "generated third-party notices were not installed");
            }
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
                        connected_phone_name,
                        connected_phone_id,
                        pending_pairing,
                        notifications,
                        productivity,
                        clipboard_enabled,
                        clipboard_configured,
                        clipboard_suppression,
                        cli_control_enabled,
                        settings,
                        command_tx,
                        command_rx,
                        app_handle,
                        telemetry_logs_enabled,
                    ));
                })
                .expect("Echo runtime thread should start");
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running Echo desktop application");
}

#[cfg(test)]
#[path = "tests/main.rs"]
mod tests;
