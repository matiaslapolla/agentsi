//! The move from the folder of the old `home` file to the one place: each stop, each refusal,
//! and the promise that the old folder never changes.
//!
//! A test that needs another process starts this test program again with `AGENTSI_MOVE_CHILD`.

use agentsi_store::db::MIGRATIONS;
use agentsi_store::relocate::{Place, Step, lock, old_folder, settle};
use agentsi_store::{Error, Result, Store};
use rusqlite::Connection;
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, SystemTime};

const CHILD: &str = "AGENTSI_MOVE_CHILD";
const STEPS: [Step; 6] = [
    Step::Read,
    Step::Checked,
    Step::Audio,
    Step::Recorded,
    Step::Placed,
    Step::Done,
];

struct World {
    dir: tempfile::TempDir,
}

impl World {
    /// An old folder with a schema 4 database, a registry and call audio, and its `home` file.
    fn new() -> World {
        let w = World::empty();
        std::fs::create_dir_all(w.old().join("workspace/p/audio/m1")).unwrap();
        std::fs::write(w.old().join("workspace/p/audio/m1/call.opus"), [7; 5000]).unwrap();
        std::fs::write(w.old().join("agentsi.config.json"), "{\"products\":[]}").unwrap();
        old_db(&w.old().join("agentsi.db"), "old");
        w
    }

    fn empty() -> World {
        let dir = tempfile::tempdir().unwrap();
        let w = World { dir };
        std::fs::create_dir_all(w.old()).unwrap();
        std::fs::write(w.home_file(), format!("{}\n", w.old().display())).unwrap();
        w
    }

    fn old(&self) -> PathBuf {
        self.dir.path().join("old")
    }
    fn new_root(&self) -> PathBuf {
        self.dir.path().join("share/agentsi/data")
    }
    fn home_file(&self) -> PathBuf {
        self.dir.path().join("home")
    }

    fn start(&self) -> Result<Place> {
        start(self.dir.path(), &mut |_| {})
    }

    fn titles(&self) -> Vec<String> {
        titles(&self.new_root().join("agentsi.db"))
    }
}

/// What the core does: the lock, the move, then the open with the upgrade.
fn start(dir: &Path, step: &mut dyn FnMut(Step)) -> Result<Place> {
    let root = dir.join("share/agentsi/data");
    let _guard = lock(&root, true)?;
    let place = settle(
        &root,
        Some(&dir.join("home")),
        Some(&dir.join("state/data-folder")),
        SystemTime::now(),
        step,
    )?;
    Store::open(&root.join("agentsi.db"))?;
    Ok(place)
}

fn old_db(db: &Path, title: &str) {
    let conn = Connection::open(db).unwrap();
    conn.pragma_update(None, "journal_mode", "WAL").unwrap();
    for (n, sql) in &MIGRATIONS[..4] {
        conn.execute_batch(sql).unwrap();
        conn.pragma_update(None, "user_version", n).unwrap();
    }
    add(&conn, title);
    conn.close().unwrap();
}

fn add(conn: &Connection, title: &str) {
    conn.execute(
        "insert into documents (product, kind, ref, title) values ('p', 'doc', hex(randomblob(8)), ?1)",
        [title],
    )
    .unwrap();
}

fn titles(db: &Path) -> Vec<String> {
    let conn = Connection::open(db).unwrap();
    let mut stmt = conn
        .prepare("select title from documents order by id")
        .unwrap();
    let rows = stmt.query_map([], |r| r.get(0)).unwrap();
    rows.collect::<rusqlite::Result<_>>().unwrap()
}

/// Each file and folder below `dir`, with its bytes and its time.
fn tree(dir: &Path) -> BTreeMap<PathBuf, (Vec<u8>, SystemTime)> {
    let mut out = BTreeMap::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let time = path.metadata().unwrap().modified().unwrap();
        if path.is_dir() {
            out.extend(tree(&path));
            out.insert(path, (Vec::new(), time));
        } else {
            out.insert(path.clone(), (std::fs::read(&path).unwrap(), time));
        }
    }
    out
}

fn blocked(r: Result<Place>) -> String {
    match r {
        Err(e @ Error::Blocked { .. }) => e.to_string(),
        other => panic!("not blocked: {other:?}"),
    }
}

fn child(job: &str, dir: &Path) -> Child {
    Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "the_child", "--nocapture"])
        .env(CHILD, format!("{job}|{}", dir.display()))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}

/// Not a test of its own: the work of the other processes.
#[test]
fn the_child() {
    let Ok(job) = std::env::var(CHILD) else {
        return;
    };
    let (job, dir) = job.split_once('|').unwrap();
    let dir = Path::new(dir);
    if job == "start" {
        start(dir, &mut |_| {}).unwrap();
    } else if let Some(n) = job.strip_prefix("abort ") {
        let at = STEPS[n.parse::<usize>().unwrap()];
        start(dir, &mut |s| {
            if s == at {
                std::process::abort();
            }
        })
        .unwrap();
    } else {
        // An older core: it holds the database open, and leaves the log behind when it dies.
        let conn = Connection::open(dir.join(job.strip_prefix("hold ").unwrap())).unwrap();
        add(&conn, "from the older core");
        println!("\nready");
        std::io::stdout().flush().unwrap();
        let _ = std::io::stdin().read_line(&mut String::new());
        std::process::abort();
    }
}

/// Another process that has the database open. It dies like a crash when it is told to.
struct Holder(Child);

impl Holder {
    fn new(w: &World, db: &str) -> Holder {
        let mut c = child(&format!("hold {db}"), w.dir.path());
        let mut out = BufReader::new(c.stdout.take().unwrap());
        let mut line = String::new();
        while line.trim() != "ready" {
            line.clear();
            assert!(out.read_line(&mut line).unwrap() > 0, "the child ended");
        }
        Holder(c)
    }

    fn crash(mut self) {
        drop(self.0.stdin.take());
        self.0.wait().unwrap();
    }
}

#[test]
fn the_data_moves_once_and_the_old_folder_stays_as_it_was() {
    let w = World::new();
    let before = tree(&w.old());
    let place = w.start().unwrap();
    assert_eq!(place.old, Some(w.old()));
    assert_eq!(place.notice, None);
    assert_eq!(w.titles(), ["old"]);
    assert_eq!(
        std::fs::read(w.new_root().join("workspace/p/audio/m1/call.opus")).unwrap(),
        [7; 5000]
    );
    assert!(!w.new_root().join(".move").exists());
    // The upgrade of the moved data made its backup in the new place.
    assert_eq!(
        std::fs::read_dir(w.new_root().join("backups"))
            .unwrap()
            .count(),
        1
    );

    // New work goes to the new place only, and the `home` file has no more effect.
    add(
        &Connection::open(w.new_root().join("agentsi.db")).unwrap(),
        "new",
    );
    std::fs::write(w.home_file(), "/somewhere/else\n").unwrap();
    assert_eq!(w.start().unwrap(), place);
    assert_eq!(w.titles(), ["old", "new"]);
    assert_eq!(tree(&w.old()), before);
}

#[test]
fn a_log_that_a_crashed_core_left_comes_along() {
    let w = World::new();
    Holder::new(&w, "old/agentsi.db").crash();
    assert!(w.old().join("agentsi.db-wal").metadata().unwrap().len() > 0);
    let before = tree(&w.old());
    w.start().unwrap();
    assert_eq!(w.titles(), ["old", "from the older core"]);
    assert_eq!(tree(&w.old()), before);
}

#[test]
fn a_stop_at_each_step_leaves_a_state_that_the_next_start_completes() {
    for (n, at) in STEPS.iter().enumerate() {
        let w = World::new();
        let before = tree(&w.old());
        let end = child(&format!("abort {n}"), w.dir.path()).wait().unwrap();
        assert_eq!(end.signal(), Some(6), "{:?}", at);
        assert_eq!(w.start().unwrap().old, Some(w.old()), "{:?}", at);
        assert_eq!(w.titles(), ["old"], "{:?}", at);
        assert!(!w.new_root().join(".move").exists());
        assert!(w.new_root().join("workspace/p/audio/m1/call.opus").exists());
        assert_eq!(tree(&w.old()), before, "{:?}", at);
    }
}

#[test]
fn six_processes_at_once_move_the_data_one_time() {
    let w = World::new();
    let before = tree(&w.old());
    let children: Vec<Child> = (0..6).map(|_| child("start", w.dir.path())).collect();
    for mut c in children {
        assert!(c.wait().unwrap().success());
    }
    assert_eq!(w.titles(), ["old"]);
    assert_eq!(
        std::fs::read_dir(w.new_root().join("backups"))
            .unwrap()
            .count(),
        1
    );
    assert_eq!(tree(&w.old()), before);
}

#[test]
fn an_older_core_that_runs_stops_the_move_and_a_later_start_too() {
    let w = World::new();
    let holder = Holder::new(&w, "old/agentsi.db");
    let message = blocked(w.start());
    assert!(message.contains("older AgentSI still runs"), "{message}");
    assert!(message.contains("restart the computer"), "{message}");
    assert!(!w.new_root().join("agentsi.db").exists());
    holder.crash();
    w.start().unwrap();
    assert_eq!(old_folder(&w.new_root()).notice, None);

    // It comes back after the move: no start, so no two places take new work.
    let holder = Holder::new(&w, "old/agentsi.db");
    assert!(blocked(w.start()).contains("older AgentSI still runs"));
    assert!(old_folder(&w.new_root()).notice.is_some());
    holder.crash();
    // It wrote there, and the owner hears about it. The data of the new place stays.
    let place = w.start().unwrap();
    let notice = place.notice.unwrap();
    assert!(notice.contains("changed after the move"), "{notice}");
    assert!(notice.contains(&w.old().display().to_string()), "{notice}");
    // One line for one change.
    assert_eq!(w.start().unwrap().notice, None);
    assert_eq!(w.titles(), ["old", "from the older core"]);
}

#[test]
fn an_older_core_on_the_same_folder_stops_the_upgrade() {
    let w = World::empty();
    std::fs::create_dir_all(w.new_root()).unwrap();
    std::fs::write(w.home_file(), w.new_root().display().to_string()).unwrap();
    old_db(&w.new_root().join("agentsi.db"), "here");
    let holder = Holder::new(&w, "share/agentsi/data/agentsi.db");
    assert!(blocked(w.start()).contains("older AgentSI still runs"));
    holder.crash();
    // The same folder: nothing to move, and no old folder to speak of.
    assert_eq!(w.start().unwrap(), Place::default());
    assert_eq!(w.titles(), ["here", "from the older core"]);
    assert!(!w.new_root().join("moved.json").exists());
}

#[test]
fn a_missing_or_empty_old_folder_makes_no_new_data() {
    for empty in [false, true] {
        let w = World::empty();
        if !empty {
            std::fs::remove_dir(w.old()).unwrap();
        }
        let message = blocked(w.start());
        assert!(
            message.contains(&w.old().display().to_string()),
            "{message}"
        );
        assert!(message.contains("disk"), "{message}");
        assert!(
            message.contains(&w.home_file().display().to_string()),
            "{message}"
        );
        assert!(!w.new_root().join("agentsi.db").exists());
        // The owner does what the message says.
        std::fs::remove_file(w.home_file()).unwrap();
        assert_eq!(w.start().unwrap(), Place::default());
    }
}

#[test]
fn an_unreadable_old_database_makes_no_new_data() {
    // SAFETY: the call has no arguments and cannot fail.
    if unsafe { libc::geteuid() } == 0 {
        return; // root reads each file
    }
    let w = World::new();
    let db = w.old().join("agentsi.db");
    std::fs::set_permissions(&db, std::fs::Permissions::from_mode(0o000)).unwrap();
    assert!(blocked(w.start()).contains("permission"));
    assert!(!w.new_root().join("agentsi.db").exists());
    std::fs::set_permissions(&db, std::fs::Permissions::from_mode(0o600)).unwrap();
    w.start().unwrap();
    assert_eq!(w.titles(), ["old"]);
}

#[test]
fn a_new_place_with_data_is_never_overwritten() {
    let w = World::new();
    std::fs::create_dir_all(w.new_root()).unwrap();
    old_db(&w.new_root().join("agentsi.db"), "other");
    let (old, new) = (tree(&w.old()), titles(&w.new_root().join("agentsi.db")));
    let message = blocked(w.start());
    assert!(
        message.contains("Two folders have AgentSI data"),
        "{message}"
    );
    assert_eq!(tree(&w.old()), old);
    assert_eq!(w.titles(), new);
    // The owner keeps the first one.
    std::fs::rename(w.new_root(), w.dir.path().join("aside")).unwrap();
    w.start().unwrap();
    assert_eq!(w.titles(), ["old"]);
}

#[test]
fn a_damaged_old_database_does_not_move() {
    let w = World::new();
    let db = w.old().join("agentsi.db");
    let mut bytes = std::fs::read(&db).unwrap();
    let from = 4096;
    let len = bytes.len();
    bytes[from..len].fill(0xAA);
    std::fs::write(&db, &bytes).unwrap();
    assert!(blocked(w.start()).contains("damaged"));
    assert!(!w.new_root().join("agentsi.db").exists());
    assert_eq!(std::fs::read(&db).unwrap(), bytes);
}

#[test]
fn a_disk_that_cannot_take_the_data_leaves_the_old_folder_in_use() {
    let w = World::new();
    // A file in the place of a folder stops the write, as a full disk does.
    std::fs::create_dir_all(w.new_root()).unwrap();
    std::fs::write(w.new_root().join("workspace"), "x").unwrap();
    let before = tree(&w.old());
    let message = blocked(w.start());
    assert!(message.contains("Nothing changed."), "{message}");
    assert!(!w.new_root().join("agentsi.db").exists());
    assert!(!w.new_root().join(".move").exists());
    assert_eq!(tree(&w.old()), before);
    std::fs::remove_file(w.new_root().join("workspace")).unwrap();
    w.start().unwrap();
    assert_eq!(w.titles(), ["old"]);
}

#[test]
fn a_registry_with_no_database_and_a_first_install_both_start() {
    let w = World::empty();
    std::fs::write(w.old().join("agentsi.config.json"), "{\"products\":[]}").unwrap();
    assert_eq!(w.start().unwrap().old, Some(w.old()));
    assert!(w.titles().is_empty());
    assert_eq!(w.start().unwrap().old, Some(w.old()));

    let w = World::empty();
    std::fs::remove_file(w.home_file()).unwrap();
    assert_eq!(w.start().unwrap(), Place::default());
    let mode = w.new_root().metadata().unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
}

#[test]
fn a_database_that_left_the_new_place_is_not_replaced_with_old_data() {
    let w = World::new();
    w.start().unwrap();
    std::thread::sleep(Duration::from_millis(5));
    for end in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(w.new_root().join(format!("agentsi.db{end}")));
    }
    let message = blocked(w.start());
    assert!(message.contains("is gone"), "{message}");
    assert!(message.contains("agentsi-schema-4-"), "{message}");
    assert!(!w.new_root().join("agentsi.db").exists());
}

#[test]
fn another_data_folder_never_hides_the_data_of_the_last_start() {
    let w = World::new();
    w.start().unwrap();
    let other = w.dir.path().join("disk/agentsi/data");
    let used = w.dir.path().join("state/data-folder");
    let settle_other = || {
        let _guard = lock(&other, true)?;
        let home = w.home_file();
        settle(
            &other,
            Some(&home),
            Some(&used),
            SystemTime::now(),
            &mut |_| {},
        )
    };
    let message = blocked(settle_other());
    assert!(
        message.contains(&w.new_root().display().to_string()),
        "{message}"
    );
    assert!(message.contains("XDG_DATA_HOME"), "{message}");
    assert!(!other.join("agentsi.db").exists());
    // The first folder still works. After the owner moves it, the second one is in use.
    w.start().unwrap();
    std::fs::remove_dir_all(&other).unwrap();
    std::fs::rename(w.new_root(), &other).unwrap();
    settle_other().unwrap();
    assert_eq!(titles(&other.join("agentsi.db")), ["old"]);
}

#[test]
fn a_backup_in_the_place_of_a_lost_database_does_not_get_the_old_log() {
    let w = World::new();
    w.start().unwrap();
    // A crash leaves the log, and the owner deletes only the database.
    Holder::new(&w, "share/agentsi/data/agentsi.db").crash();
    let db = w.new_root().join("agentsi.db");
    let wal = w.new_root().join("agentsi.db-wal");
    assert!(wal.metadata().unwrap().len() > 0);
    std::fs::remove_file(&db).unwrap();
    let message = blocked(w.start());
    assert!(!wal.exists());
    assert!(w.new_root().join("agentsi.db-wal.left-1").exists());
    let backup = message
        .split("in its place: ")
        .nth(1)
        .and_then(|m| m.split(". Then").next())
        .unwrap();
    std::fs::copy(backup, &db).unwrap();
    w.start().unwrap();
    assert_eq!(w.titles(), ["old"]);
    let check: String = Connection::open(&db)
        .unwrap()
        .query_row("pragma integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(check, "ok");
}

#[test]
fn on_the_day_of_the_update_the_daily_backup_is_the_newest() {
    let w = World::new();
    w.start().unwrap();
    let conn = Connection::open(w.new_root().join("agentsi.db")).unwrap();
    let done = agentsi_store::backup::backup(&conn, &w.new_root(), 14, SystemTime::now()).unwrap();
    conn.close().unwrap();
    std::fs::remove_file(w.new_root().join("agentsi.db")).unwrap();
    let message = blocked(w.start());
    assert!(
        message.contains(&done.file.display().to_string()),
        "{message}"
    );
}
