//! Echo "phone role" — the passive side of a connection.
//!
//! Both the desktop's `--simulate-phone` mode and the Android device run this
//! exact same code (Milestone 9): answer UDP discovery with a `DeviceInfo`
//! reply, accept the manager-initiated TCP connection, and run the Hello/Pong
//! side of the handshake plus the heartbeat. A single implementation keeps the
//! desktop simulator and the real device from drifting apart.

use crate::keys;
use crate::pairing_mode::PairingMode;
use crate::trust::{self, PairingContext, PairingOutcome};
use crate::{Connection, Event, IdentityStore, DISCOVERY_PORT, FILE_TRANSFER_PORT, TCP_PORT};
use protocol::{
    Capabilities, Packet, Platform, MAX_CHUNK_SIZE, MAX_THUMBNAIL_SIZE, PROTOCOL_VERSION,
};
use rustls::ServerConfig;
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::Cursor;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::sync::{broadcast, mpsc, Notify};

/// Controls whether heartbeats are mirrored to the platform UI sink via
/// `report(...)`. Off by default because heartbeats fire every few seconds and
/// would otherwise flood the on-screen dev log, pushing the one-shot discovery
/// and connect lines off the screen. Logcat always shows them (via `tracing`);
/// this only gates the *on-screen* copy. `None` today; both platforms can flip
/// it through a UI toggle (e.g. the Android dev build's "Log heartbeats" box).
pub static HEARTBEAT_VISIBLE: AtomicBool = AtomicBool::new(false);

/// Turn on-screen heartbeat reporting on or off (see [`HEARTBEAT_VISIBLE`]).
pub fn set_heartbeat_visible(on: bool) {
    HEARTBEAT_VISIBLE.store(on, Ordering::Relaxed);
}

/// Optional hook to report lifecycle milestones (running/connected/stopped) to
/// a platform UI (e.g. the Android service's notification). `None` logs only.
pub type StatusSink = Arc<dyn Fn(&str) + Send + Sync>;
pub type ThumbnailProvider = Arc<dyn Fn(&str, u32) -> std::io::Result<Vec<u8>> + Send + Sync>;

#[derive(Debug, Clone)]
pub struct NotificationEvent {
    pub id: String,
    pub package_name: String,
    pub app_name: String,
    pub title: String,
    pub body: String,
    pub timestamp_unix: u64,
    pub app_icon_base64: Option<String>,
    pub can_reply: bool,
    pub actions: Vec<protocol::NotificationAction>,
    pub dismissed: bool,
}

#[derive(Debug, Clone)]
pub enum DeviceLiveEvent {
    Telemetry(protocol::DeviceTelemetry),
    ClipboardText(String),
    RequestComputerTelemetry,
    ActionRequest(protocol::QuickActionType),
}

pub struct ProductivityProvider {
    pub sms_threads:
        Arc<dyn Fn(u64) -> Result<Vec<protocol::SmsThreadSummary>, String> + Send + Sync>,
    pub sms_messages:
        Arc<dyn Fn(String, u64) -> Result<Vec<protocol::SmsMessage>, String> + Send + Sync>,
    pub sms_subscriptions:
        Arc<dyn Fn() -> Result<Vec<protocol::SmsSubscription>, String> + Send + Sync>,
    pub send_sms: Arc<dyn Fn(String, String, Option<i32>) -> Result<(), String> + Send + Sync>,
    pub call_log: Arc<dyn Fn(u64) -> Result<Vec<protocol::CallLogEntry>, String> + Send + Sync>,
    pub device_telemetry: Arc<dyn Fn() -> Result<protocol::DeviceTelemetry, String> + Send + Sync>,
    pub quick_action:
        Arc<dyn Fn(protocol::QuickActionType) -> Result<String, String> + Send + Sync>,
    pub set_clipboard_text: Arc<dyn Fn(String) -> Result<(), String> + Send + Sync>,
    pub device_events: Option<broadcast::Sender<DeviceLiveEvent>>,
    pub notification_events: Option<broadcast::Sender<NotificationEvent>>,
    pub notification_snapshot: Option<
        Arc<dyn Fn() -> Result<Vec<protocol::NotificationPostedData>, String> + Send + Sync>,
    >,
    pub notification_action: Option<
        Arc<dyn Fn(String, protocol::NotificationActionType) -> Result<(), String> + Send + Sync>,
    >,
    pub show_phone_notification:
        Option<Arc<dyn Fn(String, String, String, String) -> Result<(), String> + Send + Sync>>,
}

struct IncomingTransfer {
    final_path: PathBuf,
    temp_path: PathBuf,
    file: File,
    next_sequence: u32,
    bytes_done: u64,
    bytes_total: u64,
}

struct OutgoingTransfer {
    transfer_id: uuid::Uuid,
    file: File,
    bytes_total: u64,
    next_sequence: u32,
    acked_sequence: u32,
    accepted: bool,
    complete_sent: bool,
    paused: bool,
}

fn cleanup_incoming_transfer(transfer: IncomingTransfer) {
    drop(transfer.file);
    let _ = std::fs::remove_file(&transfer.temp_path);
    #[cfg(unix)]
    let _ = std::fs::remove_file(&transfer.final_path);
}

fn report(status: &Option<StatusSink>, msg: &str) {
    if let Some(f) = status {
        f(msg);
    }
}

fn directory_entries(path: &str) -> std::io::Result<Vec<protocol::DirEntry>> {
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(path)? {
        let entry = entry?;
        let metadata = entry.metadata()?;
        let modified_unix = metadata
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        entries.push(protocol::DirEntry {
            name: entry.file_name().to_string_lossy().into_owned(),
            is_dir: metadata.is_dir(),
            size_bytes: metadata.len(),
            modified_unix,
        });
    }
    entries.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Ok(entries)
}

fn collision_free_path(directory: &std::path::Path, name: &str) -> PathBuf {
    let source = PathBuf::from(name);
    let stem = source
        .file_stem()
        .map(|value| value.to_string_lossy().into_owned())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "received".to_owned());
    let extension = source
        .extension()
        .map(|value| format!(".{}", value.to_string_lossy()))
        .unwrap_or_default();

    let candidate = directory.join(name);
    if !candidate.exists() && !candidate.with_extension("echo-part").exists() {
        return candidate;
    }
    for index in 1..=10_000 {
        let candidate = directory.join(format!("{stem} ({index}){extension}"));
        if !candidate.exists() && !candidate.with_extension("echo-part").exists() {
            return candidate;
        }
    }
    directory.join(format!("{stem} ({}){extension}", uuid::Uuid::new_v4()))
}

fn incoming_transfer_paths(path: &str) -> std::io::Result<(PathBuf, PathBuf)> {
    let configured_base = std::env::var_os("ECHO_PHONE_RECEIVE_DIR").map(PathBuf::from);
    let base = configured_base.clone().unwrap_or_else(default_receive_dir);
    let remote = PathBuf::from(path);
    let name = remote
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "received.bin".to_string());
    let final_dir = if configured_base.is_some() {
        base
    } else if path.starts_with("/storage/emulated/0/") {
        let relative_parent = remote
            .parent()
            .and_then(|parent| parent.strip_prefix("/storage/emulated/0").ok())
            .unwrap_or_else(|| std::path::Path::new(""));
        if base == PathBuf::from("/storage/emulated/0/Download") {
            remote.parent().unwrap_or(&base).to_path_buf()
        } else {
            base.join(relative_parent)
        }
    } else {
        base
    };
    std::fs::create_dir_all(&final_dir)?;
    let final_path = collision_free_path(&final_dir, &name);
    let temp_path = final_path.with_extension("echo-part");
    Ok((final_path, temp_path))
}

fn pump_outgoing(conn: &Connection, transfer: &mut OutgoingTransfer) -> Result<(), String> {
    if !transfer.accepted || transfer.complete_sent || transfer.paused {
        return Ok(());
    }
    let total = transfer.bytes_total.div_ceil(MAX_CHUNK_SIZE as u64) as u32;
    while transfer.next_sequence < total
        && transfer
            .next_sequence
            .saturating_sub(transfer.acked_sequence)
            < 8
    {
        let start = transfer.next_sequence as usize * MAX_CHUNK_SIZE;
        let remaining = transfer.bytes_total.saturating_sub(start as u64) as usize;
        let chunk_len = remaining.min(MAX_CHUNK_SIZE);
        let mut data = vec![0u8; chunk_len];
        transfer
            .file
            .seek(SeekFrom::Start(start as u64))
            .and_then(|_| transfer.file.read_exact(&mut data))
            .map_err(|error| format!("phone could not read file chunk: {error}"))?;
        conn.send(Packet::FileChunk {
            transfer_id: transfer.transfer_id,
            sequence: transfer.next_sequence,
            data,
        })
        .map_err(|_| "phone could not send file chunk".to_owned())?;
        transfer.next_sequence += 1;
    }
    if transfer.acked_sequence == total && !transfer.complete_sent {
        conn.send(Packet::FileComplete {
            transfer_id: transfer.transfer_id,
        })
        .map_err(|_| "phone could not complete file transfer".to_owned())?;
        transfer.complete_sent = true;
    }
    Ok(())
}

fn default_receive_dir() -> PathBuf {
    let android_download = PathBuf::from("/storage/emulated/0/Download");
    if android_download.is_dir() {
        android_download
    } else {
        PathBuf::from("echo_phone_received")
    }
}

fn thumbnail_jpeg(path: &str, max_dimension: u32) -> std::io::Result<Vec<u8>> {
    let max_dimension = max_dimension.max(1);
    let image = image::open(path)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()))?;
    let thumbnail = image.thumbnail(max_dimension, max_dimension);
    let mut out = Cursor::new(Vec::new());
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 75);
    encoder
        .encode_image(&thumbnail)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()))?;
    let bytes = out.into_inner();
    if bytes.len() > MAX_THUMBNAIL_SIZE {
        Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!(
                "thumbnail is {} bytes, over {} byte limit",
                bytes.len(),
                MAX_THUMBNAIL_SIZE
            ),
        ))
    } else {
        Ok(bytes)
    }
}

fn is_video_path(path: &str) -> bool {
    matches!(
        std::path::Path::new(path)
            .extension()
            .and_then(|extension| extension.to_str())
            .map(|extension| extension.to_ascii_lowercase())
            .as_deref(),
        Some("3gp" | "avi" | "m4v" | "mkv" | "mov" | "mp4" | "webm")
    )
}

/// Build the `DeviceInfo` advertisement a phone replies to discovery with.
pub fn device_info(identity: &dyn IdentityStore, name: &str) -> Packet {
    Packet::DeviceInfo {
        device_id: identity.get_or_create_device_id(),
        name: name.to_string(),
        platform: Platform::Android,
        protocol_version: PROTOCOL_VERSION,
        tcp_port: TCP_PORT,
        capabilities: Capabilities::CLIPBOARD
            | Capabilities::NOTIFICATIONS
            | Capabilities::SMS
            | Capabilities::CALL_LOG
            | Capabilities::AUDIO_CONTROL,
    }
}

/// Run the phone role: answer discovery and serve manager-initiated TCP
/// connections until `shutdown` fires.
///
/// `tls` is the mutual-TLS server configuration (Milestone 12) — every accepted
/// TCP stream is wrapped in TLS (via `TlsAcceptor`) before any Echo framing
/// bytes are read or written.
pub async fn run_phone(
    identity: &dyn IdentityStore,
    name: &str,
    tls: Arc<ServerConfig>,
    shutdown: mpsc::UnboundedReceiver<()>,
    status: Option<StatusSink>,
    pairing: PairingContext,
    pairing_mode: Arc<PairingMode>,
) {
    run_phone_with_thumbnail_provider(
        identity,
        name,
        tls,
        shutdown,
        status,
        pairing,
        pairing_mode,
        None,
        None,
        None,
    )
    .await;
}

pub async fn run_phone_with_thumbnail_provider(
    identity: &dyn IdentityStore,
    name: &str,
    tls: Arc<ServerConfig>,
    shutdown: mpsc::UnboundedReceiver<()>,
    status: Option<StatusSink>,
    pairing: PairingContext,
    pairing_mode: Arc<PairingMode>,
    thumbnail_provider: Option<ThumbnailProvider>,
    share_requests: Option<Arc<tokio::sync::Mutex<mpsc::UnboundedReceiver<String>>>>,
    peer_disconnect: Option<Arc<Notify>>,
) {
    run_phone_with_providers(
        identity,
        name,
        tls,
        shutdown,
        status,
        pairing,
        pairing_mode,
        thumbnail_provider,
        None,
        share_requests,
        peer_disconnect,
    )
    .await;
}

pub async fn run_phone_with_providers(
    identity: &dyn IdentityStore,
    name: &str,
    tls: Arc<ServerConfig>,
    mut shutdown: mpsc::UnboundedReceiver<()>,
    status: Option<StatusSink>,
    pairing: PairingContext,
    pairing_mode: Arc<PairingMode>,
    thumbnail_provider: Option<ThumbnailProvider>,
    productivity_provider: Option<Arc<ProductivityProvider>>,
    share_requests: Option<Arc<tokio::sync::Mutex<mpsc::UnboundedReceiver<String>>>>,
    peer_disconnect: Option<Arc<Notify>>,
) {
    let udp = match tokio::net::UdpSocket::bind(("0.0.0.0", DISCOVERY_PORT)).await {
        Ok(s) => s,
        Err(e) => {
            tracing::error!(error = %e, "failed to bind discovery port; phone role cannot start");
            return;
        }
    };
    if let Err(e) = udp.set_broadcast(true) {
        tracing::error!(error = %e, "failed to enable broadcast on phone discovery socket");
        return;
    }
    let tcp_listener = match tokio::net::TcpListener::bind(("0.0.0.0", TCP_PORT)).await {
        Ok(l) => l,
        Err(e) => {
            tracing::error!(error = %e, "failed to bind TCP port; phone role cannot start");
            return;
        }
    };
    let transfer_listener = match tokio::net::TcpListener::bind(("0.0.0.0", FILE_TRANSFER_PORT))
        .await
    {
        Ok(listener) => listener,
        Err(error) => {
            tracing::error!(error = %error, "failed to bind file transfer port; phone role cannot start");
            return;
        }
    };
    let stop = Arc::new(Notify::new());
    let stop_signal = stop.clone();
    tokio::spawn(async move {
        let _ = shutdown.recv().await;
        stop_signal.notify_waiters();
    });
    let info = device_info(identity, name);
    report(
        &status,
        &format!("ready (udp {}, tcp {})", DISCOVERY_PORT, TCP_PORT),
    );
    tracing::info!(
        "phone role ready (discovery udp {DISCOVERY_PORT}, tcp {TCP_PORT}); awaiting requests"
    );

    let mut buf = vec![0u8; 1024];
    loop {
        tokio::select! {
            _ = stop.notified() => {
                tracing::info!("phone role shutting down");
                report(&status, "stopped");
                break;
            }
            res = udp.recv_from(&mut buf) => {
                let (n, requester) = match res {
                    Ok(x) => x,
                    Err(e) => {
                        tracing::warn!(error = %e, "udp recv failed");
                        continue;
                    }
                };
                if let Some(requester_fp) = crate::discovery::parse_request(&buf[..n]) {
                    // Milestone 16: gate the reply on the requester's advertised
                    // cert fingerprint. Trusted peers are always answered (the
                    // living-room path). Untrusted peers are answered only while
                    // the pairing window is open; otherwise they are dropped with
                    // a debug log and no reply at all.
                    if pairing.is_trusted(&requester_fp) {
                        tracing::info!(%requester, "discovery request from trusted device; replying");
                        reply_to_discovery(&udp, requester, &info, &status).await;
                    } else if pairing_mode.is_open() {
                        tracing::info!(
                            %requester,
                            "discovery request from untrusted device (pairing mode open); replying"
                        );
                        reply_to_discovery(&udp, requester, &info, &status).await;
                    } else {
                        tracing::debug!(
                            fingerprint = %crate::keys::fingerprint_hex(&requester_fp),
                            "discovery probe from untrusted device ignored (pairing mode closed)"
                        );
                    }
                }
            }
            res = tcp_listener.accept() => {
                if let Ok((stream, peer)) = res {
                    tokio::spawn(accept_phone_connection(
                        stream,
                        peer,
                        true,
                        tls.clone(),
                        stop.clone(),
                        peer_disconnect.clone(),
                        status.clone(),
                        pairing.clone(),
                        pairing_mode.clone(),
                        thumbnail_provider.clone(),
                        productivity_provider.clone(),
                        // ShareFileRequest is a control-plane trigger. Keep
                        // its queue on the control channel so the bulk
                        // transfer reader cannot consume and drop it.
                        None,
                    ));
                }
            }
            res = transfer_listener.accept() => {
                if let Ok((stream, peer)) = res {
                    tokio::spawn(accept_phone_connection(
                        stream,
                        peer,
                        false,
                        tls.clone(),
                        stop.clone(),
                        peer_disconnect.clone(),
                        status.clone(),
                        pairing.clone(),
                        pairing_mode.clone(),
                        thumbnail_provider.clone(),
                        productivity_provider.clone(),
                        share_requests.clone(),
                    ));
                }
            }
        }
    }
}

mod connection {
    include!("connection.rs");
}

use connection::*;
#[cfg(test)]
#[path = "tests/phone.rs"]
mod tests;
