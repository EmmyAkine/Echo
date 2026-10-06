//! Echo desktop daemon.
//!
//! This is the only desktop process that owns the phone connection. CLI and GUI
//! front-ends talk to it through `desktop_core::local_control`.

use desktop_core::identity::{FileIdentityStore, FileKeyStore};
use desktop_core::local_control::{self, ControlCommand};
use desktop_core::EchoApp;
use protocol::{Packet, MAX_CHUNK_SIZE};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc as std_mpsc;
use std::thread;
use transport::Event;
use uuid::Uuid;

struct DaemonCommand {
    command: ControlCommand,
    response: std_mpsc::Sender<String>,
}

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

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    if let Some(owner) = local_control::active_owner_record() {
        println!(
            "desktop daemon already running: kind={} pid={} addr={}",
            owner.kind, owner.pid, owner.addr
        );
        return;
    }

    let app = match EchoApp::new(
        FileIdentityStore::new(PathBuf::from("echo_device_id")),
        FileKeyStore::new(PathBuf::from("echo_device_key")),
        PathBuf::from("echo_trust.json"),
    ) {
        Ok(app) => app,
        Err(e) => {
            tracing::error!(error = %e, "desktop daemon could not start core");
            return;
        }
    };

    let (command_tx, command_rx) = tokio::sync::mpsc::unbounded_channel();
    let Some(_server) = start_control_server(command_tx) else {
        return;
    };

    run_daemon(&app, command_rx).await;
}

fn start_control_server(
    command_tx: tokio::sync::mpsc::UnboundedSender<DaemonCommand>,
) -> Option<thread::JoinHandle<()>> {
    let listener = match std::net::TcpListener::bind(local_control::CONTROL_ADDR) {
        Ok(listener) => listener,
        Err(e) => {
            tracing::warn!(
                addr = local_control::CONTROL_ADDR,
                error = %e,
                "desktop daemon control port is already in use"
            );
            return None;
        }
    };

    if let Err(e) = local_control::register_owner("desktop-daemon") {
        tracing::warn!(error = %e, "failed to write desktop daemon registry");
    }

    Some(
        thread::Builder::new()
            .name("echo-desktop-daemon-control".to_owned())
            .spawn(move || {
                for stream in listener.incoming() {
                    let Ok(mut stream) = stream else {
                        continue;
                    };
                    let response = handle_control_stream(&stream, &command_tx);
                    let _ = stream.write_all(response.as_bytes());
                    let _ = stream.flush();
                }
            })
            .expect("desktop daemon control thread should spawn"),
    )
}

fn handle_control_stream(
    stream: &std::net::TcpStream,
    command_tx: &tokio::sync::mpsc::UnboundedSender<DaemonCommand>,
) -> String {
    let mut line = String::new();
    match stream.try_clone() {
        Ok(clone) => match std::io::BufReader::new(clone).read_line(&mut line) {
            Ok(0) => local_control::response_err("empty command"),
            Ok(_) => match ControlCommand::parse(&line) {
                Ok(ControlCommand::Ping) => local_control::response_ok("desktop daemon"),
                Ok(command) => {
                    let (response_tx, response_rx) = std_mpsc::channel();
                    if command_tx
                        .send(DaemonCommand {
                            command,
                            response: response_tx,
                        })
                        .is_err()
                    {
                        local_control::response_err("desktop daemon command queue closed")
                    } else {
                        match response_rx.recv_timeout(std::time::Duration::from_secs(35)) {
                            Ok(response) => response,
                            Err(_) => {
                                local_control::response_err("desktop daemon command timed out")
                            }
                        }
                    }
                }
                Err(e) => local_control::response_err(&e),
            },
            Err(e) => local_control::response_err(&format!("read failed: {e}")),
        },
        Err(e) => local_control::response_err(&format!("clone failed: {e}")),
    }
}

async fn run_daemon(
    app: &EchoApp,
    mut command_rx: tokio::sync::mpsc::UnboundedReceiver<DaemonCommand>,
) {
    let mut events = app.subscribe();
    let mut run_task = app.start_connection();
    let mut current_status = transport::ConnectionState::Idle;
    let mut push_state: Option<PushState> = None;

    loop {
        tokio::select! {
            _ = &mut run_task => {
                tracing::warn!("desktop daemon connection manager finished");
                break;
            }
            command = command_rx.recv() => {
                let Some(command) = command else {
                    continue;
                };
                handle_daemon_command(app, command, &mut push_state, &current_status);
            }
            event = events.recv() => match event {
                Ok(event) => {
                    if let Event::StateChanged { to, .. } = &event {
                        current_status = to.clone();
                    } else if let Event::Disconnected { reason } = &event {
                        current_status = transport::ConnectionState::Disconnected(reason.clone());
                    }
                    apply_push_event(app, &event, &mut push_state);
                    log_event(&event);
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                    tracing::warn!(skipped, "desktop daemon event stream lagged");
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    }
}

fn handle_daemon_command(
    app: &EchoApp,
    command: DaemonCommand,
    push_state: &mut Option<PushState>,
    current_status: &transport::ConnectionState,
) {
    match command.command {
        ControlCommand::Ping => {
            let _ = command
                .response
                .send(local_control::response_ok("desktop daemon"));
        }
        ControlCommand::Status => {
            let _ = command.response.send(local_control::response_ok(&format!(
                "owner=desktop-daemon state={}",
                connection_state_text(current_status)
            )));
        }
        ControlCommand::List { path } => {
            let response = match app.send_packet(Packet::ListDirectory { path }) {
                Ok(()) => local_control::response_ok("list requested"),
                Err(e) => local_control::response_err(&format!("list failed to send: {e}")),
            };
            let _ = command.response.send(response);
        }
        ControlCommand::Thumbnail {
            path,
            max_dimension,
        } => {
            let response = match app.send_packet(Packet::RequestThumbnail {
                path,
                max_dimension,
            }) {
                Ok(()) => local_control::response_ok("thumbnail requested"),
                Err(e) => local_control::response_err(&format!("thumbnail failed to send: {e}")),
            };
            let _ = command.response.send(response);
        }
        ControlCommand::Push { path } => match start_push(app, &path, command.response) {
            Some(state) => *push_state = Some(state),
            None => {}
        },
        ControlCommand::PairConfirm => {
            app.confirm_pairing();
            let _ = command
                .response
                .send(local_control::response_ok("pairing confirmed"));
        }
        ControlCommand::PairReject => {
            app.reject_pairing();
            let _ = command
                .response
                .send(local_control::response_ok("pairing rejected"));
        }
    }
}

fn start_push(app: &EchoApp, path: &Path, response: std_mpsc::Sender<String>) -> Option<PushState> {
    match build_push_state(path) {
        Ok(mut state) => {
            if let Err(e) = app.send_packet(Packet::FileOffer {
                transfer_id: state.transfer_id,
                path: state.display_path.clone(),
                size_bytes: state.bytes.len() as u64,
            }) {
                let _ = response.send(local_control::response_err(&format!(
                    "push offer failed: {e}"
                )));
                None
            } else {
                state.owner_response = Some(response);
                Some(state)
            }
        }
        Err(e) => {
            let _ = response.send(local_control::response_err(&format!(
                "push failed to read local file: {e}"
            )));
            None
        }
    }
}

fn apply_push_event(app: &EchoApp, event: &Event, push_state: &mut Option<PushState>) {
    let mut clear_push = false;
    if let Some(state) = push_state.as_mut() {
        match event {
            Event::FileAcceptReceived { transfer_id } if *transfer_id == state.transfer_id => {
                state.accepted = true;
                pump_push_window(app, state);
            }
            Event::FileChunkAckReceived {
                transfer_id,
                sequence,
            } if *transfer_id == state.transfer_id => {
                state.acked_sequence = state.acked_sequence.max(sequence + 1);
                pump_push_window(app, state);
            }
            Event::FileRejectReceived {
                transfer_id,
                reason,
            } if *transfer_id == state.transfer_id => {
                respond_to_owner(
                    state,
                    local_control::response_err(&format!("push rejected: {reason}")),
                );
                clear_push = true;
            }
            Event::FileCancelReceived {
                transfer_id,
                reason,
            } if *transfer_id == state.transfer_id => {
                respond_to_owner(
                    state,
                    local_control::response_err(&format!("push canceled: {reason}")),
                );
                clear_push = true;
            }
            Event::TransferComplete { transfer_id } if *transfer_id == state.transfer_id => {
                respond_to_owner(state, local_control::response_ok("push complete"));
                clear_push = true;
            }
            Event::TransferFailed {
                transfer_id,
                reason,
            } if *transfer_id == state.transfer_id => {
                respond_to_owner(
                    state,
                    local_control::response_err(&format!("push failed: {reason}")),
                );
                clear_push = true;
            }
            _ => {}
        }
    }
    if clear_push {
        *push_state = None;
    }
}

fn build_push_state(path: &Path) -> std::io::Result<PushState> {
    let bytes = std::fs::read(path)?;
    let display_path = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "upload.bin".to_string());
    Ok(PushState {
        transfer_id: Uuid::new_v4(),
        display_path,
        bytes,
        next_sequence: 0,
        acked_sequence: 0,
        accepted: false,
        complete_sent: false,
        owner_response: None,
    })
}

fn pump_push_window(app: &EchoApp, state: &mut PushState) {
    if !state.accepted || state.complete_sent {
        return;
    }
    let total_chunks = total_chunks(state.bytes.len());
    while state.next_sequence < total_chunks
        && state.next_sequence.saturating_sub(state.acked_sequence) < 8
    {
        let start = state.next_sequence as usize * MAX_CHUNK_SIZE;
        let end = (start + MAX_CHUNK_SIZE).min(state.bytes.len());
        let data = state.bytes[start..end].to_vec();
        let sequence = state.next_sequence;
        if app
            .send_packet(Packet::FileChunk {
                transfer_id: state.transfer_id,
                sequence,
                data,
            })
            .is_err()
        {
            return;
        }
        state.next_sequence += 1;
    }
    if state.acked_sequence == total_chunks && !state.complete_sent {
        if app
            .send_packet(Packet::FileComplete {
                transfer_id: state.transfer_id,
            })
            .is_ok()
        {
            state.complete_sent = true;
        }
    }
}

fn respond_to_owner(state: &mut PushState, response: String) {
    if let Some(sender) = state.owner_response.take() {
        let _ = sender.send(response);
    }
}

fn total_chunks(byte_len: usize) -> u32 {
    if byte_len == 0 {
        0
    } else {
        byte_len.div_ceil(MAX_CHUNK_SIZE) as u32
    }
}

fn connection_state_text(state: &transport::ConnectionState) -> String {
    match state {
        transport::ConnectionState::Idle => "idle".to_owned(),
        transport::ConnectionState::Discovering => "discovering".to_owned(),
        transport::ConnectionState::Connecting => "connecting".to_owned(),
        transport::ConnectionState::Connected => "connected".to_owned(),
        transport::ConnectionState::Reconnecting => "reconnecting".to_owned(),
        transport::ConnectionState::Disconnected(reason) => format!("disconnected:{reason}"),
    }
}

fn log_event(event: &Event) {
    match event {
        Event::StateChanged { from, to } => tracing::info!(?from, ?to, "state change"),
        Event::Connected { device_id } => tracing::info!(%device_id, "connected"),
        Event::Disconnected { reason } => tracing::info!(%reason, "disconnected"),
        Event::PairingRequired { code, .. } => tracing::warn!(%code, "pairing required"),
        Event::TrustedPeerKeyChanged { device_id, .. } => {
            tracing::error!(%device_id, "trusted peer key changed")
        }
        Event::DirectoryListingReceived { path, entries } => {
            tracing::info!(%path, entries = entries.len(), "directory listing received")
        }
        Event::TransferComplete { transfer_id } => {
            tracing::info!(%transfer_id, "transfer complete")
        }
        Event::TransferFailed {
            transfer_id,
            reason,
        } => tracing::warn!(%transfer_id, %reason, "transfer failed"),
        _ => {}
    }
}
