//! Tauri commands exposed to the desktop frontend.
//!
//! These functions are kept together so their responsibility is visible to
//! contributors without requiring them to read the application bootstrap.

use super::*;
use crate::storage::{echo_data_dir, persist_desktop_settings, DesktopSettings};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::process::Command;
use std::sync::atomic::Ordering;
use std::time::{SystemTime, UNIX_EPOCH};
use zip::write::FileOptions;
use zip::{CompressionMethod, ZipWriter};

const DISCORD_INVITE_URL: &str = "https://discord.gg/52WSEhNZY";
const CLI_DOCS_URL: &str = "https://github.com/EmmyAkine/Echo/blob/main/crates/desktop-cli/README.md";
const THIRD_PARTY_NOTICES_FILE: &str = "THIRD_PARTY_NOTICES.html";

#[cfg(target_os = "windows")]
fn windows_hidden_command(program: &str) -> Command {
    use std::os::windows::process::CommandExt;

    let mut command = Command::new(program);
    command.creation_flags(0x08000000);
    command
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CliStatus {
    installed: bool,
    path: Option<String>,
}

#[tauri::command]
pub(crate) fn cli_status() -> CliStatus {
    let mut candidates = Vec::new();
    let local_cli_name = if cfg!(target_os = "windows") {
        "echo-cli.exe"
    } else {
        "echo-cli"
    };
    candidates.push(echo_data_dir().join("bin").join(local_cli_name));
    if let Ok(executable) = std::env::current_exe() {
        if let Some(directory) = executable.parent() {
            candidates.extend([
                directory.join("echo-cli-x86_64-pc-windows-msvc.exe"),
                directory.join("echo-cli.exe"),
                directory.join("desktop-cli.exe"),
                directory.join("echo-cli-x86_64-pc-windows-msvc"),
                directory.join("echo-cli"),
                directory.join("desktop-cli"),
            ]);
        }
    }
    if let Some(path) = std::env::var_os("PATH") {
        for directory in std::env::split_paths(&path) {
            candidates.extend([
                directory.join("echo-cli-x86_64-pc-windows-msvc.exe"),
                directory.join("echo-cli.exe"),
                directory.join("desktop-cli.exe"),
                directory.join("echo-cli-x86_64-pc-windows-msvc"),
                directory.join("echo-cli"),
                directory.join("desktop-cli"),
            ]);
        }
    }
    let path = candidates.into_iter().find(|candidate| candidate.is_file());
    CliStatus {
        installed: path.is_some(),
        path: path.map(|value| value.to_string_lossy().into_owned()),
    }
}

#[tauri::command]
pub(crate) fn repair_cli_path() -> Result<CliStatus, String> {
    let status = cli_status();
    let source_path = status
        .path
        .ok_or_else(|| "Echo could not find the CLI beside the desktop app or on PATH".to_owned())?;

    #[cfg(target_os = "windows")]
    {
        let destination = echo_data_dir().join("bin").join("echo-cli.exe");
        if Path::new(&source_path) != destination {
            if let Some(parent) = destination.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|error| format!("could not create the CLI folder: {error}"))?;
            }
            std::fs::copy(&source_path, &destination)
                .map_err(|error| format!("could not install the CLI: {error}"))?;
        }
        let directory = destination
            .parent()
            .ok_or_else(|| "Echo could not determine the CLI install folder".to_owned())?
            .to_string_lossy()
            .into_owned();
        let query = windows_hidden_command("reg")
            .args(["query", "HKCU\\Environment", "/v", "Path"])
            .output()
            .map_err(|error| format!("could not read the user PATH: {error}"))?;
        let output = String::from_utf8_lossy(&query.stdout);
        let existing = output
            .lines()
            .find_map(|line| {
                let upper = line.to_ascii_uppercase();
                ["REG_EXPAND_SZ", "REG_SZ"].iter().find_map(|kind| {
                    upper
                        .find(kind)
                        .map(|index| line[index + kind.len()..].trim().to_owned())
                })
            })
            .unwrap_or_default();
        let already_present = existing
            .split(';')
            .any(|entry| entry.trim().eq_ignore_ascii_case(&directory));
        if !already_present {
            let next = if existing.trim().is_empty() {
                directory
            } else {
                format!("{existing};{directory}")
            };
            let result = windows_hidden_command("reg")
                .args([
                    "add",
                    "HKCU\\Environment",
                    "/v",
                    "Path",
                    "/t",
                    "REG_EXPAND_SZ",
                    "/d",
                ])
                .arg(&next)
                .args(["/f"])
                .output()
                .map_err(|error| format!("could not update the user PATH: {error}"))?;
            if !result.status.success() {
                return Err(String::from_utf8_lossy(&result.stderr).trim().to_owned());
            }
        }
        return Ok(cli_status());
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = source_path;
        Err("CLI PATH repair is currently supported on Windows only".to_owned())
    }
}

#[tauri::command]
pub(crate) fn open_cli_docs() -> Result<(), String> {
    #[cfg(target_os = "windows")]
    let mut command = {
        let mut command = windows_hidden_command("explorer.exe");
        command.arg(CLI_DOCS_URL);
        command
    };

    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = Command::new("open");
        command.arg(CLI_DOCS_URL);
        command
    };

    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = {
        let mut command = Command::new("xdg-open");
        command.arg(CLI_DOCS_URL);
        command
    };

    command
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("could not open CLI documentation: {error}"))
}

/// Copies the generated release notice into Echo's per-user data directory
/// and opens it with the operating system's default handler.
pub(crate) fn sync_third_party_notices(app: &tauri::AppHandle) -> Result<std::path::PathBuf, String> {
    let resource_directory = app
        .path()
        .resolve("licence", tauri::path::BaseDirectory::Resource)
        .map_err(|error| format!("could not resolve bundled third-party notices: {error}"))?;
    let index_path = resource_directory.join(THIRD_PARTY_NOTICES_FILE);
    if !index_path.is_file() {
        return Err("the generated third-party notices are not present in this build".to_owned());
    }

    let licence_directory = echo_data_dir().join("licence");
    std::fs::create_dir_all(&licence_directory)
        .map_err(|error| format!("could not create the licence directory: {error}"))?;
    for entry in std::fs::read_dir(&resource_directory)
        .map_err(|error| format!("could not read bundled third-party notices: {error}"))?
    {
        let entry = entry.map_err(|error| format!("could not inspect bundled third-party notices: {error}"))?;
        let source = entry.path();
        if !source.is_file() {
            continue;
        }
        let Some(name) = source.file_name() else {
            continue;
        };
        if name == ".gitkeep" {
            continue;
        }
        std::fs::copy(&source, licence_directory.join(name))
            .map_err(|error| format!("could not install the third-party notices: {error}"))?;
    }
    Ok(licence_directory.join(THIRD_PARTY_NOTICES_FILE))
}

#[tauri::command]
pub(crate) fn open_third_party_notices(app: tauri::AppHandle) -> Result<(), String> {
    let path = sync_third_party_notices(&app)?;

    #[cfg(target_os = "windows")]
    let mut command = {
        let mut command = windows_hidden_command("explorer.exe");
        command.arg(&path);
        command
    };

    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = Command::new("open");
        command.arg(&path);
        command
    };

    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = {
        let mut command = Command::new("xdg-open");
        command.arg(&path);
        command
    };

    command
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("could not open the third-party notices: {error}"))
}

#[tauri::command]
pub(crate) fn open_discord_invite() -> Result<(), String> {
    #[cfg(target_os = "windows")]
    let mut command = {
        let mut command = windows_hidden_command("explorer.exe");
        command.arg(DISCORD_INVITE_URL);
        command
    };

    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = Command::new("open");
        command.arg(DISCORD_INVITE_URL);
        command
    };

    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = {
        let mut command = Command::new("xdg-open");
        command.arg(DISCORD_INVITE_URL);
        command
    };

    command
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("could not open the Echo Discord invite: {error}"))
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct PairingQrPayload {
    pub(crate) payload: String,
    pub(crate) fingerprint: String,
}

#[derive(Debug, Deserialize)]
pub(crate) struct FeedbackReportInput {
    pub(crate) category: String,
    pub(crate) summary: String,
    pub(crate) description: String,
    pub(crate) steps: String,
    pub(crate) diagnostics: String,
    pub(crate) include_diagnostics: bool,
}

#[derive(Debug, Serialize)]
pub(crate) struct FeedbackReportPayload {
    pub(crate) path: String,
    pub(crate) included_log_files: Vec<String>,
}

fn limit_report_text(value: &str, max_chars: usize) -> String {
    value.chars().take(max_chars).collect()
}

fn sanitize_log_text(value: &str) -> String {
    const SENSITIVE_MARKERS: [&str; 10] = [
        "fingerprint",
        "pairing",
        "clipboard",
        "notification",
        "sms",
        "call",
        "remote_path",
        "path=",
        "body=",
        "payload",
    ];
    value
        .lines()
        .take(20_000)
        .map(|line| {
            let lower = line.to_ascii_lowercase();
            if SENSITIVE_MARKERS.iter().any(|marker| lower.contains(marker)) {
                "[redacted sensitive log line]".to_owned()
            } else {
                limit_report_text(line, 2_000)
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[tauri::command]
pub(crate) fn prepare_feedback_report(
    input: FeedbackReportInput,
) -> Result<FeedbackReportPayload, String> {
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| error.to_string())?
        .as_secs();
    let report_directory = crate::storage::echo_data_dir().join("support-reports");
    std::fs::create_dir_all(&report_directory).map_err(|error| error.to_string())?;
    let report_path = report_directory.join(format!("echo-feedback-{timestamp}.zip"));
    let report_file = std::fs::File::create(&report_path).map_err(|error| error.to_string())?;
    let mut archive = ZipWriter::new(report_file);
    let options = || FileOptions::default().compression_method(CompressionMethod::Deflated);

    let feedback = format!(
        "Category: {}\nSummary: {}\n\nDescription:\n{}\n\nSteps to reproduce:\n{}\n",
        limit_report_text(&input.category, 80),
        limit_report_text(&input.summary, 500),
        limit_report_text(&input.description, 8_000),
        limit_report_text(&input.steps, 6_000),
    );
    archive
        .start_file("feedback.txt", options())
        .map_err(|error| error.to_string())?;
    archive
        .write_all(feedback.as_bytes())
        .map_err(|error| error.to_string())?;

    let mut included_log_files = Vec::new();
    if input.include_diagnostics {
        archive
            .start_file("diagnostics.txt", options())
            .map_err(|error| error.to_string())?;
        archive
            .write_all(limit_report_text(&input.diagnostics, 30_000).as_bytes())
            .map_err(|error| error.to_string())?;

        let log_directory = crate::storage::echo_data_dir().join("logs");
        let mut log_paths = std::fs::read_dir(log_directory)
            .ok()
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_type().map(|kind| kind.is_file()).unwrap_or(false))
            .filter(|entry| entry.file_name().to_string_lossy().starts_with("echo.log"))
            .collect::<Vec<_>>();
        log_paths.sort_by_key(|entry| std::cmp::Reverse(entry.metadata().and_then(|meta| meta.modified()).ok()));
        for entry in log_paths.into_iter().take(7) {
            let name = entry.file_name().to_string_lossy().to_string();
            let log_text = std::fs::read_to_string(entry.path()).unwrap_or_default();
            archive
                .start_file(format!("logs/{name}"), options())
                .map_err(|error| error.to_string())?;
            archive
                .write_all(sanitize_log_text(&log_text).as_bytes())
                .map_err(|error| error.to_string())?;
            included_log_files.push(name);
        }
    }

    let manifest = serde_json::json!({
        "format": 1,
        "generated_unix": timestamp,
        "diagnostics_included": input.include_diagnostics,
        "log_files": included_log_files,
    });
    archive
        .start_file("manifest.json", options())
        .map_err(|error| error.to_string())?;
    archive
        .write_all(manifest.to_string().as_bytes())
        .map_err(|error| error.to_string())?;
    archive.finish().map_err(|error| error.to_string())?;

    Ok(FeedbackReportPayload {
        path: report_path.to_string_lossy().to_string(),
        included_log_files,
    })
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
pub(crate) fn connected_device_name(state: tauri::State<'_, AppState>) -> Option<String> {
    state
        .connected_device_name
        .lock()
        .ok()
        .and_then(|name| name.clone())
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
pub(crate) fn set_connection_enabled(
    enabled: bool,
    state: tauri::State<'_, AppState>,
) -> Result<String, String> {
    let (response_tx, response_rx) = std_mpsc::channel();
    state
        .command_tx
        .send(GuiCommand::SetConnectionEnabled {
            enabled,
            response: response_tx,
        })
        .map_err(|_| "desktop GUI command loop is unavailable".to_owned())?;
    response_rx
        .recv_timeout(std::time::Duration::from_secs(5))
        .map_err(|_| "connection toggle timed out".to_owned())
        .and_then(|response| {
            if response.starts_with("OK\t") {
                Ok(local_control::decode_response_message(&response).unwrap_or(response))
            } else {
                Err(local_control::decode_response_message(&response).unwrap_or(response))
            }
        })
}

#[tauri::command]
pub(crate) fn connect_device(
    device_id: String,
    state: tauri::State<'_, AppState>,
) -> Result<String, String> {
    let device_id = Uuid::parse_str(&device_id).map_err(|_| "invalid paired device id".to_owned())?;
    let (response_tx, response_rx) = std_mpsc::channel();
    state
        .command_tx
        .send(GuiCommand::ConnectDevice {
            device_id,
            response: response_tx,
        })
        .map_err(|_| "desktop GUI command loop is unavailable".to_owned())?;
    response_rx
        .recv_timeout(std::time::Duration::from_secs(5))
        .map_err(|_| "targeted connection timed out".to_owned())
        .and_then(|response| {
            if response.starts_with("OK\t") {
                Ok(local_control::decode_response_message(&response).unwrap_or(response))
            } else {
                Err(local_control::decode_response_message(&response).unwrap_or(response))
            }
        })
}

#[tauri::command]
pub(crate) fn remove_connected_device(
    device_id: Option<String>,
    state: tauri::State<'_, AppState>,
) -> Result<String, String> {
    let device_id = device_id
        .as_deref()
        .and_then(|value| Uuid::parse_str(value).ok())
        .or_else(|| state.connected_device_id.lock().ok().and_then(|value| *value))
        .ok_or_else(|| "no paired device is available to remove".to_owned())?;
    let active_device_id = state
        .connected_device_id
        .lock()
        .ok()
        .and_then(|value| *value);
    // Only stop the lifecycle when the record being removed is the active
    // session. Removing an inactive trusted phone must not disconnect another
    // phone that is currently connected.
    if active_device_id == Some(device_id) {
        set_connection_enabled(false, state.clone())?;
    }
    if !state.core.forget_trusted_device(device_id) {
        return Err("the connected device is not in Echo's trusted-device store".to_owned());
    }
    Ok("device removed; enable the connection to pair it again".to_owned())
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

#[tauri::command]
pub(crate) fn desktop_settings(state: tauri::State<'_, AppState>) -> Result<DesktopSettings, String> {
    state
        .settings
        .lock()
        .map(|settings| settings.clone())
        .map_err(|_| "desktop settings are unavailable".to_owned())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PairedDevice {
    device_id: String,
    name: String,
    active: bool,
}

#[tauri::command]
pub(crate) fn paired_devices(state: tauri::State<'_, AppState>) -> Result<Vec<PairedDevice>, String> {
    let active_device_id = state
        .connected_device_id
        .lock()
        .map_err(|_| "connected device state is unavailable".to_owned())?
        .as_ref()
        .map(ToString::to_string);
    let connected_name = state
        .connected_device_name
        .lock()
        .map_err(|_| "connected device name is unavailable".to_owned())?
        .clone();

    let mut devices = Vec::new();
    for (device_id, stored_name) in state.core.trusted_devices() {
        let device_id = device_id.to_string();
        let active = active_device_id.as_deref() == Some(device_id.as_str());
        let name = if active {
            connected_name.clone().unwrap_or(stored_name)
        } else {
            stored_name
        };
        let name = if name.trim().is_empty() {
            "Echo Phone".to_owned()
        } else {
            name
        };
        let device = PairedDevice {
            device_id,
            name,
            active,
        };

        devices.push(device);
    }

    devices.sort_by_key(|device| !device.active);
    Ok(devices)
}

#[tauri::command]
pub(crate) fn update_desktop_settings(
    mut settings: DesktopSettings,
    state: tauri::State<'_, AppState>,
) -> Result<DesktopSettings, String> {
    if !matches!(settings.theme.as_str(), "Dark" | "Light" | "System") {
        return Err("unknown app theme".to_owned());
    }
    if !matches!(
        settings.notification_sound.as_str(),
        "Windows Default / Subdued Chime" | "Soft Echo Pulse" | "Minimalist Click" | "None (Mute)"
    ) {
        return Err("unknown notification sound".to_owned());
    }
    settings.received_files_location = settings
        .received_files_location
        .as_deref()
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .map(ToOwned::to_owned);
    configure_startup(settings.launch_on_startup)?;
    persist_desktop_settings(&settings)?;
    transport::manager::set_receive_directory(
        settings
            .received_files_location
            .as_deref()
            .map(std::path::PathBuf::from),
    );
    *state
        .settings
        .lock()
        .map_err(|_| "desktop settings are unavailable".to_owned())? = settings.clone();
    state
        .cli_control_enabled
        .store(settings.cli_control_enabled, Ordering::Relaxed);
    tracing::info!(?settings, "desktop settings updated");
    Ok(settings)
}

fn configure_startup(enabled: bool) -> Result<(), String> {
    let result = if enabled {
        let executable = std::env::current_exe().map_err(|error| error.to_string())?;
        let command = format!("\"{}\"", executable.display());
        windows_hidden_command("reg")
            .args([
                "add",
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                "/v",
                "Echo",
                "/t",
                "REG_SZ",
                "/d",
                &command,
                "/f",
            ])
            .status()
    } else {
        windows_hidden_command("reg")
            .args([
                "delete",
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                "/v",
                "Echo",
                "/f",
            ])
            .status()
    }
    .map_err(|error| format!("Windows startup registration failed: {error}"))?;
    if result.success() || !enabled {
        Ok(())
    } else {
        Err("Windows startup registration was rejected".to_owned())
    }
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
