//! Device identity persistence for the desktop build.
//!
//! [`FileIdentityStore`] stores the device UUID in a plain-text file. For the
//! MVP this sits in the working directory; see the TODO in
//! `get_or_create_device_id` about the eventual per-user config directory.

use std::path::PathBuf;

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
