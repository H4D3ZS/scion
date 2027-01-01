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

    /// Brings the database to version `steps.len()`. Step `n` is the SQL that makes version `n + 1` of what the one
    /// before left, and runs once in the life of a database. Never change a step that was shipped: add one.
    ///
    /// Each step is whole or not at all, also when the process ends in the middle of it. Foreign keys are not enforced
    /// while it runs, so a table can be made anew the way SQLite describes it (new table, copy, drop, rename); a step
    /// that leaves rows pointing to nothing fails.
    ///
    /// ```
    /// use scion_platform::sdk::sqlite::Database;
    /// # fn main() -> Result<(), scion_platform::PlatformError> {
    /// let db = Database::open_in_memory()?;
    /// let steps = ["CREATE TABLE trips (name TEXT)", "ALTER TABLE trips ADD COLUMN days INTEGER DEFAULT 1"];
    /// db.migrate(&steps)?;
    /// db.migrate(&steps)?; // at each start; there is nothing left to do
    /// db.execute("INSERT INTO trips VALUES ('Lisbon', 4)", &[])?;
    /// # Ok(()) }
    /// ```
    ///
    /// # Errors
    /// When a step fails, which leaves the version before it, or when the database is from a later version of the app.
    pub fn migrate(&self, steps: &[&str]) -> Result<(), PlatformError> {
        crate::storage::migrate(&self.conn, steps).map_err(map_err)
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

    const STEPS: [&str; 3] = [
        "CREATE TABLE trips (name TEXT)",
        "ALTER TABLE trips ADD COLUMN days INTEGER DEFAULT 1; UPDATE trips SET name = trim(name)",
        "CREATE TABLE travellers (trip TEXT, name TEXT); INSERT INTO travellers SELECT name, 'Ada' FROM trips",
    ];

    /// Every version the app ever had, with something in it.
    #[test]
    fn a_database_of_each_earlier_version_becomes_the_last_one() {
        for from in 1..=STEPS.len() {
            let db = Database::open_in_memory().unwrap();
            db.migrate(&STEPS[..from]).unwrap();
            db.execute("INSERT INTO trips (name) VALUES ('Lisbon')", &[]).unwrap();
            db.migrate(&STEPS).unwrap();
            db.migrate(&STEPS).unwrap();
            let rows = db.query("SELECT name, days FROM trips", &[]).unwrap();
            assert_eq!(rows, [Row(vec![SqlValue::Text("Lisbon".into()), SqlValue::Integer(1)])], "from version {from}");
            let there = db.query("SELECT count(*) FROM travellers", &[]).unwrap();
            assert_eq!(there[0].get(0), Some(&SqlValue::Integer(i64::from(from < STEPS.len()))), "from version {from}");
        }
    }

    const TRIPS: &str = "CREATE TABLE trips (id INTEGER PRIMARY KEY, name TEXT);
        CREATE TABLE stops (trip INTEGER REFERENCES trips(id) ON DELETE CASCADE, name TEXT)";

    fn count(db: &Database, table: &str) -> Option<SqlValue> {
        db.query(&format!("SELECT count(*) FROM {table}"), &[]).unwrap()[0].get(0).cloned()
    }

    /// The way SQLite documents to change a column. The keys were enforced inside of the transaction, so dropping the old
    /// table deleted every stop.
    #[test]
    fn a_table_that_is_made_anew_keeps_the_rows_that_point_to_it() {
        let db = Database::open_in_memory().unwrap();
        db.migrate(&[TRIPS]).unwrap();
        db.execute("INSERT INTO trips VALUES (1, 'Lisbon')", &[]).unwrap();
        db.execute("INSERT INTO stops VALUES (1, 'Belem')", &[]).unwrap();
        let anew = "PRAGMA foreign_keys=OFF;
            CREATE TABLE new_trips (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
            INSERT INTO new_trips SELECT * FROM trips;
            DROP TABLE trips;
            ALTER TABLE new_trips RENAME TO trips;
            PRAGMA foreign_keys=ON";
        db.migrate(&[TRIPS, anew]).unwrap();
        assert_eq!((count(&db, "trips"), count(&db, "stops")), (Some(SqlValue::Integer(1)), Some(SqlValue::Integer(1))));

        // The keys are as they were: a stop of no trip is refused, and one goes with its trip.
        assert!(db.execute("INSERT INTO stops VALUES (2, 'nowhere')", &[]).is_err());
        db.execute("DELETE FROM trips", &[]).unwrap();
        assert_eq!(count(&db, "stops"), Some(SqlValue::Integer(0)));
    }

    #[test]
    fn a_step_that_leaves_rows_pointing_to_nothing_fails_and_the_keys_are_enforced_again() {
        let db = Database::open_in_memory().unwrap();
        db.migrate(&[TRIPS]).unwrap();
        db.execute("INSERT INTO trips VALUES (1, 'Lisbon')", &[]).unwrap();
        db.execute("INSERT INTO stops VALUES (1, 'Belem')", &[]).unwrap();
        let why = db.migrate(&[TRIPS, "DELETE FROM trips"]).unwrap_err().to_string();
        assert!(why.contains("point to nothing"), "{why}");
        assert_eq!(count(&db, "trips"), Some(SqlValue::Integer(1)), "the step was taken back");
        assert!(db.execute("INSERT INTO stops VALUES (2, 'nowhere')", &[]).is_err());
    }

    /// As many as before, and another one.
    #[test]
    fn a_step_that_repairs_one_row_and_breaks_another_is_refused() {
        let db = Database::open_in_memory().unwrap();
        db.migrate(&[TRIPS]).unwrap();
        db.execute("PRAGMA foreign_keys=OFF", &[]).unwrap();
        db.execute("INSERT INTO trips VALUES (1, 'Lisbon'), (2, 'Porto')", &[]).unwrap();
        db.execute("INSERT INTO stops VALUES (1, 'Belem'), (77, 'nowhere')", &[]).unwrap();
        let step = "DELETE FROM stops WHERE name = 'nowhere'; DELETE FROM trips WHERE id = 1";
        assert!(db.migrate(&[TRIPS, step]).is_err());
        assert_eq!(count(&db, "trips"), Some(SqlValue::Integer(2)));
        // A table that gets another name brings its old fault along, and that is no new one.
        db.migrate(&[TRIPS, "ALTER TABLE stops RENAME TO places"]).unwrap();
    }

    #[test]
    fn a_step_that_fails_leaves_nothing_of_itself_and_a_later_version_is_refused() {
        let db = Database::open_in_memory().unwrap();
        let broken = [STEPS[0], "ALTER TABLE trips ADD COLUMN days INTEGER; INSERT INTO nowhere VALUES (1)"];
        assert!(db.migrate(&broken).is_err());
        // As after the process ended in the middle: the column is not there, so the step can be made.
        db.migrate(&STEPS).unwrap();
        let refused = db.migrate(&STEPS[..1]).unwrap_err().to_string();
        assert!(refused.contains("version 3"), "{refused}");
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
