//! Echo CLI client.
//!
//! The desktop GUI owns the connection lifecycle. This binary is intentionally
//! only a local-control client, except for the explicit simulated-phone test
//! mode.

use desktop_core::identity::{FileIdentityStore, FileKeyStore};
use desktop_core::local_control::{self, ControlCommand};
use desktop_core::EchoApp;
use std::io::{self, IsTerminal, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::AsyncBufReadExt;
use tracing_subscriber::EnvFilter;

#[derive(Clone, Default)]
struct ShellLogBuffer {
    lines: Arc<std::sync::Mutex<Vec<String>>>,
}

impl ShellLogBuffer {
    fn push(&self, line: String) {
        if let Ok(mut lines) = self.lines.lock() {
            if let Some(key) = transfer_progress_key(&line) {
                if let Some(previous) = lines
                    .iter_mut()
                    .rev()
                    .find(|previous| transfer_progress_key(previous) == Some(key))
                {
                    *previous = line;
                    return;
                }
            }
            // Keep terminal output bounded if the GUI emits a burst while the
            // user is composing a command.
            if lines.len() >= 256 {
                lines.remove(0);
            }
            lines.push(line);
        }
    }

    fn drain_to_stdout(&self) {
        let Ok(mut lines) = self.lines.lock() else {
            return;
        };
        for line in lines.drain(..) {
            print!("{}", colorize_shell_line(&line, colors_enabled()));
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
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if let Ok(mut lines) = self.buffer.lines.lock() {
            lines.push(String::from_utf8_lossy(buf).into_owned());
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[tokio::main]
async fn main() {
    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    let json_output = raw_args.iter().any(|arg| arg == "--json");
    let args: Vec<String> = raw_args.into_iter().filter(|arg| arg != "--json").collect();
    let shell_logs = init_tracing(args.first().map(String::as_str) == Some("--shell"));

    let exit_code = match args.first().map(String::as_str) {
        Some("--simulate-phone") => {
            let Some(app) = build_app() else {
                return;
            };
            simulate_phone(&app).await;
            0
        }
        Some("--status") | None => dispatch(ControlCommand::Status, json_output, true),
        Some("--list") => match args.get(1) {
            Some(path) => dispatch(ControlCommand::List { path: path.clone() }, json_output, true),
            None => {
                eprintln!("usage: desktop-cli --list <remote-path>");
                2
            }
        },
        Some("--push") | Some("--send-to-phone") => match args.get(1) {
            Some(path) => {
                let extra: Vec<&String> = args.iter().skip(2).filter(|arg| !is_background_arg(arg)).collect();
                dispatch(ControlCommand::Push {
                    path: PathBuf::from(path),
                    remote_path: extra.first().map(|value| (*value).clone()).unwrap_or_default(),
                    wait_for_completion: !args.iter().any(is_background_arg),
                }, json_output, true)
            }
            None => {
                eprintln!("usage: desktop-cli --push <local-file>");
                2
            }
        },
        Some("--pull") => match args.get(1) {
            Some(remote_path) => {
                let extra: Vec<&String> = args.iter().skip(2).filter(|arg| !is_background_arg(arg)).collect();
                dispatch(ControlCommand::Pull {
                    remote_path: remote_path.clone(),
                    local_path: extra.first().map(|value| PathBuf::from((*value).clone())),
                    wait_for_completion: !args.iter().any(is_background_arg),
                }, json_output, true)
            }
            None => {
                eprintln!("usage: desktop-cli --pull <remote-path> [local-path]");
                2
            }
        },
        Some("--transfer-status")
        | Some("--transfer-pause")
        | Some("--transfer-resume")
        | Some("--transfer-cancel") => {
            match (args.first().map(String::as_str), args.get(1)) {
                (Some(command), Some(value)) => match uuid::Uuid::parse_str(value) {
                    Ok(transfer_id) => dispatch(match command {
                        "--transfer-status" => ControlCommand::TransferStatus { transfer_id },
                        "--transfer-pause" => ControlCommand::TransferPause { transfer_id },
                        "--transfer-resume" => ControlCommand::TransferResume { transfer_id },
                        "--transfer-cancel" => ControlCommand::TransferCancel { transfer_id },
                        _ => unreachable!(),
                    }, json_output, true),
                    Err(error) => {
                        eprintln!("invalid transfer id: {error}");
                        2
                    }
                },
                _ => {
                    eprintln!(
                        "usage: desktop-cli {} <transfer-id>",
                        args.first().map(String::as_str).unwrap_or("--transfer-status")
                    );
                    2
                }
            }
        }
        Some("--shell") => {
            run_shell(shell_logs.expect("shell logs initialized")).await;
            0
        }
        Some("--restart-gui") | Some("--restart-daemon") => {
            println!("restart is GUI-owned; close and reopen desktop-gui to restart the connection lifecycle");
            0
        }
        Some("--help") | Some("-h") => {
            print_help();
            0
        }
        Some(other) => {
            eprintln!("unknown command `{other}`; use --help");
            2
        }
    };
    std::process::exit(exit_code);
}

fn build_app() -> Option<EchoApp> {
    match EchoApp::new(
        FileIdentityStore::new(PathBuf::from("echo_device_id")),
        FileKeyStore::new(PathBuf::from("echo_device_key")),
        PathBuf::from("echo_trust.json"),
    ) {
        Ok(app) => Some(app),
        Err(e) => {
            tracing::error!(error = %e, "desktop core failed to start");
            None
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

fn dispatch(command: ControlCommand, json_output: bool, show_progress: bool) -> i32 {
    let command_name = command_name(&command);
    if show_progress && transfer_waits(&command) {
        start_one_shot_event_monitor(json_output);
    }
    match local_control::send_command(&command) {
        Ok(response) => {
            println!("{}", format_response(&response, command_name, json_output));
            if response.starts_with("OK") {
                0
            } else {
                classify_response_error(&response)
            }
        }
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::ConnectionRefused
                    | io::ErrorKind::NotFound
                    | io::ErrorKind::TimedOut
            ) =>
        {
            println!("{}", render_error(command_name, "GUI_UNAVAILABLE", "Echo Desktop is not running.", json_output));
            3
        }
        Err(e) => {
            println!("{}", render_error(command_name, "INTERNAL_ERROR", &format!("Desktop command failed: {e}"), json_output));
            1
        }
    }
}

fn is_background_arg(arg: &String) -> bool {
    matches!(arg.as_str(), "--background" | "--async")
}

fn transfer_waits(command: &ControlCommand) -> bool {
    match command {
        ControlCommand::Push {
            wait_for_completion,
            ..
        }
        | ControlCommand::Pull {
            wait_for_completion,
            ..
        } => *wait_for_completion,
        _ => false,
    }
}

fn command_name(command: &ControlCommand) -> &'static str {
    match command {
        ControlCommand::Status => "status",
        ControlCommand::List { .. } => "list",
        ControlCommand::Push { .. } => "push",
        ControlCommand::Pull { .. } => "pull",
        ControlCommand::TransferStatus { .. } => "transfer status",
        ControlCommand::TransferPause { .. } => "transfer pause",
        ControlCommand::TransferResume { .. } => "transfer resume",
        ControlCommand::TransferCancel { .. } => "transfer cancel",
        _ => "command",
    }
}

fn start_one_shot_event_monitor(json_output: bool) {
    let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("echo-cli-transfer-events".to_owned())
        .spawn(move || {
            let progress_started = std::time::Instant::now();
            let mut reader = match local_control::subscribe_events() {
                Ok(reader) => {
                    let _ = ready_tx.send(true);
                    reader
                }
                Err(_) => {
                    let _ = ready_tx.send(false);
                    return;
                }
            };
            loop {
                let mut line = String::new();
                match std::io::BufRead::read_line(&mut reader, &mut line) {
                    Ok(0) | Err(_) => return,
                    Ok(_) if !json_output && should_display_event(&line) => {
                        if is_transfer_progress_event(&line) {
                            write_progress_update(&format_event_line_with_elapsed(
                                &line,
                                progress_started.elapsed(),
                            ));
                        } else if is_transfer_terminal_event(&line) {
                            finish_progress_line();
                        } else {
                            println!("{}", format_event_line(&line));
                        }
                    }
                    Ok(_) => {}
                }
            }
        })
        .ok();
    let _ = ready_rx.recv_timeout(Duration::from_secs(2));
}

fn classify_response_error(response: &str) -> i32 {
    let message = local_control::decode_response_message(response)
        .unwrap_or_else(|| response.to_owned())
        .to_ascii_lowercase();
    match error_code(&message) {
        "DEVICE_DISCONNECTED" => 4,
        "PERMISSION_DENIED" => 5,
        "LOCAL_NOT_FOUND" | "REMOTE_NOT_FOUND" | "NOT_A_FILE" | "INVALID_PATH" => 6,
        "TRANSFER_FAILED" | "TRANSFER_NOT_FOUND" => 7,
        "PROTOCOL_ERROR" => 8,
        "TRANSFER_CANCELED" => 9,
        _ => 1,
    }
}

fn format_response(response: &str, command: &str, json_output: bool) -> String {
    let rendered = if let Some(message) = local_control::decode_response_message(response) {
        if response.starts_with("OK\t") {
            render_success(command, &message, json_output)
        } else {
            let code = error_code(&message);
            render_error(command, code, &strip_metadata(&message), json_output)
        }
    } else {
        render_error(command, "INVALID_RESPONSE", "The GUI returned an invalid response.", json_output)
    };
    if json_output {
        rendered
    } else {
        colorize_human_output(&rendered, colors_enabled())
    }
}

const RESET: &str = "\x1b[0m";
const BOLD: &str = "\x1b[1m";
const CYAN: &str = "\x1b[36m";
const GREEN: &str = "\x1b[32m";
const YELLOW: &str = "\x1b[33m";
const RED: &str = "\x1b[31m";
const DIM: &str = "\x1b[2m";

fn colors_enabled() -> bool {
    io::stdout().is_terminal()
        && std::env::var_os("NO_COLOR").is_none()
        && std::env::var_os("ECHO_NO_COLOR").is_none()
}

fn colorize_human_output(output: &str, enabled: bool) -> String {
    if !enabled {
        return output.to_owned();
    }
    output
        .lines()
        .map(|line| {
            if line.starts_with("Error [") {
                format!("{RED}{BOLD}{line}{RESET}")
            } else if line.starts_with("Next step:") {
                format!("{YELLOW}{line}{RESET}")
            } else if line.starts_with("Echo Status") || line.starts_with("Remote directory") {
                format!("{CYAN}{BOLD}{line}{RESET}")
            } else if line.starts_with("Upload complete") || line.starts_with("Download complete") {
                format!("{GREEN}{BOLD}{line}{RESET}")
            } else if line.starts_with("TYPE") {
                format!("{BOLD}{line}{RESET}")
            } else if line.contains("Connected") || line.contains("ready") {
                format!("{GREEN}{line}{RESET}")
            } else {
                line.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn colorize_shell_line(line: &str, enabled: bool) -> String {
    if !enabled {
        return line.to_owned();
    }
    let trimmed = line.trim_end_matches(['\r', '\n']);
    let styled = if trimmed.contains("failed") || trimmed.contains("unavailable") {
        format!("{RED}{trimmed}{RESET}")
    } else if trimmed.contains("complete") || trimmed.contains("Connected") {
        format!("{GREEN}{trimmed}{RESET}")
    } else if trimmed.starts_with("state:") {
        format!("{CYAN}{trimmed}{RESET}")
    } else {
        format!("{DIM}{trimmed}{RESET}")
    };
    if line.ends_with('\n') {
        format!("{styled}\n")
    } else {
        styled
    }
}

fn render_success(command: &str, message: &str, json_output: bool) -> String {
    if command == "list" {
        if let Some(entries) = message.strip_prefix("request_id=")
            .and_then(|value| value.split_once(' '))
            .and_then(|(_, value)| value.strip_prefix("listing="))
            .and_then(|value| serde_json::from_str::<Vec<protocol::DirEntry>>(value).ok())
        {
            let total_bytes: u64 = entries.iter().filter(|entry| !entry.is_dir).map(|entry| entry.size_bytes).sum();
            let directories = entries.iter().filter(|entry| entry.is_dir).count();
            let files = entries.len() - directories;
            if json_output {
                return serde_json::json!({
                    "schema_version": 1,
                    "command": command,
                    "success": true,
                    "data": { "entries": entries, "summary": { "directories": directories, "files": files, "total_bytes": total_bytes } },
                    "error": null
                }).to_string();
            }
            return render_listing(&entries, directories, files, total_bytes);
        }
    }
    if command == "status" {
        let fields = key_value_fields(message);
        let state = fields.get("state").map(String::as_str).unwrap_or("Unknown");
        if json_output {
            return serde_json::json!({
                "schema_version": 1,
                "command": command,
                "success": true,
                "data": { "desktop": "running", "android": state, "control_protocol": fields.get("control") },
                "error": null
            }).to_string();
        }
        return format!("Echo Status\n\nDesktop       Running\nAndroid       {state}\n\n{}", status_next_step(state));
    }
    if matches!(command, "push" | "pull") {
        let fields = key_value_fields(message);
        if let Some(transfer_id) = fields.get("transfer_id") {
            let state = fields.get("state").map(String::as_str).unwrap_or("unknown");
            let details = strip_metadata(message);
            if json_output {
                return serde_json::json!({
                    "schema_version": 1,
                    "command": command,
                    "success": true,
                    "data": { "transfer_id": transfer_id, "state": state, "message": details },
                    "error": null
                }).to_string();
            }
            return format!(
                "{} {}\n\nTransfer ID   {transfer_id}\nState         {state}\nDetails       {details}",
                if command == "push" { "Upload" } else { "Download" },
                if state == "running" { "started" } else { "complete" }
            );
        }
    }
    if json_output {
        return serde_json::json!({
            "schema_version": 1,
            "command": command,
            "success": true,
            "data": { "message": strip_request_id(message) },
            "error": null
        }).to_string();
    }
    format_success_message(command, &strip_request_id(message))
}

fn render_listing(entries: &[protocol::DirEntry], directories: usize, files: usize, total_bytes: u64) -> String {
    let mut output = String::from("Remote directory\n\nTYPE   SIZE       MODIFIED_UNIX   NAME\n");
    for entry in entries {
        let kind = if entry.is_dir { "DIR" } else { "FILE" };
        let size = if entry.is_dir { "-".to_owned() } else { format_size(entry.size_bytes) };
        output.push_str(&format!("{kind:<6}{size:<11}{:<16}{}\n", entry.modified_unix, entry.name));
    }
    output.push_str(&format!("\n{directories} directories, {files} files ({})", format_size(total_bytes)));
    output
}

fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 { value /= 1024.0; unit += 1; }
    if unit == 0 { format!("{} B", bytes) } else { format!("{value:.1} {}", UNITS[unit]) }
}

fn key_value_fields(message: &str) -> std::collections::HashMap<String, String> {
    message.split_whitespace().filter_map(|field| field.split_once('=').map(|(key, value)| (key.to_owned(), value.to_owned()))).collect()
}

fn strip_request_id(message: &str) -> String {
    message.strip_prefix("request_id=").and_then(|value| value.split_once(' ').map(|(_, rest)| rest.to_owned())).unwrap_or_else(|| message.to_owned())
}

fn strip_metadata(message: &str) -> String {
    message
        .split_whitespace()
        .filter(|field| {
            !field.starts_with("request_id=")
                && !field.starts_with("transfer_id=")
                && !field.starts_with("state=")
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn status_next_step(state: &str) -> &'static str {
    match state { "Connected" => "Android is ready.", "Disconnected" => "No Android device connected.", "Pairing required" => "Complete pairing in Echo Desktop.", _ => "Echo Desktop is managing the connection." }
}

fn format_success_message(command: &str, message: &str) -> String {
    match command { "push" => format!("Upload complete\n\n{message}"), "pull" => format!("Download complete\n\n{message}"), _ => format!("{command}: {message}") }
}

fn error_code(message: &str) -> &'static str {
    let message = message.to_ascii_lowercase();
    if message.contains("not actively connected") || message.contains("phone disconnected") { "DEVICE_DISCONNECTED" }
    else if message.contains("permission denied") || message.contains("access is denied") { "PERMISSION_DENIED" }
    else if message.contains("is a directory") || message.contains("not a file") { "NOT_A_FILE" }
    else if message.contains("not found") || message.contains("cannot find") || message.contains("no such file") { if message.contains("remote") || message.contains("pull") || message.contains("list directory") { "REMOTE_NOT_FOUND" } else { "LOCAL_NOT_FOUND" } }
    else if message.contains("path") || message.contains("directory") { "INVALID_PATH" }
    else if message.contains("canceled") || message.contains("cancelled") { "TRANSFER_CANCELED" }
    else if message.contains("transfer") || message.contains("push") || message.contains("pull") { "TRANSFER_FAILED" }
    else if message.contains("protocol") || message.contains("control") || message.contains("response") { "PROTOCOL_ERROR" }
    else { "INTERNAL_ERROR" }
}

fn render_error(command: &str, code: &str, message: &str, json_output: bool) -> String {
    if json_output {
        serde_json::json!({ "schema_version": 1, "command": command, "success": false, "data": null, "error": { "code": code, "message": message, "retryable": false, "details": {} } }).to_string()
    } else {
        format!("Error [{code}]\n{message}\n\nNext step: {}", error_next_step(code))
    }
}

fn error_next_step(code: &str) -> &'static str {
    match code { "GUI_UNAVAILABLE" => "Start Echo Desktop and try again.", "REMOTE_NOT_FOUND" | "LOCAL_NOT_FOUND" => "Check the path and try again.", "NOT_A_FILE" => "Specify a file path, not a directory.", "DEVICE_DISCONNECTED" => "Check Android connectivity and retry.", "PERMISSION_DENIED" => "Check Echo and filesystem permissions.", "TRANSFER_CANCELED" => "Start the transfer again if needed.", _ => "Check the command output and retry if appropriate." }
}

enum ShellCommand {
    Command(ControlCommand),
    Help,
    Quit,
}

async fn run_shell(logs: ShellLogBuffer) {
    println!("{}", colorize_human_output(
        "Echo dev shell connected to the running desktop GUI.",
        colors_enabled(),
    ));
    start_event_monitor(logs.clone());
    print_shell_help();
    print_prompt();
    let mut lines = tokio::io::BufReader::new(tokio::io::stdin()).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        if line.trim().is_empty() {
            continue;
        }
        match parse_shell_command(&line) {
            Ok(ShellCommand::Command(command)) => {
                let _ = dispatch(command, false, false);
            }
            Ok(ShellCommand::Help) => print_shell_help(),
            Ok(ShellCommand::Quit) => break,
            Err(error) => println!("{}", colorize_shell_line(&error, colors_enabled())),
        }
        logs.drain_to_stdout();
        print_prompt();
    }
}

fn start_event_monitor(logs: ShellLogBuffer) {
    std::thread::Builder::new()
        .name("echo-cli-events".to_owned())
        .spawn(move || {
            let progress_started = std::time::Instant::now();
            let mut reader = match local_control::subscribe_events() {
                Ok(reader) => reader,
                Err(error) => {
                    logs.push(format!("event monitor unavailable: {error}"));
                    return;
                }
            };
            loop {
                let mut line = String::new();
                match std::io::BufRead::read_line(&mut reader, &mut line) {
                    Ok(0) => return,
                    Ok(_) if should_display_event(&line) => logs.push(format_event_line_with_elapsed(&line, progress_started.elapsed())),
                    Ok(_) => {}
                    Err(error) => {
                        logs.push(format!("event monitor stopped: {error}"));
                        return;
                    }
                }
            }
        })
        .ok();
}

fn format_event_line(line: &str) -> String {
    format_event_line_with_elapsed(line, Duration::ZERO)
}

fn format_event_line_with_elapsed(line: &str, elapsed: Duration) -> String {
    let Some((kind, fields)) = local_control::decode_event_fields(line) else {
        return format!("event: {}", line.trim());
    };
    match kind.as_str() {
        "STATE_CHANGED" => format!("state: {}", fields.first().cloned().unwrap_or_default()),
        "TRANSFER_PROGRESS" if fields.len() >= 3 => {
            format_transfer_progress(&fields, elapsed)
        }
        "TRANSFER_COMPLETE" => format!(
            "transfer {} complete",
            fields.first().cloned().unwrap_or_default()
        ),
        "TRANSFER_FAILED" => format!(
            "transfer {} failed: {}",
            fields.first().cloned().unwrap_or_default(),
            fields.get(1).cloned().unwrap_or_default()
        ),
        "DIRECTORY_LISTING" if fields.len() >= 2 => {
            format!("directory {}: {}", fields[0], fields[1])
        }
        _ => format!("event {kind}: {}", fields.join(" | ")),
    }
}

fn format_transfer_progress(fields: &[String], elapsed: Duration) -> String {
    let parsed = fields
        .get(1)
        .and_then(|value| value.parse::<u64>().ok())
        .zip(fields.get(2).and_then(|value| value.parse::<u64>().ok()));
    let Some((done, total)) = parsed.filter(|(_, total)| *total > 0) else {
        return format!(
            "transfer {}: {} / {}",
            fields.first().cloned().unwrap_or_default(),
            fields.get(1).cloned().unwrap_or_default(),
            fields.get(2).cloned().unwrap_or_default()
        );
    };
    let percent = (done as f64 / total as f64 * 100.0).min(100.0);
    let seconds = elapsed.as_secs_f64();
    let speed_mb = if seconds > 0.0 {
        done as f64 / seconds / (1024.0 * 1024.0)
    } else {
        0.0
    };
    let eta = if speed_mb > 0.0 {
        (((total.saturating_sub(done)) as f64 / (1024.0 * 1024.0)) / speed_mb).ceil() as u64
    } else {
        0
    };
    format!(
        "transfer {}: {:.1}% | {} / {} | {:.2} MB/s | ETA {}s",
        fields.first().cloned().unwrap_or_default(),
        percent,
        format_size(done),
        format_size(total),
        speed_mb,
        eta
    )
}

fn is_transfer_progress_event(line: &str) -> bool {
    local_control::decode_event_fields(line)
        .map(|(kind, _)| kind == "TRANSFER_PROGRESS")
        .unwrap_or(false)
}

fn is_transfer_terminal_event(line: &str) -> bool {
    local_control::decode_event_fields(line)
        .map(|(kind, _)| matches!(kind.as_str(), "TRANSFER_COMPLETE" | "TRANSFER_FAILED"))
        .unwrap_or(false)
}

fn write_progress_update(line: &str) {
    if io::stdout().is_terminal() {
        print!("\r\x1b[2K{line}");
    } else {
        println!("{line}");
    }
    let _ = io::stdout().flush();
}

fn finish_progress_line() {
    if io::stdout().is_terminal() {
        print!("\r\x1b[2K");
        let _ = io::stdout().flush();
    }
}

fn should_display_event(line: &str) -> bool {
    let Some((kind, _)) = local_control::decode_event_fields(line) else {
        return true;
    };
    !matches!(kind.as_str(), "LOG" | "DIRECTORY_LISTING")
}

fn transfer_progress_key(line: &str) -> Option<&str> {
    let line = line.strip_prefix("transfer ")?;
    line.split_once(": ").map(|(transfer_id, _)| transfer_id)
}

fn parse_shell_command(line: &str) -> Result<ShellCommand, String> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return Err("empty command".to_owned());
    }
    let args = shell_words(trimmed)?;
    let command = args.first().map(String::as_str).unwrap_or_default();
    match command {
        "help" | "h" | "?" => Ok(ShellCommand::Help),
        "quit" | "exit" => Ok(ShellCommand::Quit),
        "status" | "st" => Ok(ShellCommand::Command(ControlCommand::Status)),
        "list" | "ls" if args.len() == 2 => Ok(ShellCommand::Command(ControlCommand::List {
            path: args[1].clone(),
        })),
        "push" | "send" if args.len() >= 2 => {
            let local_path = &args[1];
            let remote_path = args.get(2).cloned().unwrap_or_default();
            Ok(ShellCommand::Command(ControlCommand::Push {
                path: PathBuf::from(local_path),
                remote_path,
                wait_for_completion: false,
            }))
        }
        "pull" if args.len() >= 2 => {
            let remote_path = &args[1];
            let local_path = args.get(2).cloned().unwrap_or_default();
            Ok(ShellCommand::Command(ControlCommand::Pull {
                remote_path: remote_path.clone(),
                local_path: (!local_path.is_empty()).then_some(PathBuf::from(local_path)),
                wait_for_completion: false,
            }))
        }
        "transfer" if args.len() == 3 => {
            let transfer_id = uuid::Uuid::parse_str(&args[2])
                .map_err(|error| format!("invalid transfer id: {error}"))?;
            let command = match args[1].as_str() {
                "status" => ControlCommand::TransferStatus { transfer_id },
                "pause" => ControlCommand::TransferPause { transfer_id },
                "resume" => ControlCommand::TransferResume { transfer_id },
                "cancel" => ControlCommand::TransferCancel { transfer_id },
                action => return Err(format!("unknown transfer action `{action}`")),
            };
            Ok(ShellCommand::Command(command))
        }
        "list" | "ls" => Err("usage: list <remote-path>".to_owned()),
        "push" | "send" => Err("usage: push <local-path> [remote-path]".to_owned()),
        "pull" => Err("usage: pull <remote-path> [local-path]".to_owned()),
        other => Err(format!("unknown command `{other}`; type `help`")),
    }
}

fn shell_words(line: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut quote = None;
    let mut escaped = false;
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        if escaped {
            current.push(ch);
            escaped = false;
            continue;
        }
        match quote {
            Some(q) if ch == q => quote = None,
            Some('"') if ch == '\\' => {
                if matches!(chars.peek(), Some('"') | Some('\\')) {
                    escaped = true;
                } else {
                    current.push('\\');
                }
            }
            Some(_) => current.push(ch),
            None => match ch {
                '\\' if matches!(
                    chars.peek(),
                    Some(' ') | Some('\t') | Some('\\') | Some('"') | Some('\'')
                ) => escaped = true,
                '\\' => current.push('\\'),
                '\'' | '"' => quote = Some(ch),
                c if c.is_whitespace() => {
                    if !current.is_empty() {
                        words.push(std::mem::take(&mut current));
                    }
                }
                c => current.push(c),
            },
        }
    }
    if escaped {
        return Err("unterminated escape".to_owned());
    }
    if quote.is_some() {
        return Err("unterminated quote".to_owned());
    }
    if !current.is_empty() {
        words.push(current);
    }
    Ok(words)
}

fn print_shell_help() {
    let help = "commands:\n  list <remote-path>\n  pull <remote-path> [local-path]\n  push <local-path> [remote-path]\n  status\n  transfer <status|pause|resume|cancel> <transfer-id>\n  help\n  quit";
    println!("{}", colorize_human_output(help, colors_enabled()));
}

fn print_prompt() {
    if colors_enabled() {
        print!("{GREEN}echo>{RESET} ");
    } else {
        print!("echo> ");
    }
    let _ = io::stdout().flush();
}

fn print_help() {
    println!("usage: desktop-cli --status");
    println!("       desktop-cli --list <remote-path>");
    println!("       desktop-cli --pull <remote-path> [local-path]");
    println!("       desktop-cli --push <local-path> [remote-path]");
    println!("       add --background for non-blocking transfers");
    println!("       desktop-cli --json <command> ...");
    println!("       desktop-cli --transfer-status <transfer-id>");
    println!("       desktop-cli --transfer-pause <transfer-id>");
    println!("       desktop-cli --transfer-resume <transfer-id>");
    println!("       desktop-cli --transfer-cancel <transfer-id>");
    println!("       desktop-cli --shell");
    println!("       desktop-cli --simulate-phone");
}

async fn simulate_phone(app: &EchoApp) {
    let pairing_mode = Arc::new(transport::pairing_mode::PairingMode::new());
    let (shutdown_tx, shutdown_rx) = tokio::sync::mpsc::unbounded_channel::<()>();
    let _keep_alive = shutdown_tx.clone();
    let pairing_mode_input = pairing_mode.clone();
    tokio::spawn(async move {
        let mut reader = tokio::io::BufReader::new(tokio::io::stdin());
        loop {
            let mut line = String::new();
            match reader.read_line(&mut line).await {
                Ok(0) => return,
                Ok(_) if line.trim().is_empty() => continue,
                Ok(_) if line.trim() == "pair" => pairing_mode_input.open(Duration::from_secs(120)),
                Ok(_) => {
                    let _ = shutdown_tx.send(());
                    return;
                }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_words_preserves_quoted_windows_paths() {
        assert_eq!(
            shell_words(
                r#"push "C:\\Users\\Ada Lovelace\\photo.jpg" "/Download/My Photos/photo.jpg""#
            )
            .unwrap(),
            vec![
                "push",
                r#"C:\Users\Ada Lovelace\photo.jpg"#,
                "/Download/My Photos/photo.jpg",
            ]
        );
    }

    #[test]
    fn shell_words_preserves_single_backslashes_in_windows_paths() {
        assert_eq!(
            shell_words(r#"push "C:\Users\Emmy2\Downloads\Echo Phone Downloads\HS\_Tools\_3.5.1.exe""#)
                .unwrap(),
            vec![
                "push",
                r#"C:\Users\Emmy2\Downloads\Echo Phone Downloads\HS\_Tools\_3.5.1.exe"#
            ]
        );
    }

    #[test]
    fn shell_words_rejects_unterminated_quotes() {
        assert!(shell_words(r#"list "/storage/emulated/0"#).is_err());
    }

    #[test]
    fn list_human_output_is_a_table_not_raw_json() {
        let response = local_control::response_ok(
            r#"request_id=test listing=[{"name":"photo.jpg","is_dir":false,"size_bytes":2048,"modified_unix":1700000000}]"#,
        );
        let output = format_response(&response, "list", false);
        assert!(output.contains("TYPE"));
        assert!(output.contains("photo.jpg"));
        assert!(!output.trim_start().starts_with('['));
    }

    #[test]
    fn json_output_has_stable_envelope() {
        let response = local_control::response_ok("request_id=test state=Connected control=3");
        let value: serde_json::Value =
            serde_json::from_str(&format_response(&response, "status", true)).unwrap();
        assert_eq!(value["schema_version"], 1);
        assert_eq!(value["command"], "status");
        assert_eq!(value["success"], true);
        assert_eq!(value["data"]["android"], "Connected");
    }

    #[test]
    fn error_codes_map_to_stable_exit_categories() {
        assert_eq!(classify_response_error("ERR\tremote file not found\n"), 6);
        assert_eq!(
            error_code("push failed to read local file: The system cannot find the file specified"),
            "LOCAL_NOT_FOUND"
        );
        assert_eq!(classify_response_error("ERR\tphone disconnected\n"), 4);
        assert_eq!(classify_response_error("ERR\ttransfer canceled\n"), 9);
    }

    #[test]
    fn transfer_success_output_exposes_terminal_identity() {
        let response = local_control::response_ok(
            "request_id=test transfer_id=550e8400-e29b-41d4-a716-446655440000 state=completed push complete",
        );
        let output = format_response(&response, "push", false);
        assert!(output.contains("Upload complete"));
        assert!(output.contains("Transfer ID"));
        assert!(output.contains("550e8400-e29b-41d4-a716-446655440000"));
        assert!(!output.contains("request_id="));
    }

    #[test]
    fn human_output_can_be_colored_without_changing_no_color_text() {
        let plain = "Echo Status\n\nAndroid       Connected\n\nAndroid is ready.";
        let colored = colorize_human_output(plain, true);
        assert!(colored.contains("\x1b[1mEcho Status\x1b[0m"));
        assert!(colored.contains("\x1b[32mAndroid       Connected\x1b[0m"));
        assert_eq!(colorize_human_output(plain, false), plain);
    }

    #[test]
    fn json_output_never_contains_terminal_escape_codes() {
        let response = local_control::response_ok("request_id=test state=Connected control=3");
        let output = format_response(&response, "status", true);
        assert!(!output.contains('\x1b'));
    }

    #[test]
    fn shell_hides_background_telemetry_and_raw_listing_events() {
        assert!(!should_display_event("EVENT\tLOG\ttelemetry"));
        assert!(!should_display_event("EVENT\tDIRECTORY_LISTING\t/path\t[]"));
        assert!(should_display_event("EVENT\tTRANSFER_COMPLETE\tid"));
    }

    #[test]
    fn shell_progress_key_identifies_one_transfer() {
        assert_eq!(
            transfer_progress_key("transfer abc: 65536 / 100000 bytes"),
            Some("abc")
        );
        assert_eq!(transfer_progress_key("transfer abc complete"), None);
    }

    #[test]
    fn transfer_progress_is_human_readable() {
        let output = format_event_line_with_elapsed(
            "EVENT\tTRANSFER_PROGRESS\tabc\t5242880\t10485760",
            Duration::from_secs(2),
        );
        assert!(output.contains("50.0% | 5.0 MB / 10.0 MB"));
        assert!(output.contains("2.50 MB/s | ETA 2s"));
        assert!(!output.contains("5242880 / 10485760 bytes"));
    }
}
