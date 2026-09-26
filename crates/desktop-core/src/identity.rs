//! Device identity persistence for the desktop build.
//!
//! Two stores live here, both plain-text files in the working directory for the
//! MVP:
//!
//! * [`FileIdentityStore`] — the device UUID (Milestone 4).
//! * [`FileKeyStore`] — the persistent Ed25519 signing key (Milestone 11),
//!   stored as lowercase hex of the 32-byte seed.

use std::path::PathBuf;

use ed25519_dalek::SigningKey;
use transport::keys::{self, KeyStore};
use transport::IdentityStore;
use uuid::Uuid;

/// An [`IdentityStore`] backed by a file containing the UUID string.
pub struct FileIdentityStore {
    path: PathBuf,
}

impl FileIdentityStore {
    /// Create a store persisting the identity at `path`.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }
}

impl IdentityStore for FileIdentityStore {
    fn get_or_create_device_id(&self) -> Uuid {
        // TODO: move to a proper per-user config dir (e.g. %APPDATA%\Echo)
        // before any real release — a file in the working directory is fine
        // for the MVP.
        if let Ok(contents) = std::fs::read_to_string(&self.path) {
            if let Ok(id) = Uuid::parse_str(contents.trim()) {
                return id;
            }
            tracing::warn!(
                path = ?self.path,
                "identity file holds an invalid UUID; generating a new one"
            );
        }

        let id = Uuid::new_v4();
        match std::fs::write(&self.path, id.to_string()) {
            Ok(()) => tracing::info!(path = ?self.path, "persisted new device id"),
            Err(e) => tracing::warn!(
                error = %e,
                path = ?self.path,
                "failed to persist device id; running with an in-memory UUID"
            ),
        }
        id
    }
}

/// A [`KeyStore`] backed by a file containing the 32-byte seed as hex (Milestone 11).
pub struct FileKeyStore {
    path: PathBuf,
}

impl FileKeyStore {
    /// Create a store persisting the signing key at `path`.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }
}

impl KeyStore for FileKeyStore {
    fn get_or_create_keypair(&self) -> SigningKey {
        if let Ok(contents) = std::fs::read_to_string(&self.path) {
            if let Some(key) = keys::seed_from_hex(&contents) {
                return key;
            }
            tracing::warn!(
                path = ?self.path,
                "key file holds an invalid seed; generating a new one"
            );
        }

        let key = keys::new_signing_key();
        match std::fs::write(&self.path, keys::seed_hex(&key)) {
            Ok(()) => tracing::info!(path = ?self.path, "persisted new signing key"),
            Err(e) => tracing::warn!(
                error = %e,
                path = ?self.path,
                "failed to persist signing key; running with an ephemeral key"
            ),
        }
        key
    }
}