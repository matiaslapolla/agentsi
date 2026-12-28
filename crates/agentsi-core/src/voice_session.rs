//! Voice mode of a Claude Code session that runs outside the app.
//!
//! The table `voice_sessions` holds the state, so it survives a restart. The hook bridge has no
//! time for the database, so each session in the table also has an empty file, its marker, in
//! `<socket>.voice/`, next to the socket of the core. The core makes the markers again when it
//! opens the database. A session that nobody turned off leaves its row. The core removes the rows
//! that no hook touched for `STALE` when a session turns voice mode on.

use agentsi_proto::socket::socket_path;
use agentsi_store::{Result, Store};
use rusqlite::{Connection, OptionalExtension, params};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const STALE: Duration = Duration::from_secs(14 * 24 * 3600);

/// The session id as a file name, or `None` when it is not a plain id: 1 to 100 ASCII
/// letters, digits, `_` and `-`, with at least one letter or digit. The id is the name,
/// so two ids never share a marker.
pub fn safe_name(session: &str) -> Option<String> {
    let plain = (1..=100).contains(&session.len())
        && session
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        && session.bytes().any(|b| b.is_ascii_alphanumeric());
    plain.then(|| session.to_string())
}

/// The folder of the markers of the core that listens on `socket`.
fn markers(socket: &Path) -> PathBuf {
    socket.with_extension("voice")
}

fn own_markers() -> Option<PathBuf> {
    socket_path().ok().map(|s| markers(&s.path))
}

/// True when some session has voice mode on. The bridge tests this before it reads stdin.
pub fn any_marked(socket: &Path) -> bool {
    std::fs::read_dir(markers(socket)).is_ok_and(|mut entries| entries.next().is_some())
}

pub fn is_marked(socket: &Path, session: &str) -> bool {
    safe_name(session).is_some_and(|name| markers(socket).join(name).exists())
}

fn mark(dir: Option<&Path>, name: &str, on: bool) {
    let Some(dir) = dir else { return };
    let file = dir.join(name);
    let done = if on {
        std::fs::create_dir_all(dir).and_then(|()| std::fs::write(&file, ""))
    } else {
        match std::fs::remove_file(&file) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    };
    if let Err(e) = done {
        eprintln!("core: {}: {e}", file.display());
    }
}

/// Makes the markers of the sessions in the table, and removes the others.
pub fn mark_all(store: &Store) -> Result<()> {
    let Some(dir) = own_markers() else {
        return Ok(());
    };
    let _ = std::fs::remove_dir_all(&dir);
    for id in store.read(|c| {
        let mut stmt = c.prepare("select id from voice_sessions")?;
        let ids = stmt.query_map([], |r| r.get::<_, String>(0))?;
        Ok(ids.collect::<rusqlite::Result<Vec<_>>>()?)
    })? {
        if let Some(name) = safe_name(&id) {
            mark(Some(&dir), &name, true);
        }
    }
    Ok(())
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

fn stored(c: &Connection, id: &str) -> Result<bool> {
    Ok(
        c.query_row("select 1 from voice_sessions where id = ?1", [id], |_| {
            Ok(())
        })
        .optional()?
        .is_some(),
    )
}

/// Voice mode of `session` now. `None`: the id is not a plain id.
pub fn is_on(store: &Store, session: &str) -> Result<Option<bool>> {
    match safe_name(session) {
        Some(name) => store.read(|c| stored(c, &name)).map(Some),
        None => Ok(None),
    }
}

/// Turns voice mode of `session` on or off. False: the id is not a plain id.
pub fn set(store: &Store, session: &str, on: bool) -> Result<bool> {
    set_at(store, session, on, own_markers().as_deref())
}

fn set_at(store: &Store, session: &str, on: bool, dir: Option<&Path>) -> Result<bool> {
    let Some(name) = safe_name(session) else {
        return Ok(false);
    };
    let id = name.clone();
    let stale = store.write(move |tx| {
        if !on {
            tx.execute("delete from voice_sessions where id = ?1", [&id])?;
            return Ok(Vec::new());
        }
        let limit = now() - STALE.as_secs() as i64;
        let mut stmt =
            tx.prepare("delete from voice_sessions where touched_at < ?1 returning id")?;
        let stale = stmt
            .query_map([limit], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        tx.execute(
            "insert into voice_sessions (id, touched_at) values (?1, ?2)
             on conflict (id) do update set touched_at = excluded.touched_at",
            params![id, now()],
        )?;
        Ok(stale)
    })?;
    for old in stale.iter().filter_map(|s| safe_name(s)) {
        mark(dir, &old, false);
    }
    mark(dir, &name, on);
    Ok(true)
}

/// Records that the session is in use, so its row stays. False when voice mode is off.
pub fn touch(store: &Store, session: &str) -> Result<bool> {
    let Some(name) = safe_name(session) else {
        return Ok(false);
    };
    store.write(move |tx| {
        Ok(tx.execute(
            "update voice_sessions set touched_at = ?2 where id = ?1",
            params![name, now()],
        )? > 0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct World {
        _dir: tempfile::TempDir,
        store: Store,
        socket: PathBuf,
    }

    impl World {
        fn new() -> World {
            let dir = tempfile::tempdir().unwrap();
            World {
                store: Store::open(&dir.path().join("agentsi.db")).unwrap(),
                socket: dir.path().join("core.sock"),
                _dir: dir,
            }
        }
        fn set(&self, session: &str, on: bool) -> bool {
            set_at(&self.store, session, on, Some(&markers(&self.socket))).unwrap()
        }
        fn on(&self, session: &str) -> bool {
            let on = is_on(&self.store, session).unwrap().unwrap_or(false);
            assert_eq!(is_marked(&self.socket, session), on, "{session}");
            on
        }
    }

    #[test]
    fn a_session_turns_on_and_off_and_its_marker_follows() {
        let w = World::new();
        assert!(!any_marked(&w.socket) && !w.on("s-1"));
        assert!(w.set("s-1", true));
        assert!(w.on("s-1") && any_marked(&w.socket) && !w.on("s-2"));
        assert!(touch(&w.store, "s-1").unwrap() && !touch(&w.store, "s-2").unwrap());
        assert!(w.set("s-1", false) && w.set("s-1", false));
        assert!(!w.on("s-1") && !any_marked(&w.socket));
    }

    #[test]
    fn only_letters_digits_underscore_and_hyphen_make_an_id() {
        let w = World::new();
        let long = "a".repeat(101);
        let cjk = "漢".repeat(100);
        for bad in [
            "", "   ", "///", "..", "---", "___", "_-_", "../../x", ".hidden", "a/b", "a b", "é",
            &long, &cjk,
        ] {
            assert!(!w.set(bad, true), "{bad}");
            assert_eq!(is_on(&w.store, bad).unwrap(), None, "{bad}");
        }
        assert!(!any_marked(&w.socket));
        let ok = "a".repeat(100);
        for good in [
            "s-1",
            "0f3c1e2a-7b9d-4c11-8a55-0123456789ab",
            "A_b-9",
            ok.as_str(),
        ] {
            w.set(good, true);
            assert!(w.on(good), "{good}");
        }
    }

    #[test]
    fn turning_on_removes_the_sessions_that_no_hook_touched_for_two_weeks() {
        let w = World::new();
        w.set("old", true);
        w.store
            .write(|tx| {
                let old = now() - STALE.as_secs() as i64 - 60;
                tx.execute("update voice_sessions set touched_at = ?1", [old])?;
                Ok(())
            })
            .unwrap();
        w.set("fresh", true);
        assert!(!w.on("old") && w.on("fresh"));
    }
}
