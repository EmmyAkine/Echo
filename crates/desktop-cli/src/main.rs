//! Echo CLI client.
//!
//! The desktop GUI owns the connection lifecycle. This binary is intentionally
//! only a local-control client, except for the explicit simulated-phone test
//! mode.

use desktop_core::identity::{FileIdentityStore, FileKeyStore};
use desktop_core::local_control::{self, ControlCommand};
use desktop_core::EchoApp;
use std::io::{self, Write};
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
    fn drain_to_stdout(&self) {
        let Ok(mut lines) = self.lines.lock() else {
            return;
        };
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
    let args: Vec<String> = std::env::args().skip(1).collect();
    let shell_logs = init_tracing(args.first().map(String::as_str) == Some("--shell"));

    let exit_code = match args.first().map(String::as_str) {
        Some("--simulate-phone") => {
            let Some(app) = build_app() else {
                return;
            };
            simulate_phone(&app).await;
            0
        }
        Some("--status") | None => dispatch(ControlCommand::Status) as i32 ^ 1,
        Some("--list") => match args.get(1) {
            Some(path) => dispatch(ControlCommand::List { path: path.clone() }) as i32 ^ 1,
            None => {
                eprintln!("usage: desktop-cli --list <remote-path>");
                2
            }
        },
        Some("--push") | Some("--send-to-phone") => match args.get(1) {
            Some(path) => {
                dispatch(ControlCommand::Push {
                    path: PathBuf::from(path),
                    remote_path: args.get(2).cloned().unwrap_or_default(),
                }) as i32
                    ^ 1
            }
            None => {
                eprintln!("usage: desktop-cli --push <local-file>");
                2
            }
        },
        Some("--pull") => match args.get(1) {
            Some(remote_path) => {
                dispatch(ControlCommand::Pull {
                    remote_path: remote_path.clone(),
                    local_path: args.get(2).map(PathBuf::from),
                }) as i32
                    ^ 1
            }
            None => {
                eprintln!("usage: desktop-cli --pull <remote-path> [local-path]");
                2
            }
        },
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

fn dispatch(command: ControlCommand) -> bool {
    match local_control::send_command(&command) {
        Ok(response) => {
            println!("{}", format_response(&response));
            response.starts_with("OK")
        }
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::ConnectionRefused
                    | io::ErrorKind::NotFound
                    | io::ErrorKind::TimedOut
            ) =>
        {
            println!("desktop GUI unavailable: no running desktop GUI owns the connection");
            false
        }
        Err(e) => {
            println!("desktop GUI command failed: {e}");
            false
        }
    }
}

fn format_response(response: &str) -> String {
    if let Some(message) = local_control::decode_response_message(response) {
        if response.starts_with("OK\t") {
            if let Some(json) = message.strip_prefix("listing=") {
                if let Ok(value) = serde_json::from_str::<serde_json::Value>(json) {
                    return serde_json::to_string_pretty(&value).unwrap_or(message);
                }
            }
            format!("ok: {message}")
        } else {
            format!("error: {message}")
        }
    } else {
        response.to_owned()
    }
}

enum ShellCommand {
    Command(ControlCommand),
    Help,
    Quit,
}

async fn run_shell(logs: ShellLogBuffer) {
    println!("Echo dev shell connected to the running desktop GUI.");
    print_shell_help();
    print_prompt();
    let mut lines = tokio::io::BufReader::new(tokio::io::stdin()).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        logs.drain_to_stdout();
        match parse_shell_command(&line) {
            Ok(ShellCommand::Command(command)) => {
                let _ = dispatch(command);
            }
            Ok(ShellCommand::Help) => print_shell_help(),
            Ok(ShellCommand::Quit) => break,
            Err(error) => println!("{error}"),
        }
        print_prompt();
    }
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
            }))
        }
        "pull" if args.len() >= 2 => {
            let remote_path = &args[1];
            let local_path = args.get(2).cloned().unwrap_or_default();
            Ok(ShellCommand::Command(ControlCommand::Pull {
                remote_path: remote_path.clone(),
                local_path: (!local_path.is_empty()).then_some(PathBuf::from(local_path)),
            }))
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
    for ch in line.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
            continue;
        }
        match (quote, ch) {
            (_, '\\') => escaped = true,
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => current.push(c),
            (None, '\'' | '"') => quote = Some(ch),
            (None, c) if c.is_whitespace() => {
                if !current.is_empty() {
                    words.push(std::mem::take(&mut current));
                }
            }
            (None, c) => current.push(c),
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
    println!("commands:");
    println!("  list <remote-path>");
    println!("  pull <remote-path> [local-path]");
    println!("  push <local-path> [remote-path]");
    println!("  status");
    println!("  help");
    println!("  quit");
}

fn print_prompt() {
    print!("$ ");
    let _ = io::stdout().flush();
}

fn print_help() {
    println!("usage: desktop-cli --status");
    println!("       desktop-cli --list <remote-path>");
    println!("       desktop-cli --pull <remote-path> [local-path]");
    println!("       desktop-cli --push <local-path> [remote-path]");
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
    fn shell_words_rejects_unterminated_quotes() {
        assert!(shell_words(r#"list "/storage/emulated/0"#).is_err());
    }
}
