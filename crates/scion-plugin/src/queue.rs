//! Offline event queue for telemetry plugins, backed by `scion_platform::storage::open_db`.
//!
//! The database lives in the app data directory, `$SCION_APP_DATA_DIR`. On a device the platform
//! host must point that at writable app storage before the queue is opened.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use rusqlite::{Connection, OptionalExtension};
use scion_platform::http::HttpMethod;
use scion_platform::storage;

use crate::PluginError;
use crate::rest::{Body, RestClient};

/// Oldest events are dropped once the queue holds this many.
const MAX_QUEUED: i64 = 10_000;

/// An event the service has answered with an error this many times is dropped, so that it cannot
/// block the events behind it forever. Being offline does not count.
const MAX_ATTEMPTS: i64 = 20;

/// Whose the events are, as the file of the queue has it. A file has 0 until somebody says something else.
const OF_THE_APP: i64 = 0;
const OF_A_PERSON: i64 = 0x5363_6f31;

// `IF NOT EXISTS` because two tasks may open the queue for the first time at once.
const MIGRATIONS: &[&str] = &["CREATE TABLE IF NOT EXISTS outbox (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    path TEXT NOT NULL,
    is_json INTEGER NOT NULL,
    body TEXT NOT NULL,
    attempts INTEGER NOT NULL DEFAULT 0
);"];

/// Persistent first-in, first-out queue of unsent requests.
///
/// **An event is sent at least once, with two exceptions, in which it is dropped**: the service has answered it with an error twenty times,
/// or ten thousand newer ones wait behind it. A phone without a network counts for neither. An event can arrive twice: a process that
/// ends between sending it and deleting it sends it again.
///
/// **The queue belongs to the person who used the app**, and outlives a sign-out with their events in it. Opened with
/// [`open_for_a_person`](Self::open_for_a_person), as `open_queue` of a generated plugin does, they are deleted by one. To keep them, because that
/// is what was agreed with whoever it is about, open it with [`open`](Self::open). To send them, [`flush`](RestClient::flush) before the sign-out.
pub struct OfflineQueue {
    db: Connection,
    flushing: Arc<Mutex<()>>,
}

/// Returns the lock that keeps two handles on the queue called `name` from flushing at once, which
/// would send every event twice.
fn flush_lock(name: &str) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> = OnceLock::new();
    LOCKS
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .entry(name.to_string())
        .or_default()
        .clone()
}

/// One queued request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueuedRequest {
    /// Queue position.
    pub id: i64,
    /// Request path, relative to the client's base URL.
    pub path: String,
    /// `true` for a JSON body, `false` for plain text.
    pub is_json: bool,
    /// Request body, before auth fields are added.
    pub body: String,
}

/// Outcome of [`RestClient::post_or_queue`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    /// The service accepted the event.
    Sent,
    /// The service is unreachable, so the event was queued.
    Queued,
}

/// Outcome of [`RestClient::flush`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FlushReport {
    /// Events the service accepted.
    pub sent: usize,
    /// Events the service permanently rejected, which were dropped.
    pub rejected: usize,
}

fn db_error(error: impl std::fmt::Display) -> PluginError {
    PluginError::Storage(error.to_string())
}

impl OfflineQueue {
    /// Has every sign-out from now on in this process [clear](Self::clear) the queue called `name`, if it was opened with
    /// [`open_for_a_person`](Self::open_for_a_person), in this process or in an earlier one. `part` is what
    /// [`SignedOut::left`](scion_core::SignedOut) calls it if that does not work, such as "the events of PostHog that wait". The client of a
    /// generated plugin does this, so the events go also when nobody has opened the queue since the app was started.
    /// **A process that never makes the client knows nothing of the queue**, such as one that a push has started: a sign-out there leaves it.
    pub fn clear_at_sign_out(name: &'static str, part: &'static str) {
        scion_core::forgets(part, move || {
            if !storage::app_data_path(format!("scion-plugin-{name}.db")).exists() {
                return Ok(());
            }
            let queue = Self::at(name)?;
            if queue.is_of_a_person()? { Ok(queue.clear()?) } else { Ok(()) }
        });
    }

    /// Opens (creating if needed) the queue called `name` in the app data directory, and has it remember that its events belong to the
    /// person who uses the app: see [`clear_at_sign_out`](Self::clear_at_sign_out).
    pub fn open_for_a_person(name: &str) -> Result<Self, PluginError> {
        Self::at(name)?.belonging(OF_A_PERSON)
    }

    /// Opens (creating if needed) the queue called `name` in the app data directory. A sign-out leaves it as it is.
    pub fn open(name: &str) -> Result<Self, PluginError> {
        Self::at(name)?.belonging(OF_THE_APP)
    }

    /// Writes down whose the events are, where it is not written already.
    fn belonging(self, to: i64) -> Result<Self, PluginError> {
        if self.belongs_to()? != to {
            self.db.pragma_update(None, "application_id", to).map_err(db_error)?;
        }
        Ok(self)
    }

    fn belongs_to(&self) -> Result<i64, PluginError> {
        self.db.query_row("PRAGMA application_id", [], |row| row.get(0)).map_err(db_error)
    }

    fn is_of_a_person(&self) -> Result<bool, PluginError> {
        Ok(self.belongs_to()? == OF_A_PERSON)
    }

    fn at(name: &str) -> Result<Self, PluginError> {
        let valid = !name.is_empty()
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'));
        if !valid {
            return Err(PluginError::Configuration(format!(
                "invalid offline queue name '{name}'"
            )));
        }
        let db = storage::open_db(&format!("scion-plugin-{name}"), MIGRATIONS).map_err(db_error)?;
        Ok(Self {
            db,
            flushing: flush_lock(name),
        })
    }

    /// Appends a request, dropping the oldest ones when the queue is full.
    pub fn push(&self, path: &str, body: Body<'_>) -> Result<(), PluginError> {
        let (is_json, body) = match body {
            Body::Json(value) => (true, value.to_string()),
            Body::Text(text) => (false, text.to_string()),
            _ => {
                return Err(PluginError::Configuration(
                    "only JSON and text bodies can be queued".into(),
                ));
            }
        };
        self.db
            .execute(
                "INSERT INTO outbox (path, is_json, body) VALUES (?1, ?2, ?3)",
                (path, is_json, body),
            )
            .map_err(db_error)?;
        self.db
            .execute(
                "DELETE FROM outbox WHERE id <= (SELECT MAX(id) FROM outbox) - ?1",
                [MAX_QUEUED],
            )
            .map_err(db_error)?;
        Ok(())
    }

    /// Returns the number of queued requests.
    pub fn len(&self) -> Result<usize, PluginError> {
        self.db
            .query_row("SELECT COUNT(*) FROM outbox", [], |row| row.get(0))
            .map_err(db_error)
    }

    /// `true` when nothing is queued.
    pub fn is_empty(&self) -> Result<bool, PluginError> {
        Ok(self.len()? == 0)
    }

    /// Returns up to `limit` of the oldest queued requests.
    pub fn peek(&self, limit: usize) -> Result<Vec<QueuedRequest>, PluginError> {
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let mut statement = self
            .db
            .prepare("SELECT id, path, is_json, body FROM outbox ORDER BY id LIMIT ?1")
            .map_err(db_error)?;
        let rows = statement
            .query_map([limit], |row| {
                Ok(QueuedRequest {
                    id: row.get(0)?,
                    path: row.get(1)?,
                    is_json: row.get(2)?,
                    body: row.get(3)?,
                })
            })
            .map_err(db_error)?;
        rows.collect::<Result<_, _>>().map_err(db_error)
    }

    /// Whether the request is still queued.
    fn holds(&self, id: i64) -> Result<bool, PluginError> {
        self.db.query_row("SELECT EXISTS (SELECT 1 FROM outbox WHERE id = ?1)", [id], |row| row.get(0)).map_err(db_error)
    }

    /// Counts a failed attempt, returning `true` once the request has used them all up. One that is gone meanwhile has not.
    fn exhausted(&self, id: i64) -> Result<bool, PluginError> {
        self.db
            .query_row(
                "UPDATE outbox SET attempts = attempts + 1 WHERE id = ?1 RETURNING attempts",
                [id],
                |row| row.get::<_, i64>(0),
            )
            .optional()
            .map(|attempts| attempts.is_some_and(|attempts| attempts >= MAX_ATTEMPTS))
            .map_err(db_error)
    }

    /// Removes one queued request.
    pub fn remove(&self, id: i64) -> Result<(), PluginError> {
        self.db
            .execute("DELETE FROM outbox WHERE id = ?1", [id])
            .map_err(db_error)?;
        Ok(())
    }

    /// Deletes every event that waits, for a sign-out. It does not wait for a [`RestClient::flush`] that runs: that one sends no further
    /// event, but the one that is on its way may arrive. An event that is posted after this, by work that was not ended, is queued again.
    ///
    /// # Errors
    /// When an event may still be there.
    pub fn clear(&self) -> Result<(), PluginError> {
        // What is deleted is overwritten, or the text of it would stay in the file.
        self.db
            .execute_batch("PRAGMA secure_delete = ON; DELETE FROM outbox; PRAGMA wal_checkpoint(TRUNCATE);")
            .map_err(db_error)
    }
}

impl RestClient {
    /// Posts an event, queueing it when the service is unreachable.
    pub fn post_or_queue(
        &self,
        queue: &OfflineQueue,
        path: &str,
        body: Body<'_>,
    ) -> Result<Delivery, PluginError> {
        match self.checked(HttpMethod::Post, path, &[], body) {
            Ok(_) => Ok(Delivery::Sent),
            Err(error) if error.is_transient() => {
                queue.push(path, body)?;
                Ok(Delivery::Queued)
            }
            Err(error) => Err(error),
        }
    }

    /// Sends up to `limit` queued events, oldest first. Stops early when the service is
    /// unreachable or refuses the client's credentials, and drops events it rejects for good.
    /// Waits for any other flush of the same queue to finish first. An event that [`OfflineQueue::clear`] deletes meanwhile is not sent.
    pub fn flush(&self, queue: &OfflineQueue, limit: usize) -> Result<FlushReport, PluginError> {
        let _guard = queue
            .flushing
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let mut report = FlushReport::default();
        for request in queue.peek(limit)? {
            // Deleted since the list was read, as by a sign-out.
            if !queue.holds(request.id)? {
                continue;
            }
            let sent = if request.is_json {
                let value = serde_json::from_str(&request.body)
                    .map_err(|e| PluginError::Decode(e.to_string()))?;
                self.checked(HttpMethod::Post, &request.path, &[], Body::Json(&value))
            } else {
                self.checked(
                    HttpMethod::Post,
                    &request.path,
                    &[],
                    Body::Text(&request.body),
                )
            };
            match sent {
                Ok(_) => report.sent += 1,
                Err(error @ PluginError::Http { status, .. }) => {
                    let refused = matches!(status, 401 | 403);
                    if (refused || error.is_transient()) && !queue.exhausted(request.id)? {
                        return if refused { Err(error) } else { Ok(report) };
                    }
                    report.rejected += 1;
                }
                Err(error) if error.is_transient() => return Ok(report),
                Err(error) => return Err(error),
            }
            queue.remove(request.id)?;
        }
        Ok(report)
    }
}
