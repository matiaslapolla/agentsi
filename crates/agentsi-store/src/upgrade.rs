//! The upgrade of a database file to a newer schema. A complete and checked backup comes
//! first, and no backup means no upgrade. Spec: `docs/specs/redesign-b3-safe-update.md`.
//!
//! The upgrade holds the write lock of SQLite from before the backup until the commit. Thus
//! no write falls between the backup and the new schema, and a second process waits, then
//! finds the work done. All the migrations are one transaction: after a crash, SQLite rolls
//! back to the old schema.
//!
//! The backup is `<root>/backups/agentsi-schema-<version>-<UTC date>.db`, with a copy of the
//! registry next to it. The name is not the name of a daily backup, so the pruning of any
//! version of the program leaves it alone.

use crate::backup::{backup_dir, dated, utc_date};
use crate::error::{Error, Result};
use rusqlite::backup::{Backup, StepResult};
use rusqlite::{Connection, ErrorCode, OpenFlags, TransactionBehavior};
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// How long an upgrade waits for another process that upgrades the same file.
const LOCK_WAIT: Duration = Duration::from_secs(300);
/// The pages of one step of the copy.
const COPY_PAGES: i32 = 1024;
const PREFIX: &str = "agentsi-schema-";
const REGISTRY_PREFIX: &str = "agentsi.config-schema-";
const PARTIAL: &str = ".partial";
const GUIDE: &str = "The guide page \"Go back to the previous version\" has the steps.";

/// Where an upgrade is. The crash tests stop the process at each one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// A part of the backup is on the disk.
    Copying,
    /// The backup is complete, under a temporary name, and not checked.
    Copied,
    /// The backup has its final name.
    Kept,
    /// This migration ran, and is not committed.
    Migrated(u32),
    Committed,
}

/// Brings the file of `conn` to the last of `migrations`, and gives that version. `root` is
/// the folder that holds `backups/`.
pub fn run(
    conn: &mut Connection,
    root: &Path,
    migrations: &[(u32, &str)],
    now: SystemTime,
    step: &mut dyn FnMut(Step),
) -> Result<u32> {
    let known = migrations.last().map_or(0, |m| m.0);
    if behind(conn, root, known)?.is_none() {
        return Ok(known);
    }
    let wait: u32 = conn.pragma_query_value(None, "busy_timeout", |r| r.get(0))?;
    conn.busy_timeout(LOCK_WAIT)?;
    let done = locked(conn, root, migrations, known, now, step);
    conn.busy_timeout(Duration::from_millis(wait.into()))?;
    done.map(|()| known)
}

/// The version of the file when it is older than `known`.
fn behind(conn: &Connection, root: &Path, known: u32) -> Result<Option<u32>> {
    let found = conn
        .pragma_query_value(None, "user_version", |r| r.get::<_, u32>(0))
        .map_err(|e| match e.sqlite_error_code() {
            Some(ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt) => {
                damaged(root, known, &e.to_string())
            }
            _ => e.into(),
        })?;
    if found > known {
        return Err(Error::TooNew {
            found,
            known,
            backup: newest_backup(root, known),
        });
    }
    Ok((found < known).then_some(found))
}

fn locked(
    conn: &mut Connection,
    root: &Path,
    migrations: &[(u32, &str)],
    known: u32,
    now: SystemTime,
    step: &mut dyn FnMut(Step),
) -> Result<()> {
    let db = conn.path().map(PathBuf::from).unwrap_or_default();
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| refuse_lock(root, known, e))?;
    // Another process can have upgraded the file while this one waited.
    let Some(found) = behind(&tx, root, known)? else {
        return Ok(());
    };
    let empty = tx.query_row("select count(*) = 0 from sqlite_schema", [], |r| r.get(0))?;
    let kept = if empty {
        None
    } else {
        Some(keep(&db, root, found, now, step).map_err(|e| no_backup(root, known, e))?)
    };
    let migrated = (|| {
        for (number, sql) in migrations.iter().filter(|m| m.0 > found) {
            tx.execute_batch(sql)?;
            tx.pragma_update(None, "user_version", number)?;
            step(Step::Migrated(*number));
        }
        tx.commit()
    })();
    match (migrated, kept) {
        (Ok(()), _) => {
            step(Step::Committed);
            Ok(())
        }
        (Err(e), None) => Err(e.into()),
        (Err(e), Some(file)) => Err(Error::Blocked {
            why: format!(
                "Your data was not updated, because a step of the update failed: {e}. Nothing changed, and a backup is at {}.",
                file.display()
            ),
            next: format!("Restart the core to try again, or go back. {GUIDE}"),
        }),
    }
}

/// Why no backup was kept.
enum Failure {
    /// The copy is not a sound database, or it is not the same as the source.
    Damaged(String),
    Store(Error),
}

impl<E: Into<Error>> From<E> for Failure {
    fn from(e: E) -> Failure {
        Failure::Store(e.into())
    }
}

/// Copies the database and the registry, checks the copy, and gives it its final name. The
/// caller holds the write lock of `db`, so the source stands still, and no other process
/// writes a file with these names.
fn keep(
    db: &Path,
    root: &Path,
    version: u32,
    now: SystemTime,
    step: &mut dyn FnMut(Step),
) -> std::result::Result<PathBuf, Failure> {
    let dir = backup_dir(root);
    std::fs::create_dir_all(&dir)?;
    remove_partials(&dir)?;
    let partial = dir.join(format!("{PREFIX}{version}.db{PARTIAL}"));
    let registry_partial = dir.join(format!("{REGISTRY_PREFIX}{version}.json{PARTIAL}"));
    let written = (|| {
        copy(db, &partial, step)?;
        step(Step::Copied);
        verify(db, &partial, version)?;
        File::open(&partial)?.sync_all()?;
        let registry = root.join("agentsi.config.json");
        let registry = registry.exists().then_some(registry);
        if let Some(from) = &registry {
            std::fs::copy(from, &registry_partial)?;
            File::open(&registry_partial)?.sync_all()?;
        }

        // An upgrade that failed and runs again has the same data: one backup is enough.
        // Other data never takes the place of a backup.
        let stem = format!("{version}-{}", utc_date(now));
        let mut n = 1;
        let (file, registry_file) = loop {
            let suffix = if n == 1 {
                String::new()
            } else {
                format!("-{n}")
            };
            let file = dir.join(format!("{PREFIX}{stem}{suffix}.db"));
            let registry_file = dir.join(format!("{REGISTRY_PREFIX}{stem}{suffix}.json"));
            if !file.exists() {
                break (file, registry_file);
            }
            let same_registry = match &registry {
                Some(_) => registry_file.exists() && same(&registry_partial, &registry_file)?,
                None => !registry_file.exists(),
            };
            if same_registry && same(&partial, &file)? {
                remove_partials(&dir)?;
                return Ok(file);
            }
            n += 1;
        };
        // The database goes last: a backup with its final name is complete.
        if registry.is_some() {
            std::fs::rename(&registry_partial, &registry_file)?;
        }
        std::fs::rename(&partial, &file)?;
        File::open(&dir)?.sync_all()?;
        step(Step::Kept);
        Ok(file)
    })();
    if written.is_err() {
        let _ = remove_partials(&dir);
    }
    written
}

fn read_only(path: &Path) -> rusqlite::Result<Connection> {
    Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
}

fn copy(db: &Path, partial: &Path, step: &mut dyn FnMut(Step)) -> std::result::Result<(), Failure> {
    // SQLite does not copy from the connection that holds the write lock.
    let from = read_only(db)?;
    let mut to = Connection::open(partial)?;
    {
        let copy = Backup::new(&from, &mut to)?;
        loop {
            match copy.step(COPY_PAGES)? {
                StepResult::Done => break,
                StepResult::More => step(Step::Copying),
                _ => return Err(Error::Other("the database is busy".into()).into()),
            }
        }
    }
    // The copy has the WAL mode of the source. Without it the backup is one file, with no
    // `-wal` or `-shm` that a copy by hand could miss.
    to.pragma_update_and_check(None, "journal_mode", "DELETE", |_| Ok(()))?;
    to.close().map_err(|(_, e)| Error::from(e))?;
    Ok(())
}

fn verify(db: &Path, partial: &Path, version: u32) -> std::result::Result<(), Failure> {
    let copy = read_only(partial)?;
    let problem: String = copy.query_row("pragma integrity_check(1)", [], |r| r.get(0))?;
    if problem != "ok" {
        return Err(Failure::Damaged(problem));
    }
    let found: u32 = copy.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if found != version {
        return Err(Failure::Damaged(format!(
            "the copy has schema {found}, not {version}"
        )));
    }
    let (want, got) = (counts(&read_only(db)?)?, counts(&copy)?);
    if want != got {
        return Err(Failure::Damaged(
            "the copy does not have the same rows".into(),
        ));
    }
    Ok(())
}

/// The number of rows of each table of the file, also of a table that this program does not know.
fn counts(c: &Connection) -> rusqlite::Result<Vec<(String, i64)>> {
    let mut stmt =
        c.prepare("select name from sqlite_schema where type = 'table' order by name")?;
    let names = stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    names
        .into_iter()
        .map(|name| {
            let sql = format!("select count(*) from \"{}\"", name.replace('"', "\"\""));
            let n = c.query_row(&sql, [], |r| r.get(0))?;
            Ok((name, n))
        })
        .collect()
}

/// Removes what a stopped upgrade left. A partial copy can have a journal next to it.
fn remove_partials(dir: &Path) -> io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if (name.starts_with(PREFIX) || name.starts_with(REGISTRY_PREFIX)) && name.contains(PARTIAL)
        {
            std::fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

fn same(a: &Path, b: &Path) -> io::Result<bool> {
    let (mut a, mut b) = (File::open(a)?, File::open(b)?);
    if a.metadata()?.len() != b.metadata()?.len() {
        return Ok(false);
    }
    let (mut x, mut y) = (vec![0; 1 << 16], vec![0; 1 << 16]);
    loop {
        let n = a.read(&mut x)?;
        if n == 0 {
            return Ok(true);
        }
        match b.read_exact(&mut y[..n]) {
            Ok(()) if x[..n] == y[..n] => {}
            Ok(()) => return Ok(false),
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(false),
            Err(e) => return Err(e),
        }
    }
}

/// The schema version in the header of a database file. It opens no connection, which could
/// write next to a backup.
fn version_of(file: &Path) -> Option<u32> {
    let mut header = [0u8; 64];
    File::open(file).ok()?.read_exact(&mut header).ok()?;
    header
        .starts_with(b"SQLite format 3\0")
        .then(|| u32::from_be_bytes([header[60], header[61], header[62], header[63]]))
}

/// The date and the number of `agentsi-schema-<version>-<date>[-<n>].db`.
fn upgrade_backup(name: &str) -> Option<(String, u32)> {
    let rest = name.strip_prefix(PREFIX)?.strip_suffix(".db")?;
    let (_, rest) = rest.split_once('-')?;
    let date = rest.get(..10)?;
    dated(&format!("agentsi-{date}.db"))?;
    let n = match &rest[10..] {
        "" => 1,
        n => n.strip_prefix('-')?.parse().ok()?,
    };
    Some((date.to_string(), n))
}

/// The newest backup that a program of schema `known` can open. On one date, the backup of
/// an upgrade is newer than the daily one.
pub fn newest_backup(root: &Path, known: u32) -> Option<PathBuf> {
    std::fs::read_dir(backup_dir(root))
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let name = name.to_str()?;
            let (date, upgrade) = match dated(name) {
                Some(date) => (date.to_string(), None),
                None => upgrade_backup(name).map(|(date, n)| (date, Some(n)))?,
            };
            let version = version_of(&entry.path()).filter(|v| *v <= known)?;
            Some(((date, upgrade.is_some(), version, upgrade), entry.path()))
        })
        .max()
        .map(|(_, path)| path)
}

fn damaged(root: &Path, known: u32, problem: &str) -> Error {
    let next = match newest_backup(root, known) {
        Some(file) => format!(
            "Put the newest backup in its place: {}. {GUIDE}",
            file.display()
        ),
        None => "There is no backup to go back to. Keep the file, and report the problem.".into(),
    };
    Error::Blocked {
        why: format!(
            "The database file is damaged, so AgentSI did not update it: {problem}. The file did not change."
        ),
        next,
    }
}

fn refuse_lock(root: &Path, known: u32, e: rusqlite::Error) -> Error {
    match e.sqlite_error_code() {
        Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => Error::Blocked {
            why: "Your data was not updated, because another program uses the database. Nothing changed.".into(),
            next: "Close the other AgentSI programs, then restart the core.".into(),
        },
        Some(ErrorCode::ReadOnly | ErrorCode::PermissionDenied | ErrorCode::CannotOpen) => {
            Error::Blocked {
                why: format!("Your data was not updated, because AgentSI cannot write in {}. Nothing changed.", root.display()),
                next: "Give your user write permission on that folder and its files, then restart the core.".into(),
            }
        }
        Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase) => {
            damaged(root, known, &e.to_string())
        }
        _ => e.into(),
    }
}

fn no_backup(root: &Path, known: u32, failure: Failure) -> Error {
    let e = match failure {
        Failure::Damaged(problem) => return damaged(root, known, &problem),
        Failure::Store(e) => e,
    };
    let code = match &e {
        Error::Sqlite(e) => e.sqlite_error_code(),
        _ => None,
    };
    let kind = match &e {
        Error::Io(e) => Some(e.kind()),
        _ => None,
    };
    let dir = backup_dir(root);
    let dir = dir.display();
    let next = match (code, kind) {
        (Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase), _) => {
            return damaged(root, known, &e.to_string());
        }
        (Some(ErrorCode::DiskFull), _)
        | (_, Some(io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded)) => {
            let size = std::fs::metadata(root.join(crate::db::DB_FILE)).map_or(0, |m| m.len());
            // The copy, and the same again for the update itself.
            let mb = (2 * size).div_ceil(1 << 20) + 1;
            format!("Free {mb} MB on the disk of {dir}, then restart the core.")
        }
        (Some(ErrorCode::ReadOnly | ErrorCode::PermissionDenied | ErrorCode::CannotOpen), _)
        | (_, Some(io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem)) => {
            format!("Give your user write permission on {dir}, then restart the core.")
        }
        _ => format!("Check that {dir} is a folder that you can write in, then restart the core."),
    };
    Error::Blocked {
        why: format!(
            "Your data was not updated, because the backup before the update failed: {e}. Nothing changed."
        ),
        next,
    }
}
