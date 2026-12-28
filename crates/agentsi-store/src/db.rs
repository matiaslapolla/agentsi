//! The database file: connection settings, migrations, and the store with
//! one writer thread and a pool of readers.

use crate::error::{Error, Result};
use crate::upgrade;
use rusqlite::{Connection, ErrorCode, OpenFlags, Transaction};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

/// Each migration, in order. The number of the last applied one is in
/// `PRAGMA user_version`.
pub const MIGRATIONS: &[(u32, &str)] = &[
    (1, include_str!("../sql/0001_init.sql")),
    (2, include_str!("../sql/0002_tickets.sql")),
    (3, include_str!("../sql/0003_desk.sql")),
    (4, include_str!("../sql/0004_desk_model.sql")),
    (5, include_str!("../sql/0005_activity.sql")),
    (6, include_str!("../sql/0006_one_place.sql")),
    (7, include_str!("../sql/0007_agents.sql")),
    (8, include_str!("../sql/0008_threads.sql")),
    (9, include_str!("../sql/0009_triggers.sql")),
    (10, include_str!("../sql/0010_permissions.sql")),
    (11, include_str!("../sql/0011_meetings.sql")),
];

pub const DB_FILE: &str = "agentsi.db";

const BUSY_WAIT: Duration = Duration::from_secs(5);

/// The settings of the data spec for each connection.
pub fn configure(conn: &Connection) -> Result<()> {
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.busy_timeout(BUSY_WAIT)?;
    Ok(())
}

/// Opens a connection that can write, in WAL mode, with the migrations applied. A file of an
/// older schema gets a backup first: see [`crate::upgrade`].
pub fn open_writer(path: &Path) -> Result<Connection> {
    let mut conn = Connection::open(path)?;
    configure(&conn)?;
    // Before the WAL mode, so a file that cannot be upgraded stays as it is.
    migrate(&mut conn)?;
    use_wal(&conn)?;
    Ok(conn)
}

/// SQLite does not wait for the lock of this change when another process opens the same file,
/// so this does.
fn use_wal(conn: &Connection) -> Result<()> {
    let deadline = Instant::now() + BUSY_WAIT;
    loop {
        match conn.pragma_update(None, "journal_mode", "WAL") {
            Err(e)
                if e.sqlite_error_code() == Some(ErrorCode::DatabaseBusy)
                    && Instant::now() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(5));
            }
            done => return Ok(done?),
        }
    }
}

/// Applies the missing migrations, after a backup in the `backups` folder next to the file.
pub fn migrate(conn: &mut Connection) -> Result<u32> {
    let root = conn
        .path()
        .and_then(|p| Path::new(p).parent())
        .unwrap_or(Path::new(""))
        .to_path_buf();
    upgrade::run(conn, &root, MIGRATIONS, SystemTime::now(), &mut |_| {})
}

/// Reads the database of the data root of this process on a connection of its own, for code with
/// no store at hand. `None` while there is no database, or when the read fails.
pub fn peek<T>(f: impl FnOnce(&Connection) -> Result<T>) -> Option<T> {
    let path = crate::paths::db_path(&crate::paths::data_root(None).ok()?);
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .ok()?;
    configure(&conn).ok()?;
    f(&conn).ok()
}

type Job = Box<dyn FnOnce(&mut Connection) + Send>;

/// The database file of one host. Only the core opens it. Each write runs on
/// the writer thread, in one transaction. Reads use a pool of connections.
pub struct Store {
    path: PathBuf,
    jobs: Option<mpsc::Sender<Job>>,
    writer: Option<JoinHandle<()>>,
    readers: Mutex<Vec<Connection>>,
}

/// Connections kept in the pool. A read that finds the pool empty opens one more.
const POOL: usize = 4;

impl Store {
    pub fn open(path: &Path) -> Result<Store> {
        let mut conn = open_writer(path)?;
        let (jobs, inbox) = mpsc::channel::<Job>();
        let writer = std::thread::Builder::new()
            .name("agentsi-store-writer".into())
            .spawn(move || {
                while let Ok(job) = inbox.recv() {
                    job(&mut conn);
                }
            })?;
        Ok(Store {
            path: path.to_path_buf(),
            jobs: Some(jobs),
            writer: Some(writer),
            readers: Mutex::new(Vec::new()),
        })
    }

    /// Runs `f` on a reader connection, which cannot write.
    pub fn read<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let pooled = self.readers.lock().map_err(|_| Error::Closed)?.pop();
        let conn = match pooled {
            Some(c) => c,
            None => {
                let c = Connection::open_with_flags(
                    &self.path,
                    OpenFlags::SQLITE_OPEN_READ_ONLY
                        | OpenFlags::SQLITE_OPEN_NO_MUTEX
                        | OpenFlags::SQLITE_OPEN_URI,
                )?;
                configure(&c)?;
                c
            }
        };
        let result = f(&conn);
        if let Ok(mut pool) = self.readers.lock()
            && pool.len() < POOL
        {
            pool.push(conn);
        }
        result
    }

    /// Runs `f` in one transaction on the writer thread. An error rolls it back.
    pub fn write<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Transaction) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        self.with_writer(move |conn| {
            let tx = conn.transaction()?;
            let value = f(&tx)?;
            tx.commit()?;
            Ok(value)
        })
    }

    /// Like `write`, for a function with its own error type. An `Err` of `f`
    /// rolls the transaction back, so a failed write leaves no row, and comes
    /// back as the inner `Err`. The outer `Err` is a failure of the store.
    pub fn try_write<T: Send + 'static, E: Send + 'static>(
        &self,
        f: impl FnOnce(&Transaction) -> std::result::Result<T, E> + Send + 'static,
    ) -> Result<std::result::Result<T, E>> {
        self.with_writer(move |conn| {
            let tx = conn.transaction()?;
            match f(&tx) {
                Ok(value) => {
                    tx.commit()?;
                    Ok(Ok(value))
                }
                Err(e) => {
                    tx.rollback()?;
                    Ok(Err(e))
                }
            }
        })
    }

    /// Runs `f` with the writer connection itself, outside a transaction.
    /// The online backup uses it.
    pub fn with_writer<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Connection) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let (reply, answer) = mpsc::channel();
        let job: Job = Box::new(move |conn| {
            let _ = reply.send(f(conn));
        });
        self.jobs
            .as_ref()
            .ok_or(Error::Closed)?
            .send(job)
            .map_err(|_| Error::Closed)?;
        answer.recv().map_err(|_| Error::Closed)?
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        self.readers.get_mut().map(|p| p.clear()).ok();
        drop(self.jobs.take());
        if let Some(w) = self.writer.take() {
            let _ = w.join();
        }
    }
}
