//! Echo desktop CLI (Milestone 17) — thin terminal front-end.
//!
//! All application logic now lives in `desktop-core::EchoApp`; this binary only
//! handles console concerns (tracing init, arg parsing, the stdin pairing loop,
//! security prompts, and event logging) and drives the shared app via its small
//! public API. Behavior is identical to the pre-split `desktop` binary (M16).

use protocol::{Packet, MAX_CHUNK_SIZE};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc as std_mpsc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
use tokio::io::AsyncBufReadExt;
use tracing_subscriber::EnvFilter;
use transport::keys;
use transport::Event;

use desktop_core::identity::{FileIdentityStore, FileKeyStore};
use desktop_core::local_control::{self, ControlCommand};
use desktop_core::EchoApp;

enum ShellCommand {
    Debug(DebugCommand),
    ConfirmPairing,
    RejectPairing,
    Status,
    Help,
    Quit,
}

enum DebugCommand {
    List { path: String },
    Thumbnail { path: String, max_dimension: u32 },
    Push { path: PathBuf },
}

struct PushState {
    transfer_id: uuid::Uuid,
    display_path: String,
    bytes: Vec<u8>,
    next_sequence: u32,
    acked_sequence: u32,
    accepted: bool,
    complete_sent: bool,
    owner_response: Option<std_mpsc::Sender<String>>,
}

struct OwnerCommand {
    command: ControlCommand,
    response: std_mpsc::Sender<String>,
}

#[derive(Clone, Default)]
struct ShellLogBuffer {
    lines: Arc<Mutex<Vec<String>>>,
}

impl ShellLogBuffer {
    fn push(&self, line: String) {
        if line.trim().is_empty() {
            return;
        }
        if let Ok(mut lines) = self.lines.lock() {
            lines.push(line);
        }
    }

    fn drain_to_stdout(&self) {
        let Ok(mut lines) = self.lines.lock() else {
            return;
        };
        if lines.is_empty() {
            return;
        }
        println!("background logs:");
        for line in lines.drain(..) {
            print!("{line}");
            if !line.ends_with('\n') {
                println!();
            }
        }
    }
}

struct ShellLogWriter {
    buffer: ShellLogBuffer,
}

impl Write for ShellLogWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.buffer.push(String::from_utf8_lossy(buf).into_owned());
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let shell_logs = init_tracing(args.first().map(String::as_str) == Some("--shell"));

    let mut pre_args = args.iter();
    match pre_args.next().map(String::as_str) {
        Some("--status") => {
            if !dispatch_control_to_owner(ControlCommand::Status) {
                println!(
                    "owner missing: no desktop core is listening on {}",
                    local_control::CONTROL_ADDR
                );
            }
            return;
        }
        Some("--list") => {
            if let Some(path) = pre_args.next() {
                let command = DebugCommand::List { path: path.clone() };
                if dispatch_to_owner(&command) {
                    return;
                }
            }
        }
        Some("--thumbnail") => {
            if let Some(path) = pre_args.next() {
                let command = DebugCommand::Thumbnail {
                    path: path.clone(),
                    max_dimension: 256,
                };
                if dispatch_to_owner(&command) {
                    return;
                }
            }
        }
        Some("--push") | Some("--send-to-phone") => {
            if let Some(path) = pre_args.next() {
                let command = DebugCommand::Push {
                    path: PathBuf::from(path),
                };
                if dispatch_to_owner(&command) {
                    return;
                }
            }
        }
        Some("--simulate-phone") | Some("--shell") | Some("--help") | Some("-h") => {}
        Some(_) => {}
        None => {
            if dispatch_control_to_owner(ControlCommand::Status) {
                return;
            }
        }
    }

    // Build the shared desktop app: loads/creates identity, signing key, cert
    // and the mutual-TLS configs, and opens the event channel.
    let app = match EchoApp::new(
        FileIdentityStore::new(PathBuf::from("echo_device_id")),
        FileKeyStore::new(PathBuf::from("echo_device_key")),
        PathBuf::from("echo_trust.json"),
    ) {
        Ok(app) => app,
        Err(e) => {
            tracing::error!(error = %e, "desktop core failed to start");
            return;
        }
    };

    let mut args = args.into_iter();
    match args.next().as_deref() {
        Some("--simulate-phone") => simulate_phone(&app).await,
        Some("--shell") => run_shell(&app, shell_logs.expect("shell logs initialized")).await,
        Some("--status") => {
            unreachable!("--status is handled before EchoApp startup")
        }
        Some("--list") => match args.next() {
            Some(path) => {
                let command = DebugCommand::List { path };
                if dispatch_to_owner(&command) {
                    return;
                }
                let (owner_tx, owner_rx) = tokio::sync::mpsc::unbounded_channel();
                let Some(_guard) = start_cli_owner_guard(owner_tx) else {
                    return;
                };
                run_manager(&app, Some(command), Some(owner_rx)).await
            }
            None => eprintln!("usage: desktop-cli --list <remote-path>"),
        },
        Some("--thumbnail") => match args.next() {
            Some(path) => {
                let command = DebugCommand::Thumbnail {
                    path,
                    max_dimension: 256,
                };
                if dispatch_to_owner(&command) {
                    return;
                }
                let (owner_tx, owner_rx) = tokio::sync::mpsc::unbounded_channel();
                let Some(_guard) = start_cli_owner_guard(owner_tx) else {
                    return;
                };
                run_manager(&app, Some(command), Some(owner_rx)).await
            }
            None => eprintln!("usage: desktop-cli --thumbnail <remote-path>"),
        },
        Some("--push") | Some("--send-to-phone") => match args.next() {
            Some(path) => {
                let command = DebugCommand::Push {
                    path: PathBuf::from(path),
                };
                if dispatch_to_owner(&command) {
                    return;
                }
                let (owner_tx, owner_rx) = tokio::sync::mpsc::unbounded_channel();
                let Some(_guard) = start_cli_owner_guard(owner_tx) else {
                    return;
                };
                run_manager(&app, Some(command), Some(owner_rx)).await
            }
            None => eprintln!("usage: desktop-cli --push <local-file>"),
        },
        Some("--help") | Some("-h") => {
            println!("usage: desktop-cli [--simulate-phone]");
            println!("       desktop-cli --status");
            println!("       desktop-cli --list <remote-path>");
            println!("       desktop-cli --thumbnail <remote-path>");
            println!("       desktop-cli --push <local-file>");
            println!("       desktop-cli --send-to-phone <local-file>");
            println!("       desktop-cli --shell");
            println!("  default: unified lifecycle mode (discover -> connect -> heartbeat)");
        }
        // Unified lifecycle mode (Milestone 6): drive the ConnectionManager
        // through discovery, connect, heartbeat, and reconnection.
        _ => {
            if desktop_owner_running() {
                tracing::warn!(
                    addr = local_control::CONTROL_ADDR,
                    "desktop owner already running; not starting a second connection manager"
                );
                return;
            }
            let (owner_tx, owner_rx) = tokio::sync::mpsc::unbounded_channel();
            let Some(_guard) = start_cli_owner_guard(owner_tx) else {
                return;
            };
            run_manager(&app, None, Some(owner_rx)).await
        }
    }
}

fn init_tracing(shell_mode: bool) -> Option<ShellLogBuffer> {
    if shell_mode {
        let buffer = ShellLogBuffer::default();
        let writer_buffer = buffer.clone();
        tracing_subscriber::fmt()
            .with_env_filter(EnvFilter::new("warn"))
            .with_writer(move || ShellLogWriter {
                buffer: writer_buffer.clone(),
            })
            .init();
        Some(buffer)
    } else {
        tracing_subscriber::fmt()
            .with_env_filter(
                EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
            )
            .init();
        None
    }
}

fn dispatch_to_owner(command: &DebugCommand) -> bool {
    let control = match command {
        DebugCommand::List { path } => ControlCommand::List { path: path.clone() },
        DebugCommand::Thumbnail {
            path,
            max_dimension,
        } => ControlCommand::Thumbnail {
            path: path.clone(),
            max_dimension: *max_dimension,
        },
        DebugCommand::Push { path } => ControlCommand::Push { path: path.clone() },
    };

    dispatch_control_to_owner(control)
}

fn dispatch_control_to_owner(command: ControlCommand) -> bool {
    match local_control::send_command(&command) {
        Ok(response) if response.starts_with("OK") => {
            println!("{}", format_owner_response(&response));
            tracing::info!(%response, "dispatched command to desktop owner");
            true
        }
        Ok(response) => {
            println!("{}", format_owner_response(&response));
            tracing::warn!(%response, "desktop owner rejected command");
            true
        }
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::ConnectionRefused
                    | std::io::ErrorKind::NotFound
                    | std::io::ErrorKind::TimedOut
            ) =>
        {
            false
        }
        Err(e) => {
            tracing::warn!(error = %e, "failed to dispatch to desktop owner");
            true
        }
    }
}

fn format_owner_response(response: &str) -> String {
    if let Some(message) = response.strip_prefix("OK\t") {
        format!("owner ok: {message}")
    } else if let Some(message) = response.strip_prefix("ERR\t") {
        format!("owner error: {message}")
    } else {
        format!("owner: {response}")
    }
}

fn desktop_owner_running() -> bool {
    local_control::send_command(&ControlCommand::Ping).is_ok()
}

fn start_cli_owner_guard(
    owner_tx: tokio::sync::mpsc::UnboundedSender<OwnerCommand>,
) -> Option<thread::JoinHandle<()>> {
    let listener = match std::net::TcpListener::bind(local_control::CONTROL_ADDR) {
        Ok(listener) => listener,
        Err(e) => {
            tracing::warn!(
                addr = local_control::CONTROL_ADDR,
                error = %e,
                "desktop owner already running; not starting a second connection manager"
            );
            return None;
        }
    };
    if let Err(e) = local_control::register_owner("desktop-cli") {
        tracing::warn!(error = %e, "failed to write desktop owner registry");
    }

    Some(
        thread::Builder::new()
            .name("echo-cli-owner-guard".to_owned())
            .spawn(move || {
                for stream in listener.incoming() {
                    let Ok(mut stream) = stream else {
                        continue;
                    };
                    let mut line = String::new();
                    let response = match stream.try_clone() {
                        Ok(clone) => match std::io::BufReader::new(clone).read_line(&mut line) {
                            Ok(0) => local_control::response_err("empty command"),
                            Ok(_) => match ControlCommand::parse(&line) {
                                Ok(ControlCommand::Ping) => local_control::response_ok("cli owner"),
                                Ok(command) => {
                                    let (response_tx, response_rx) = std_mpsc::channel();
                                    if owner_tx
                                        .send(OwnerCommand {
                                            command,
                                            response: response_tx,
                                        })
                                        .is_err()
                                    {
                                        local_control::response_err(
                                            "desktop-cli owner command queue closed",
                                        )
                                    } else {
                                        match response_rx.recv_timeout(Duration::from_secs(30)) {
                                            Ok(response) => response,
                                            Err(_) => local_control::response_err(
                                                "desktop-cli owner command timed out",
                                            ),
                                        }
                                    }
                                }
                                Err(e) => local_control::response_err(&e),
                            },
                            Err(e) => local_control::response_err(&format!("read failed: {e}")),
                        },
                        Err(e) => local_control::response_err(&format!("clone failed: {e}")),
                    };
                    let _ = std::io::Write::write_all(&mut stream, response.as_bytes());
                    let _ = std::io::Write::flush(&mut stream);
                }
            })
            .expect("desktop-cli owner guard thread should spawn"),
    )
}

async fn run_shell(app: &EchoApp, logs: ShellLogBuffer) {
    if desktop_owner_running() {
        let Some(initial_command) = run_dispatch_shell(logs.clone()).await else {
            return;
        };
        println!("desktop owner disappeared; this shell is taking ownership");
        let (owner_tx, owner_rx) = tokio::sync::mpsc::unbounded_channel();
        let Some(_guard) = start_cli_owner_guard(owner_tx) else {
            return;
        };
        run_owner_shell(app, logs, owner_rx, Some(initial_command)).await;
        return;
    }

    let (owner_tx, owner_rx) = tokio::sync::mpsc::unbounded_channel();
    let Some(_guard) = start_cli_owner_guard(owner_tx) else {
        return;
    };
    run_owner_shell(app, logs, owner_rx, None).await;
}

async fn run_dispatch_shell(logs: ShellLogBuffer) -> Option<DebugCommand> {
    println!(
        "Echo dev shell connected to desktop owner at {}",
        local_control::CONTROL_ADDR
    );
    print_shell_help();
    print_shell_prompt();
    let mut stdin = tokio::io::BufReader::new(tokio::io::stdin()).lines();
    while let Ok(Some(line)) = stdin.next_line().await {
        logs.drain_to_stdout();
        match parse_shell_command(&line) {
            Ok(ShellCommand::Debug(command)) => {
                if !dispatch_to_owner(&command) {
                    return Some(command);
                }
            }
            Ok(ShellCommand::Status) => {
                if !dispatch_control_to_owner(ControlCommand::Status) {
                    println!(
                        "owner missing: no desktop core is listening on {}",
                        local_control::CONTROL_ADDR
                    );
                }
            }
            Ok(ShellCommand::Help) => print_shell_help(),
            Ok(ShellCommand::Quit) => break,
            Ok(ShellCommand::ConfirmPairing | ShellCommand::RejectPairing) => {
                println!("pair yes/no is only available when this shell owns the connection");
            }
            Err(e) => println!("{e}"),
        }
        print_shell_prompt();
    }
    None
}

async fn run_owner_shell(
    app: &EchoApp,
    logs: ShellLogBuffer,
    mut owner_rx: tokio::sync::mpsc::UnboundedReceiver<OwnerCommand>,
    initial_command: Option<DebugCommand>,
) {
    println!("Echo dev shell owning desktop connection");
    print_shell_help();
    print_shell_prompt();

    let mut events = app.subscribe();
    let control = app.pairing_control();
    let mut run_task = app.start_connection();
    let (line_tx, mut line_rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    thread::Builder::new()
        .name("echo-dev-shell-stdin".to_owned())
        .spawn(move || {
            let stdin = std::io::stdin();
            for line in stdin.lock().lines() {
                let Ok(line) = line else {
                    return;
                };
                if line_tx.send(line).is_err() {
                    return;
                }
            }
        })
        .expect("dev shell stdin thread should spawn");

    let mut push_state: Option<PushState> = None;
    let mut pending_initial_command = initial_command;
    let mut current_status = transport::ConnectionState::Idle;
    loop {
        tokio::select! {
            _ = &mut run_task => {
                tracing::info!("connection manager finished");
                break;
            }
            line = line_rx.recv() => {
                let Some(line) = line else {
                    break;
                };
                logs.drain_to_stdout();
                match parse_shell_command(&line) {
                    Ok(ShellCommand::Debug(command)) => {
                        if let Some(state) = start_debug_command(app, &command, CommandOutput::Shell) {
                            push_state = Some(state);
                            if let Some(state) = push_state.as_mut() {
                                pump_push_window(app, state, CommandOutput::Shell);
                            }
                        }
                    }
                    Ok(ShellCommand::Status) => {
                        println!(
                            "mode=owner owner=desktop-cli state={}",
                            connection_state_text(&current_status)
                        );
                    }
                    Ok(ShellCommand::ConfirmPairing) => {
                        control.confirm_pairing("");
                        println!("pairing confirmed");
                    }
                    Ok(ShellCommand::RejectPairing) => {
                        control.reject_pairing();
                        println!("pairing rejected");
                    }
                    Ok(ShellCommand::Help) => print_shell_help(),
                    Ok(ShellCommand::Quit) => break,
                    Err(e) => println!("{e}"),
                }
                print_shell_prompt();
            }
            owner_command = owner_rx.recv() => {
                let Some(owner_command) = owner_command else {
                    continue;
                };
                run_owner_command(
                    app,
                    owner_command.command,
                    &mut push_state,
                    CommandOutput::Quiet,
                    owner_command.response,
                    &current_status,
                );
            }
            res = events.recv() => match res {
                Ok(event) => {
                    if let Event::StateChanged { to, .. } = &event {
                        current_status = to.clone();
                    } else if let Event::Disconnected { reason } = &event {
                        current_status = transport::ConnectionState::Disconnected(reason.clone());
                    }
                    if let Event::StateChanged { to: transport::ConnectionState::Connected, .. } = &event {
                        if let Some(command) = pending_initial_command.take() {
                            if let Some(state) = start_debug_command(app, &command, CommandOutput::Shell) {
                                push_state = Some(state);
                                if let Some(state) = push_state.as_mut() {
                                    pump_push_window(app, state, CommandOutput::Shell);
                                }
                            }
                            print_shell_prompt();
                        }
                    }
                    if let Event::PairingRequired { code, peer_fingerprint } = &event {
                        print_shell_async_message(format!(
                            "PAIRING REQUIRED code={code} fingerprint={}. Type `pair yes` or `pair no`.",
                            keys::fingerprint_hex(peer_fingerprint)
                        ));
                    }
                    let mut clear_push = false;
                    if let Some(state) = push_state.as_mut() {
                        match &event {
                            Event::FileAcceptReceived { transfer_id }
                                if *transfer_id == state.transfer_id =>
                            {
                                state.accepted = true;
                                print_shell_async_message(format!(
                                    "push accepted: {}",
                                    state.display_path
                                ));
                                pump_push_window(app, state, CommandOutput::Shell);
                            }
                            Event::FileChunkAckReceived {
                                transfer_id,
                                sequence,
                            } if *transfer_id == state.transfer_id => {
                                state.acked_sequence = state.acked_sequence.max(sequence + 1);
                                pump_push_window(app, state, CommandOutput::Shell);
                            }
                            Event::FileRejectReceived {
                                transfer_id,
                                reason,
                            } if *transfer_id == state.transfer_id => {
                                tracing::warn!(%transfer_id, %reason, "shell push rejected");
                                print_shell_async_message(format!("push rejected: {reason}"));
                                respond_to_owner(state, local_control::response_err(&format!("push rejected: {reason}")));
                                clear_push = true;
                            }
                            Event::FileCancelReceived {
                                transfer_id,
                                reason,
                            } if *transfer_id == state.transfer_id => {
                                tracing::warn!(%transfer_id, %reason, "shell push canceled");
                                print_shell_async_message(format!("push canceled: {reason}"));
                                respond_to_owner(state, local_control::response_err(&format!("push canceled: {reason}")));
                                clear_push = true;
                            }
                            Event::TransferComplete { transfer_id }
                                if *transfer_id == state.transfer_id =>
                            {
                                print_shell_async_message(format!(
                                    "push complete: {}",
                                    state.display_path
                                ));
                                respond_to_owner(state, local_control::response_ok("push complete"));
                                clear_push = true;
                            }
                            Event::TransferFailed {
                                transfer_id,
                                reason,
                            } if *transfer_id == state.transfer_id => {
                                print_shell_async_message(format!("push failed: {reason}"));
                                respond_to_owner(state, local_control::response_err(&format!("push failed: {reason}")));
                                clear_push = true;
                            }
                            _ => {}
                        }
                    }
                    if clear_push {
                        push_state = None;
                    }
                    log_event(&event);
                }
                Err(_) => {
                    tracing::warn!("event stream closed");
                    break;
                }
            }
        }
    }
}

fn parse_shell_command(line: &str) -> Result<ShellCommand, String> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return Err("empty command".to_string());
    }
    let (cmd, rest) = trimmed
        .split_once(char::is_whitespace)
        .map(|(cmd, rest)| (cmd, rest.trim()))
        .unwrap_or((trimmed, ""));
    match cmd {
        "help" | "h" | "?" => Ok(ShellCommand::Help),
        "quit" | "exit" => Ok(ShellCommand::Quit),
        "list" | "ls" if !rest.is_empty() => Ok(ShellCommand::Debug(DebugCommand::List {
            path: rest.to_string(),
        })),
        "thumbnail" | "thumb" if !rest.is_empty() => {
            Ok(ShellCommand::Debug(DebugCommand::Thumbnail {
                path: rest.to_string(),
                max_dimension: 256,
            }))
        }
        "push" | "send" if !rest.is_empty() => Ok(ShellCommand::Debug(DebugCommand::Push {
            path: PathBuf::from(rest),
        })),
        "status" | "st" => Ok(ShellCommand::Status),
        "pair" => match rest {
            "yes" | "y" | "confirm" => Ok(ShellCommand::ConfirmPairing),
            "no" | "n" | "reject" => Ok(ShellCommand::RejectPairing),
            _ => Err("usage: pair yes|no".to_string()),
        },
        "list" | "ls" => Err("usage: list <remote-path>".to_string()),
        "thumbnail" | "thumb" => Err("usage: thumbnail <remote-path>".to_string()),
        "push" | "send" => Err("usage: push <local-file>".to_string()),
        other => Err(format!("unknown command `{other}`; type `help`")),
    }
}

fn print_shell_help() {
    println!("commands:");
    println!("  list <remote-path>");
    println!("  thumbnail <remote-path>");
    println!("  push <local-file>");
    println!("  status");
    println!("  pair yes|no");
    println!("  help");
    println!("  quit");
}

fn print_shell_prompt() {
    print!("$ ");
    let _ = std::io::stdout().flush();
}

fn print_shell_async_message(message: impl AsRef<str>) {
    println!();
    println!("{}", message.as_ref());
    print_shell_prompt();
}

/// Print a clear terminal banner that a decision is required, and that the
/// transport/trust layer is verified. Used for every interactive security
/// prompt on the desktop so the user never sees a silent stdin block.
fn print_security_prompt(title: &str, detail: &str) {
    println!("──────────────────────────────────────────────");
    println!("  SECURITY VERIFICATION — INPUT REQUIRED");
    println!("  {title}");
    println!("  {detail}");
    println!("  Transport security is active: mutual TLS + fingerprint pinning.");
    println!("  Type 'y' to approve, or anything else to reject.");
    println!("  (auto-rejects after 60 seconds if unanswered)");
    print!("  > ");
    let _ = std::io::Write::flush(&mut std::io::stdout());
}

#[derive(Clone, Copy)]
enum CommandOutput {
    Shell,
    Quiet,
}

impl CommandOutput {
    fn print(self, message: impl AsRef<str>) {
        if matches!(self, CommandOutput::Shell) {
            println!("{}", message.as_ref());
        }
    }
}

fn start_debug_command(
    app: &EchoApp,
    command: &DebugCommand,
    output: CommandOutput,
) -> Option<PushState> {
    match command {
        DebugCommand::List { path } => {
            if let Err(e) = app.send_packet(Packet::ListDirectory { path: path.clone() }) {
                tracing::warn!(error = %e, "failed to send ListDirectory");
                output.print(format!("list failed to send: {e}"));
            } else {
                tracing::info!(%path, "sent ListDirectory");
                output.print(format!("list requested: {path}"));
            }
            None
        }
        DebugCommand::Thumbnail {
            path,
            max_dimension,
        } => {
            if let Err(e) = app.send_packet(Packet::RequestThumbnail {
                path: path.clone(),
                max_dimension: *max_dimension,
            }) {
                tracing::warn!(error = %e, "failed to send RequestThumbnail");
                output.print(format!("thumbnail failed to send: {e}"));
            } else {
                tracing::info!(%path, max_dimension, "sent RequestThumbnail");
                output.print(format!("thumbnail requested: {path}"));
            }
            None
        }
        DebugCommand::Push { path } => match build_push_state(path) {
            Ok(state) => {
                if let Err(e) = app.send_packet(Packet::FileOffer {
                    transfer_id: state.transfer_id,
                    path: state.display_path.clone(),
                    size_bytes: state.bytes.len() as u64,
                }) {
                    tracing::warn!(error = %e, "failed to send FileOffer");
                    output.print(format!("push offer failed: {e}"));
                    None
                } else {
                    tracing::info!(
                        transfer_id = %state.transfer_id,
                        path = %state.display_path,
                        bytes = state.bytes.len(),
                        "sent FileOffer"
                    );
                    output.print(format!(
                        "push offered: {} ({} bytes)",
                        state.display_path,
                        state.bytes.len()
                    ));
                    Some(state)
                }
            }
            Err(e) => {
                tracing::warn!(error = %e, ?path, "failed to prepare push file");
                output.print(format!("push failed to read local file: {e}"));
                None
            }
        },
    }
}

fn run_owner_command(
    app: &EchoApp,
    command: ControlCommand,
    push_state: &mut Option<PushState>,
    output: CommandOutput,
    response: std_mpsc::Sender<String>,
    current_status: &transport::ConnectionState,
) {
    match command {
        ControlCommand::Ping => {
            let _ = response.send(local_control::response_ok("cli owner"));
        }
        ControlCommand::Status => {
            let _ = response.send(local_control::response_ok(&format!(
                "owner=desktop-cli state={}",
                connection_state_text(current_status)
            )));
        }
        ControlCommand::List { path } => {
            let command = DebugCommand::List { path };
            start_debug_command(app, &command, output);
            let _ = response.send(local_control::response_ok("list requested"));
        }
        ControlCommand::Thumbnail {
            path,
            max_dimension,
        } => {
            let command = DebugCommand::Thumbnail {
                path,
                max_dimension,
            };
            start_debug_command(app, &command, output);
            let _ = response.send(local_control::response_ok("thumbnail requested"));
        }
        ControlCommand::Push { path } => {
            let command = DebugCommand::Push { path };
            match start_debug_command(app, &command, output) {
                Some(mut state) => {
                    state.owner_response = Some(response);
                    *push_state = Some(state);
                    if let Some(state) = push_state.as_mut() {
                        pump_push_window(app, state, output);
                    }
                }
                None => {
                    let _ = response.send(local_control::response_err("push failed to start"));
                }
            }
        }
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
        transfer_id: uuid::Uuid::new_v4(),
        display_path,
        bytes,
        next_sequence: 0,
        acked_sequence: 0,
        accepted: false,
        complete_sent: false,
        owner_response: None,
    })
}

fn respond_to_owner(state: &mut PushState, response: String) {
    if let Some(sender) = state.owner_response.take() {
        let _ = sender.send(response);
    }
}

fn pump_push_window(app: &EchoApp, state: &mut PushState, output: CommandOutput) {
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
        if let Err(e) = app.send_packet(Packet::FileChunk {
            transfer_id: state.transfer_id,
            sequence,
            data,
        }) {
            tracing::warn!(error = %e, transfer_id = %state.transfer_id, sequence, "failed to send FileChunk");
            output.print(format!("push chunk send failed: {e}"));
            return;
        }
        state.next_sequence += 1;
    }
    if state.acked_sequence == total_chunks && !state.complete_sent {
        if let Err(e) = app.send_packet(Packet::FileComplete {
            transfer_id: state.transfer_id,
        }) {
            tracing::warn!(error = %e, transfer_id = %state.transfer_id, "failed to send FileComplete");
            output.print(format!("push completion send failed: {e}"));
        } else {
            state.complete_sent = true;
            tracing::info!(transfer_id = %state.transfer_id, "sent FileComplete");
            output.print("push complete sent; waiting for peer confirmation");
        }
    }
}

fn total_chunks(byte_len: usize) -> u32 {
    if byte_len == 0 {
        0
    } else {
        byte_len.div_ceil(MAX_CHUNK_SIZE) as u32
    }
}

/// Unified desktop mode: subscribe to the lifecycle events from
/// [`EchoApp`], spawn the always-on connection loop, and answer any pairing
/// prompt on stdin through the app's shared pairing control.
async fn run_manager(
    app: &EchoApp,
    debug_command: Option<DebugCommand>,
    mut owner_rx: Option<tokio::sync::mpsc::UnboundedReceiver<OwnerCommand>>,
) {
    let mut events = app.subscribe();
    let control = app.pairing_control();
    let mut run_task = app.start_connection();
    let mut debug_started = false;
    let mut push_state: Option<PushState> = None;
    let mut current_status = transport::ConnectionState::Idle;

    // The M13 pairing gate blocks until the human answers; answer `y`/`n` on
    // stdin against the same `PairingControl` the manager installed.
    let mut stdin = tokio::io::BufReader::new(tokio::io::stdin());
    loop {
        tokio::select! {
            _ = &mut run_task => {
                tracing::info!("connection manager finished; press Ctrl-C to exit");
                break;
            }
            res = events.recv() => match res {
                Ok(Event::PairingRequired { code, peer_fingerprint }) => {
                    tracing::warn!(
                        code = %code, fingerprint = %keys::fingerprint_hex(&peer_fingerprint),
                        "first-connect pairing required"
                    );
                    print_security_prompt(
                        "FIRST-CONNECT PAIRING",
                        &format!(
                            "A device asked to connect. Its fingerprint: {}. Compare the pairing code on BOTH screens: {}.",
                            keys::fingerprint_hex(&peer_fingerprint),
                            code,
                        ),
                    );
                    let mut line = String::new();
                    if stdin.read_line(&mut line).await.is_ok() {
                        match line.trim() {
                            "y" | "Y" | "yes" => {
                                tracing::info!("pairing confirmed on stdin");
                                control.confirm_pairing("");
                            }
                            _ => {
                                tracing::warn!("pairing rejected on stdin");
                                control.reject_pairing();
                            }
                        }
                    } else {
                        control.reject_pairing();
                    }
                }
                Ok(Event::TrustedPeerKeyChanged {
                    device_id,
                    old_fingerprint,
                    new_fingerprint,
                }) => {
                    tracing::error!(
                        %device_id,
                        old = %keys::fingerprint_hex(&old_fingerprint),
                        new = %keys::fingerprint_hex(&new_fingerprint),
                        "TRUSTED DEVICE CHANGED ITS KEY - re-approval required"
                    );
                    print_security_prompt(
                        "TRUSTED DEVICE CHANGED ITS KEY — RE-APPROVAL REQUIRED",
                        &format!(
                            "Device {device_id} presented a different identity key. Approve only if this is expected (e.g. a factory reset)."
                        ),
                    );
                    let mut line = String::new();
                    if stdin.read_line(&mut line).await.is_ok() {
                        match line.trim() {
                            "y" | "Y" | "yes" => {
                                tracing::info!("key change accepted on stdin");
                                control.confirm_pairing("");
                            }
                            _ => {
                                tracing::warn!("key change rejected on stdin");
                                control.reject_pairing();
                            }
                        }
                    } else {
                        control.reject_pairing();
                    }
                }
                Ok(event) => {
                    if let Event::StateChanged { to, .. } = &event {
                        current_status = to.clone();
                    } else if let Event::Disconnected { reason } = &event {
                        current_status = transport::ConnectionState::Disconnected(reason.clone());
                    }
                    if let Event::StateChanged { to: transport::ConnectionState::Connected, .. } = &event {
                        if !debug_started {
                            if let Some(command) = &debug_command {
                                push_state = start_debug_command(app, command, CommandOutput::Quiet);
                                if let Some(state) = push_state.as_mut() {
                                    pump_push_window(app, state, CommandOutput::Quiet);
                                }
                            }
                            debug_started = true;
                        }
                    }
                    let mut clear_push = false;
                    if let Some(state) = push_state.as_mut() {
                        match &event {
                            Event::FileAcceptReceived { transfer_id }
                                if *transfer_id == state.transfer_id =>
                            {
                                state.accepted = true;
                                pump_push_window(app, state, CommandOutput::Quiet);
                            }
                            Event::FileChunkAckReceived {
                                transfer_id,
                                sequence,
                            } if *transfer_id == state.transfer_id => {
                                state.acked_sequence = state.acked_sequence.max(sequence + 1);
                                pump_push_window(app, state, CommandOutput::Quiet);
                            }
                            Event::FileRejectReceived {
                                transfer_id,
                                reason,
                            } if *transfer_id == state.transfer_id => {
                                tracing::warn!(%transfer_id, %reason, "debug push rejected");
                                respond_to_owner(state, local_control::response_err(&format!("push rejected: {reason}")));
                                clear_push = true;
                            }
                            Event::FileCancelReceived {
                                transfer_id,
                                reason,
                            } if *transfer_id == state.transfer_id => {
                                tracing::warn!(%transfer_id, %reason, "debug push canceled");
                                respond_to_owner(state, local_control::response_err(&format!("push canceled: {reason}")));
                                clear_push = true;
                            }
                            Event::TransferComplete { transfer_id }
                                if *transfer_id == state.transfer_id =>
                            {
                                respond_to_owner(state, local_control::response_ok("push complete"));
                                clear_push = true;
                            }
                            Event::TransferFailed {
                                transfer_id,
                                reason,
                            } if *transfer_id == state.transfer_id => {
                                respond_to_owner(state, local_control::response_err(&format!("push failed: {reason}")));
                                clear_push = true;
                            }
                            _ => {}
                        }
                    }
                    if clear_push {
                        push_state = None;
                    }
                    log_event(&event)
                },
                Err(_) => {
                    tracing::warn!("event stream closed");
                    break;
                }
            },
            owner_command = async {
                match owner_rx.as_mut() {
                    Some(rx) => rx.recv().await,
                    None => std::future::pending().await,
                }
            } => {
                if let Some(owner_command) = owner_command {
                    run_owner_command(
                        app,
                        owner_command.command,
                        &mut push_state,
                        CommandOutput::Quiet,
                        owner_command.response,
                        &current_status,
                    );
                }
            }
        }
    }
    wait_for_ctrl_c().await;
}
fn log_event(event: &Event) {
    match event {
        Event::StateChanged { from, to } => tracing::info!(?from, ?to, "state change"),
        Event::Connected { device_id } => tracing::info!(%device_id, "connected"),
        Event::Disconnected { reason } => tracing::info!(%reason, "disconnected"),
        Event::PingReceived => tracing::info!("ping received"),
        Event::PongReceived => tracing::info!("pong received"),
        Event::DeviceInfoReceived {
            device_id,
            name,
            platform,
            capabilities,
        } => tracing::info!(%device_id, %name, ?platform, ?capabilities, "device info received"),
        Event::ErrorReceived { message } => tracing::warn!(%message, "error event"),
        Event::ReconnectAttempt {
            attempt,
            next_delay,
        } => tracing::info!(attempt, next_delay = ?next_delay, "reconnect attempt scheduled"),
        Event::PairingRequired {
            code,
            peer_fingerprint,
        } => tracing::warn!(
            %code, fingerprint = %keys::fingerprint_hex(peer_fingerprint),
            "pairing required"
        ),
        Event::PairingConfirmed => tracing::info!("pairing confirmed"),
        Event::PairingRejected => tracing::warn!("pairing rejected"),
        Event::TrustedPeerKeyChanged {
            device_id,
            old_fingerprint,
            new_fingerprint,
        } => tracing::error!(
            %device_id,
            old = %keys::fingerprint_hex(old_fingerprint),
            new = %keys::fingerprint_hex(new_fingerprint),
            "trusted device changed its key (re-approval prompted)"
        ),
        Event::UntrustedPeerRejected { fingerprint } => tracing::warn!(
            fingerprint = %keys::fingerprint_hex(fingerprint),
            "untrusted peer rejected (or pairing timed out)"
        ),
        Event::PairingModeOpened { seconds_remaining } => {
            tracing::info!(seconds_remaining, "pairing mode opened")
        }
        Event::PairingModeClosed => tracing::info!("pairing mode closed"),
        Event::DirectoryListingReceived { path, entries } => {
            tracing::info!(%path, entries = entries.len(), "directory listing received")
        }
        Event::ListDirectoryRequested { path } => {
            tracing::info!(%path, "directory listing requested")
        }
        Event::FileOfferReceived {
            transfer_id,
            path,
            size_bytes,
        } => tracing::info!(%transfer_id, %path, size_bytes, "file offer received"),
        Event::FileAcceptReceived { transfer_id } => {
            tracing::info!(%transfer_id, "file transfer accepted")
        }
        Event::FileRejectReceived {
            transfer_id,
            reason,
        } => tracing::warn!(%transfer_id, %reason, "file transfer rejected"),
        Event::FileChunkReceived {
            transfer_id,
            sequence,
            data,
        } => tracing::info!(%transfer_id, sequence, bytes = data.len(), "file chunk received"),
        Event::FileChunkAckReceived {
            transfer_id,
            sequence,
        } => tracing::info!(%transfer_id, sequence, "file chunk acknowledged"),
        Event::FileCompleteReceived { transfer_id } => {
            tracing::info!(%transfer_id, "file complete received")
        }
        Event::FileCancelReceived {
            transfer_id,
            reason,
        } => tracing::warn!(%transfer_id, %reason, "file transfer canceled"),
        Event::ThumbnailDataReceived { path, jpeg_bytes } => {
            tracing::info!(%path, bytes = jpeg_bytes.len(), "thumbnail received")
        }
        Event::ThumbnailRequested {
            path,
            max_dimension,
        } => tracing::info!(%path, max_dimension, "thumbnail requested"),
        Event::TransferProgress {
            transfer_id,
            bytes_done,
            bytes_total,
        } => tracing::info!(%transfer_id, bytes_done, bytes_total, "transfer progress"),
        Event::TransferComplete { transfer_id } => {
            tracing::info!(%transfer_id, "transfer complete")
        }
        Event::TransferFailed {
            transfer_id,
            reason,
        } => tracing::warn!(%transfer_id, %reason, "transfer failed"),
        Event::NotificationPosted {
            id,
            app_name,
            title,
            ..
        } => tracing::info!(%id, %app_name, %title, "notification posted"),
        Event::NotificationDismissed { id } => tracing::info!(%id, "notification dismissed"),
        Event::SmsThreadsRequested => tracing::info!("SMS threads requested"),
        Event::SmsThreadListReceived { threads } => {
            tracing::info!(threads = threads.len(), "SMS thread list received")
        }
        Event::SmsMessagesRequested { thread_id } => {
            tracing::info!(%thread_id, "SMS messages requested")
        }
        Event::SmsMessagesReceived {
            thread_id,
            messages,
        } => tracing::info!(%thread_id, messages = messages.len(), "SMS messages received"),
        Event::SendSmsRequested { to, body } => {
            tracing::info!(%to, bytes = body.len(), "send SMS requested")
        }
        Event::SmsReceived { thread_id, message } => {
            tracing::info!(%thread_id, id = %message.id, "SMS received")
        }
        Event::CallLogRequested => tracing::info!("call log requested"),
        Event::CallLogEntriesReceived { entries } => {
            tracing::info!(entries = entries.len(), "call log entries received")
        }
        Event::CallLogEntryAdded { entry } => {
            tracing::info!(number = %entry.number, missed = entry.missed, "call log entry added")
        }
        Event::ClipboardUpdateReceived {
            content_type,
            text,
            image_jpeg,
        } => tracing::info!(
            ?content_type,
            text_bytes = text.as_ref().map(|s| s.len()).unwrap_or(0),
            image_bytes = image_jpeg.as_ref().map(|b| b.len()).unwrap_or(0),
            "clipboard update received"
        ),
        Event::MediaStateChanged {
            app_name,
            title,
            artist,
            is_playing,
        } => tracing::info!(%app_name, %title, %artist, is_playing, "media state changed"),
        Event::MediaCommandReceived { action } => {
            tracing::info!(?action, "media command received")
        }
    }
}

fn connection_state_text(state: &transport::ConnectionState) -> String {
    match state {
        transport::ConnectionState::Idle => "idle".to_string(),
        transport::ConnectionState::Discovering => "discovering".to_string(),
        transport::ConnectionState::Connecting => "connecting".to_string(),
        transport::ConnectionState::Connected => "connected".to_string(),
        transport::ConnectionState::Reconnecting => "reconnecting".to_string(),
        transport::ConnectionState::Disconnected(reason) => format!("disconnected:{reason}"),
    }
}

/// Simulated phone mode — delegates to the shared [`transport::phone`] role so
/// the desktop simulator and the Android device run identical phone-side code
/// (Milestone 9). The `pair` command (Milestone 16) opens the shared pairing
/// window so an untrusted peer can be paired for 120 s.
async fn simulate_phone(app: &EchoApp) {
    let pairing_mode = Arc::new(transport::pairing_mode::PairingMode::new());
    let (shutdown_tx, shutdown_rx) = tokio::sync::mpsc::unbounded_channel::<()>();
    // A sender is kept alive here so stdin EOF can never be mistaken for a
    // shutdown request; `pair` opens the pairing window, any other non-empty
    // line requests a clean shutdown.
    let _keep_alive = shutdown_tx.clone();
    let pairing_mode_input = pairing_mode.clone();
    tokio::spawn(async move {
        let mut reader = tokio::io::BufReader::new(tokio::io::stdin());
        loop {
            let mut line = String::new();
            match reader.read_line(&mut line).await {
                Ok(0) => return, // stdin EOF: never triggered
                Ok(_) if line.trim().is_empty() => continue,
                Ok(_) => match line.trim() {
                    "pair" => {
                        tracing::info!(
                            "pairing mode opened for 120s (type anything else to stop/exit)"
                        );
                        pairing_mode_input.open(Duration::from_secs(120));
                    }
                    _ => {
                        let _ = shutdown_tx.send(());
                        return;
                    }
                },
                Err(_) => return,
            }
        }
    });

    let pairing = transport::trust::PairingContext::new(
        app.local_fingerprint(),
        Arc::new(transport::trust::FileTrustStore::new(PathBuf::from(
            "echo_trust.json",
        ))),
    );
    transport::phone::run_phone(
        app.identity_store(),
        "Simulated Phone",
        app.server_config(),
        shutdown_rx,
        None,
        pairing,
        pairing_mode,
    )
    .await;
}

async fn wait_for_ctrl_c() {
    match tokio::signal::ctrl_c().await {
        Ok(()) => tracing::info!("Ctrl-C received; exiting cleanly"),
        Err(e) => tracing::warn!(error = %e, "failed to wait for Ctrl-C"),
    }
}
