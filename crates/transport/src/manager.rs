//! Connection lifecycle: discovery → connect → heartbeat → (re)connect.
//!
//! [`ConnectionManager`] composes the `discovery` module (Milestone 5) and
//! [`Connection`] (Milestones 2/3), and emits [`Event::StateChanged`] and
//! [`Event::ReconnectAttempt`] so subscribers can observe the lifecycle. A
//! clean `Goodbye` is terminal; anything else triggers reconnection with
//! exponential backoff and jitter (Milestone 7).

use crate::trust::{self, GateDecision, PairingContext, PairingOutcome};
use crate::{
    discovery, Connection, ConnectionState, Event, DISCOVERY_PORT, FILE_TRANSFER_PORT,
    GOODBYE_REASON,
};
use protocol::Packet;
use rand::Rng;
use rustls::pki_types::ServerName;
use rustls::ClientConfig;
use std::collections::HashMap;
use std::fs::File;
use std::io::{Seek, SeekFrom, Write};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket as StdUdpSocket};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::Duration;
use tokio::net::{TcpStream, UdpSocket};
use tokio::sync::{broadcast, mpsc};
use tokio::time::Instant;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum HeartbeatLogMode {
    Full = 0,
    Temporary = 1,
    None = 2,
}

static HEARTBEAT_LOG_MODE: AtomicU8 = AtomicU8::new(HeartbeatLogMode::Full as u8);
static RECEIVE_DIRECTORY: OnceLock<RwLock<Option<PathBuf>>> = OnceLock::new();

pub fn set_heartbeat_log_mode(mode: HeartbeatLogMode) {
    HEARTBEAT_LOG_MODE.store(mode as u8, Ordering::Relaxed);
}

/// Sets the destination for newly received files in this process.
///
/// Desktop settings call this when the user chooses a folder, rather than
/// mutating `ECHO_RECEIVE_DIR` at runtime. That makes the change immediate and
/// avoids the process-wide environment mutation that Rust correctly marks as
/// unsafe in concurrent programs.
pub fn set_receive_directory(path: Option<PathBuf>) {
    let directory = RECEIVE_DIRECTORY.get_or_init(|| RwLock::new(None));
    if let Ok(mut configured) = directory.write() {
        *configured = path;
    }
}

fn configured_receive_directory() -> Option<PathBuf> {
    RECEIVE_DIRECTORY
        .get()
        .and_then(|directory| directory.read().ok().and_then(|configured| configured.clone()))
}

fn heartbeat_log_mode() -> HeartbeatLogMode {
    match HEARTBEAT_LOG_MODE.load(Ordering::Relaxed) {
        1 => HeartbeatLogMode::Temporary,
        2 => HeartbeatLogMode::None,
        _ => HeartbeatLogMode::Full,
    }
}

/// Data learned about a peer from its `DeviceInfo` discovery reply.
struct PeerInfo {
    device_id: Uuid,
    name: String,
    tcp_port: u16,
}

/// Why the steady-state connected loop ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DisconnectCause {
    /// Peer sent `Goodbye`: terminal, must not reconnect.
    Clean,
    /// Heartbeat timeout or socket error: reconnect with backoff.
    Unexpected,
}

/// Result of one full connect attempt (TCP + TLS + trust gate).
enum ConnectOutcome {
    /// The connection is established and the manager may proceed to `run_connected`.
    Connected {
        control: Connection,
        transfer: Connection,
    },
    /// Transport/TLS failure: M7 may retry with backoff.
    Failed,
    /// The human refused the pairing prompt: the attempt is terminal and must
    /// NOT be retried (a deliberate refusal, not an unexpected drop).
    Rejected,
}

struct IncomingTransfer {
    final_path: PathBuf,
    temp_path: PathBuf,
    file: File,
    next_sequence: u32,
    bytes_done: u64,
    bytes_total: u64,
}

/// Exponential backoff delay for a reconnect attempt:
/// `min(30s, 1s * 2^attempt)` with ±20% random jitter.
fn backoff_delay(attempt: u32) -> Duration {
    let exponent = attempt.min(30);
    let base_ms: u64 = (1000u64 << exponent).min(30_000);
    let jitter = 0.8 + rand::thread_rng().gen::<f64>() * 0.4; // [0.8, 1.2)
    Duration::from_millis((base_ms as f64 * jitter) as u64)
}

/// Directed broadcast for the IPv4 interface the OS would use for normal
/// outbound traffic. On Windows this avoids `255.255.255.255` being swallowed
/// by Hyper-V/VPN/virtual adapters instead of the Wi-Fi interface.
fn default_route_directed_broadcast() -> Option<SocketAddr> {
    let socket = StdUdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    // UDP connect only selects a route/local address; it does not send data.
    socket.connect((Ipv4Addr::new(8, 8, 8, 8), 80)).ok()?;
    let SocketAddr::V4(local) = socket.local_addr().ok()? else {
        return None;
    };
    let octets = local.ip().octets();
    if octets[0] == 127 || octets[0] == 0 {
        return None;
    }
    Some(SocketAddr::V4(SocketAddrV4::new(
        Ipv4Addr::new(octets[0], octets[1], octets[2], 255),
        DISCOVERY_PORT,
    )))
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

/// Collect the small set of desktop facts shown by the Android connection
/// card. The Windows APIs are used for power state; `netsh` is the built-in
/// Windows Wi-Fi diagnostic command and avoids adding a native dependency just
/// for link speed discovery.
fn computer_telemetry() -> protocol::ComputerTelemetry {
    let (wifi_connected, wifi_link_mbps) = wifi_telemetry();
    let (battery_level, on_ac_power) = power_telemetry();
    protocol::ComputerTelemetry {
        wifi_connected,
        wifi_link_mbps,
        battery_level,
        on_ac_power,
    }
}

#[cfg(windows)]
fn wifi_telemetry() -> (bool, Option<u32>) {
    use std::os::windows::process::CommandExt;

    let mut command = std::process::Command::new("netsh");
    command.creation_flags(0x08000000);
    let output = command
        .args(["wlan", "show", "interfaces"])
        .output();
    let Ok(output) = output else {
        return (false, None);
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let mut connected = false;
    let mut link_mbps: Option<u32> = None;
    for line in text.lines() {
        let lower = line.to_ascii_lowercase();
        let Some((_, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        if lower.contains("state") {
            connected = value.eq_ignore_ascii_case("connected");
        }
        if lower.contains("receive rate") || lower.contains("transmit rate") {
            if let Some(rate) = value
                .split_whitespace()
                .next()
                .and_then(|value| value.parse::<u32>().ok())
            {
                link_mbps = Some(link_mbps.map_or(rate, |current| current.max(rate)));
            }
        }
    }
    (connected, link_mbps)
}

#[cfg(not(windows))]
fn wifi_telemetry() -> (bool, Option<u32>) {
    (false, None)
}

#[cfg(windows)]
#[repr(C)]
struct WindowsSystemPowerStatus {
    ac_line_status: u8,
    battery_flag: u8,
    battery_life_percent: u8,
    reserved: u8,
    battery_life_time: u32,
    battery_full_life_time: u32,
}

#[cfg(windows)]
extern "system" {
    fn GetSystemPowerStatus(status: *mut WindowsSystemPowerStatus) -> i32;
}

#[cfg(windows)]
fn power_telemetry() -> (Option<u8>, bool) {
    let mut status = WindowsSystemPowerStatus {
        ac_line_status: 0,
        battery_flag: 0,
        battery_life_percent: 255,
        reserved: 0,
        battery_life_time: 0,
        battery_full_life_time: 0,
    };
    let success = unsafe { GetSystemPowerStatus(&mut status) } != 0;
    if !success {
        return (None, false);
    }
    let battery_level = (status.battery_life_percent != 255)
        .then_some(status.battery_life_percent);
    (battery_level, status.ac_line_status == 1)
}

#[cfg(not(windows))]
fn power_telemetry() -> (Option<u8>, bool) {
    (None, false)
}

#[cfg(windows)]
fn lock_workstation() -> Result<String, String> {
    #[link(name = "user32")]
    extern "system" {
        fn LockWorkStation() -> i32;
    }
    let success = unsafe { LockWorkStation() } != 0;
    if success {
        Ok("PC lock requested".to_owned())
    } else {
        Err("Windows rejected the lock request".to_owned())
    }
}

#[cfg(not(windows))]
fn lock_workstation() -> Result<String, String> {
    Err("remote PC lock is only available on Windows".to_owned())
}

fn incoming_transfer_paths(path: &str) -> std::io::Result<(PathBuf, PathBuf)> {
    let base = configured_receive_directory()
        .or_else(|| std::env::var_os("ECHO_RECEIVE_DIR").map(PathBuf::from))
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
    if let Some(local_app_data) = std::env::var_os("LOCALAPPDATA") {
        return PathBuf::from(local_app_data).join("Echo").join("received");
    }
    std::env::temp_dir().join("Echo").join("received")
}

/// Owns the full connect lifecycle and reports transitions as events.
///
/// `tls` is the mutual-TLS client configuration (Milestone 12) every outbound
/// TCP connection is wrapped with before the Echo framing begins. Both peers
/// present certificates, so the manager always connects over TLS.
///
/// `pairing` carries the M13 trust gate ingredients: this device's own cert
/// fingerprint, the platform's [`TrustStore`](crate::trust::TrustStore), and
/// the [`PairingControl`](crate::trust::PairingControl) handle the application
/// layer uses to answer a first-connect prompt.
pub struct ConnectionManager {
    tls: Arc<ClientConfig>,
    pairing: PairingContext,
    local_device_info: Option<Packet>,
    target_device_id: Option<Uuid>,
    active_outgoing: Option<Arc<Mutex<Option<mpsc::UnboundedSender<Packet>>>>>,
    active_transfer: Option<Arc<Mutex<Option<mpsc::UnboundedSender<Packet>>>>>,
}

async fn run_transfer_channel(conn: Connection, event_tx: broadcast::Sender<Event>) {
    let mut events = conn.subscribe();
    let mut incoming: HashMap<Uuid, IncomingTransfer> = HashMap::new();
    loop {
        match events.recv().await {
            Ok(Event::FileOfferReceived {
                transfer_id,
                path,
                size_bytes,
            }) => {
                let _ = event_tx.send(Event::FileOfferReceived {
                    transfer_id,
                    path: path.clone(),
                    size_bytes,
                });
                match incoming_transfer_paths(&path).and_then(|(final_path, temp_path)| {
                    File::create(&temp_path).map(|file| (final_path, temp_path, file))
                }) {
                    Ok((final_path, temp_path, file)) => {
                        tracing::info!(%transfer_id, ?final_path, size_bytes, "accepting incoming file on transfer channel");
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
                    Err(error) => {
                        let reason = format!("failed to prepare receive path: {error}");
                        let _ = conn.send(Packet::FileReject {
                            transfer_id,
                            reason: reason.clone(),
                        });
                        let _ = event_tx.send(Event::TransferFailed {
                            transfer_id,
                            reason,
                        });
                    }
                }
            }
            Ok(Event::FileChunkReceived {
                transfer_id,
                sequence,
                data,
            }) => {
                let Some(transfer) = incoming.get_mut(&transfer_id) else {
                    let _ = conn.send(Packet::FileCancel {
                        transfer_id,
                        reason: "chunk for unknown transfer".to_owned(),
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
                    let _ = event_tx.send(Event::TransferFailed {
                        transfer_id,
                        reason,
                    });
                    continue;
                }
                if let Err(error) = transfer.file.write_all(&data) {
                    let reason = format!("failed to write chunk: {error}");
                    let failed = incoming.remove(&transfer_id).expect("entry exists");
                    let _ = std::fs::remove_file(failed.temp_path);
                    let _ = conn.send(Packet::FileCancel {
                        transfer_id,
                        reason: reason.clone(),
                    });
                    let _ = event_tx.send(Event::TransferFailed {
                        transfer_id,
                        reason,
                    });
                    continue;
                }
                transfer.next_sequence += 1;
                transfer.bytes_done += data.len() as u64;
                let _ = conn.send(Packet::FileChunkAck {
                    transfer_id,
                    sequence,
                });
                let _ = event_tx.send(Event::TransferProgress {
                    transfer_id,
                    bytes_done: transfer.bytes_done,
                    bytes_total: transfer.bytes_total,
                });
            }
            Ok(Event::FileCompleteReceived { transfer_id }) => {
                let Some(mut transfer) = incoming.remove(&transfer_id) else {
                    let _ = event_tx.send(Event::TransferComplete { transfer_id });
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
                        let _ = event_tx.send(Event::TransferComplete { transfer_id });
                    }
                    Err(error) => {
                        let _ = std::fs::remove_file(transfer.temp_path);
                        let _ = event_tx.send(Event::TransferFailed {
                            transfer_id,
                            reason: format!("failed to finalize incoming file: {error}"),
                        });
                    }
                }
            }
            Ok(
                event @ (Event::FileRequestReceived { .. }
                | Event::FileAcceptReceived { .. }
                | Event::FileRejectReceived { .. }
                | Event::FileChunkAckReceived { .. }
                | Event::FilePauseReceived { .. }
                | Event::FileResumeReceived { .. }
                | Event::FileCancelReceived { .. }),
            ) => {
                let _ = event_tx.send(event);
            }
            // Keep the transfer channel tolerant of older phone builds that
            // may still emit the share trigger there. New phone builds route
            // it through the control channel only.
            Ok(Event::ShareFileRequested { path }) => {
                let _ = event_tx.send(Event::ShareFileRequested { path });
            }
            Ok(Event::ErrorReceived { message }) => {
                let _ = event_tx.send(Event::ErrorReceived { message });
            }
            Ok(Event::Disconnected { reason }) => {
                tracing::warn!(%reason, "file transfer channel disconnected");
                return;
            }
            Ok(_) => {}
            Err(_) => return,
        }
    }
}

impl ConnectionManager {
    /// Create a manager that wraps every connection in mutual TLS using `config`
    /// and gates first connections on the M13 trust store.
    pub fn new(tls: Arc<ClientConfig>, pairing: PairingContext) -> Self {
        Self {
            tls,
            pairing,
            local_device_info: None,
            target_device_id: None,
            active_outgoing: None,
            active_transfer: None,
        }
    }

    /// Advertise this side's human-readable identity after the TCP handshake.
    /// Discovery only tells the desktop about the phone; the reverse identity
    /// must be sent on the established connection so the phone can label it.
    pub fn with_local_device_info(mut self, info: Packet) -> Self {
        self.local_device_info = Some(info);
        self
    }

    /// Restrict discovery to one already-paired device. A targeted lifecycle
    /// is used by the Settings Connect action so another trusted phone cannot
    /// win the first discovery reply.
    pub fn with_target_device_id(mut self, device_id: Option<Uuid>) -> Self {
        self.target_device_id = device_id;
        self
    }

    /// Publish the currently connected packet sender into `slot` while the
    /// steady-state connection is alive. Desktop debug/GUI code can use this
    /// to initiate higher-level feature packets without owning the socket.
    pub fn with_active_outgoing(
        mut self,
        slot: Arc<Mutex<Option<mpsc::UnboundedSender<Packet>>>>,
    ) -> Self {
        self.active_outgoing = Some(slot);
        self
    }

    pub fn with_active_transfer(
        mut self,
        slot: Arc<Mutex<Option<mpsc::UnboundedSender<Packet>>>>,
    ) -> Self {
        self.active_transfer = Some(slot);
        self
    }

    /// Run the lifecycle as a system loop until the process exits.
    ///
    /// Transitions: `Idle → Discovering → Connecting → Connected`, then stays
    /// connected with a 5s heartbeat. A clean `Goodbye`, a heartbeat/socket
    /// failure, a refused pairing, or a failed connect all fall back to
    /// `Discovering` and the loop re-probes — repeated non-clean attempts use
    /// the exponential backoff from [`backoff_delay`]. This is what keeps a
    /// connection alive when a negotiation attempt is refused or a connection
    /// silently stalls: neither side treats "it didn't work this time" as
    /// terminal; both go back to discovery.
    pub async fn run(&mut self, event_tx: broadcast::Sender<Event>) {
        let socket = match UdpSocket::bind(("0.0.0.0", 0)).await {
            Ok(s) => s,
            Err(e) => {
                tracing::error!(error = %e, "failed to bind discovery socket");
                return;
            }
        };
        if let Err(e) = socket.set_broadcast(true) {
            tracing::error!(error = %e, "failed to enable broadcast on discovery socket");
            return;
        }

        let mut attempt: u32 = 0;
        // Whether the previous phase reached `Connected`; decides which
        // transition we emit when steering back into `Discovering`.
        let mut prev_connected = false;

        loop {
            // Steer into `Discovering`, from the state the previous phase left.
            if prev_connected {
                self.transition(
                    &event_tx,
                    ConnectionState::Reconnecting,
                    ConnectionState::Discovering,
                )
                .await;
                prev_connected = false;
            } else if attempt == 0 {
                self.transition(
                    &event_tx,
                    ConnectionState::Idle,
                    ConnectionState::Discovering,
                )
                .await;
            } else {
                self.transition(
                    &event_tx,
                    ConnectionState::Connecting,
                    ConnectionState::Discovering,
                )
                .await;
            }

            // Back off before re-probing (except the very first pass). Any
            // non-clean return from connect/run_connected bumps `attempt`, so a
            // stubborn peer is re-probed with exponential backoff rather than
            // being hammered.
            if attempt > 0 {
                let delay = backoff_delay(attempt - 1);
                let _ = event_tx.send(Event::ReconnectAttempt {
                    attempt,
                    next_delay: delay,
                });
                tracing::info!(attempt, ?delay, "returning to discovery with backoff");
                tokio::time::sleep(delay).await;
            }

            let (requester, info) = match self.discover(&socket, &event_tx).await {
                Some(found) => found,
                // Unreachable in practice: `discover` probes until a reply
                // arrives. Kept for type-safety; re-probe if it ever fires.
                None => {
                    if let Some(target) = self.target_device_id {
                        let message = format!("could not find the selected device {target} within 90 seconds; ensure Echo is running on the phone and both devices are on the same Wi-Fi network");
                        let _ = event_tx.send(Event::ErrorReceived { message });
                        return;
                    }
                    tracing::error!("discovery unexpectedly returned nothing; re-probing");
                    attempt += 1;
                    continue;
                }
            };
            self.transition(
                &event_tx,
                ConnectionState::Discovering,
                ConnectionState::Connecting,
            )
            .await;

            match self.connect(&event_tx, requester, info).await {
                ConnectOutcome::Connected { control, transfer } => {
                    if let Some(slot) = &self.active_outgoing {
                        if let Ok(mut guard) = slot.lock() {
                            *guard = Some(control.outgoing_sender());
                        }
                    }
                    if let Some(slot) = &self.active_transfer {
                        if let Ok(mut guard) = slot.lock() {
                            *guard = Some(transfer.outgoing_sender());
                        }
                    }
                    self.transition(
                        &event_tx,
                        ConnectionState::Connecting,
                        ConnectionState::Connected,
                    )
                    .await;

                    let cause = self.run_connected(&event_tx, control, transfer).await;
                    match cause {
                        // Heartbeat timeout or socket error: reconnect with backoff.
                        DisconnectCause::Unexpected => {
                            self.transition(
                                &event_tx,
                                ConnectionState::Connected,
                                ConnectionState::Reconnecting,
                            )
                            .await;
                            attempt += 1;
                            prev_connected = true;
                        }
                        // Clean `Goodbye`: an intentional close, but still return
                        // to discovery so the link re-forms if the peer is back.
                        DisconnectCause::Clean => {
                            tracing::info!("clean goodbye; returning to discovery");
                            attempt = 0;
                            prev_connected = true;
                        }
                    }
                }
                // A refused pairing is not terminal: both peers fall back to
                // discovery and the desktop keeps probing (with backoff).
                ConnectOutcome::Rejected => {
                    tracing::warn!("pairing rejected; returning to discovery and re-probing");
                    attempt += 1;
                }
                ConnectOutcome::Failed => {
                    tracing::warn!("connect failed; returning to discovery and re-probing");
                    attempt += 1;
                }
            }
        }
    }

    /// Broadcast one discovery probe and wait up to `window` for a
    /// `DeviceInfo` reply. Returns the requester and parsed peer info on a
    /// valid reply, or `None` if the window elapses, the recv errors, or the
    /// datagram doesn't decode as a `DeviceInfo`. Shared by
    /// [`ConnectionManager::discover`] (unbounded) and
    /// [`ConnectionManager::discover_bounded`] (reconnection window) so the
    /// probe/reply handling lives in exactly one place.
    fn discover_targets() -> Vec<SocketAddr> {
        let mut targets = vec![SocketAddr::V4(SocketAddrV4::new(
            Ipv4Addr::BROADCAST,
            DISCOVERY_PORT,
        ))];
        if let Some(addr) = default_route_directed_broadcast() {
            targets.push(addr);
        }
        match std::env::var("ECHO_DISCOVER_PEERS") {
            Ok(s) => {
                for peer in s.split(',') {
                    let t = peer.trim();
                    if t.is_empty() {
                        continue;
                    }
                    match format!("{}:{DISCOVERY_PORT}", t).parse::<SocketAddr>() {
                        Ok(a) => targets.push(a),
                        Err(e) => {
                            tracing::warn!(
                                addr = ?t,
                                error = %e,
                                "ECHO_DISCOVER_PEERS entry ignored"
                            );
                        }
                    }
                }
            }
            Err(_) => {}
        }
        targets.sort_unstable();
        targets.dedup();
        tracing::info!(?targets, "discovery targets");
        targets
    }

    async fn probe_once(
        socket: &UdpSocket,
        targets: &[SocketAddr],
        window: Duration,
        local_fp: &[u8; 32],
        target_device_id: Option<Uuid>,
        event_tx: &broadcast::Sender<Event>,
    ) -> Option<(SocketAddr, PeerInfo)> {
        for target in targets {
            if let Err(e) = discovery::broadcast_discovery(socket, *target, local_fp).await {
                tracing::warn!(error = %e, "discovery probe failed");
            }
        }

        let mut buf = vec![0u8; 2048];
        match tokio::time::timeout(window, socket.recv_from(&mut buf)).await {
            Ok(Ok((n, from))) => {
                if let Ok(Packet::DeviceInfo {
                    device_id,
                    name,
                    platform,
                    protocol_version,
                    tcp_port,
                    capabilities,
                }) = protocol::decode_frame(&buf[..n])
                {
                    if target_device_id.is_some_and(|target| target != device_id) {
                        tracing::debug!(%device_id, ?target_device_id, "discovery reply is not the selected device");
                        return None;
                    }
                    tracing::info!(%device_id, %name, "TEMP: deserialized discovery DeviceInfo packet");
                    tracing::info!(
                        %device_id,
                        %name,
                        ?platform,
                        %protocol_version,
                        %tcp_port,
                        ?capabilities,
                        "discovered device"
                    );
                    // Discovery is where the desktop first learns the phone's
                    // name. Forward it through the ordinary event stream so
                    // consumers (including the connection card) do not have
                    // to wait for a second DeviceInfo packet over TCP.
                    let _ = event_tx.send(Event::DeviceInfoReceived {
                        device_id,
                        name: name.clone(),
                        platform,
                        capabilities,
                    });
                    Some((
                        from,
                        PeerInfo {
                            device_id,
                            name,
                            tcp_port,
                        },
                    ))
                } else {
                    None
                }
            }
            Ok(Err(e)) => {
                tracing::warn!(error = %e, "discovery recv failed");
                None
            }
            Err(_) => None, // window elapsed while waiting
        }
    }

    /// Broadcast a discovery probe every 2s until a `DeviceInfo` reply arrives.
    async fn discover(
        &self,
        socket: &UdpSocket,
        event_tx: &broadcast::Sender<Event>,
    ) -> Option<(SocketAddr, PeerInfo)> {
        let targets = Self::discover_targets();
        let deadline = self
            .target_device_id
            .map(|_| tokio::time::Instant::now() + Duration::from_secs(90));
        loop {
            let window = deadline
                .map(|limit| limit.saturating_duration_since(tokio::time::Instant::now()).min(Duration::from_secs(2)))
                .unwrap_or(Duration::from_secs(2));
            if window.is_zero() {
                return None;
            }
            if let Some(found) = Self::probe_once(
                socket,
                &targets,
                window,
                &self.pairing.local_fp,
                self.target_device_id,
                event_tx,
            )
            .await
            {
                return Some(found);
            }
        }
    }

    /// Open the TCP connection to the discovered device, wrap it in mutual TLS,
    /// run the M13 trust gate on the peer's cert fingerprint, and complete the
    /// `Hello` handshake.
    async fn connect(
        &mut self,
        event_tx: &broadcast::Sender<Event>,
        requester: SocketAddr,
        info: PeerInfo,
    ) -> ConnectOutcome {
        let peer_addr = SocketAddr::new(requester.ip(), info.tcp_port);
        let stream = match TcpStream::connect(peer_addr).await {
            Ok(s) => s,
            Err(e) => {
                tracing::error!(error = %e, %peer_addr, "TCP connect failed");
                return ConnectOutcome::Failed;
            }
        };

        // Milestone 12: wrap the raw TCP stream in mutual TLS before any Echo
        // framing bytes hit the wire. `server_name` is the peer's IP (rustls
        // supports IP SNI; the accept-any verifier ignores it anyway).
        let server_name = ServerName::try_from(requester.ip())
            .expect("ServerName is infallible from a concrete IpAddr");
        let tls_stream = match tokio_rustls::TlsConnector::from(self.tls.clone())
            .connect(server_name, stream)
            .await
        {
            Ok(s) => s,
            Err(e) => {
                tracing::error!(error = %e, %peer_addr, "TLS handshake failed");
                return ConnectOutcome::Failed;
            }
        };

        // Milestone 13: before any `Hello`, get the peer's cert fingerprint
        // from the completed TLS session and check the trust store. The
        // post-handshake session object is exposed through
        // `CommonState::peer_certificates()` (first cert → M11 fingerprint).
        let Some(peer_fp) = tls_stream
            .get_ref()
            .1
            .peer_certificates()
            .and_then(|certs| certs.first())
            .map(|der| crate::keys::cert_fingerprint(der.as_ref()))
        else {
            tracing::error!(%peer_addr, "peer presented no certificate; cannot establish trust");
            return ConnectOutcome::Failed;
        };

        // Milestone 13/14 trust gate. `peer_device_id` (the peer's stable UUID
        // from its discovery `DeviceInfo`) lets us tell an already-paired device
        // from a brand-new one, and (M14) detect when a *trusted* device
        // presents a different key than the one we persisted.
        let peer_device_id = info.device_id;
        let decision = trust::classify_peer(&self.pairing, &peer_fp, &peer_device_id);

        if decision != GateDecision::Trusted {
            let code = trust::pairing_code(&self.pairing.local_fp, &peer_fp);
            if let GateDecision::KeyChange {
                old_fingerprint: old,
            } = decision
            {
                let _ = event_tx.send(Event::TrustedPeerKeyChanged {
                    device_id: peer_device_id,
                    old_fingerprint: old,
                    new_fingerprint: peer_fp,
                });
                tracing::error!(
                    device = %peer_device_id,
                    old = %crate::keys::fingerprint_hex(&old),
                    new = %crate::keys::fingerprint_hex(&peer_fp),
                    "trusted device presented a different key; re-approval required"
                );
            } else {
                tracing::warn!(
                    code = %code,
                    fingerprint = %crate::keys::fingerprint_hex(&peer_fp),
                    "peer not trusted; pairing required"
                );
                let _ = event_tx.send(Event::PairingRequired {
                    code,
                    peer_fingerprint: peer_fp,
                });
            }

            match trust::await_pairing(&self.pairing, &peer_fp, Some(peer_device_id), &info.name)
                .await
            {
                PairingOutcome::Confirmed => {
                    // `trust` replaces any entry for this device_id, so a
                    // key-change confirm atomically swaps the old fingerprint.
                    let _ = event_tx.send(Event::PairingConfirmed);
                    tracing::info!(
                        fingerprint = %crate::keys::fingerprint_hex(&peer_fp),
                        "pairing confirmed; proceeding to Hello"
                    );
                }
                // A deliberate refusal (button) or the 60s timeout both end the
                // attempt without M7 reconnection backoff.
                PairingOutcome::Rejected => {
                    let _ = event_tx.send(Event::PairingRejected);
                    tracing::warn!(
                        fingerprint = %crate::keys::fingerprint_hex(&peer_fp),
                        "pairing rejected; tearing connection down (no retry)"
                    );
                    return ConnectOutcome::Rejected;
                }
                PairingOutcome::TimedOut => {
                    let _ = event_tx.send(Event::UntrustedPeerRejected {
                        fingerprint: peer_fp,
                    });
                    tracing::warn!(
                        fingerprint = %crate::keys::fingerprint_hex(&peer_fp),
                        "pairing timed out after 60s; treating as a rejection (no retry)"
                    );
                    return ConnectOutcome::Rejected;
                }
            }
        }

        // Guard: we reach `Hello` only if the peer is already trusted, or a
        // fresh `PairingConfirmed` just trusted it in this same attempt.
        debug_assert!(
            self.pairing.is_trusted(&peer_fp),
            "no path to Hello without a trusted peer"
        );

        let conn = match Connection::from_stream(tls_stream).await {
            Ok(c) => c,
            Err(e) => {
                tracing::error!(error = %e, "failed to spawn Connection");
                return ConnectOutcome::Failed;
            }
        };
        let mut events = conn.subscribe();
        tracing::info!(
            peer = %info.name,
            peer_device = %info.device_id,
            %peer_addr,
            "connected; sending Hello"
        );
        let _ = conn.send(Packet::Hello);
        if let Some(device_info) = self.local_device_info.clone() {
            let _ = conn.send(device_info);
        }

        // Await the peer's Hello (→ Event::Connected), answering any Ping in
        // the meantime. A peer that connects but goes silent must not block the
        // manager forever: after a handshake timeout we return `Failed` so the
        // caller falls back to discovery instead of freezing.
        let handshake_deadline = Instant::now() + Duration::from_secs(10);
        loop {
            match tokio::time::timeout_at(handshake_deadline, events.recv()).await {
                Ok(Ok(Event::Connected { device_id })) => {
                    tracing::info!(%device_id, "peer Hello received; handshake complete");
                    if conn.send(Packet::NotificationSyncRequest).is_err() {
                        tracing::warn!("notification sync request could not be queued");
                    }
                    let Some(transfer) = self.connect_transfer(event_tx, requester, &info).await
                    else {
                        return ConnectOutcome::Failed;
                    };
                    let _ = event_tx.send(Event::PeerIdentityValidated {
                        device_id: info.device_id,
                        fingerprint: peer_fp,
                    });
                    return ConnectOutcome::Connected {
                        control: conn,
                        transfer,
                    };
                }
                Ok(Ok(Event::PingReceived)) => {
                    let _ = conn.send(Packet::Pong);
                }
                Ok(Ok(Event::PongReceived)) => {}
                Ok(Ok(Event::DeviceInfoReceived { .. })) => {}
                // StateChanged, ReconnectAttempt, and the pairing events are
                // emitted only around connect/pairing, never by a connection's
                // read loop — ignore any stale copies during the handshake.
                Ok(Ok(Event::StateChanged { .. }))
                | Ok(Ok(Event::ReconnectAttempt { .. }))
                | Ok(Ok(Event::PairingRequired { .. }))
                | Ok(Ok(Event::PairingConfirmed))
                | Ok(Ok(Event::PairingRejected))
                | Ok(Ok(Event::TrustedPeerKeyChanged { .. }))
                | Ok(Ok(Event::UntrustedPeerRejected { .. }))
                | Ok(Ok(Event::PairingModeOpened { .. }))
                | Ok(Ok(Event::PairingModeClosed))
                | Ok(Ok(Event::PeerIdentityValidated { .. }))
                | Ok(Ok(Event::DirectoryListingReceived { .. }))
                | Ok(Ok(Event::ListDirectoryRequested { .. }))
                | Ok(Ok(Event::FileRequestReceived { .. }))
                | Ok(Ok(Event::ShareFileRequested { .. }))
                | Ok(Ok(Event::FileOfferReceived { .. }))
                | Ok(Ok(Event::FileAcceptReceived { .. }))
                | Ok(Ok(Event::FileRejectReceived { .. }))
                | Ok(Ok(Event::FileChunkReceived { .. }))
                | Ok(Ok(Event::FileChunkAckReceived { .. }))
                | Ok(Ok(Event::FileCompleteReceived { .. }))
                | Ok(Ok(Event::FileCancelReceived { .. }))
                | Ok(Ok(Event::FilePauseReceived { .. }))
                | Ok(Ok(Event::FileResumeReceived { .. }))
                | Ok(Ok(Event::ThumbnailDataReceived { .. }))
                | Ok(Ok(Event::ThumbnailRequested { .. }))
                | Ok(Ok(Event::TransferProgress { .. }))
                | Ok(Ok(Event::TransferComplete { .. }))
                | Ok(Ok(Event::TransferFailed { .. }))
                | Ok(Ok(Event::NotificationPosted { .. }))
                | Ok(Ok(Event::NotificationDismissed { .. }))
                | Ok(Ok(Event::NotificationSyncRequested))
                | Ok(Ok(Event::NotificationSyncResponse { .. }))
                | Ok(Ok(Event::NotificationActionRequested { .. }))
                | Ok(Ok(Event::ShowPhoneNotificationRequested { .. }))
                | Ok(Ok(Event::SmsThreadsRequested))
                | Ok(Ok(Event::SmsThreadListReceived { .. }))
                | Ok(Ok(Event::SmsMessagesRequested { .. }))
                | Ok(Ok(Event::SmsMessagesReceived { .. }))
                | Ok(Ok(Event::SendSmsRequested { .. }))
                | Ok(Ok(Event::SmsSubscriptionsRequested))
                | Ok(Ok(Event::SmsSubscriptionsReceived { .. }))
                | Ok(Ok(Event::SendSmsViaSubscriptionRequested { .. }))
                | Ok(Ok(Event::SmsReceived { .. }))
                | Ok(Ok(Event::CallLogRequested))
                | Ok(Ok(Event::CallLogEntriesReceived { .. }))
                | Ok(Ok(Event::CallLogEntryAdded { .. }))
                | Ok(Ok(Event::SmsThreadsSyncRequested { .. }))
                | Ok(Ok(Event::SmsMessagesSyncRequested { .. }))
                | Ok(Ok(Event::CallLogSyncRequested { .. }))
                | Ok(Ok(Event::DeviceTelemetryRequested))
                | Ok(Ok(Event::ComputerTelemetryRequested))
                | Ok(Ok(Event::DeviceTelemetryReceived { .. }))
                | Ok(Ok(Event::ComputerTelemetryReceived { .. }))
                | Ok(Ok(Event::DeviceActionRequested { .. }))
                | Ok(Ok(Event::DeviceActionResultReceived { .. }))
                | Ok(Ok(Event::ClipboardUpdateReceived { .. }))
                | Ok(Ok(Event::MediaStateChanged { .. }))
                | Ok(Ok(Event::MediaCommandReceived { .. })) => {}
                Ok(Ok(Event::ErrorReceived { message })) => {
                    tracing::warn!(%message, "received Error event");
                }
                Ok(Ok(Event::Disconnected { reason })) => {
                    tracing::warn!(%reason, "peer disconnected during handshake");
                    return ConnectOutcome::Failed;
                }
                Ok(Err(_)) => {
                    tracing::warn!("event stream closed during handshake");
                    return ConnectOutcome::Failed;
                }
                Err(_elapsed) => {
                    tracing::warn!("handshake timed out; peer did not complete Hello");
                    return ConnectOutcome::Failed;
                }
            }
        }
    }

    async fn connect_transfer(
        &self,
        _event_tx: &broadcast::Sender<Event>,
        requester: SocketAddr,
        info: &PeerInfo,
    ) -> Option<Connection> {
        let peer_addr = SocketAddr::new(requester.ip(), FILE_TRANSFER_PORT);
        let stream = match TcpStream::connect(peer_addr).await {
            Ok(stream) => stream,
            Err(error) => {
                tracing::error!(error = %error, %peer_addr, "file transfer TCP connect failed");
                return None;
            }
        };
        let server_name = ServerName::try_from(requester.ip()).ok()?;
        let tls_stream = match tokio_rustls::TlsConnector::from(self.tls.clone())
            .connect(server_name, stream)
            .await
        {
            Ok(stream) => stream,
            Err(error) => {
                tracing::error!(error = %error, %peer_addr, "file transfer TLS handshake failed");
                return None;
            }
        };
        let Some(peer_fp) = tls_stream
            .get_ref()
            .1
            .peer_certificates()
            .and_then(|certs| certs.first())
            .map(|der| crate::keys::cert_fingerprint(der.as_ref()))
        else {
            tracing::error!(%peer_addr, "file transfer peer presented no certificate");
            return None;
        };
        if !self.pairing.is_trusted(&peer_fp) {
            tracing::error!(peer = %info.name, "file transfer peer is not trusted");
            return None;
        }
        let conn = Connection::from_stream(tls_stream).await.ok()?;
        let mut events = conn.subscribe();
        conn.send(Packet::Hello).ok()?;
        if let Some(device_info) = self.local_device_info.clone() {
            conn.send(device_info).ok()?;
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            match tokio::time::timeout_at(deadline, events.recv()).await {
                Ok(Ok(Event::Connected { .. })) => {
                    tracing::info!(peer = %info.name, %peer_addr, "file transfer channel connected");
                    return Some(conn);
                }
                Ok(Ok(Event::PingReceived)) => {
                    let _ = conn.send(Packet::Pong);
                }
                Ok(Ok(Event::PongReceived)) => {}
                Ok(Ok(Event::Disconnected { reason })) => {
                    tracing::warn!(%reason, "file transfer channel disconnected during handshake");
                    return None;
                }
                Ok(Err(_)) | Err(_) => return None,
                Ok(Ok(_)) => {}
            }
        }
    }

    /// Steady-state: heartbeat `Ping` every 5s, answer inbound `Ping`s, and
    /// end when the peer is gone. A clean `Goodbye` returns `Clean` (terminal);
    /// heartbeat timeouts and socket errors return `Unexpected` so the caller
    /// can start the reconnection loop.
    async fn run_connected(
        &mut self,
        event_tx: &broadcast::Sender<Event>,
        conn: Connection,
        transfer: Connection,
    ) -> DisconnectCause {
        let transfer_task = tokio::spawn(run_transfer_channel(transfer, event_tx.clone()));
        let sender = conn.outgoing_sender();
        if let Some(slot) = &self.active_outgoing {
            if let Ok(mut guard) = slot.lock() {
                *guard = Some(sender.clone());
            }
        }
        let heartbeat_sender = sender.clone();
        let heartbeat_log_pending = Arc::new(AtomicBool::new(false));
        let heartbeat_log_pending_for_ping = heartbeat_log_pending.clone();
        let heartbeat = tokio::spawn(async move {
            let mut last_temporary_log = None;
            loop {
                tokio::time::sleep(Duration::from_secs(5)).await;
                if heartbeat_sender.send(Packet::Ping).is_err() {
                    tracing::info!("heartbeat stopped (connection closed)");
                    break;
                }
                let should_log = match heartbeat_log_mode() {
                    HeartbeatLogMode::Full => true,
                    HeartbeatLogMode::Temporary => {
                        let now = Instant::now();
                        let allowed = last_temporary_log
                            .map(|last| now.duration_since(last) >= Duration::from_secs(30))
                            .unwrap_or(true);
                        if allowed {
                            last_temporary_log = Some(now);
                        }
                        allowed
                    }
                    HeartbeatLogMode::None => false,
                };
                if should_log {
                    heartbeat_log_pending_for_ping.store(true, Ordering::Relaxed);
                    tracing::info!("heartbeat: sent Ping");
                }
            }
        });

        let mut events = conn.subscribe();
        let mut incoming: HashMap<Uuid, IncomingTransfer> = HashMap::new();
        // Any inbound Pong/Ping proves the peer is alive; if 10s pass with no
        // such proof (heartbeat timeout), the connection is deemed dead.
        let mut last_alive = Instant::now();

        let cause = loop {
            let deadline = last_alive + Duration::from_secs(10);
            match tokio::time::timeout_at(deadline, events.recv()).await {
                Err(_elapsed) => {
                    tracing::warn!("heartbeat timeout: no Pong within 10s");
                    break DisconnectCause::Unexpected;
                }
                Ok(Err(_)) => {
                    tracing::warn!("event stream closed");
                    break DisconnectCause::Unexpected;
                }
                Ok(Ok(event)) => match event {
                    Event::PingReceived => {
                        if heartbeat_log_mode() == HeartbeatLogMode::Full {
                            tracing::info!("received Ping; replying Pong");
                        }
                        let _ = conn.send(Packet::Pong);
                        last_alive = Instant::now();
                    }
                    Event::PongReceived => {
                        match heartbeat_log_mode() {
                            HeartbeatLogMode::Full => {
                                tracing::info!("heartbeat pong received");
                            }
                            HeartbeatLogMode::Temporary => {
                                if heartbeat_log_pending.swap(false, Ordering::Relaxed) {
                                    tracing::info!("heartbeat pong received");
                                }
                            }
                            HeartbeatLogMode::None => {
                                heartbeat_log_pending.store(false, Ordering::Relaxed);
                            }
                        }
                        last_alive = Instant::now();
                    }
                    Event::ListDirectoryRequested { path } => {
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
                    Event::ShareFileRequested { path } => {
                        let _ = event_tx.send(Event::ShareFileRequested { path });
                        last_alive = Instant::now();
                    }
                    Event::ThumbnailRequested { path, .. } => {
                        let _ = conn.send(Packet::Error {
                            message: format!(
                                "thumbnail generation is not available on this endpoint for {path}"
                            ),
                        });
                    }
                    Event::SmsThreadsRequested => {
                        let _ = conn.send(Packet::Error {
                            message: "SMS threads are only available from the phone endpoint"
                                .to_string(),
                        });
                    }
                    Event::SmsMessagesRequested { thread_id } => {
                        let _ = conn.send(Packet::Error {
                            message: format!(
                                "SMS thread {thread_id} is only available from the phone endpoint"
                            ),
                        });
                    }
                    Event::SendSmsRequested { .. } => {
                        let _ = conn.send(Packet::Error {
                            message: "sending SMS from the desktop endpoint is not supported"
                                .to_string(),
                        });
                    }
                    Event::SmsSubscriptionsRequested
                    | Event::SendSmsViaSubscriptionRequested { .. } => {
                        let _ = conn.send(Packet::Error {
                            message: "SMS subscription operations are only available from the phone endpoint"
                                .to_string(),
                        });
                    }
                    Event::CallLogRequested => {
                        let _ = conn.send(Packet::Error {
                            message: "call log is only available from the phone endpoint"
                                .to_string(),
                        });
                    }
                    Event::SmsThreadsSyncRequested { .. }
                    | Event::SmsMessagesSyncRequested { .. }
                    | Event::CallLogSyncRequested { .. } => {
                        let _ = conn.send(Packet::Error {
                            message: "productivity sync is only available from the phone endpoint"
                                .to_string(),
                        });
                    }
                    Event::ComputerTelemetryRequested => {
                        let sender = sender.clone();
                        tokio::task::spawn_blocking(move || {
                            let telemetry = computer_telemetry();
                            let _ = sender.send(Packet::ComputerTelemetryUpdate { telemetry });
                        });
                    }
                    Event::DeviceActionRequested {
                        action: protocol::QuickActionType::LockPc,
                    } => {
                        let (success, message) = match lock_workstation() {
                            Ok(message) => (true, message),
                            Err(message) => (false, message),
                        };
                        let _ = conn.send(Packet::DeviceActionResult {
                            action: protocol::QuickActionType::LockPc,
                            success,
                            message,
                        });
                    }
                    Event::DeviceTelemetryRequested | Event::DeviceActionRequested { .. } => {
                        let _ = conn.send(Packet::Error {
                            message: "device telemetry and quick actions are only available from the phone endpoint"
                                .to_string(),
                        });
                    }
                    Event::NotificationDismissed { id } => {
                        let _ = event_tx.send(Event::NotificationDismissed { id });
                    }
                    Event::NotificationPosted { .. }
                    | Event::NotificationSyncResponse { .. }
                    | Event::NotificationSyncRequested
                    | Event::NotificationActionRequested { .. } => {
                        let _ = event_tx.send(event);
                    }
                    Event::ShowPhoneNotificationRequested { .. } => {
                        tracing::warn!(
                            "ignored phone-notification command received on the desktop endpoint"
                        );
                    }
                    Event::MediaCommandReceived { action } => {
                        let _ = event_tx.send(Event::MediaCommandReceived { action });
                    }
                    Event::FileOfferReceived {
                        transfer_id,
                        path,
                        size_bytes,
                    } => {
                        let _ = event_tx.send(Event::FileOfferReceived {
                            transfer_id,
                            path: path.clone(),
                            size_bytes,
                        });
                        match incoming_transfer_paths(&path).and_then(|(final_path, temp_path)| {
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
                                let _ = event_tx.send(Event::TransferFailed {
                                    transfer_id,
                                    reason,
                                });
                            }
                        }
                    }
                    Event::FileChunkReceived {
                        transfer_id,
                        sequence,
                        data,
                    } => {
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
                            tracing::warn!(%transfer_id, %reason, "canceling incoming file");
                            let failed = incoming.remove(&transfer_id).expect("entry exists");
                            let _ = std::fs::remove_file(failed.temp_path);
                            let _ = conn.send(Packet::FileCancel {
                                transfer_id,
                                reason: reason.clone(),
                            });
                            let _ = event_tx.send(Event::TransferFailed {
                                transfer_id,
                                reason,
                            });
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
                            let _ = event_tx.send(Event::TransferFailed {
                                transfer_id,
                                reason,
                            });
                            continue;
                        }
                        transfer.next_sequence += 1;
                        transfer.bytes_done += data.len() as u64;
                        let _ = conn.send(Packet::FileChunkAck {
                            transfer_id,
                            sequence,
                        });
                        let _ = event_tx.send(Event::TransferProgress {
                            transfer_id,
                            bytes_done: transfer.bytes_done,
                            bytes_total: transfer.bytes_total,
                        });
                    }
                    Event::FileCompleteReceived { transfer_id } => {
                        let Some(mut transfer) = incoming.remove(&transfer_id) else {
                            let _ = event_tx.send(Event::TransferComplete { transfer_id });
                            continue;
                        };
                        let result = transfer
                            .file
                            .flush()
                            .and_then(|_| transfer.file.seek(SeekFrom::End(0)).map(|_| ()))
                            .and_then(|_| {
                                std::fs::rename(&transfer.temp_path, &transfer.final_path)
                            });
                        match result {
                            Ok(()) => {
                                tracing::info!(%transfer_id, ?transfer.final_path, "incoming file complete");
                                let _ = event_tx.send(Event::TransferComplete { transfer_id });
                            }
                            Err(e) => {
                                let reason = format!("failed to finalize incoming file: {e}");
                                let _ = std::fs::remove_file(transfer.temp_path);
                                let _ = event_tx.send(Event::TransferFailed {
                                    transfer_id,
                                    reason,
                                });
                            }
                        }
                    }
                    Event::FileCancelReceived {
                        transfer_id,
                        reason,
                    } => {
                        if let Some(transfer) = incoming.remove(&transfer_id) {
                            let _ = std::fs::remove_file(transfer.temp_path);
                        }
                        let _ = event_tx.send(Event::FileCancelReceived {
                            transfer_id,
                            reason: reason.clone(),
                        });
                        let _ = event_tx.send(Event::TransferFailed {
                            transfer_id,
                            reason,
                        });
                    }
                    event @ (Event::FileAcceptReceived { .. }
                    | Event::FileRejectReceived { .. }
                    | Event::FileChunkAckReceived { .. }
                    | Event::FilePauseReceived { .. }
                    | Event::FileResumeReceived { .. }
                    | Event::FileRequestReceived { .. }
                    | Event::DirectoryListingReceived { .. }
                    | Event::ThumbnailDataReceived { .. }
                    | Event::SmsThreadListReceived { .. }
                    | Event::SmsMessagesReceived { .. }
                    | Event::SmsSubscriptionsReceived { .. }
                    | Event::SmsReceived { .. }
                    | Event::CallLogEntriesReceived { .. }
                    | Event::CallLogEntryAdded { .. }
                    | Event::DeviceTelemetryReceived { .. }
                    | Event::ComputerTelemetryReceived { .. }
                    | Event::DeviceActionResultReceived { .. }
                    | Event::ClipboardUpdateReceived { .. }
                    | Event::MediaStateChanged { .. }) => {
                        let _ = event_tx.send(event);
                    }
                    Event::TransferProgress { .. }
                    | Event::TransferComplete { .. }
                    | Event::TransferFailed { .. } => {}
                    // StateChanged is emitted only by the manager's own event
                    // channel, never by a connection's read loop. The pairing
                    // events are likewise emitted only around connect/pairing;
                    // ignore any late copies during steady state.
                    Event::StateChanged { .. }
                    | Event::ReconnectAttempt { .. }
                    | Event::PairingRequired { .. }
                    | Event::PairingConfirmed
                    | Event::PairingRejected
                    | Event::TrustedPeerKeyChanged { .. }
                    | Event::UntrustedPeerRejected { .. }
                    | Event::PairingModeOpened { .. }
                    | Event::PairingModeClosed
                    | Event::PeerIdentityValidated { .. } => {}
                    Event::DeviceInfoReceived {
                        device_id,
                        name,
                        platform,
                        capabilities,
                    } => {
                        tracing::info!(%device_id, %name, ?platform, ?capabilities, "received DeviceInfo");
                    }
                    Event::ErrorReceived { message } => {
                        tracing::warn!(%message, "received Error event");
                        let _ = event_tx.send(Event::ErrorReceived { message });
                    }
                    Event::Connected { device_id } => {
                        tracing::info!(%device_id, "peer (re)connected");
                    }
                    Event::Disconnected { reason } => {
                        tracing::info!(%reason, "disconnected");
                        if reason == GOODBYE_REASON {
                            self.transition(
                                event_tx,
                                ConnectionState::Connected,
                                ConnectionState::Disconnected(reason),
                            )
                            .await;
                            break DisconnectCause::Clean;
                        }
                        break DisconnectCause::Unexpected;
                    }
                },
            }
        };

        heartbeat.abort();
        transfer_task.abort();
        if let Some(slot) = &self.active_outgoing {
            if let Ok(mut guard) = slot.lock() {
                *guard = None;
            }
        }
        if let Some(slot) = &self.active_transfer {
            if let Ok(mut guard) = slot.lock() {
                *guard = None;
            }
        }
        cause
    }

    async fn transition(
        &self,
        event_tx: &broadcast::Sender<Event>,
        from: ConnectionState,
        to: ConnectionState,
    ) {
        let _ = event_tx.send(Event::StateChanged { from, to });
    }
}
