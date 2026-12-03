//! Shared application state and event payloads used by the desktop GUI.

use crate::db::ProductivityStore;
use crate::storage::{DesktopSettings, NotificationStore};
use desktop_core::local_control::ControlCommand;
use desktop_core::EchoApp;
use serde::Serialize;
use std::fs::File;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{mpsc as std_mpsc, Arc, Mutex};
use transport::ConnectionState;
use uuid::Uuid;

/// Runtime handles shared by Tauri commands and the connection worker.
#[derive(Clone)]
pub(crate) struct AppState {
    pub(crate) core: Arc<EchoApp>,
    pub(crate) command_tx: tokio::sync::mpsc::UnboundedSender<GuiCommand>,
    pub(crate) status: Arc<Mutex<ConnectionState>>,
    pub(crate) connected_device_name: Arc<Mutex<Option<String>>>,
    pub(crate) connected_device_id: Arc<Mutex<Option<uuid::Uuid>>>,
    pub(crate) pending_pairing: Arc<Mutex<Option<UiEvent>>>,
    pub(crate) notifications: Arc<NotificationStore>,
    pub(crate) productivity: Arc<ProductivityStore>,
    pub(crate) clipboard_enabled: Arc<AtomicBool>,
    pub(crate) clipboard_configured: Arc<AtomicBool>,
    pub(crate) cli_control_enabled: Arc<AtomicBool>,
    pub(crate) settings: Arc<Mutex<DesktopSettings>>,
}

/// Commands sent from Tauri and the local-control server to the runtime.
pub(crate) enum GuiCommand {
    ConnectDevice {
        device_id: Uuid,
        response: std_mpsc::Sender<String>,
    },
    RestartConnection {
        response: std_mpsc::Sender<String>,
    },
    /// Stops or resumes this desktop's connection lifecycle without changing
    /// the Echo service running on the phone.
    SetConnectionEnabled {
        enabled: bool,
        response: std_mpsc::Sender<String>,
    },
    Control {
        command: ControlCommand,
        response: std_mpsc::Sender<String>,
    },
    /// Legacy in-memory upload path retained for internal compatibility.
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

/// User controls that can be applied to an active transfer.
#[derive(Clone, Copy)]
pub(crate) enum TransferAction {
    Pause,
    Resume,
    Cancel,
}

/// Subscribers connected to the GUI's loopback event stream.
pub(crate) type Subscribers = Arc<Mutex<Vec<std_mpsc::SyncSender<String>>>>;

/// Mutable sender-side transfer state owned by the runtime thread.
pub(crate) struct PushState {
    pub(crate) transfer_id: Uuid,
    pub(crate) display_path: String,
    pub(crate) bytes: Option<Vec<u8>>,
    pub(crate) file: Option<File>,
    pub(crate) bytes_total: u64,
    pub(crate) next_sequence: u32,
    pub(crate) acked_sequence: u32,
    pub(crate) bytes_sent: u64,
    pub(crate) accepted: bool,
    pub(crate) complete_sent: bool,
    pub(crate) paused: bool,
    pub(crate) owner_response: Option<std_mpsc::Sender<String>>,
}

/// Mutable receiver-side transfer state owned by the runtime thread.
pub(crate) struct PullState {
    pub(crate) transfer_id: Uuid,
    pub(crate) local_dir: PathBuf,
    pub(crate) source_path: Option<PathBuf>,
    pub(crate) expected_size: Option<u64>,
    pub(crate) paused: bool,
    pub(crate) owner_response: Option<std_mpsc::Sender<String>>,
}

/// State for an asynchronous remote directory listing.
pub(crate) struct ListState {
    pub(crate) path: String,
    pub(crate) owner_response: Option<std_mpsc::Sender<String>>,
}

/// Structured event emitted to the Tauri frontend and CLI subscribers.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct UiEvent {
    pub(crate) kind: String,
    pub(crate) message: String,
    pub(crate) device_name: Option<String>,
    pub(crate) state: Option<String>,
    pub(crate) pairing_code: Option<String>,
    pub(crate) fingerprint: Option<String>,
    pub(crate) path: Option<String>,
    pub(crate) entries: Option<Vec<protocol::DirEntry>>,
    pub(crate) thumbnail_bytes: Option<Vec<u8>>,
    pub(crate) transfer_id: Option<Uuid>,
    pub(crate) bytes_done: Option<u64>,
    pub(crate) bytes_total: Option<u64>,
    pub(crate) notifications: Option<Vec<protocol::NotificationPostedData>>,
    pub(crate) notification_id: Option<String>,
    pub(crate) package_name: Option<String>,
    pub(crate) app_name: Option<String>,
    pub(crate) title: Option<String>,
    pub(crate) body: Option<String>,
    pub(crate) timestamp_unix: Option<u64>,
    pub(crate) app_icon_base64: Option<String>,
    pub(crate) can_reply: Option<bool>,
    pub(crate) notification_actions: Option<Vec<protocol::NotificationAction>>,
    pub(crate) telemetry: Option<protocol::DeviceTelemetry>,
    pub(crate) quick_action: Option<protocol::QuickActionType>,
    pub(crate) action_success: Option<bool>,
}

/// Compact connection status returned by the desktop status command.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct StatusPayload {
    pub(crate) owner: String,
    pub(crate) control: u32,
    pub(crate) state: String,
    pub(crate) device_id: String,
    pub(crate) fingerprint: String,
}

/// Device identity information shown by the GUI.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct DeviceInfo {
    pub(crate) device_id: String,
    pub(crate) fingerprint: String,
}

/// SMS message update delivered after a thread is queried.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct SmsMessagesUpdate {
    pub(crate) thread_id: String,
    pub(crate) messages: Vec<protocol::SmsMessage>,
}
