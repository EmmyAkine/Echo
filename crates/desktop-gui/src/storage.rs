//! Local persistence used by the desktop GUI.

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

/// Returns Echo's per-user data directory.
pub(crate) fn echo_data_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("Echo")
}

fn clipboard_sync_setting_path() -> PathBuf {
    echo_data_dir().join("clipboard-sync.enabled")
}

fn desktop_settings_path() -> PathBuf {
    echo_data_dir().join("settings.json")
}

fn default_cli_control_enabled() -> bool {
    true
}

/// Preferences that have a real desktop-side effect and survive app restarts.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DeviceFeatureSettings {
    pub(crate) notifications_sync: bool,
    pub(crate) messages: bool,
    pub(crate) calls: bool,
    pub(crate) files: bool,
    pub(crate) clipboard_sync: bool,
    pub(crate) audio: bool,
}

impl Default for DeviceFeatureSettings {
    fn default() -> Self {
        Self {
            notifications_sync: true,
            messages: true,
            calls: true,
            files: true,
            clipboard_sync: false,
            audio: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DesktopSettings {
    pub(crate) desktop_notifications: bool,
    pub(crate) notification_sound: String,
    pub(crate) privacy_mode: bool,
    pub(crate) launch_on_startup: bool,
    pub(crate) theme: String,
    #[serde(default = "default_cli_control_enabled")]
    pub(crate) cli_control_enabled: bool,
    pub(crate) notifications_sync: bool,
    pub(crate) messages: bool,
    pub(crate) calls: bool,
    pub(crate) files: bool,
    pub(crate) audio: bool,
    #[serde(default)]
    pub(crate) device_features: BTreeMap<String, DeviceFeatureSettings>,
    pub(crate) received_files_location: Option<String>,
}

impl Default for DesktopSettings {
    fn default() -> Self {
        Self {
            desktop_notifications: true,
            notification_sound: "Windows Default / Subdued Chime".to_owned(),
            privacy_mode: false,
            launch_on_startup: false,
            theme: "System".to_owned(),
            cli_control_enabled: true,
            notifications_sync: true,
            messages: true,
            calls: true,
            files: true,
            audio: true,
            device_features: BTreeMap::new(),
            received_files_location: None,
        }
    }
}

pub(crate) fn load_desktop_settings() -> DesktopSettings {
    let path = desktop_settings_path();
    match std::fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_else(|error| {
            tracing::warn!(path = %path.display(), %error, "desktop settings could not be decoded");
            DesktopSettings::default()
        }),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => DesktopSettings::default(),
        Err(error) => {
            tracing::warn!(path = %path.display(), %error, "desktop settings could not be loaded");
            DesktopSettings::default()
        }
    }
}

pub(crate) fn persist_desktop_settings(settings: &DesktopSettings) -> Result<(), String> {
    let path = desktop_settings_path();
    let directory = path.parent().ok_or_else(|| "settings path has no parent directory".to_owned())?;
    std::fs::create_dir_all(directory).map_err(|error| error.to_string())?;
    let body = serde_json::to_string_pretty(settings).map_err(|error| error.to_string())?;
    std::fs::write(path, body).map_err(|error| error.to_string())
}

/// Loads the persisted clipboard-sync preference, if one exists.
pub(crate) fn load_clipboard_sync_setting() -> Option<bool> {
    let path = clipboard_sync_setting_path();
    match std::fs::read_to_string(&path) {
        Ok(value) => match value.trim() {
            "true" => Some(true),
            "false" => Some(false),
            value => {
                tracing::warn!(path = %path.display(), value, "clipboard sync setting is invalid");
                None
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => {
            tracing::warn!(path = %path.display(), %error, "clipboard sync setting could not be loaded");
            None
        }
    }
}

/// Persists the clipboard-sync preference for the next application launch.
pub(crate) fn persist_clipboard_sync_setting(enabled: bool) -> Result<(), String> {
    let path = clipboard_sync_setting_path();
    let directory = path
        .parent()
        .ok_or_else(|| "clipboard setting path has no parent directory".to_owned())?;
    std::fs::create_dir_all(directory).map_err(|error| error.to_string())?;
    std::fs::write(&path, enabled.to_string()).map_err(|error| error.to_string())
}

/// SQLite-backed notification cache used to keep notifications across restarts.
pub(crate) struct NotificationStore {
    pub(crate) connection: Mutex<Connection>,
}

impl NotificationStore {
    /// Opens the notification database and creates its schema when necessary.
    pub(crate) fn open() -> Result<Self, String> {
        let directory = echo_data_dir();
        std::fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
        let connection = Connection::open(directory.join("notifications.sqlite3"))
            .map_err(|error| error.to_string())?;
        Self::from_connection(connection)
    }

    /// Initializes a notification store around an existing SQLite connection.
    pub(crate) fn from_connection(connection: Connection) -> Result<Self, String> {
        connection.execute_batch("CREATE TABLE IF NOT EXISTS notifications (id TEXT PRIMARY KEY, package_name TEXT NOT NULL, app_name TEXT NOT NULL, title TEXT NOT NULL, body TEXT NOT NULL, timestamp_unix INTEGER NOT NULL, icon_base64 TEXT, can_reply INTEGER NOT NULL, actions_json TEXT NOT NULL, created_at INTEGER NOT NULL DEFAULT (unixepoch()));").map_err(|error| error.to_string())?;
        Ok(Self {
            connection: Mutex::new(connection),
        })
    }

    /// Inserts or updates one Android notification in the local cache.
    pub(crate) fn upsert(
        &self,
        notification: &protocol::NotificationPostedData,
    ) -> Result<(), String> {
        let actions =
            serde_json::to_string(&notification.actions).map_err(|error| error.to_string())?;
        self.connection.lock().map_err(|_| "notification database lock poisoned".to_owned())?.execute("INSERT INTO notifications (id, package_name, app_name, title, body, timestamp_unix, icon_base64, can_reply, actions_json) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) ON CONFLICT(id) DO UPDATE SET package_name=excluded.package_name, app_name=excluded.app_name, title=excluded.title, body=excluded.body, timestamp_unix=excluded.timestamp_unix, icon_base64=excluded.icon_base64, can_reply=excluded.can_reply, actions_json=excluded.actions_json", params![notification.id, notification.package_name, notification.app_name, notification.title, notification.body, notification.timestamp_unix as i64, notification.app_icon_base64, notification.can_reply, actions]).map_err(|error| error.to_string())?;
        Ok(())
    }

    /// Removes one notification from the cache.
    pub(crate) fn remove(&self, id: &str) -> Result<(), String> {
        self.connection
            .lock()
            .map_err(|_| "notification database lock poisoned".to_owned())?
            .execute("DELETE FROM notifications WHERE id=?1", params![id])
            .map_err(|error| error.to_string())?;
        Ok(())
    }

    /// Removes all cached notifications.
    pub(crate) fn clear(&self) -> Result<(), String> {
        self.connection
            .lock()
            .map_err(|_| "notification database lock poisoned".to_owned())?
            .execute("DELETE FROM notifications", [])
            .map_err(|error| error.to_string())?;
        Ok(())
    }

    /// Replaces the cache with the phone's current notification snapshot.
    pub(crate) fn replace_snapshot(
        &self,
        notifications: &[protocol::NotificationPostedData],
    ) -> Result<(), String> {
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| "notification database lock poisoned".to_owned())?;
        let transaction = connection
            .transaction()
            .map_err(|error| error.to_string())?;
        transaction
            .execute("DELETE FROM notifications", [])
            .map_err(|error| error.to_string())?;
        for notification in notifications {
            let actions =
                serde_json::to_string(&notification.actions).map_err(|error| error.to_string())?;
            transaction.execute("INSERT INTO notifications (id, package_name, app_name, title, body, timestamp_unix, icon_base64, can_reply, actions_json) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)", params![notification.id, notification.package_name, notification.app_name, notification.title, notification.body, notification.timestamp_unix as i64, notification.app_icon_base64, notification.can_reply, actions]).map_err(|error| error.to_string())?;
        }
        transaction.commit().map_err(|error| error.to_string())
    }

    /// Returns cached notifications ordered from newest to oldest.
    pub(crate) fn list(&self) -> Result<Vec<protocol::NotificationPostedData>, String> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| "notification database lock poisoned".to_owned())?;
        let mut statement = connection.prepare("SELECT id, package_name, app_name, title, body, timestamp_unix, icon_base64, can_reply, actions_json FROM notifications ORDER BY timestamp_unix DESC").map_err(|error| error.to_string())?;
        let rows = statement
            .query_map([], |row| {
                let actions_json: String = row.get(8)?;
                Ok(protocol::NotificationPostedData {
                    id: row.get(0)?,
                    package_name: row.get(1)?,
                    app_name: row.get(2)?,
                    title: row.get(3)?,
                    body: row.get(4)?,
                    timestamp_unix: row.get::<_, i64>(5)?.max(0) as u64,
                    app_icon_base64: row.get(6)?,
                    can_reply: row.get(7)?,
                    actions: serde_json::from_str(&actions_json).unwrap_or_default(),
                })
            })
            .map_err(|error| error.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())
    }
}
