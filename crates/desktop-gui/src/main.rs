//! Echo desktop application.
//!
//! Tauri owns the native window and Fluent UI owns presentation. This Rust
//! process remains the sole owner of EchoApp and the phone connection.

use desktop_core::identity::{FileIdentityStore, FileKeyStore};
use desktop_core::local_control::{self, ControlCommand};
use desktop_core::EchoApp;
use protocol::{Packet, MAX_CHUNK_SIZE};
use serde::Serialize;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::{mpsc as std_mpsc, Arc, Mutex};
use std::thread;
use tauri::{Emitter, Manager};
use transport::{ConnectionState, Event};
use uuid::Uuid;

#[derive(Clone)]
struct AppState {
    core: Arc<EchoApp>,
    command_tx: tokio::sync::mpsc::UnboundedSender<GuiCommand>,
    status: Arc<Mutex<ConnectionState>>,
    pending_pairing: Arc<Mutex<Option<UiEvent>>>,
}

enum GuiCommand {
    Control {
        command: ControlCommand,
        response: std_mpsc::Sender<String>,
    },
    PushBytes {
        name: String,
        bytes: Vec<u8>,
        response: std_mpsc::Sender<String>,
    },
}

type Subscribers = Arc<Mutex<Vec<std_mpsc::Sender<String>>>>;

struct PushState {
    transfer_id: Uuid,
    display_path: String,
    bytes: Vec<u8>,
    next_sequence: u32,
    acked_sequence: u32,
    accepted: bool,
    complete_sent: bool,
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
    let state = AppState {
        core: core.clone(),
        command_tx,
        status: status.clone(),
        pending_pairing: pending_pairing_state.clone(),
    };

    tauri::Builder::default()
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            desktop_status,
            device_info,
            pending_pairing,
            request_directory,
            request_thumbnail,
            push_file,
            push_file_bytes,
            confirm_pairing,
            reject_pairing
        ])
        .setup(move |app| {
            let app_handle = app.handle().clone();
            let core = core.clone();
            let command_tx = app.state::<AppState>().command_tx.clone();
            let pending_pairing = app.state::<AppState>().pending_pairing.clone();
            thread::Builder::new()
                .name("echo-tauri-runtime".to_owned())
                .spawn(move || {
                    let runtime =
                        tokio::runtime::Runtime::new().expect("Echo runtime should be available");
                    runtime.block_on(run_runtime(
                        core, status, pending_pairing, command_tx, command_rx, app_handle,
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
fn push_file(path: String, state: tauri::State<'_, AppState>) -> Result<String, String> {
    dispatch_control(
        &state.command_tx,
        ControlCommand::Push {
            path: PathBuf::from(path),
        },
    )
}

#[tauri::command]
fn push_file_bytes(
    name: String,
    bytes: Vec<u8>,
    state: tauri::State<'_, AppState>,
) -> Result<String, String> {
    let (response_tx, response_rx) = std_mpsc::channel();
    state
        .command_tx
        .send(GuiCommand::PushBytes {
            name,
            bytes,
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

    loop {
        tokio::select! {
            _ = &mut run_task => break,
            command = command_rx.recv() => {
                let Some(command) = command else { break; };
                handle_command(&core, command, &mut push_state, &current_status);
            }
            event = events.recv() => match event {
                Ok(event) => {
                    if let Event::StateChanged { to, .. } = &event {
                        current_status = to.clone();
                        if let Ok(mut value) = status.lock() { *value = to.clone(); }
                    } else if let Event::Disconnected { reason } = &event {
                        current_status = ConnectionState::Disconnected(reason.clone());
                        if let Ok(mut value) = status.lock() { *value = current_status.clone(); }
                    }
                    apply_push_event(&core, &event, &mut push_state);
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
    local_control::register_owner("desktop-gui")?;
    Ok(thread::Builder::new()
        .name("echo-gui-control".to_owned())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                let command_tx = command_tx.clone();
                let subscribers = subscribers.clone();
                let _ =
                    thread::spawn(move || handle_control_stream(stream, command_tx, subscribers));
            }
        })?)
}

fn handle_control_stream(
    mut stream: std::net::TcpStream,
    command_tx: tokio::sync::mpsc::UnboundedSender<GuiCommand>,
    subscribers: Subscribers,
) {
    let mut line = String::new();
    let response = match stream.try_clone() {
        Ok(clone) => match std::io::BufReader::new(clone).read_line(&mut line) {
            Ok(0) => local_control::response_err("empty command"),
            Ok(_) => match ControlCommand::parse(&line) {
                Ok(ControlCommand::Ping) => local_control::response_ok("desktop-gui"),
                Ok(ControlCommand::Subscribe) => {
                    handle_subscription(stream, subscribers);
                    return;
                }
                Ok(command) => {
                    let (response_tx, response_rx) = std_mpsc::channel();
                    if command_tx
                        .send(GuiCommand::Control {
                            command,
                            response: response_tx,
                        })
                        .is_err()
                    {
                        local_control::response_err("desktop GUI command loop is unavailable")
                    } else {
                        response_rx
                            .recv_timeout(std::time::Duration::from_secs(35))
                            .unwrap_or_else(|_| {
                                local_control::response_err("desktop GUI command timed out")
                            })
                    }
                }
                Err(error) => local_control::response_err(&error),
            },
            Err(error) => local_control::response_err(&format!("read failed: {error}")),
        },
        Err(error) => local_control::response_err(&format!("clone failed: {error}")),
    };
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}

fn handle_subscription(mut stream: std::net::TcpStream, subscribers: Subscribers) {
    let (event_tx, event_rx) = std_mpsc::channel();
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
    status: &ConnectionState,
) {
    let requires_phone = match &command {
        GuiCommand::Control { command, .. } => matches!(
            command,
            ControlCommand::List { .. }
                | ControlCommand::Thumbnail { .. }
                | ControlCommand::Push { .. }
                | ControlCommand::SendPacket { .. }
        ),
        GuiCommand::PushBytes { .. } => true,
    };
    if requires_phone && !matches!(status, ConnectionState::Connected) {
        let response = match command {
            GuiCommand::Control { response, .. } | GuiCommand::PushBytes { response, .. } => response,
        };
        let _ = response.send(local_control::response_err(&format!(
            "phone is not actively connected; state={}", state_text(status)
        )));
        return;
    }
    match command {
        GuiCommand::PushBytes { name, bytes, response } => {
            start_push_bytes(core, name, bytes, response, push_state)
        }
        GuiCommand::Control { command, response } => match command {
            ControlCommand::Status => {
                let _ = response.send(local_control::response_ok(&format!(
                    "owner=desktop-gui control={} state={}",
                    local_control::CONTROL_PROTOCOL_VERSION,
                    state_text(status)
                )));
            }
            ControlCommand::List { path } => send_packet_response(
                core, Packet::ListDirectory { path }, response, "list requested",
            ),
            ControlCommand::Thumbnail { path, max_dimension } => send_packet_response(
                core,
                Packet::RequestThumbnail { path, max_dimension },
                response,
                "thumbnail requested",
            ),
            ControlCommand::SendPacket { packet } => {
                send_packet_response(core, packet, response, "packet sent")
            }
            ControlCommand::Push { path } => start_push(core, &path, response, push_state),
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
                let _ = response.send(local_control::response_err("subscribe is a streaming command"));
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

fn start_push(
    core: &EchoApp,
    path: &Path,
    response: std_mpsc::Sender<String>,
    push_state: &mut Option<PushState>,
) {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            let _ = response.send(local_control::response_err(&format!(
                "push failed to read local file: {error}"
            )));
            return;
        }
    };
    let display_path = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "upload.bin".to_owned());
    start_push_bytes(core, display_path, bytes, response, push_state);
}

fn start_push_bytes(
    core: &EchoApp,
    display_path: String,
    bytes: Vec<u8>,
    response: std_mpsc::Sender<String>,
    push_state: &mut Option<PushState>,
) {
    if push_state.is_some() {
        let _ = response.send(local_control::response_err(
            "another file transfer is already in progress",
        ));
        return;
    }
    let mut state = PushState {
        transfer_id: Uuid::new_v4(),
        display_path,
        bytes,
        next_sequence: 0,
        acked_sequence: 0,
        accepted: false,
        complete_sent: false,
        owner_response: Some(response),
    };
    match core.send_packet(Packet::FileOffer {
        transfer_id: state.transfer_id,
        path: state.display_path.clone(),
        size_bytes: state.bytes.len() as u64,
    }) {
        Ok(()) => *push_state = Some(state),
        Err(error) => {
            if let Some(sender) = state.owner_response.take() {
                let _ = sender.send(local_control::response_err(&format!(
                    "push offer failed: {error}"
                )));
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

fn pump_push(core: &EchoApp, state: &mut PushState) -> Result<(), String> {
    if !state.accepted || state.complete_sent {
        return Ok(());
    }
    let total = if state.bytes.is_empty() {
        0
    } else {
        state.bytes.len().div_ceil(MAX_CHUNK_SIZE) as u32
    };
    while state.next_sequence < total
        && state.next_sequence.saturating_sub(state.acked_sequence) < 8
    {
        let start = state.next_sequence as usize * MAX_CHUNK_SIZE;
        let end = (start + MAX_CHUNK_SIZE).min(state.bytes.len());
        if core
            .send_packet(Packet::FileChunk {
                transfer_id: state.transfer_id,
                sequence: state.next_sequence,
                data: state.bytes[start..end].to_vec(),
            })
            .is_err()
        {
            return Err("push failed while sending a file chunk".to_owned());
        }
        state.next_sequence += 1;
    }
    if state.acked_sequence == total
        && !state.complete_sent
        && !state.complete_sent
    {
        core.send_packet(Packet::FileComplete {
            transfer_id: state.transfer_id,
        })
        .map_err(|error| format!("push failed while completing transfer: {error}"))?;
        state.complete_sent = true;
    }
    Ok(())
}

fn respond_push(state: &mut PushState, response: String) {
    if let Some(sender) = state.owner_response.take() {
        let _ = sender.send(response);
    }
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
        Event::ErrorReceived { .. } => ("error".to_owned(), None, None),
        _ => ("event".to_owned(), None, None),
    };
    let state = match event {
        Event::StateChanged { to, .. } => Some(state_text(to)),
        Event::Disconnected { reason } => Some(format!("Disconnected: {reason}")),
        _ => None,
    };
    let message = match event {
        Event::ErrorReceived { message } => message.clone(),
        _ => format!("{event:?}"),
    };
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
        },
    );
}

fn broadcast_event(subscribers: &Subscribers, event: &Event) {
    let line = local_control::response_event(&format!("{event:?}"));
    if let Ok(mut values) = subscribers.lock() {
        values.retain(|subscriber| subscriber.send(line.clone()).is_ok());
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
