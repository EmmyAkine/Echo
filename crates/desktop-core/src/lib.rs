//! Echo desktop core (Milestone 17).
//!
//! The single shared desktop application type behind both the terminal CLI and
//! the GUI. Everything that is not console/UI I/O lives here: device identity
//! + key persistence, mutual-TLS configs, the trust store, the event broadcast
//! channel, the connection lifecycle, and the pairing gate — exposed through a
//! small [`EchoApp`] API that both front-ends consume identically.

pub mod identity;
pub mod local_control;

use identity::{FileIdentityStore, FileKeyStore};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use protocol::{Capabilities, Packet, Platform, PROTOCOL_VERSION};
use transport::keys as keys;
use transport::keys::KeyStore;
use transport::trust::{FileTrustStore, PairingContext, PairingControl, TrustStore};
use transport::{Event, IdentityStore, TCP_PORT};
use uuid::Uuid;

/// The desktop application, wired once and shared by the CLI and the GUI.
///
/// A single shared [`PairingControl`] is held here and cloned into each fresh
/// [`PairingContext`] the lifecycle builds, so whichever front-end drives
/// `confirm_pairing()`/`reject_pairing()` reaches the *same* pending prompt as
/// the manager. (`PairingContext` is not `Clone`; `PairingControl` is, and its
/// inner `Arc<Mutex<…>>` is what must be shared.) The trust file is re-read per
/// connection so confirmations persist across restarts.
pub struct EchoApp {
    identity: FileIdentityStore,
    device_id: Uuid,
    local_fp: [u8; 32],
    tls_client: transport::tls::TlsClientConfig,
    tls_server: transport::tls::TlsServerConfig,
    trust_path: PathBuf,
    event_tx: tokio::sync::broadcast::Sender<Event>,
    control: PairingControl,
    active_outgoing: Arc<Mutex<Option<tokio::sync::mpsc::UnboundedSender<Packet>>>>,
    active_transfer: Arc<Mutex<Option<tokio::sync::mpsc::UnboundedSender<Packet>>>>,
}

impl EchoApp {
    /// Load (or create) identity + signing key + self-signed cert, build the
    /// mutual-TLS configs, and open the shared event channel.
    pub fn new(
        identity: FileIdentityStore,
        keystore: FileKeyStore,
        trust_path: impl Into<PathBuf>,
    ) -> std::io::Result<Self> {
        let device_id = identity.get_or_create_device_id();
        tracing::info!(%device_id, "device id loaded");

        let key = keystore.get_or_create_keypair();
        let cert = match keys::build_self_signed_cert(&key) {
            Ok(c) => c,
            Err(e) => {
                tracing::error!(error = %e, "failed to build self-signed device cert; cannot run TLS");
                return Err(std::io::Error::new(std::io::ErrorKind::Other, "cert build failed"));
            }
        };
        let local_fp = keys::cert_fingerprint(cert.der().as_ref());
        tracing::info!(fingerprint = %keys::fingerprint_hex(&local_fp), "device cert fingerprint");

        let tls_client = transport::tls::client_config(&key, &cert).map_err(|e| {
            std::io::Error::new(std::io::ErrorKind::Other, format!("tls client config: {e}"))
        })?;
        let tls_server = transport::tls::server_config(&key, &cert).map_err(|e| {
            std::io::Error::new(std::io::ErrorKind::Other, format!("tls server config: {e}"))
        })?;

        let (event_tx, _) = tokio::sync::broadcast::channel::<Event>(32);
        tracing::info!("desktop core ready: session = {device_id} (waiting for a front-end)");

        Ok(Self {
            identity,
            device_id,
            local_fp,
            tls_client,
            tls_server,
            trust_path: trust_path.into(),
            event_tx,
            control: PairingControl::new(),
            active_outgoing: Arc::new(Mutex::new(None)),
            active_transfer: Arc::new(Mutex::new(None)),
        })
    }

    /// The stable device UUID (Milestone 4).
    pub fn device_id(&self) -> Uuid {
        self.device_id
    }

    /// This device's cert fingerprint — the value its peer pairs against.
    pub fn local_fingerprint(&self) -> [u8; 32] {
        self.local_fp
    }

    /// Return the persisted display name for a trusted peer device.
    pub fn trusted_device_name(&self, device_id: Uuid) -> Option<String> {
        FileTrustStore::new(self.trust_path.clone())
            .entries()
            .into_iter()
            .find(|(_, record)| record.device_id == Some(device_id))
            .filter(|(_, record)| !record.display_name.trim().is_empty())
            .map(|(_, record)| record.display_name)
    }

    /// Return every trusted mobile device together with its persisted display
    /// name. The desktop settings UI uses this to scope feature switches to a
    /// specific paired device instead of treating them as global toggles.
    pub fn trusted_devices(&self) -> Vec<(Uuid, String)> {
        let mut devices = std::collections::BTreeMap::<Uuid, String>::new();
        for (_, record) in FileTrustStore::new(self.trust_path.clone()).entries() {
            let Some(device_id) = record.device_id else {
                continue;
            };
            let name = record.display_name.trim();
            devices
                .entry(device_id)
                .and_modify(|existing| {
                    if existing.trim().is_empty() && !name.is_empty() {
                        *existing = name.to_owned();
                    }
                })
                .or_insert_with(|| name.to_owned());
        }
        devices.into_iter().collect()
    }

    /// Keep the stored human-readable trusted-peer name in sync with the
    /// peer's latest DeviceInfo advertisement.
    pub fn update_trusted_device_name(&self, device_id: Uuid, display_name: &str) {
        let display_name = display_name.trim();
        if display_name.is_empty() {
            return;
        }

        let store = FileTrustStore::new(self.trust_path.clone());
        if let Some((fingerprint, _)) = store
            .entries()
            .into_iter()
            .find(|(_, record)| record.device_id == Some(device_id))
        {
            store.rename_hex(&fingerprint, display_name);
        }
    }

    /// Forget one paired peer so its next connection must go through pairing again.
    pub fn forget_trusted_device(&self, device_id: Uuid) -> bool {
        let store = FileTrustStore::new(self.trust_path.clone());
        let fingerprints: Vec<String> = store
            .entries()
            .into_iter()
            .filter(|(_, record)| record.device_id == Some(device_id))
            .map(|(fingerprint, _)| fingerprint)
            .collect();
        if fingerprints.is_empty() {
            return false;
        }
        for fingerprint in fingerprints {
            store.forget_hex(&fingerprint);
        }
        true
    }

    /// The underlying identity store, for callers needing the raw trait (e.g.
    /// the phone-role simulator advertising this device's UUID).
    pub fn identity_store(&self) -> &dyn IdentityStore {
        &self.identity
    }

    /// The mutual-TLS server config built from this device's keypair + cert.
    pub fn server_config(&self) -> transport::tls::TlsServerConfig {
        self.tls_server.clone()
    }

    /// Subscribe to the connection-lifecycle event stream.
    pub fn subscribe(&self) -> tokio::sync::broadcast::Receiver<Event> {
        self.event_tx.subscribe()
    }

    /// A handle that answers the *current* pending pairing prompt. Cloning shares
    /// the same gate as the running manager, so confirm/reject are seen on both sides.
    pub fn pairing_control(&self) -> PairingControl {
        self.control.clone()
    }

    /// Build the desktop identity sent after the TCP handshake. The phone's
    /// discovery response identifies the phone to the desktop, but the phone
    /// otherwise has no way to learn the desktop's human-readable name.
    pub fn local_device_info(&self) -> Packet {
        let name = std::env::var("COMPUTERNAME")
            .or_else(|_| std::env::var("HOSTNAME"))
            .ok()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| "Echo Desktop".to_owned());
        Packet::DeviceInfo {
            device_id: self.device_id,
            name,
            platform: Platform::Windows,
            protocol_version: PROTOCOL_VERSION,
            tcp_port: TCP_PORT,
            capabilities: Capabilities::FILE_TRANSFER,
        }
    }

    /// Approve the pending pairing prompt, if one is awaiting an answer.
    pub fn confirm_pairing(&self) {
        self.control.confirm_pairing("");
    }

    /// Refuse the pending pairing prompt, if one is awaiting an answer.
    pub fn reject_pairing(&self) {
        self.control.reject_pairing();
    }

    /// Send a protocol packet on the current connected session.
    pub fn send_packet(&self, packet: Packet) -> std::io::Result<()> {
        Self::send_from_slot(&self.active_outgoing, packet)
    }

    pub fn send_transfer_packet(&self, packet: Packet) -> std::io::Result<()> {
        Self::send_from_slot(&self.active_transfer, packet)
    }

    fn send_from_slot(
        slot: &Arc<Mutex<Option<tokio::sync::mpsc::UnboundedSender<Packet>>>>,
        packet: Packet,
    ) -> std::io::Result<()> {
        let sender = slot
            .lock()
            .ok()
            .and_then(|guard| guard.clone())
            .ok_or_else(|| {
                std::io::Error::new(std::io::ErrorKind::NotConnected, "Echo is not connected")
            })?;
        sender.send(packet).map_err(|_| {
            std::io::Error::new(std::io::ErrorKind::BrokenPipe, "Echo connection is closed")
        })
    }

    /// Ask the active phone session to close cleanly before the desktop stops
    /// its lifecycle. Dropping the task alone leaves the phone waiting for a
    /// heartbeat timeout and makes the connection toggle look cosmetic.
    pub fn send_goodbye(&self) -> bool {
        Self::send_from_slot(&self.active_outgoing, protocol::Packet::Goodbye).is_ok()
    }

    /// Start the unified connection lifecycle (discover → connect → heartbeat,
    /// with M7-style reconnection) on a new task, returning its join handle so
    /// the caller can drive the pairing stdin loop beside it.
    pub fn start_connection(&self) -> tokio::task::JoinHandle<()> {
        self.start_connection_to(None)
    }

    /// Start the connection lifecycle while optionally restricting discovery
    /// to one trusted device UUID.
    pub fn start_connection_to(&self, target_device_id: Option<Uuid>) -> tokio::task::JoinHandle<()> {
        let mut pairing = self.fresh_pairing();
        pairing.control = self.control.clone();
        let mut manager = transport::manager::ConnectionManager::new(
            self.tls_client.clone(),
            pairing,
        )
        .with_target_device_id(target_device_id)
        .with_local_device_info(self.local_device_info())
        .with_active_outgoing(self.active_outgoing.clone())
        .with_active_transfer(self.active_transfer.clone());
        let event_tx = self.event_tx.clone();
        tokio::spawn(async move { manager.run(event_tx).await })
    }

    /// Build a fresh [`PairingContext`] for one connection: a new trust-store
    /// handle over the same file, plus the shared pairing control.
    fn fresh_pairing(&self) -> PairingContext {
        let trust: Arc<dyn TrustStore> =
            Arc::new(FileTrustStore::new(self.trust_path.clone()));
        PairingContext::new(self.local_fp, trust)
    }
}
