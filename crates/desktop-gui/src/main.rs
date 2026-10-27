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
use storage::{load_clipboard_sync_setting, persist_clipboard_sync_setting, NotificationStore};
use tauri::{Emitter, Manager};
use tauri_plugin_notification::NotificationExt;
use transport::{ConnectionState, Event};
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

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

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
