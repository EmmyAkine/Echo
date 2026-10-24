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
                        status.clone(),
                        pairing.clone(),
                        pairing_mode.clone(),
                        thumbnail_provider.clone(),
                        productivity_provider.clone(),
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
                        status.clone(),
                        pairing.clone(),
                        pairing_mode.clone(),
                        thumbnail_provider.clone(),
                        productivity_provider.clone(),
                    ));
                }
            }
        }
    }
}

async fn accept_phone_connection(
    stream: tokio::net::TcpStream,
    peer: std::net::SocketAddr,
    is_control: bool,
    tls: Arc<ServerConfig>,
    stop: Arc<Notify>,
    status: Option<StatusSink>,
    pairing: PairingContext,
    pairing_mode: Arc<PairingMode>,
    thumbnail_provider: Option<ThumbnailProvider>,
    productivity_provider: Option<Arc<ProductivityProvider>>,
) {
    tracing::info!(%peer, "accepted TCP connection");
    let acceptor = tokio_rustls::TlsAcceptor::from(tls);
    let tls_stream = match acceptor.accept(stream).await {
        Ok(stream) => stream,
        Err(error) => {
            tracing::warn!(error = %error, %peer, "TLS accept/handshake failed");
            return;
        }
    };
    tracing::info!(%peer, "TLS handshake complete");
    let unified = tokio_rustls::TlsStream::Server(tls_stream);
    handle_phone_connection(
        unified,
        is_control,
        stop,
        &status,
        &pairing,
        pairing_mode,
        thumbnail_provider,
        productivity_provider,
    )
    .await;
}

/// Serve one manager-initiated TLS connection from the phone side: run the M13
/// trust gate on the peer's cert fingerprint, then send `Hello`, reply `Pong`
/// to heartbeats, and send a clean `Goodbye` on shutdown.
///
/// `stream` is already TLS-wrapped (`TlsStream<TcpStream>`) by the caller —
/// the framing/message code never sees plaintext.
async fn handle_phone_connection(
    stream: tokio_rustls::TlsStream<tokio::net::TcpStream>,
    is_control: bool,
    stop: Arc<Notify>,
    status: &Option<StatusSink>,
    pairing: &PairingContext,
    pairing_mode: Arc<PairingMode>,
    thumbnail_provider: Option<ThumbnailProvider>,
    productivity_provider: Option<Arc<ProductivityProvider>>,
) {
    // Milestone 13: before any `Hello`, get the peer's cert fingerprint from
    // the completed TLS session and check the trust store. The phone side
    // surfaces the pairing prompt through the status sink (the on-screen dev
    // log / Android EchoStatusListener); the app layer answers via the shared
    // PairingControl.
    let Some(peer_fp) = stream
        .get_ref()
        .1
        .peer_certificates()
        .and_then(|certs| certs.first())
        .map(|der| keys::cert_fingerprint(der.as_ref()))
    else {
        tracing::warn!("peer presented no certificate; cannot establish trust; closing connection");
        return;
    };

    if !pairing.is_trusted(&peer_fp) {
        // Milestone 16: the pairing prompt must only ever appear while the
        // pairing window is open. If it is closed, a stranger who completed a
        // TLS handshake (e.g. connected straight to the TCP port, bypassing
        // discovery) gets the same treatment as one whose probe was ignored:
        // torn down with no human prompt at all.
        if !pairing_mode.is_open() {
            report(
                status,
                &format!(
                    "UNTRUSTED_REJECTED fingerprint={}",
                    keys::fingerprint_hex(&peer_fp)
                ),
            );
            tracing::warn!(
                fingerprint = %keys::fingerprint_hex(&peer_fp),
                "untrusted peer connected while pairing mode closed; tearing down without prompting"
            );
            return;
        }

        let code = trust::pairing_code(&pairing.local_fp, &peer_fp);
        tracing::warn!(
            code = %code,
            fingerprint = %keys::fingerprint_hex(&peer_fp),
            "peer not trusted; pairing required"
        );
        report(
            status,
            &format!(
                "PAIRING_REQUIRED code={code} peer_fingerprint={}",
                keys::fingerprint_hex(&peer_fp)
            ),
        );
        match trust::await_pairing(pairing, &peer_fp, None, "Unknown device").await {
            PairingOutcome::Confirmed => {
                report(status, "PAIRING_CONFIRMED");
                tracing::info!(
                    fingerprint = %keys::fingerprint_hex(&peer_fp),
                    "pairing confirmed; sending Hello"
                );
            }
            PairingOutcome::Rejected => {
                report(status, "PAIRING_REJECTED");
                tracing::warn!(
                    fingerprint = %keys::fingerprint_hex(&peer_fp),
                    "pairing rejected; closing connection (no retry)"
                );
                return;
            }
            PairingOutcome::TimedOut => {
                report(status, "PAIRING_TIMEOUT");
                tracing::warn!(
                    fingerprint = %keys::fingerprint_hex(&peer_fp),
                    "pairing timed out after 60s; closing connection (no retry)"
                );
                return;
            }
        }
    }

    // Guard: we send `Hello` only if the peer is already trusted, or a fresh
    // `PairingConfirmed` just trusted it in this same attempt. The phone role
    // gates purely on fingerprint (it hasn't seen the peer's `DeviceInfo` yet,
    // so identical `device_id` / different-key detection happens on the manager
    // side which discovers the peer's UUID before pairing).
    debug_assert!(
        pairing.is_trusted(&peer_fp),
        "no path to Hello without a trusted peer"
    );

    let conn = match Connection::from_stream(stream).await {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!(error = %e, "failed to spawn Connection");
            return;
        }
    };
    let mut events = conn.subscribe();
    let sender = conn.outgoing_sender();
    let mut incoming: HashMap<uuid::Uuid, IncomingTransfer> = HashMap::new();
    let mut outgoing: HashMap<uuid::Uuid, OutgoingTransfer> = HashMap::new();
    let mut notification_events = is_control
        .then(|| {
            productivity_provider
                .as_ref()
                .and_then(|provider| provider.notification_events.as_ref())
                .map(broadcast::Sender::subscribe)
        })
        .flatten();
    let mut device_events = is_control
        .then(|| {
            productivity_provider
                .as_ref()
                .and_then(|provider| provider.device_events.as_ref())
                .map(broadcast::Sender::subscribe)
        })
        .flatten();
    tracing::debug!(
        is_control,
        subscribed = notification_events.is_some(),
        "phone connection notification subscription initialized"
    );
    let _ = conn.send(Packet::Hello);
    tracing::info!("sent Hello; awaiting manager handshake and heartbeats");

    loop {
        tokio::select! {
            _ = stop.notified() => {
                tracing::info!("clean shutdown requested; sending Goodbye");
                let _ = conn.send(Packet::Goodbye);
                return;
            }
            res = events.recv() => match res {
                Ok(Event::Connected { device_id }) => {
                    tracing::info!(%device_id, "manager handshake complete");
                    report(status, &format!("connected to {}", device_id));
                }
                Ok(Event::PingReceived) => {
                    tracing::info!("received Ping; replying Pong");
                    let _ = conn.send(Packet::Pong);
                    if HEARTBEAT_VISIBLE.load(Ordering::Relaxed) {
                        report(status, "heartbeat: Ping received -> Pong sent");
                    }
                }
                Ok(Event::PongReceived) => {
                    tracing::info!("received Pong");
                    if HEARTBEAT_VISIBLE.load(Ordering::Relaxed) {
                        report(status, "heartbeat: Pong received");
                    }
                }
                Ok(Event::ListDirectoryRequested { path }) => {
                    let sender = sender.clone();
                    tokio::task::spawn_blocking(move || {
                        let packet = match directory_entries(&path) {
                            Ok(entries) => Packet::DirectoryListing { path, entries },
                            Err(e) => Packet::Error {
                                message: format!("list directory failed for {path}: {e}"),
                            },
                        };
                        let _ = sender.send(packet);
                    });
                }
                Ok(Event::ThumbnailRequested {
                    path,
                    max_dimension,
                }) => {
                    let sender = sender.clone();
                    let thumbnail_provider = thumbnail_provider.clone();
                    tokio::task::spawn_blocking(move || {
                        let thumbnail = is_video_path(&path)
                            .then(|| thumbnail_provider.as_ref().map(|provider| provider(&path, max_dimension)))
                            .flatten();
                        let result = match thumbnail {
                            Some(result) => result,
                            None => thumbnail_jpeg(&path, max_dimension),
                        };
                        let packet = match result {
                            Ok(jpeg_bytes) => Packet::ThumbnailData { path, jpeg_bytes },
                            Err(e) => Packet::Error {
                                message: format!("thumbnail failed for {path}: {e}"),
                            },
                        };
                        let _ = sender.send(packet);
                    });
                }
                Ok(Event::FileRequestReceived { transfer_id, path }) => {
                    match std::fs::File::open(&path).and_then(|file| {
                        file.metadata().and_then(|metadata| {
                            if metadata.is_file() {
                                Ok((file, metadata.len()))
                            } else {
                                Err(std::io::Error::new(
                                    std::io::ErrorKind::IsADirectory,
                                    "remote path is not a file",
                                ))
                            }
                        })
                    }) {
                        Ok((file, size_bytes)) => {
                            let offer_path = path.clone();
                            outgoing.insert(
                                transfer_id,
                                OutgoingTransfer {
                                    transfer_id,
                                    file,
                                    bytes_total: size_bytes,
                                    next_sequence: 0,
                                    acked_sequence: 0,
                                    accepted: false,
                                    complete_sent: false,
                                    paused: false,
                                },
                            );
                            if conn
                                .send(Packet::FileOffer {
                                    transfer_id,
                                    path: offer_path,
                                    size_bytes,
                                })
                                .is_err()
                            {
                                outgoing.remove(&transfer_id);
                            }
                        }
                        Err(error) => {
                            let _ = conn.send(Packet::FileReject {
                                transfer_id,
                                reason: format!("pull failed for {path}: {error}"),
                            });
                        }
                    }
                }
                Ok(Event::FileAcceptReceived { transfer_id }) => {
                    if let Some(transfer) = outgoing.get_mut(&transfer_id) {
                        transfer.accepted = true;
                        if let Err(reason) = pump_outgoing(&conn, transfer) {
                            let _ = conn.send(Packet::FileCancel { transfer_id, reason: reason.to_string() });
                            outgoing.remove(&transfer_id);
                        }
                    }
                }
                Ok(Event::FileChunkAckReceived { transfer_id, sequence }) => {
                    if let Some(transfer) = outgoing.get_mut(&transfer_id) {
                        transfer.acked_sequence = transfer.acked_sequence.max(sequence + 1);
                        if let Err(reason) = pump_outgoing(&conn, transfer) {
                            let _ = conn.send(Packet::FileCancel { transfer_id, reason: reason.to_string() });
                            outgoing.remove(&transfer_id);
                        } else if transfer.complete_sent {
                            outgoing.remove(&transfer_id);
                        }
                    }
                }
                Ok(Event::FilePauseReceived { transfer_id }) => {
                    if let Some(transfer) = outgoing.get_mut(&transfer_id) {
                        transfer.paused = true;
                    }
                }
                Ok(Event::FileResumeReceived { transfer_id }) => {
                    if let Some(transfer) = outgoing.get_mut(&transfer_id) {
                        transfer.paused = false;
                        if let Err(reason) = pump_outgoing(&conn, transfer) {
                            let _ = conn.send(Packet::FileCancel { transfer_id, reason });
                            outgoing.remove(&transfer_id);
                        }
                    }
                }
                Ok(Event::NotificationDismissed { id }) => {
                    report(status, &format!("NOTIFICATION_DISMISSED {id}"));
                }
                Ok(Event::NotificationSyncRequested)
                => {
                    if !is_control {
                        let _ = conn.send(Packet::Error {
                            message: "notification sync is only available on the control connection".to_owned(),
                        });
                        continue;
                    }
                    let notifications = productivity_provider
                        .as_ref()
                        .and_then(|provider| provider.notification_snapshot.as_ref())
                        .and_then(|snapshot| snapshot().ok())
                        .unwrap_or_default();
                    tracing::info!(count = notifications.len(), "notification sync requested; sending snapshot");
                    let _ = conn.send(Packet::NotificationSyncResponse { notifications });
                }
                Ok(Event::NotificationActionRequested { id, action_type }) => {
                    if !is_control {
                        let _ = conn.send(Packet::Error {
                            message: "notification actions are only available on the control connection".to_owned(),
                        });
                        continue;
                    }
                    let result = productivity_provider
                        .as_ref()
                        .and_then(|provider| provider.notification_action.as_ref())
                        .ok_or_else(|| "notification action provider is unavailable".to_owned())
                        .and_then(|action| action(id, action_type));
                    if let Err(message) = result {
                        let _ = conn.send(Packet::Error { message });
                    }
                }
                Ok(Event::NotificationSyncResponse { .. }) => {}
                Ok(Event::SmsThreadsRequested) => {
                    tracing::info!("SMS threads request received on phone");
                    let threads = match productivity_provider.as_ref() {
                        Some(provider) => match (provider.sms_threads)(0) {
                            Ok(threads) => {
                                tracing::info!(count = threads.len(), "SMS threads query succeeded");
                                threads
                            }
                            Err(error) => {
                                tracing::warn!(%error, "SMS threads query failed");
                                Vec::new()
                            }
                        },
                        None => {
                            tracing::warn!("SMS threads provider is unavailable");
                            Vec::new()
                        }
                    };
                    let _ = conn.send(Packet::SmsThreadList {
                        threads: threads.clone(),
                    });
                    tracing::info!(count = threads.len(), "SMS threads response sent");
                    report(status, "SMS_THREADS_REQUESTED");
                }
                Ok(Event::SmsMessagesRequested { thread_id }) => {
                    tracing::info!(%thread_id, "SMS messages request received on phone");
                    let messages = match productivity_provider.as_ref() {
                        Some(provider) => match (provider.sms_messages)(thread_id.clone(), 0) {
                            Ok(messages) => {
                                tracing::info!(%thread_id, count = messages.len(), "SMS messages query succeeded");
                                messages
                            }
                            Err(error) => {
                                tracing::warn!(%thread_id, %error, "SMS messages query failed");
                                Vec::new()
                            }
                        },
                        None => {
                            tracing::warn!(%thread_id, "SMS messages provider is unavailable");
                            Vec::new()
                        }
                    };
                    let _ = conn.send(Packet::SmsMessages {
                        thread_id: thread_id.clone(),
                        messages: messages.clone(),
                    });
                    tracing::info!(%thread_id, count = messages.len(), "SMS messages response sent");
                    report(status, &format!("SMS_MESSAGES_REQUESTED {thread_id}"));
                }
                Ok(Event::SendSmsRequested { to, body }) => {
                    tracing::info!(%to, bytes = body.len(), "SMS send request received on phone");
                    let result = productivity_provider
                        .as_ref()
                        .ok_or_else(|| "SMS send provider is unavailable".to_owned())
                        .and_then(|provider| (provider.send_sms)(to.clone(), body, None));
                    match result {
                        Ok(()) => {
                            tracing::info!(%to, "SMS queued through Android");
                            report(status, &format!("SMS_SEND_QUEUED {to}"));
                        }
                        Err(error) => {
                            tracing::warn!(%to, %error, "SMS send failed");
                            let _ = conn.send(Packet::Error {
                                message: format!("send SMS failed for {to}: {error}"),
                            });
                        }
                    }
                }
                Ok(Event::SmsSubscriptionsRequested) => {
                    let subscriptions = match productivity_provider.as_ref() {
                        Some(provider) => match (provider.sms_subscriptions)() {
                            Ok(subscriptions) => subscriptions,
                            Err(error) => {
                                tracing::warn!(%error, "SMS subscription query failed");
                                let _ = conn.send(Packet::Error {
                                    message: format!("SMS subscription query failed: {error}"),
                                });
                                Vec::new()
                            }
                        },
                        None => Vec::new(),
                    };
                    let _ = conn.send(Packet::SmsSubscriptions {
                        subscriptions: subscriptions.clone(),
                    });
                    tracing::info!(count = subscriptions.len(), "SMS subscriptions sent");
                }
                Ok(Event::SendSmsViaSubscriptionRequested {
                    to,
                    body,
                    subscription_id,
                }) => {
                    let result = productivity_provider
                        .as_ref()
                        .ok_or_else(|| "SMS send provider is unavailable".to_owned())
                        .and_then(|provider| {
                            (provider.send_sms)(to.clone(), body, subscription_id)
                        });
                    match result {
                        Ok(()) => tracing::info!(%to, ?subscription_id, "SMS queued through Android"),
                        Err(error) => {
                            tracing::warn!(%to, ?subscription_id, %error, "SMS send failed");
                            let _ = conn.send(Packet::Error {
                                message: format!("send SMS failed for {to}: {error}"),
                            });
                        }
                    }
                }
                Ok(Event::CallLogRequested) => {
                    tracing::info!("Call log request received on phone");
                    let entries = match productivity_provider.as_ref() {
                        Some(provider) => match (provider.call_log)(0) {
                            Ok(entries) => {
                                tracing::info!(count = entries.len(), "Call log query succeeded");
                                entries
                            }
                            Err(error) => {
                                tracing::warn!(%error, "Call log query failed");
                                Vec::new()
                            }
                        },
                        None => {
                            tracing::warn!("Call log provider is unavailable");
                            Vec::new()
                        }
                    };
                    let _ = conn.send(Packet::CallLogEntries {
                        entries: entries.clone(),
                    });
                    tracing::info!(count = entries.len(), "Call log response sent");
                    report(status, "CALL_LOG_REQUESTED");
                }
                Ok(Event::SmsThreadsSyncRequested {
                    since_timestamp_unix,
                }) => {
                    tracing::info!(since_timestamp_unix, "SMS thread delta requested on phone");
                    let threads = match productivity_provider.as_ref() {
                        Some(provider) => match (provider.sms_threads)(since_timestamp_unix) {
                            Ok(threads) => threads,
                            Err(error) => {
                                tracing::warn!(%error, "SMS thread delta query failed");
                                let _ = conn.send(Packet::Error {
                                    message: format!("SMS thread sync failed: {error}"),
                                });
                                Vec::new()
                            }
                        },
                        None => {
                            let message = "SMS threads provider is unavailable".to_owned();
                            tracing::warn!(%message);
                            let _ = conn.send(Packet::Error { message });
                            Vec::new()
                        }
                    };
                    let _ = conn.send(Packet::SmsThreadsSyncResponse {
                        threads: threads.clone(),
                    });
                    tracing::info!(
                        since_timestamp_unix,
                        count = threads.len(),
                        "SMS thread delta sent"
                    );
                }
                Ok(Event::SmsMessagesSyncRequested {
                    thread_id,
                    since_timestamp_unix,
                }) => {
                    tracing::info!(%thread_id, since_timestamp_unix, "SMS message delta requested on phone");
                    let messages = match productivity_provider.as_ref() {
                        Some(provider) => match (provider.sms_messages)(
                            thread_id.clone(),
                            since_timestamp_unix,
                        ) {
                            Ok(messages) => messages,
                            Err(error) => {
                                tracing::warn!(%thread_id, %error, "SMS message delta query failed");
                                let _ = conn.send(Packet::Error {
                                    message: format!("SMS message sync failed for {thread_id}: {error}"),
                                });
                                Vec::new()
                            }
                        },
                        None => {
                            let message = "SMS messages provider is unavailable".to_owned();
                            tracing::warn!(%message);
                            let _ = conn.send(Packet::Error { message });
                            Vec::new()
                        }
                    };
                    let _ = conn.send(Packet::SmsMessagesSyncResponse {
                        thread_id: thread_id.clone(),
                        messages: messages.clone(),
                    });
                    tracing::info!(
                        %thread_id,
                        since_timestamp_unix,
                        count = messages.len(),
                        "SMS message delta sent"
                    );
                }
                Ok(Event::CallLogSyncRequested {
                    since_timestamp_unix,
                }) => {
                    tracing::info!(since_timestamp_unix, "Call-log delta requested on phone");
                    let entries = match productivity_provider.as_ref() {
                        Some(provider) => match (provider.call_log)(since_timestamp_unix) {
                            Ok(entries) => entries,
                            Err(error) => {
                                tracing::warn!(%error, "Call-log delta query failed");
                                let _ = conn.send(Packet::Error {
                                    message: format!("call-log sync failed: {error}"),
                                });
                                Vec::new()
                            }
                        },
                        None => {
                            let message = "Call-log provider is unavailable".to_owned();
                            tracing::warn!(%message);
                            let _ = conn.send(Packet::Error { message });
                            Vec::new()
                        }
                    };
                    let _ = conn.send(Packet::CallLogSyncResponse {
                        entries: entries.clone(),
                    });
                    tracing::info!(
                        since_timestamp_unix,
                        count = entries.len(),
                        "Call-log delta sent"
                    );
                }
                Ok(Event::DeviceTelemetryRequested) => {
                    let result = productivity_provider
                        .as_ref()
                        .ok_or_else(|| "device telemetry provider is unavailable".to_owned())
                        .and_then(|provider| (provider.device_telemetry)());
                    match result {
                        Ok(telemetry) => {
                            let _ = conn.send(Packet::DeviceTelemetryUpdate { telemetry });
                        }
                        Err(message) => {
                            let _ = conn.send(Packet::Error { message });
                        }
                    }
                }
                Ok(Event::DeviceActionRequested { action }) => {
                    let result = productivity_provider
                        .as_ref()
                        .ok_or_else(|| "quick actions are unavailable".to_owned())
                        .and_then(|provider| (provider.quick_action)(action));
                    let (success, message) = match result {
                        Ok(message) => (true, message),
                        Err(message) => (false, message),
                    };
                    let _ = conn.send(Packet::DeviceActionResult {
                        action,
                        success,
                        message,
                    });
                }
                Ok(Event::ClipboardUpdateReceived {
                    content_type,
                    text,
                    image_jpeg,
                }) => {
                    tracing::info!(
                        content_type = ?content_type,
                        text_characters = text.as_ref().map(|value| value.chars().count()).unwrap_or(0),
                        "clipboard packet received on phone control connection"
                    );
                    report(
                        status,
                        &format!(
                            "clipboard: desktop packet received ({} text characters)",
                            text.as_ref().map(|value| value.chars().count()).unwrap_or(0)
                        ),
                    );
                    if matches!(content_type, protocol::ClipboardType::Text) {
                        if let Some(text) = text {
                            if let Some(provider) = productivity_provider.as_ref() {
                                if let Err(message) = (provider.set_clipboard_text)(text) {
                                    tracing::warn!(%message, "clipboard provider rejected desktop text");
                                    report(status, &format!("clipboard: Android write failed: {message}"));
                                    let _ = conn.send(Packet::Error { message });
                                } else {
                                    tracing::info!("clipboard provider wrote desktop text on phone");
                                    report(status, "clipboard: desktop text written on phone");
                                }
                            } else {
                                tracing::warn!("clipboard packet arrived without an Android provider");
                            }
                        }
                    } else {
                        report(
                            status,
                            &format!("clipboard image received ({} bytes)", image_jpeg.as_ref().map(|b| b.len()).unwrap_or(0)),
                        );
                    }
                }
                Ok(Event::MediaCommandReceived { action }) => {
                    report(status, &format!("MEDIA_COMMAND {:?}", action));
                }
                Ok(Event::FileOfferReceived {
                    transfer_id,
                    path,
                    size_bytes,
                }) => match incoming_transfer_paths(&path).and_then(|(final_path, temp_path)| {
                    #[cfg(unix)]
                    let reservation = OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&final_path);
                    #[cfg(not(unix))]
                    let reservation = Ok(());

                    reservation.and_then(|reservation| {
                        let _ = reservation;
                        match OpenOptions::new()
                            .write(true)
                            .create_new(true)
                            .open(&temp_path)
                        {
                            Ok(file) => Ok((final_path, temp_path, file)),
                            Err(error) => {
                                #[cfg(unix)]
                                let _ = std::fs::remove_file(&final_path);
                                Err(error)
                            }
                        }
                    })
                }) {
                    Ok((final_path, temp_path, file)) => {
                        tracing::info!(
                            %transfer_id,
                            ?final_path,
                            size_bytes,
                            "accepting incoming file"
                        );
                        incoming.insert(
                            transfer_id,
                            IncomingTransfer {
                                final_path,
                                temp_path,
                                file,
                                next_sequence: 0,
                                bytes_done: 0,
                                bytes_total: size_bytes,
                            },
                        );
                        let _ = conn.send(Packet::FileAccept { transfer_id });
                    }
                    Err(e) => {
                        let reason = format!("failed to prepare receive path: {e}");
                        let _ = conn.send(Packet::FileReject {
                            transfer_id,
                            reason: reason.clone(),
                        });
                        report(status, &format!("TRANSFER_FAILED {transfer_id}: {reason}"));
                    }
                },
                Ok(Event::FileChunkReceived {
                    transfer_id,
                    sequence,
                    data,
                }) => {
                    let Some(transfer) = incoming.get_mut(&transfer_id) else {
                        let _ = conn.send(Packet::FileCancel {
                            transfer_id,
                            reason: "chunk for unknown transfer".to_string(),
                        });
                        continue;
                    };
                    if sequence != transfer.next_sequence {
                        let reason = format!(
                            "unexpected sequence {sequence}, expected {}",
                            transfer.next_sequence
                        );
                        let failed = incoming.remove(&transfer_id).expect("entry exists");
                        cleanup_incoming_transfer(failed);
                        let _ = conn.send(Packet::FileCancel {
                            transfer_id,
                            reason: reason.clone(),
                        });
                        report(status, &format!("TRANSFER_FAILED {transfer_id}: {reason}"));
                        continue;
                    }
                    if let Err(e) = transfer.file.write_all(&data) {
                        let reason = format!("failed to write chunk: {e}");
                        let failed = incoming.remove(&transfer_id).expect("entry exists");
                        cleanup_incoming_transfer(failed);
                        let _ = conn.send(Packet::FileCancel {
                            transfer_id,
                            reason: reason.clone(),
                        });
                        report(status, &format!("TRANSFER_FAILED {transfer_id}: {reason}"));
                        continue;
                    }
                    transfer.next_sequence += 1;
                    transfer.bytes_done += data.len() as u64;
                    let _ = conn.send(Packet::FileChunkAck {
                        transfer_id,
                        sequence,
                    });
                    report(
                        status,
                        &format!(
                            "TRANSFER_PROGRESS {transfer_id} {}/{}",
                            transfer.bytes_done, transfer.bytes_total
                        ),
                    );
                }
                Ok(Event::FileCompleteReceived { transfer_id }) => {
                    let Some(mut transfer) = incoming.remove(&transfer_id) else {
                        continue;
                    };
                    let result = transfer
                        .file
                        .flush()
                        .and_then(|_| transfer.file.seek(SeekFrom::End(0)).map(|_| ()))
                        .and_then(|_| std::fs::rename(&transfer.temp_path, &transfer.final_path));
                    match result {
                        Ok(()) => {
                            tracing::info!(%transfer_id, ?transfer.final_path, "incoming file complete");
                            let _ = conn.send(Packet::FileComplete { transfer_id });
                            report(status, &format!("TRANSFER_COMPLETE {transfer_id}"));
                        }
                        Err(e) => {
                            let reason = format!("failed to finalize incoming file: {e}");
                            cleanup_incoming_transfer(transfer);
                            report(status, &format!("TRANSFER_FAILED {transfer_id}: {reason}"));
                        }
                    }
                }
                Ok(Event::FileCancelReceived {
                    transfer_id,
                    reason,
                }) => {
                    if let Some(transfer) = incoming.remove(&transfer_id) {
                        cleanup_incoming_transfer(transfer);
                    }
                    report(status, &format!("TRANSFER_FAILED {transfer_id}: {reason}"));
                    outgoing.remove(&transfer_id);
                }
                // StateChanged/ReconnectAttempt are emitted only by the
                // manager's own event channel, never by a connection's loop.
                // Pairing events surface here via the status sink; any
                // on-channel copy during steady state is ignored.
                Ok(Event::StateChanged { .. })
                | Ok(Event::ReconnectAttempt { .. })
                | Ok(Event::PairingRequired { .. })
                | Ok(Event::PairingConfirmed)
                | Ok(Event::PairingRejected)
                | Ok(Event::TrustedPeerKeyChanged { .. })
                | Ok(Event::UntrustedPeerRejected { .. })
                | Ok(Event::PairingModeOpened { .. })
                | Ok(Event::PairingModeClosed)
                | Ok(Event::FileRejectReceived { .. })
                | Ok(Event::DirectoryListingReceived { .. })
                | Ok(Event::ThumbnailDataReceived { .. })
                | Ok(Event::TransferProgress { .. })
                | Ok(Event::TransferComplete { .. })
                | Ok(Event::TransferFailed { .. })
                | Ok(Event::NotificationPosted { .. })
                | Ok(Event::SmsThreadListReceived { .. })
                | Ok(Event::SmsMessagesReceived { .. })
                | Ok(Event::SmsSubscriptionsReceived { .. })
                | Ok(Event::SmsReceived { .. })
                | Ok(Event::CallLogEntriesReceived { .. })
                | Ok(Event::CallLogEntryAdded { .. })
                | Ok(Event::DeviceTelemetryReceived { .. })
                | Ok(Event::DeviceActionResultReceived { .. })
                | Ok(Event::MediaStateChanged { .. }) => {}
                Ok(Event::DeviceInfoReceived { device_id, name, .. }) => {
                    tracing::info!(%device_id, %name, "received DeviceInfo");
                }
                Ok(Event::ErrorReceived { message }) => {
                    tracing::warn!(%message, "received Error event");
                }
                Ok(Event::Disconnected { reason }) => {
                    tracing::info!(%reason, "manager disconnected");
                    report(status, &format!("disconnected: {reason}"));
                    return;
                }
                Err(_) => {
                    tracing::warn!("event stream closed");
                    return;
                }
            },
            notification = next_notification(&mut notification_events) => {
                match notification {
                    Some(notification) => {
                        let packet = if notification.dismissed {
                            Packet::NotificationDismissed { id: notification.id }
                        } else {
                            Packet::NotificationPosted {
                                id: notification.id,
                                package_name: notification.package_name,
                                app_name: notification.app_name,
                                title: notification.title,
                                body: notification.body,
                                timestamp_unix: notification.timestamp_unix,
                                app_icon_base64: notification.app_icon_base64,
                                can_reply: notification.can_reply,
                                actions: notification.actions,
                            }
                        };
                        let _ = conn.send(packet);
                    }
                    None => notification_events = None,
                }
            }
            device_event = next_device_event(&mut device_events) => {
                match device_event {
                    Some(DeviceLiveEvent::Telemetry(telemetry)) => {
                        let _ = conn.send(Packet::DeviceTelemetryUpdate { telemetry });
                    }
                    Some(DeviceLiveEvent::ClipboardText(text)) => {
                        tracing::info!(characters = text.chars().count(), "sending phone clipboard packet to desktop");
                        report(
                            status,
                            &format!(
                                "clipboard: sending {} phone text characters to desktop",
                                text.chars().count()
                            ),
                        );
                        let _ = conn.send(Packet::ClipboardUpdate {
                            content_type: protocol::ClipboardType::Text,
                            text: Some(text),
                            image_jpeg: None,
                        });
                    }
                    None => device_events = None,
                }
            }
        }
    }
}

async fn next_device_event(
    receiver: &mut Option<broadcast::Receiver<DeviceLiveEvent>>,
) -> Option<DeviceLiveEvent> {
    match receiver {
        Some(receiver) => loop {
            match receiver.recv().await {
                Ok(event) => break Some(event),
                Err(broadcast::error::RecvError::Lagged(count)) => {
                    tracing::warn!(count, "device event stream lagged; dropped old updates");
                }
                Err(broadcast::error::RecvError::Closed) => break None,
            }
        },
        None => std::future::pending().await,
    }
}

async fn next_notification(
    receiver: &mut Option<broadcast::Receiver<NotificationEvent>>,
) -> Option<NotificationEvent> {
    match receiver {
        Some(receiver) => loop {
            match receiver.recv().await {
                Ok(notification) => break Some(notification),
                Err(broadcast::error::RecvError::Lagged(count)) => {
                    tracing::warn!(
                        count,
                        "notification stream lagged; dropped old notifications"
                    );
                }
                Err(broadcast::error::RecvError::Closed) => break None,
            }
        },
        None => std::future::pending().await,
    }
}
/// Reply to one discovery request with our `DeviceInfo`: a unicast reply to the
/// requester plus a directed-broadcast copy so the reply reaches the requester's
/// LAN even when a non-LAN interface (e.g. mobile data) is the OS default route.
/// Shared by the trusted-peer and pairing-mode-open reply paths (Milestone 16).
async fn reply_to_discovery(
    udp: &tokio::net::UdpSocket,
    requester: std::net::SocketAddr,
    info: &Packet,
    status: &Option<StatusSink>,
) {
    report(
        status,
        &format!("discovered {}; replying DeviceInfo", requester.ip()),
    );
    let mirror = crate::discovery::directed_broadcast(requester);
    if let Err(e) = crate::discovery::send_device_info(udp, requester, info).await {
        tracing::warn!(error = %e, "failed to send DeviceInfo reply");
    }
    if let Err(e) = crate::discovery::send_device_info(udp, mirror, info).await {
        tracing::warn!(error = %e, "failed to send DeviceInfo broadcast reply");
    }
    tracing::info!("sent DeviceInfo reply (unicast + LAN broadcast fallback)");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incoming_path_avoids_existing_file_and_temp_file() {
        let directory =
            std::env::temp_dir().join(format!("echo-phone-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join("photo.jpg"), b"existing").unwrap();
        std::fs::write(directory.join("photo (1).echo-part"), b"partial").unwrap();

        assert_eq!(
            collision_free_path(&directory, "photo.jpg"),
            directory.join("photo (2).jpg")
        );
        let _ = std::fs::remove_dir_all(directory);
    }
}
