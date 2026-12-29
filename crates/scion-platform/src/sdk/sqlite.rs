//! `scion::sdk::sqlite` — embedded SQLite rooted in the app-support directory.
//!
//! Backed by `rusqlite` with the `bundled` SQLite amalgamation, which cross-compiles cleanly for
//! `aarch64-apple-ios`, `aarch64-apple-ios-sim` and `aarch64-linux-android` with the NDK/Xcode C
//! toolchains and needs no system library. The module is excluded from `wasm32` (the `sdk-sqlite`
//! feature is never enabled for a wasm guest).

use std::path::PathBuf;

use rusqlite::Connection;

use crate::PlatformError;

/// A typed SQLite value for binding parameters and reading rows.
#[derive(Clone, Debug, PartialEq)]
pub enum SqlValue {
    /// `NULL`.
    Null,
    /// 64-bit signed integer.
    Integer(i64),
    /// 64-bit float.
    Real(f64),
    /// UTF-8 text.
    Text(String),
    /// Binary blob.
    Blob(Vec<u8>),
}

impl rusqlite::ToSql for SqlValue {
    fn to_sql(&self, a: rusqlite::types::Assign<'_>) -> rusqlite::Result<()> {
        match self {
            SqlValue::Null => rusqlite::types::Null.to_sql(a),
            SqlValue::Integer(i) => i.to_sql(a),
            SqlValue::Real(r) => r.to_sql(a),
            SqlValue::Text(s) => s.to_sql(a),
            SqlValue::Blob(b) => b.to_sql(a),
        }
    }
}

impl SqlValue {
    fn from_ref(value: rusqlite::types::ValueRef<'_>) -> Self {
        use rusqlite::types::ValueRef;
        match value {
            ValueRef::Null => SqlValue::Null,
            ValueRef::Integer(i) => SqlValue::Integer(i),
            ValueRef::Real(r) => SqlValue::Real(r),
            ValueRef::Text(t) => SqlValue::Text(String::from_utf8_lossy(t).into_owned()),
            ValueRef::Blob(b) => SqlValue::Blob(b.to_vec()),
        }
    }
}

/// One result row: column values in `SELECT` order.
#[derive(Clone, Debug, PartialEq)]
pub struct Row(pub Vec<SqlValue>);

impl Row {
    /// Column value by index.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<&SqlValue> {
        self.0.get(index)
    }
}

fn map_err(e: rusqlite::Error) -> PlatformError {
    PlatformError::System(format!("sqlite: {e}"))
}

/// An open SQLite database.
pub struct Database {
    conn: Connection,
}

impl Database {
    /// Opens (creating if needed) `<name>.db` in the app-support directory, in WAL mode.
    ///
    /// # Errors
    /// When the directory cannot be told or created, or SQLite cannot open the file.
    pub fn open(name: &str) -> Result<Self, PlatformError> {
        let dir = super::filesystem::app_support_dir();
        super::filesystem::usable(&dir)
            .and_then(std::fs::create_dir_all)
            .map_err(|e| PlatformError::System(format!("sqlite: create data dir: {e}")))?;
        let path: PathBuf = dir.join(format!("{name}.db"));
        let conn = Connection::open(path).map_err(map_err)?;
        conn.pragma_update(None, "journal_mode", "WAL").map_err(map_err)?;
        Ok(Self { conn })
    }

    /// Opens an in-memory database (tests).
    ///
    /// # Errors
    /// When SQLite cannot allocate the database.
    pub fn open_in_memory() -> Result<Self, PlatformError> {
        Ok(Self { conn: Connection::open_in_memory().map_err(map_err)? })
    }

    /// Runs a statement, returning the number of rows changed.
    ///
    /// # Errors
    /// On a SQL or binding error.
    pub fn execute(&self, sql: &str, params: &[SqlValue]) -> Result<usize, PlatformError> {
        self.conn
            .execute(sql, rusqlite::params_from_iter(params.iter()))
            .map_err(map_err)
    }

    /// Runs a query, collecting every row.
    ///
    /// # Errors
    /// On a SQL or binding error.
    pub fn query(&self, sql: &str, params: &[SqlValue]) -> Result<Vec<Row>, PlatformError> {
        let mut stmt = self.conn.prepare(sql).map_err(map_err)?;
        let column_count = stmt.column_count();
        let rows = stmt
            .query_map(rusqlite::params_from_iter(params.iter()), move |row| {
                let mut values = Vec::with_capacity(column_count);
                for i in 0..column_count {
                    values.push(SqlValue::from_ref(row.get_ref(i)?));
                }
                Ok(Row(values))
            })
            .map_err(map_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(map_err)?);
        }
        Ok(out)
    }

    /// Runs `body` inside a transaction, committing on `Ok` and rolling back on `Err`.
    ///
    /// # Errors
    /// Propagates `body`'s error (after rollback) or a transaction error.
    pub fn transaction<T>(
        &mut self,
        body: impl FnOnce(&Transaction<'_>) -> Result<T, PlatformError>,
    ) -> Result<T, PlatformError> {
        let tx = self.conn.transaction().map_err(map_err)?;
        let wrapper = Transaction { tx: &tx };
        match body(&wrapper) {
            Ok(value) => {
                tx.commit().map_err(map_err)?;
                Ok(value)
            }
            Err(err) => {
                // Dropping `tx` without commit rolls back; make it explicit.
                drop(tx);
                Err(err)
            }
        }
    }
}

/// A handle to statements inside an open [`Database::transaction`].
pub struct Transaction<'conn> {
    tx: &'conn rusqlite::Transaction<'conn>,
}

impl Transaction<'_> {
    /// Runs a statement in the transaction.
    ///
    /// # Errors
    /// On a SQL or binding error.
    pub fn execute(&self, sql: &str, params: &[SqlValue]) -> Result<usize, PlatformError> {
        self.tx
            .execute(sql, rusqlite::params_from_iter(params.iter()))
            .map_err(map_err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crud_round_trip_in_memory() {
        let db = Database::open_in_memory().unwrap();
        db.execute("CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT, qty INTEGER)", &[])
            .unwrap();
        db.execute(
            "INSERT INTO items (name, qty) VALUES (?1, ?2)",
            &[SqlValue::Text("widget".into()), SqlValue::Integer(3)],
        )
        .unwrap();
        let rows = db.query("SELECT name, qty FROM items", &[]).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].get(0), Some(&SqlValue::Text("widget".into())));
        assert_eq!(rows[0].get(1), Some(&SqlValue::Integer(3)));
    }

    #[test]
    fn every_value_kind_round_trips() {
        let db = Database::open_in_memory().unwrap();
        for value in [
            SqlValue::Null,
            SqlValue::Integer(i64::MIN),
            SqlValue::Real(1.5),
            SqlValue::Text(String::new()),
            SqlValue::Text("héllo".into()),
            SqlValue::Blob(Vec::new()),
            SqlValue::Blob(vec![0, 255, 7]),
        ] {
            let rows = db.query("SELECT ?1", std::slice::from_ref(&value)).unwrap();
            assert_eq!(rows[0].get(0), Some(&value));
        }
    }

    #[test]
    fn transaction_commits_and_rolls_back() {
        let mut db = Database::open_in_memory().unwrap();
        db.execute("CREATE TABLE t (v INTEGER)", &[]).unwrap();

        db.transaction(|tx| {
            tx.execute("INSERT INTO t (v) VALUES (1)", &[])?;
            tx.execute("INSERT INTO t (v) VALUES (2)", &[])?;
            Ok(())
        })
        .unwrap();
        assert_eq!(db.query("SELECT COUNT(*) FROM t", &[]).unwrap()[0].get(0), Some(&SqlValue::Integer(2)));

        let result: Result<(), PlatformError> = db.transaction(|tx| {
            tx.execute("INSERT INTO t (v) VALUES (3)", &[])?;
            Err(PlatformError::System("abort".into()))
        });
        assert!(result.is_err());
        // The aborted insert rolled back: still 2 rows.
        assert_eq!(db.query("SELECT COUNT(*) FROM t", &[]).unwrap()[0].get(0), Some(&SqlValue::Integer(2)));
    }
}
