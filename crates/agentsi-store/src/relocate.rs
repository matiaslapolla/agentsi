//! The move of the data from the folder that the old `home` file names to the one place of
//! [`crate::paths::data_root`]. Spec: `docs/specs/redesign-s1-data.md`.
//!
//! The old folder is only read: SQLite never opens it, because a connection writes `-shm` and
//! `-wal` files. The database and its log are copied as bytes while no other process has them
//! open, and the backup API makes the new database from that copy. The new database gets its
//! name last, so a stop at any moment leaves the old folder in use or the new place complete.

use crate::backup::utc_date;
use crate::db::DB_FILE;
use crate::error::{Error, Result};
use crate::paths::expand;
use crate::upgrade::{self, Failure};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{self, ErrorKind};
use std::os::fd::AsRawFd;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// The registry of the versions before 0.3.0.
pub const REGISTRY_FILE: &str = "agentsi.config.json";
/// The first schema with the settings and the registry in the database.
pub(crate) const ONE_PLACE: u32 = 6;
const RECORD: &str = "moved.json";
const LOCK: &str = "move.lock";
const WORK: &str = ".move";
const NOTHING: &str = "Nothing changed.";
const CLOSE: &str = "Close each AgentSI window and each Claude Code session that uses AgentSI, then restart the core. If this message comes back, restart the computer.";

/// Where a move is. The crash tests stop the process at each one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// The bytes of the old database are in the work folder.
    Read,
    /// The new database is complete and checked, under a temporary name.
    Checked,
    /// The call audio is in the new place.
    Audio,
    /// The record says that a move to the new place began.
    Recorded,
    /// The new database has its name.
    Placed,
    Done,
}

/// The size and the time of one file of the old folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Mark {
    bytes: u64,
    nanos: u64,
}

/// `moved.json`: from where the data came.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Record {
    from: PathBuf,
    date: String,
    /// False from before the new database has its name until after it.
    done: bool,
    /// The old database and its log at the time of the copy.
    db: Option<Mark>,
    wal: Option<Mark>,
}

/// What [`settle`] found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Place {
    /// The old data folder, when the data came from another place. It stays as it was.
    pub old: Option<PathBuf>,
    /// A line for the owner about the old folder.
    pub notice: Option<String>,
}

/// Holds the data folder for the move, the upgrade and the import. A second process waits.
/// The system frees the lock when the process ends, also after a crash.
pub struct Guard(#[allow(dead_code)] File);

/// Makes the folder `root` when `make` is true, and takes its lock.
pub fn lock(root: &Path, make: bool) -> Result<Guard> {
    let taken = (|| {
        if make {
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(root)?;
        }
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(root.join(LOCK))?;
        file.lock()?;
        Ok(Guard(file))
    })();
    taken.map_err(|e| refused("AgentSI cannot use its data folder", root, 0, e))
}

fn blocked(why: String, next: impl Into<String>) -> Error {
    Error::Blocked {
        why,
        next: next.into(),
    }
}

fn refused(what: &str, path: &Path, bytes: u64, e: io::Error) -> Error {
    let next = match e.kind() {
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => format!(
            "Make at least {} MB free on the disk of {}, then restart the core.",
            bytes.div_ceil(1 << 20) + 1,
            path.display()
        ),
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => format!(
            "Give your user permission on {} and on all that it holds, then restart the core.",
            path.display()
        ),
        _ => format!(
            "Check the disk of {}, then restart the core.",
            path.display()
        ),
    };
    blocked(format!("{what} {}: {e}. {NOTHING}", path.display()), next)
}

/// Makes sure that `root` is the place of the data. `home_file` is the old file that names a
/// data folder, and `used_file` holds the data folder of the last start; both are `None` when
/// the caller chose `root` itself. The caller holds the [`Guard`].
pub fn settle(
    root: &Path,
    home_file: Option<&Path>,
    used_file: Option<&Path>,
    now: SystemTime,
    step: &mut dyn FnMut(Step),
) -> Result<Place> {
    if !root.join(DB_FILE).exists() {
        same_folder(root, used_file)?;
        set_aside(root)?;
    }
    let place = settle_in(root, home_file, now, step)?;
    if let Some(file) = used_file {
        // Without this file only the check for another data folder is lost, so a failure to
        // write it must not stop the start.
        if let Err(e) = remember(root, file) {
            eprintln!("agentsi: cannot write {}: {e}", file.display());
        }
    }
    Ok(place)
}

fn remember(root: &Path, file: &Path) -> io::Result<()> {
    let line = format!("{}\n", root.display());
    if std::fs::read_to_string(file).is_ok_and(|text| text == line) {
        return Ok(());
    }
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut tmp = file.as_os_str().to_owned();
    tmp.push(".partial");
    std::fs::write(&tmp, line)?;
    std::fs::rename(&tmp, file)
}

/// With another `XDG_DATA_HOME` the computed folder is another one. An empty start there, or a
/// second copy of the old data, would hide the work of the owner.
fn same_folder(root: &Path, used_file: Option<&Path>) -> Result<()> {
    let Some(file) = used_file else {
        return Ok(());
    };
    let Some(used) = named(file)? else {
        return Ok(());
    };
    if same_place(&used, root) || !used.join(DB_FILE).exists() {
        return Ok(());
    }
    Err(blocked(
        format!(
            "AgentSI used the data in {} until now, and this start looks in {}, which has none. {NOTHING}",
            used.display(),
            root.display()
        ),
        format!(
            "XDG_DATA_HOME selects the folder. Give it the value that it had, or close AgentSI and move the first folder to the place of the second one. To start with no data here, delete the file {}. Then restart the core.",
            file.display()
        ),
    ))
}

/// Renames the log of a database that is gone. SQLite would write it into the next file with the
/// name of the database, for example a backup that the owner puts there.
fn set_aside(root: &Path) -> Result<()> {
    let db = root.join(DB_FILE);
    for file in [wal_of(&db), journal_of(&db), shm_of(&db)] {
        if !file.exists() {
            continue;
        }
        let mut to = file.clone();
        for n in 1u32.. {
            to = file.with_extension(format!("{}.left-{n}", ending(&file)));
            if !to.exists() {
                break;
            }
        }
        std::fs::rename(&file, &to)
            .map_err(|e| refused("AgentSI cannot rename the file", &file, 0, e))?;
    }
    Ok(())
}

fn ending(file: &Path) -> std::borrow::Cow<'_, str> {
    file.extension().unwrap_or_default().to_string_lossy()
}

fn settle_in(
    root: &Path,
    home_file: Option<&Path>,
    now: SystemTime,
    step: &mut dyn FnMut(Step),
) -> Result<Place> {
    let db = root.join(DB_FILE);
    let record = read_record(root)?;
    if let Some(mut record) = record {
        if db.exists() {
            if !record.done {
                // The process stopped between the last two steps.
                record.done = true;
                write_record(root, &record)?;
            }
            let _ = std::fs::remove_dir_all(root.join(WORK));
            let place = after_move(&record)?;
            if place.notice.is_some() {
                // The owner reads the line during this run. A new change gives a new line.
                (record.db, record.wal) = marks_of(&record.from);
                write_record(root, &record)?;
            }
            return Ok(place);
        }
        if record.done {
            let known = crate::db::MIGRATIONS.last().map_or(0, |m| m.0);
            return Err(blocked(
                format!("The database {} is gone. {NOTHING}", db.display()),
                match upgrade::newest_backup(root, known) {
                    Some(file) => format!(
                        "Put a copy of the newest good backup in its place: {}. Then restart the core.",
                        file.display()
                    ),
                    None => format!(
                        "Your data from {} is still in {}. To use it again, delete the file {}. Then restart the core.",
                        record.date,
                        record.from.display(),
                        root.join(RECORD).display()
                    ),
                },
            ));
        }
    }
    let old = match home_file {
        Some(file) => named(file)?,
        None => None,
    };
    let Some(old) = old.filter(|old| !same_place(old, root)) else {
        in_place(root, &db)?;
        return Ok(Place::default());
    };
    let home_file = home_file.unwrap_or(Path::new("")).display();
    let old_db = old.join(DB_FILE);
    let missing = |e: io::Error| {
        blocked(
            format!(
                "AgentSI cannot read your data folder {}: {e}. {NOTHING}",
                old.display()
            ),
            format!(
                "If it is on another disk, connect the disk. If you cannot open the folder, give your user permission on it. Then restart the core. If the folder is gone for good, delete the file {home_file}, and AgentSI starts with no old data."
            ),
        )
    };
    // Also a file that exists and cannot be read ends here, before anything is made.
    std::fs::read_dir(&old).map_err(missing)?;
    let readable = |path: PathBuf| match File::open(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(missing(e)),
    };
    let has_db = readable(old_db.clone())?;
    if !has_db && !readable(old.join(REGISTRY_FILE))? {
        return Err(blocked(
            format!(
                "The folder {} holds no AgentSI data. {NOTHING}",
                old.display()
            ),
            format!(
                "If its disk is not connected, connect it, then restart the core. If you have no old data, delete the file {home_file}, then restart the core."
            ),
        ));
    }
    if db.exists() {
        return Err(blocked(
            format!(
                "Two folders have AgentSI data: {} and {}. AgentSI used the first one until now. {NOTHING}",
                old.display(),
                root.display()
            ),
            format!(
                "To keep the data of the first one, rename the folder {}. To keep the data of the second one, delete the file {home_file}. Then restart the core.",
                root.display()
            ),
        ));
    }
    carry(root, &old, now, step)?;
    Ok(Place {
        old: Some(old),
        notice: None,
    })
}

/// The folder on the first line of the old `home` file. `None` without a file, or with an empty
/// one.
fn named(file: &Path) -> Result<Option<PathBuf>> {
    match std::fs::read_to_string(file) {
        Ok(text) => Ok(text
            .lines()
            .next()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(expand)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(refused(
            "AgentSI cannot read the file that names your data folder,",
            file,
            0,
            e,
        )),
    }
}

fn same_place(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// The data is in its place already. A core before 0.3.0 that has it open would go on with the
/// files that the upgrade reads for the last time.
fn in_place(root: &Path, db: &Path) -> Result<()> {
    if upgrade::version_of(db).is_some_and(|v| v < ONE_PLACE) && in_use(db) {
        return Err(older_runs(root));
    }
    Ok(())
}

fn older_runs(folder: &Path) -> Error {
    blocked(
        format!(
            "An older AgentSI still runs and uses your data in {}. {NOTHING}",
            folder.display()
        ),
        CLOSE,
    )
}

/// A line for the owner when an older AgentSI uses the old folder now, or changed it since the
/// move. It only looks at the files.
pub fn old_folder(root: &Path) -> Place {
    let Ok(Some(record)) = read_record(root) else {
        return Place::default();
    };
    after_move(&record).unwrap_or_else(|e| Place {
        old: Some(record.from),
        notice: Some(e.to_string()),
    })
}

fn after_move(record: &Record) -> Result<Place> {
    let old_db = record.from.join(DB_FILE);
    if in_use(&old_db) {
        return Err(older_runs(&record.from));
    }
    let marks = marks_of(&record.from);
    // A folder that the owner deleted has no marks, and that is fine.
    let changed = marks.0.is_some() && marks != (record.db.clone(), record.wal.clone());
    Ok(Place {
        old: Some(record.from.clone()),
        notice: changed.then(|| {
            format!(
                "The old data folder {} changed after the move of {}. If you worked with an older AgentSI since then, that work is not in this version. This version uses its own data, and it did not change the old folder. The guide page \"Go back to the previous version\" says how to see that work.",
                record.from.display(),
                record.date
            )
        }),
    })
}

/// True when another process has the database open. SQLite keeps a shared lock on one byte of
/// the `-shm` file for as long as a connection in WAL mode is open, and each AgentSI core uses
/// that mode. The question changes nothing on the disk.
pub fn in_use(db: &Path) -> bool {
    /// `UNIX_SHM_DMS` of SQLite.
    const OPEN_BYTE: libc::off_t = 128;
    let Ok(file) = File::open(shm_of(db)) else {
        return false;
    };
    // SAFETY: `flock` is plain data, and the descriptor lives until the end of the function.
    unsafe {
        let mut ask: libc::flock = std::mem::zeroed();
        ask.l_type = libc::F_WRLCK as _;
        ask.l_whence = libc::SEEK_SET as _;
        ask.l_start = OPEN_BYTE;
        ask.l_len = 1;
        libc::fcntl(file.as_raw_fd(), libc::F_GETLK, &mut ask) == 0
            && ask.l_type != libc::F_UNLCK as libc::c_short
    }
}

fn marks_of(folder: &Path) -> (Option<Mark>, Option<Mark>) {
    let db = folder.join(DB_FILE);
    (mark(&db), mark(&wal_of(&db)))
}

fn shm_of(db: &Path) -> PathBuf {
    let mut shm = db.as_os_str().to_owned();
    shm.push("-shm");
    PathBuf::from(shm)
}

fn wal_of(db: &Path) -> PathBuf {
    let mut wal = db.as_os_str().to_owned();
    wal.push("-wal");
    PathBuf::from(wal)
}

fn journal_of(db: &Path) -> PathBuf {
    let mut journal = db.as_os_str().to_owned();
    journal.push("-journal");
    PathBuf::from(journal)
}

/// An empty log has no data, so it counts as no log.
fn mark(file: &Path) -> Option<Mark> {
    let meta = std::fs::metadata(file).ok().filter(|m| m.len() > 0)?;
    Some(Mark {
        bytes: meta.len(),
        nanos: meta
            .modified()
            .ok()?
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as u64),
    })
}

fn read_record(root: &Path) -> Result<Option<Record>> {
    let file = root.join(RECORD);
    match std::fs::read(&file) {
        Ok(text) => serde_json::from_slice(&text).map(Some).map_err(|e| {
            blocked(
                format!("The file {} does not read: {e}. {NOTHING}", file.display()),
                "Report the problem, and keep the file.",
            )
        }),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(refused("AgentSI cannot read", &file, 0, e)),
    }
}

fn write_record(root: &Path, record: &Record) -> Result<()> {
    let file = root.join(RECORD);
    let tmp = root.join(format!("{RECORD}.partial"));
    (|| {
        std::fs::write(&tmp, serde_json::to_vec_pretty(record)?)?;
        File::open(&tmp)?.sync_all()?;
        std::fs::rename(&tmp, &file)?;
        File::open(root)?.sync_all()
    })()
    .map_err(|e: io::Error| refused("AgentSI cannot write", &file, 1 << 20, e))
}

fn carry(root: &Path, old: &Path, now: SystemTime, step: &mut dyn FnMut(Step)) -> Result<()> {
    let old_db = old.join(DB_FILE);
    let db = root.join(DB_FILE);
    let work = root.join(WORK);
    let audio = crate::clear::tree_bytes(&old.join("workspace"));
    let size = [old_db.clone(), wal_of(&old_db)]
        .iter()
        .filter_map(|f| std::fs::metadata(f).ok())
        .map(|m| m.len())
        .sum::<u64>();
    // The bytes, the new database, and the copy that the upgrade keeps, twice.
    let needed = 4 * size + audio;
    let full = |e: io::Error| refused("Your data was not moved to", root, needed, e);

    let done = (|| {
        if in_use(&old_db) {
            return Err(older_runs(old));
        }
        let _ = std::fs::remove_dir_all(&work);
        std::fs::create_dir(&work).map_err(full)?;
        let marks = (mark(&old_db), mark(&wal_of(&old_db)));
        let still = || {
            if in_use(&old_db) {
                return Err(older_runs(old));
            }
            if marks != (mark(&old_db), mark(&wal_of(&old_db))) {
                return Err(blocked(
                    format!(
                        "Another program changed your data in {} during the move. {NOTHING}",
                        old.display()
                    ),
                    CLOSE,
                ));
            }
            Ok(())
        };
        let ready = work.join("ready.db");
        if marks.0.is_some() {
            let bytes = work.join(DB_FILE);
            for (from, to) in [
                (old_db.clone(), bytes.clone()),
                (wal_of(&old_db), wal_of(&bytes)),
                (journal_of(&old_db), journal_of(&bytes)),
            ] {
                match copy_file(&from, &to) {
                    Ok(()) => {}
                    Err(e) if e.kind() == ErrorKind::NotFound && from != old_db => {}
                    Err(e) => return Err(full(e)),
                }
            }
            still()?;
            step(Step::Read);
            remake(&bytes, &ready).map_err(|f| failed(old, root, needed, f))?;
        }
        step(Step::Checked);
        copy_tree(&old.join("workspace"), &root.join("workspace")).map_err(full)?;
        step(Step::Audio);
        still()?;
        let mut record = Record {
            from: old.to_path_buf(),
            date: utc_date(now),
            done: false,
            db: marks.0.clone(),
            wal: marks.1.clone(),
        };
        write_record(root, &record)?;
        step(Step::Recorded);
        if marks.0.is_some() {
            std::fs::rename(&ready, &db)
                .and_then(|()| File::open(root)?.sync_all())
                .map_err(full)?;
        } else {
            // An old folder with a registry and no database: an empty one marks the place.
            crate::db::open_writer(&db)?;
        }
        step(Step::Placed);
        record.done = true;
        write_record(root, &record)?;
        step(Step::Done);
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&work);
    done
}

/// Makes `ready` from the byte copy with the backup API, and compares the two.
fn remake(bytes: &Path, ready: &Path) -> std::result::Result<(), Failure> {
    let source = Connection::open(bytes)?;
    // The first read brings the log of a core that crashed into the copy.
    let version: u32 = source.pragma_query_value(None, "user_version", |r| r.get(0))?;
    let known = crate::db::MIGRATIONS.last().map_or(0, |m| m.0);
    if version > known {
        return Err(Error::TooNew {
            found: version,
            known,
            backup: None,
        }
        .into());
    }
    let problem = upgrade::integrity(&source)?;
    if problem != "ok" {
        return Err(Failure::Damaged(problem));
    }
    upgrade::copy(bytes, ready, &mut |_| {})?;
    upgrade::verify(bytes, ready, version)?;
    File::open(ready)?.sync_all()?;
    Ok(())
}

fn failed(old: &Path, root: &Path, needed: u64, failure: Failure) -> Error {
    let damaged = |problem: String| {
        let known = crate::db::MIGRATIONS.last().map_or(0, |m| m.0);
        blocked(
            format!(
                "Your data in {} is damaged, so AgentSI did not move it: {problem}. {NOTHING}",
                old.display()
            ),
            match upgrade::newest_backup(old, known) {
                Some(file) => format!(
                    "The newest good backup is {}. The guide page \"Go back to the previous version\" says how to put it in place.",
                    file.display()
                ),
                None => "There is no good backup in the folder. Keep the folder, and report the problem.".into(),
            },
        )
    };
    match failure {
        Failure::Damaged(problem) => damaged(problem),
        Failure::Store(Error::Io(e)) => refused("Your data was not moved to", root, needed, e),
        Failure::Store(Error::Sqlite(e)) => match e.sqlite_error_code() {
            Some(rusqlite::ErrorCode::DatabaseCorrupt | rusqlite::ErrorCode::NotADatabase) => {
                damaged(e.to_string())
            }
            Some(rusqlite::ErrorCode::DiskFull | rusqlite::ErrorCode::SystemIoFailure) => refused(
                "Your data was not moved to",
                root,
                needed,
                ErrorKind::StorageFull.into(),
            ),
            _ => blocked(
                format!(
                    "Your data was not moved to {}: {e}. {NOTHING}",
                    root.display()
                ),
                "Restart the core to try again.",
            ),
        },
        Failure::Store(e) => e,
    }
}

/// Copies one file through a temporary name, with its time. A stop leaves no half file with
/// the final name.
fn copy_file(from: &Path, to: &Path) -> io::Result<()> {
    let mut tmp = to.as_os_str().to_owned();
    tmp.push(".partial");
    let tmp = PathBuf::from(tmp);
    std::fs::copy(from, &tmp)?;
    let copy = File::options().write(true).open(&tmp)?;
    if let Ok(time) = std::fs::metadata(from).and_then(|m| m.modified()) {
        copy.set_modified(time)?;
    }
    copy.sync_all()?;
    std::fs::rename(tmp, to)
}

/// Copies the files of `from`. A file that an earlier try copied stays. A link to a folder is
/// left out, so the walk always ends.
fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    let entries = match std::fs::read_dir(from) {
        Ok(entries) => entries,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    std::fs::create_dir_all(to)?;
    for entry in entries {
        let entry = entry?;
        let (path, target) = (entry.path(), to.join(entry.file_name()));
        if entry.file_type()?.is_dir() {
            copy_tree(&path, &target)?;
        } else if path.is_file() && mark(&path) != mark(&target) {
            copy_file(&path, &target)?;
        }
    }
    Ok(())
}
