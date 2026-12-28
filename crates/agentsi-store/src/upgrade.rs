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
const NOT_UPDATED: &str = "Your data was not updated";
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
    // SQLite gives a read-only file no write lock, and says so only at the first write.
    if conn.is_readonly(rusqlite::MAIN_DB)? {
        return Err(Error::Blocked {
            why: format!("{NOT_UPDATED}, because the database file is read-only. Nothing changed."),
            next: permission(root),
        });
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
        .map_err(|e| refusal(root, known, "AgentSI cannot open your data", e.into()))?;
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
        .map_err(|e| refusal(root, known, NOT_UPDATED, e.into()))?;
    // Another process can have upgraded the file while this one waited.
    let Some(found) = behind(&tx, root, known)? else {
        return Ok(());
    };
    let empty = tx.query_row("select count(*) = 0 from sqlite_schema", [], |r| r.get(0))?;
    let kept = if empty {
        None
    } else {
        Some(keep(&db, root, found, now, step).map_err(|e| no_backup(&db, root, known, e))?)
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
        (Err(e), Some(file)) => {
            let next = if e.sqlite_error_code() == Some(ErrorCode::DiskFull) {
                space(root)
            } else {
                format!("Restart the core to try again, or go back. {GUIDE}")
            };
            Err(Error::Blocked {
                why: format!(
                    "{NOT_UPDATED}, because a step of the update failed: {e}. Nothing changed, and a backup is at {}.",
                    file.display()
                ),
                next,
            })
        }
    }
}

/// Why no backup was kept.
pub(crate) enum Failure {
    /// The copy is not a sound database, or it is not the same as the source.
    Damaged(String),
    Store(Error),
}

impl<E: Into<Error>> From<E> for Failure {
    fn from(e: E) -> Failure {
        Failure::Store(e.into())
    }
}

/// Copies the database, and the registry file of an old schema, checks the copy, and gives it its final name. The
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
        // From there on, the registry is in the database.
        let registry = root.join(crate::relocate::REGISTRY_FILE);
        let registry =
            (version < crate::relocate::ONE_PLACE && registry.exists()).then_some(registry);
        if let Some(from) = &registry {
            std::fs::copy(from, &registry_partial)?;
            File::open(&registry_partial)?.sync_all()?;
        }

        // An upgrade that failed runs again at each start of the core, also on another day.
        // The same data needs one backup. Other data never takes the place of a backup.
        for file in upgrade_backups(&dir, version)? {
            let copy = registry_of(&file);
            let same_registry = match &registry {
                Some(_) => copy.exists() && same(&registry_partial, &copy)?,
                None => !copy.exists(),
            };
            if same_registry && same(&partial, &file)? {
                remove_partials(&dir)?;
                return Ok(file);
            }
        }
        let stem = format!("{PREFIX}{version}-{}", utc_date(now));
        let mut file = dir.join(format!("{stem}.db"));
        let mut n = 1;
        while file.exists() {
            n += 1;
            file = dir.join(format!("{stem}-{n}.db"));
        }
        let registry_file = registry_of(&file);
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

/// The registry copy that belongs to the backup `file`.
fn registry_of(file: &Path) -> PathBuf {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let rest = name
        .strip_prefix(PREFIX)
        .and_then(|n| n.strip_suffix(".db"))
        .unwrap_or_default();
    file.with_file_name(format!("{REGISTRY_PREFIX}{rest}.json"))
}

fn upgrade_backups(dir: &Path, version: u32) -> io::Result<Vec<PathBuf>> {
    let prefix = format!("{PREFIX}{version}-");
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        if name
            .to_str()
            .is_some_and(|n| n.starts_with(&prefix) && upgrade_backup(n).is_some())
        {
            found.push(entry.path());
        }
    }
    Ok(found)
}

/// An update of the schema ran in this data folder: its backup is never deleted.
pub fn was_updated(root: &Path) -> bool {
    std::fs::read_dir(backup_dir(root)).is_ok_and(|files| {
        files
            .flatten()
            .any(|f| f.file_name().to_str().and_then(upgrade_backup).is_some())
    })
}

fn read_only(path: &Path) -> rusqlite::Result<Connection> {
    Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
}

pub(crate) fn copy(
    db: &Path,
    partial: &Path,
    step: &mut dyn FnMut(Step),
) -> std::result::Result<(), Failure> {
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

pub(crate) fn verify(db: &Path, partial: &Path, version: u32) -> std::result::Result<(), Failure> {
    let copy = read_only(partial)?;
    let problem = integrity(&copy)?;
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
pub(crate) fn version_of(file: &Path) -> Option<u32> {
    let mut header = [0u8; 64];
    File::open(file).ok()?.read_exact(&mut header).ok()?;
    header
        .starts_with(b"SQLite format 3\0")
        .then(|| u32::from_be_bytes([header[60], header[61], header[62], header[63]]))
}

/// Whether SQLite finds no damage in a backup. `immutable` keeps SQLite from writing `-shm`
/// and `-wal` files next to it.
fn sound(file: &Path) -> bool {
    let path = file
        .to_string_lossy()
        .replace('%', "%25")
        .replace('?', "%3f")
        .replace('#', "%23");
    Connection::open_with_flags(
        format!("file:{path}?immutable=1"),
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
    )
    .and_then(|c| integrity(&c))
    .is_ok_and(|problem| problem == "ok")
}

pub(crate) fn integrity(c: &Connection) -> rusqlite::Result<String> {
    c.query_row("pragma integrity_check(1)", [], |r| r.get(0))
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

/// The newest sound backup that a program of schema `known` can open. The copy of a damaged
/// database has the same damage, so each one is checked. On one date, a newer
/// schema is newer, and in one schema the backup of an upgrade is newer than the daily one.
pub fn newest_backup(root: &Path, known: u32) -> Option<PathBuf> {
    let mut found: Vec<_> = std::fs::read_dir(backup_dir(root))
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
            Some(((date, version, upgrade.is_some(), upgrade), entry.path()))
        })
        .collect();
    found.sort();
    found
        .into_iter()
        .rev()
        .map(|(_, path)| path)
        .find(|path| sound(path))
}

fn damaged(root: &Path, known: u32, problem: &str) -> Error {
    let next = match newest_backup(root, known) {
        Some(file) => format!(
            "Put the newest good backup in its place: {}. {GUIDE}",
            file.display()
        ),
        None => {
            "There is no good backup to go back to. Keep the file, and report the problem.".into()
        }
    };
    Error::Blocked {
        why: format!(
            "The database file is damaged, so AgentSI did not update it: {problem}. The file did not change."
        ),
        next,
    }
}

fn permission(root: &Path) -> String {
    format!(
        "Give your user write permission on {} and on all that it holds, then restart the core.",
        root.display()
    )
}

fn space(root: &Path) -> String {
    let size: u64 = ["", "-wal"]
        .iter()
        .filter_map(|end| std::fs::metadata(root.join(format!("{}{end}", crate::db::DB_FILE))).ok())
        .map(|m| m.len())
        .sum();
    // The copy, and the same again for the update itself.
    let mb = (2 * size).div_ceil(1 << 20) + 1;
    format!(
        "Make at least {mb} MB free on the disk of {}, then restart the core.",
        root.display()
    )
}

/// The error of `what`, with the next step of the owner.
fn refusal(root: &Path, known: u32, what: &str, e: Error) -> Error {
    let code = match &e {
        Error::Sqlite(e) => e.sqlite_error().map(|e| (e.code, e.extended_code)),
        _ => None,
    };
    let kind = match &e {
        Error::Io(e) => Some(e.kind()),
        _ => None,
    };
    let next = match (code, kind) {
        (Some((ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase, _)), _) => {
            return damaged(root, known, &e.to_string());
        }
        // A full disk has no room for the `-shm` file, and SQLite calls that an I/O error.
        (Some((ErrorCode::DiskFull, _) | (_, rusqlite::ffi::SQLITE_IOERR_SHMSIZE)), _)
        | (_, Some(io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded)) => space(root),
        (
            Some((ErrorCode::ReadOnly | ErrorCode::PermissionDenied | ErrorCode::CannotOpen, _)),
            _,
        )
        | (_, Some(io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem)) => {
            permission(root)
        }
        (Some((ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked, _)), _) => {
            "Close the other AgentSI programs, then restart the core.".into()
        }
        _ => format!(
            "Check that you can write in {}, then restart the core.",
            backup_dir(root).display()
        ),
    };
    Error::Blocked {
        why: format!("{what}: {e}. Nothing changed."),
        next,
    }
}

fn no_backup(db: &Path, root: &Path, known: u32, failure: Failure) -> Error {
    let what = format!("{NOT_UPDATED}, because the backup before the update failed");
    match failure {
        Failure::Store(e) => refusal(root, known, &what, e),
        // The copy alone can be bad. Then the owner must not give up a good database.
        Failure::Damaged(problem) => match read_only(db).and_then(|c| integrity(&c)) {
            Ok(source) if source == "ok" => Error::Blocked {
                why: format!(
                    "{what}: the copy is not good ({problem}). Your data is good, and nothing changed."
                ),
                next: "Check the disk, then restart the core.".into(),
            },
            Ok(source) => damaged(root, known, &source),
            Err(e) => damaged(root, known, &e.to_string()),
        },
    }
}
