use protocol::{CallDirection, CallLogEntry, SmsMessage, SmsThreadSummary};
use rusqlite::{params, Connection};
use std::path::PathBuf;
use std::sync::Mutex;

pub struct ProductivityStore {
    connection: Mutex<Connection>,
}

impl ProductivityStore {
    pub fn open() -> Result<Self, String> {
        let directory = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join("Echo");
        std::fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
        let connection = Connection::open(directory.join("productivity.sqlite3"))
            .map_err(|error| error.to_string())?;
        Self::from_connection(connection)
    }

    fn from_connection(connection: Connection) -> Result<Self, String> {
        connection
            .execute_batch(
                "PRAGMA foreign_keys = ON;
                 CREATE TABLE IF NOT EXISTS sms_threads (
                     thread_id TEXT PRIMARY KEY,
                     display_name TEXT NOT NULL,
                     snippet TEXT NOT NULL,
                     latest_timestamp_unix INTEGER NOT NULL,
                     unread_count INTEGER NOT NULL DEFAULT 0
                 );
                 CREATE INDEX IF NOT EXISTS idx_sms_threads_timestamp
                     ON sms_threads(latest_timestamp_unix DESC);

                 CREATE TABLE IF NOT EXISTS sms_messages (
                     id TEXT PRIMARY KEY,
                     thread_id TEXT NOT NULL,
                     address TEXT NOT NULL,
                     body TEXT NOT NULL,
                     timestamp_unix INTEGER NOT NULL,
                     message_type INTEGER NOT NULL,
                     FOREIGN KEY(thread_id) REFERENCES sms_threads(thread_id) ON DELETE CASCADE
                 );
                 CREATE INDEX IF NOT EXISTS idx_sms_messages_thread_time
                     ON sms_messages(thread_id, timestamp_unix ASC);

                 CREATE TABLE IF NOT EXISTS call_logs (
                     id TEXT PRIMARY KEY,
                     number TEXT NOT NULL,
                     contact_name TEXT,
                     timestamp_unix INTEGER NOT NULL,
                     duration_seconds INTEGER NOT NULL,
                     direction TEXT NOT NULL
                 );
                 CREATE INDEX IF NOT EXISTS idx_call_logs_timestamp
                     ON call_logs(timestamp_unix DESC);",
            )
            .map_err(|error| error.to_string())?;
        Ok(Self {
            connection: Mutex::new(connection),
        })
    }

    pub fn upsert_sms_threads(&self, threads: &[SmsThreadSummary]) -> Result<(), String> {
        let mut connection = self.lock()?;
        let transaction = connection
            .transaction()
            .map_err(|error| error.to_string())?;
        for thread in threads {
            transaction
                .execute(
                    "INSERT INTO sms_threads
                         (thread_id, display_name, snippet, latest_timestamp_unix, unread_count)
                     VALUES (?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT(thread_id) DO UPDATE SET
                         display_name=excluded.display_name,
                         snippet=CASE
                             WHEN excluded.latest_timestamp_unix >= sms_threads.latest_timestamp_unix
                             THEN excluded.snippet ELSE sms_threads.snippet
                         END,
                         latest_timestamp_unix=MAX(
                             sms_threads.latest_timestamp_unix,
                             excluded.latest_timestamp_unix
                         ),
                         unread_count=CASE
                             WHEN excluded.latest_timestamp_unix >= sms_threads.latest_timestamp_unix
                             THEN excluded.unread_count ELSE sms_threads.unread_count
                         END",
                    params![
                        thread.thread_id,
                        thread.display_name,
                        thread.last_body,
                        as_i64(thread.timestamp_unix),
                        i64::from(thread.unread_count),
                    ],
                )
                .map_err(|error| error.to_string())?;
        }
        transaction.commit().map_err(|error| error.to_string())
    }

    pub fn sms_threads(&self) -> Result<Vec<SmsThreadSummary>, String> {
        let connection = self.lock()?;
        let mut statement = connection
            .prepare(
                "SELECT thread_id, display_name, snippet, latest_timestamp_unix, unread_count
                 FROM sms_threads
                 ORDER BY latest_timestamp_unix DESC, thread_id ASC",
            )
            .map_err(|error| error.to_string())?;
        let rows = statement
            .query_map([], |row| {
                Ok(SmsThreadSummary {
                    thread_id: row.get(0)?,
                    display_name: row.get(1)?,
                    last_body: row.get(2)?,
                    timestamp_unix: nonnegative_u64(row.get(3)?),
                    unread_count: nonnegative_u32(row.get(4)?),
                })
            })
            .map_err(|error| error.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())
    }

    pub fn sms_thread(&self, thread_id: &str) -> Result<Option<SmsThreadSummary>, String> {
        let connection = self.lock()?;
        let mut statement = connection
            .prepare(
                "SELECT thread_id, display_name, snippet, latest_timestamp_unix, unread_count
                 FROM sms_threads WHERE thread_id=?1",
            )
            .map_err(|error| error.to_string())?;
        let mut rows = statement
            .query(params![thread_id])
            .map_err(|error| error.to_string())?;
        let Some(row) = rows.next().map_err(|error| error.to_string())? else {
            return Ok(None);
        };
        Ok(Some(SmsThreadSummary {
            thread_id: row.get(0).map_err(|error| error.to_string())?,
            display_name: row.get(1).map_err(|error| error.to_string())?,
            last_body: row.get(2).map_err(|error| error.to_string())?,
            timestamp_unix: nonnegative_u64(row.get(3).map_err(|error| error.to_string())?),
            unread_count: nonnegative_u32(row.get(4).map_err(|error| error.to_string())?),
        }))
    }

    pub fn latest_sms_thread_timestamp(&self) -> Result<u64, String> {
        self.max_timestamp("SELECT MAX(latest_timestamp_unix) FROM sms_threads", [])
    }

    pub fn upsert_sms_messages(
        &self,
        thread_id: &str,
        messages: &[SmsMessage],
    ) -> Result<(), String> {
        if messages.is_empty() {
            return Ok(());
        }
        let mut connection = self.lock()?;
        let transaction = connection
            .transaction()
            .map_err(|error| error.to_string())?;
        let newest = messages
            .iter()
            .max_by_key(|message| message.timestamp_unix)
            .expect("non-empty message slice has a newest item");
        transaction
            .execute(
                "INSERT INTO sms_threads
                     (thread_id, display_name, snippet, latest_timestamp_unix, unread_count)
                 VALUES (?1, ?2, ?3, ?4, 0)
                 ON CONFLICT(thread_id) DO UPDATE SET
                     display_name=CASE
                         WHEN sms_threads.display_name='' THEN excluded.display_name
                         ELSE sms_threads.display_name
                     END,
                     snippet=CASE
                         WHEN excluded.latest_timestamp_unix >= sms_threads.latest_timestamp_unix
                         THEN excluded.snippet ELSE sms_threads.snippet
                     END,
                     latest_timestamp_unix=MAX(
                         sms_threads.latest_timestamp_unix,
                         excluded.latest_timestamp_unix
                     )",
                params![
                    thread_id,
                    newest.address,
                    newest.body,
                    as_i64(newest.timestamp_unix),
                ],
            )
            .map_err(|error| error.to_string())?;
        for message in messages {
            transaction
                .execute(
                    "INSERT INTO sms_messages
                         (id, thread_id, address, body, timestamp_unix, message_type)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                     ON CONFLICT(id) DO UPDATE SET
                         thread_id=excluded.thread_id,
                         address=excluded.address,
                         body=excluded.body,
                         timestamp_unix=excluded.timestamp_unix,
                         message_type=excluded.message_type",
                    params![
                        message.id,
                        thread_id,
                        message.address,
                        message.body,
                        as_i64(message.timestamp_unix),
                        if message.outgoing { 2_i64 } else { 1_i64 },
                    ],
                )
                .map_err(|error| error.to_string())?;
        }
        transaction.commit().map_err(|error| error.to_string())
    }

    pub fn sms_messages(&self, thread_id: &str) -> Result<Vec<SmsMessage>, String> {
        let connection = self.lock()?;
        let mut statement = connection
            .prepare(
                "SELECT id, address, body, timestamp_unix, message_type
                 FROM sms_messages
                 WHERE thread_id=?1
                 ORDER BY timestamp_unix ASC, id ASC",
            )
            .map_err(|error| error.to_string())?;
        let rows = statement
            .query_map(params![thread_id], |row| {
                Ok(SmsMessage {
                    id: row.get(0)?,
                    address: row.get(1)?,
                    body: row.get(2)?,
                    timestamp_unix: nonnegative_u64(row.get(3)?),
                    outgoing: row.get::<_, i64>(4)? == 2,
                })
            })
            .map_err(|error| error.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())
    }

    pub fn latest_sms_message_timestamp(&self, thread_id: &str) -> Result<u64, String> {
        self.max_timestamp(
            "SELECT MAX(timestamp_unix) FROM sms_messages WHERE thread_id=?1",
            params![thread_id],
        )
    }

    pub fn upsert_call_logs(&self, entries: &[CallLogEntry]) -> Result<(), String> {
        let mut connection = self.lock()?;
        let transaction = connection
            .transaction()
            .map_err(|error| error.to_string())?;
        for entry in entries {
            transaction
                .execute(
                    "INSERT INTO call_logs
                         (id, number, contact_name, timestamp_unix, duration_seconds, direction)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                     ON CONFLICT(id) DO UPDATE SET
                         number=excluded.number,
                         contact_name=excluded.contact_name,
                         timestamp_unix=excluded.timestamp_unix,
                         duration_seconds=excluded.duration_seconds,
                         direction=excluded.direction",
                    params![
                        call_cache_id(entry),
                        entry.number,
                        entry.contact_name,
                        as_i64(entry.timestamp_unix),
                        i64::from(entry.duration_seconds),
                        direction_text(entry.direction),
                    ],
                )
                .map_err(|error| error.to_string())?;
        }
        transaction.commit().map_err(|error| error.to_string())
    }

    pub fn call_logs(&self) -> Result<Vec<CallLogEntry>, String> {
        let connection = self.lock()?;
        let mut statement = connection
            .prepare(
                "SELECT number, contact_name, timestamp_unix, duration_seconds, direction
                 FROM call_logs
                 ORDER BY timestamp_unix DESC, id ASC",
            )
            .map_err(|error| error.to_string())?;
        let rows = statement
            .query_map([], |row| {
                let direction: String = row.get(4)?;
                Ok(CallLogEntry {
                    number: row.get(0)?,
                    contact_name: row.get(1)?,
                    timestamp_unix: nonnegative_u64(row.get(2)?),
                    duration_seconds: nonnegative_u32(row.get(3)?),
                    direction: parse_direction(&direction),
                })
            })
            .map_err(|error| error.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())
    }

    pub fn latest_call_timestamp(&self) -> Result<u64, String> {
        self.max_timestamp("SELECT MAX(timestamp_unix) FROM call_logs", [])
    }

    fn max_timestamp<P>(&self, sql: &str, params: P) -> Result<u64, String>
    where
        P: rusqlite::Params,
    {
        let connection = self.lock()?;
        let value = connection
            .query_row(sql, params, |row| row.get::<_, Option<i64>>(0))
            .map_err(|error| error.to_string())?;
        Ok(value.map(nonnegative_u64).unwrap_or(0))
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Connection>, String> {
        self.connection
            .lock()
            .map_err(|_| "productivity database lock poisoned".to_owned())
    }
}

fn as_i64(value: u64) -> i64 {
    value.min(i64::MAX as u64) as i64
}

fn nonnegative_u64(value: i64) -> u64 {
    value.max(0) as u64
}

fn nonnegative_u32(value: i64) -> u32 {
    value.clamp(0, i64::from(u32::MAX)) as u32
}

fn direction_text(direction: CallDirection) -> &'static str {
    match direction {
        CallDirection::Incoming => "incoming",
        CallDirection::Outgoing => "outgoing",
        CallDirection::Missed => "missed",
    }
}

fn parse_direction(value: &str) -> CallDirection {
    match value {
        "outgoing" => CallDirection::Outgoing,
        "missed" => CallDirection::Missed,
        _ => CallDirection::Incoming,
    }
}

fn call_cache_id(entry: &CallLogEntry) -> String {
    format!(
        "{}\u{1f}{}\u{1f}{}\u{1f}{}",
        entry.number,
        entry.timestamp_unix,
        direction_text(entry.direction),
        entry.duration_seconds
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> ProductivityStore {
        ProductivityStore::from_connection(Connection::open_in_memory().unwrap()).unwrap()
    }

    #[test]
    fn sms_cache_upserts_and_orders_threads_and_messages() {
        let store = store();
        let old_thread = SmsThreadSummary {
            thread_id: "one".to_owned(),
            display_name: "+100".to_owned(),
            last_body: "old".to_owned(),
            timestamp_unix: 10,
            unread_count: 1,
        };
        let new_thread = SmsThreadSummary {
            thread_id: "two".to_owned(),
            display_name: "+200".to_owned(),
            last_body: "new".to_owned(),
            timestamp_unix: 20,
            unread_count: 0,
        };
        store
            .upsert_sms_threads(&[old_thread.clone(), new_thread.clone()])
            .unwrap();
        assert_eq!(
            store.sms_threads().unwrap(),
            vec![new_thread.clone(), old_thread]
        );
        assert_eq!(store.latest_sms_thread_timestamp().unwrap(), 20);
        let stale_thread = SmsThreadSummary {
            last_body: "stale".to_owned(),
            timestamp_unix: 15,
            unread_count: 9,
            ..new_thread.clone()
        };
        store.upsert_sms_threads(&[stale_thread]).unwrap();
        assert_eq!(store.sms_threads().unwrap()[0], new_thread);

        let later = SmsMessage {
            id: "m2".to_owned(),
            address: "+100".to_owned(),
            body: "later".to_owned(),
            timestamp_unix: 12,
            outgoing: true,
        };
        let earlier = SmsMessage {
            id: "m1".to_owned(),
            address: "+100".to_owned(),
            body: "earlier".to_owned(),
            timestamp_unix: 11,
            outgoing: false,
        };
        store
            .upsert_sms_messages("one", &[later.clone(), earlier.clone(), later.clone()])
            .unwrap();
        assert_eq!(store.sms_messages("one").unwrap(), vec![earlier, later]);
        assert_eq!(store.latest_sms_message_timestamp("one").unwrap(), 12);
    }

    #[test]
    fn call_cache_deduplicates_and_orders_entries() {
        let store = store();
        let older = CallLogEntry {
            number: "+100".to_owned(),
            contact_name: None,
            timestamp_unix: 10,
            duration_seconds: 3,
            direction: CallDirection::Incoming,
        };
        let newer = CallLogEntry {
            number: "+200".to_owned(),
            contact_name: Some("Ada".to_owned()),
            timestamp_unix: 20,
            duration_seconds: 0,
            direction: CallDirection::Missed,
        };
        store
            .upsert_call_logs(&[older.clone(), newer.clone(), newer.clone()])
            .unwrap();
        assert_eq!(store.call_logs().unwrap(), vec![newer, older]);
        assert_eq!(store.latest_call_timestamp().unwrap(), 20);
    }
}
