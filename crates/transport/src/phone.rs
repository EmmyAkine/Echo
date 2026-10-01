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
use crate::{Connection, Event, IdentityStore, DISCOVERY_PORT, TCP_PORT};
use protocol::{Capabilities, Packet, Platform, MAX_THUMBNAIL_SIZE, PROTOCOL_VERSION};
use rustls::ServerConfig;
use std::collections::HashMap;
use std::fs::File;
use std::io::Cursor;
use std::io::{Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::sync::mpsc;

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

struct IncomingTransfer {
    final_path: PathBuf,
    temp_path: PathBuf,
    file: File,
    next_sequence: u32,
    bytes_done: u64,
    bytes_total: u64,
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

fn incoming_transfer_paths(path: &str) -> std::io::Result<(PathBuf, PathBuf)> {
    let base = std::env::var_os("ECHO_PHONE_RECEIVE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(default_receive_dir);
    std::fs::create_dir_all(&base)?;
    let name = PathBuf::from(path)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "received.bin".to_string());
    let final_path = base.join(name);
    let temp_path = final_path.with_extension("echo-part");
    Ok((final_path, temp_path))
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
    mut shutdown: mpsc::UnboundedReceiver<()>,
    status: Option<StatusSink>,
    pairing: PairingContext,
    pairing_mode: Arc<PairingMode>,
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
            _ = shutdown.recv() => {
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
                let (stream, peer) = match res {
                    Ok(x) => x,
                    Err(e) => {
                        tracing::warn!(error = %e, "tcp accept failed");
                        continue;
                    }
                };
                tracing::info!(%peer, "accepted TCP connection");
                let acceptor = tokio_rustls::TlsAcceptor::from(tls.clone());
                let tls_stream = match acceptor.accept(stream).await {
                    Ok(s) => s,
                    Err(e) => {
                        tracing::warn!(error = %e, %peer, "TLS accept/handshake failed");
                        continue;
                    }
                };
                tracing::info!(%peer, "TLS handshake complete");
                // Unify the server-side TLS stream type so the shared
                // `handle_phone_connection` (and `Connection`) don't care which
                // side produced it.
                let unified: tokio_rustls::TlsStream<tokio::net::TcpStream> =
                    tokio_rustls::TlsStream::Server(tls_stream);
                handle_phone_connection(
                    unified,
                    &mut shutdown,
                    &status,
                    &pairing,
                    pairing_mode.clone(),
                )
                .await;
            }
        }
    }
}

/// Serve one manager-initiated TLS connection from the phone side: run the M13
/// trust gate on the peer's cert fingerprint, then send `Hello`, reply `Pong`
/// to heartbeats, and send a clean `Goodbye` on shutdown.
///
/// `stream` is already TLS-wrapped (`TlsStream<TcpStream>`) by the caller —
/// the framing/message code never sees plaintext.
async fn handle_phone_connection(
    stream: tokio_rustls::TlsStream<tokio::net::TcpStream>,
    shutdown_rx: &mut mpsc::UnboundedReceiver<()>,
    status: &Option<StatusSink>,
    pairing: &PairingContext,
    pairing_mode: Arc<PairingMode>,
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
    let _ = conn.send(Packet::Hello);
    tracing::info!("sent Hello; awaiting manager handshake and heartbeats");

    loop {
        tokio::select! {
            shutdown = shutdown_rx.recv() => {
                if shutdown.is_some() {
                    tracing::info!("clean shutdown requested; sending Goodbye");
                    let _ = conn.send(Packet::Goodbye);
                }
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
                    tokio::task::spawn_blocking(move || {
                        let packet = match thumbnail_jpeg(&path, max_dimension) {
                            Ok(jpeg_bytes) => Packet::ThumbnailData { path, jpeg_bytes },
                            Err(e) => Packet::Error {
                                message: format!("thumbnail failed for {path}: {e}"),
                            },
                        };
                        let _ = sender.send(packet);
                    });
                }
                Ok(Event::NotificationDismissed { id }) => {
                    report(status, &format!("NOTIFICATION_DISMISSED {id}"));
                }
                Ok(Event::SmsThreadsRequested) => {
                    let _ = conn.send(Packet::SmsThreadList {
                        threads: Vec::new(),
                    });
                    report(status, "SMS_THREADS_REQUESTED empty response");
                }
                Ok(Event::SmsMessagesRequested { thread_id }) => {
                    let _ = conn.send(Packet::SmsMessages {
                        thread_id: thread_id.clone(),
                        messages: Vec::new(),
                    });
                    report(status, &format!("SMS_MESSAGES_REQUESTED {thread_id} empty response"));
                }
                Ok(Event::SendSmsRequested { to, body }) => {
                    let _ = conn.send(Packet::Error {
                        message: format!(
                            "SMS send provider is not wired yet for {to} ({} bytes)",
                            body.len()
                        ),
                    });
                    report(status, &format!("SEND_SMS_REQUESTED {to}"));
                }
                Ok(Event::CallLogRequested) => {
                    let _ = conn.send(Packet::CallLogEntries {
                        entries: Vec::new(),
                    });
                    report(status, "CALL_LOG_REQUESTED empty response");
                }
                Ok(Event::ClipboardUpdateReceived {
                    content_type,
                    text,
                    image_jpeg,
                }) => {
                    report(
                        status,
                        &format!(
                            "CLIPBOARD_UPDATE {:?} text={} image_bytes={}",
                            content_type,
                            text.as_ref().map(|s| s.len()).unwrap_or(0),
                            image_jpeg.as_ref().map(|b| b.len()).unwrap_or(0)
                        ),
                    );
                }
                Ok(Event::MediaCommandReceived { action }) => {
                    report(status, &format!("MEDIA_COMMAND {:?}", action));
                }
                Ok(Event::FileOfferReceived {
                    transfer_id,
                    path,
                    size_bytes,
                }) => match incoming_transfer_paths(&path).and_then(|(final_path, temp_path)| {
                    File::create(&temp_path).map(|file| (final_path, temp_path, file))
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
                        let _ = std::fs::remove_file(failed.temp_path);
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
                        let _ = std::fs::remove_file(failed.temp_path);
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
                            report(status, &format!("TRANSFER_COMPLETE {transfer_id}"));
                        }
                        Err(e) => {
                            let reason = format!("failed to finalize incoming file: {e}");
                            let _ = std::fs::remove_file(transfer.temp_path);
                            report(status, &format!("TRANSFER_FAILED {transfer_id}: {reason}"));
                        }
                    }
                }
                Ok(Event::FileCancelReceived {
                    transfer_id,
                    reason,
                }) => {
                    if let Some(transfer) = incoming.remove(&transfer_id) {
                        let _ = std::fs::remove_file(transfer.temp_path);
                    }
                    report(status, &format!("TRANSFER_FAILED {transfer_id}: {reason}"));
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
                | Ok(Event::FileAcceptReceived { .. })
                | Ok(Event::FileRejectReceived { .. })
                | Ok(Event::FileChunkAckReceived { .. })
                | Ok(Event::DirectoryListingReceived { .. })
                | Ok(Event::ThumbnailDataReceived { .. })
                | Ok(Event::TransferProgress { .. })
                | Ok(Event::TransferComplete { .. })
                | Ok(Event::TransferFailed { .. })
                | Ok(Event::NotificationPosted { .. })
                | Ok(Event::SmsThreadListReceived { .. })
                | Ok(Event::SmsMessagesReceived { .. })
                | Ok(Event::SmsReceived { .. })
                | Ok(Event::CallLogEntriesReceived { .. })
                | Ok(Event::CallLogEntryAdded { .. })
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
        }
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
