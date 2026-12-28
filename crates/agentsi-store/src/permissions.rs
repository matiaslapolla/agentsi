//! The permission requests of the conversations, what the owner allowed for the rest of one, and
//! its work copy. Spec: `docs/specs/redesign-c2-permissions.md`.

use crate::error::Result;
use rusqlite::{Connection, OptionalExtension, Row, params};

/// A request. The body is the JSON of the request of the protocol, and `state` wins over the
/// one in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub id: String,
    pub thread: String,
    pub seq: i64,
    pub body: String,
    pub state: String,
}

const REQUEST: &str = "p.id, p.thread, p.seq, p.body, p.state";

fn request_of(r: &Row) -> rusqlite::Result<Request> {
    Ok(Request {
        id: r.get(0)?,
        thread: r.get(1)?,
        seq: r.get(2)?,
        body: r.get(3)?,
        state: r.get(4)?,
    })
}

pub fn add(c: &Connection, id: &str, thread: &str, seq: i64, body: &str, at: &str) -> Result<()> {
    c.execute(
        "insert into thread_permissions (id, thread, seq, body, state, at)
         values (?1, ?2, ?3, ?4, 'waiting', ?5)",
        params![id, thread, seq, body, at],
    )?;
    Ok(())
}

pub fn get(c: &Connection, id: &str) -> Result<Option<Request>> {
    Ok(c.prepare_cached(&format!(
        "select {REQUEST} from thread_permissions p where p.id = ?1"
    ))?
    .query_row([id], request_of)
    .optional()?)
}

/// The requests that wait, the oldest first.
pub fn waiting(
    c: &Connection,
    product: Option<&str>,
    thread: Option<&str>,
) -> Result<Vec<Request>> {
    let mut stmt = c.prepare_cached(&format!(
        "select {REQUEST} from thread_permissions p join threads t on t.id = p.thread
         where p.state = 'waiting' and (?1 is null or t.product = ?1)
           and (?2 is null or p.thread = ?2)
         order by p.at, p.rowid"
    ))?;
    let rows = stmt.query_map(params![product, thread], request_of)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn count_waiting(c: &Connection, thread: &str) -> Result<u32> {
    Ok(c.prepare_cached(
        "select count(*) from thread_permissions where thread = ?1 and state = 'waiting'",
    )?
    .query_row([thread], |r| r.get(0))?)
}

/// Ends the wait of a request. False when it does not wait any more, so an answer counts once.
pub fn settle(c: &Connection, id: &str, state: &str, body: &str) -> Result<bool> {
    let n = c.execute(
        "update thread_permissions set state = ?2, body = ?3 where id = ?1 and state = 'waiting'",
        [id, state, body],
    )?;
    Ok(n == 1)
}

/// One thing that the owner allowed for the rest of a conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Allowed {
    pub id: i64,
    /// A JSON list of the keys of the actions.
    pub keys: String,
    pub text: String,
    pub at: String,
}

pub fn allow(c: &Connection, thread: &str, keys: &str, text: &str, at: &str) -> Result<()> {
    c.execute(
        "insert into thread_allowed (thread, keys, text, at) values (?1, ?2, ?3, ?4)
         on conflict (thread, keys) do nothing",
        [thread, keys, text, at],
    )?;
    Ok(())
}

pub fn allowed(c: &Connection, thread: &str) -> Result<Vec<Allowed>> {
    let mut stmt = c.prepare_cached(
        "select id, keys, text, at from thread_allowed where thread = ?1 order by id",
    )?;
    let rows = stmt.query_map([thread], |r| {
        Ok(Allowed {
            id: r.get(0)?,
            keys: r.get(1)?,
            text: r.get(2)?,
            at: r.get(3)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn disallow(c: &Connection, thread: &str, id: i64) -> Result<bool> {
    let n = c.execute(
        "delete from thread_allowed where thread = ?1 and id = ?2",
        params![thread, id],
    )?;
    Ok(n == 1)
}

/// The work copy of a conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Work {
    pub path: String,
    pub branch: String,
    pub base: String,
    /// The changes of the project folder that the copy does not have.
    pub not_in_copy: u32,
}

pub fn work(c: &Connection, thread: &str) -> Result<Option<Work>> {
    Ok(c.prepare_cached(
        "select path, branch, base, not_in_copy from thread_work where thread = ?1",
    )?
    .query_row([thread], |r| {
        Ok(Work {
            path: r.get(0)?,
            branch: r.get(1)?,
            base: r.get(2)?,
            not_in_copy: r.get(3)?,
        })
    })
    .optional()?)
}

/// Keeps the work copy of a conversation, or forgets it with `None`.
pub fn set_work(c: &Connection, thread: &str, work: Option<&Work>, at: &str) -> Result<()> {
    match work {
        Some(w) => c.execute(
            "insert into thread_work (thread, path, branch, base, not_in_copy, created_at)
             values (?1, ?2, ?3, ?4, ?5, ?6)
             on conflict (thread) do update set path = excluded.path, branch = excluded.branch,
               base = excluded.base, not_in_copy = excluded.not_in_copy",
            params![thread, w.path, w.branch, w.base, w.not_in_copy, at],
        )?,
        None => c.execute("delete from thread_work where thread = ?1", [thread])?,
    };
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::threads::{self as rows, New};

    fn db() -> (tempfile::TempDir, Connection) {
        let dir = tempfile::tempdir().unwrap();
        let c = crate::db::open_writer(&dir.path().join("agentsi.db")).unwrap();
        for (id, product) in [("a", "p"), ("b", "q")] {
            let new = New {
                id,
                product,
                agent: "pm",
                provider: "claude",
                at: "x",
                parent: None,
            };
            rows::add(&c, &new).unwrap();
        }
        (dir, c)
    }

    #[test]
    fn an_answer_counts_once_and_the_list_has_every_project() {
        let (_dir, c) = db();
        assert_eq!(rows::get(&c, "a").unwrap().unwrap().mode, "read");
        add(&c, "1", "a", 1, "{}", "2").unwrap();
        add(&c, "2", "b", 1, "{}", "1").unwrap();
        let ids = |product, thread| -> Vec<String> {
            let found = waiting(&c, product, thread).unwrap();
            found.into_iter().map(|r| r.id).collect()
        };
        assert_eq!(ids(None, None), ["2", "1"]);
        assert_eq!(ids(Some("p"), None), ["1"]);
        assert_eq!(ids(None, Some("b")), ["2"]);
        assert!(settle(&c, "1", "denied", "{}").unwrap());
        assert!(!settle(&c, "1", "allowed", "{}").unwrap());
        assert_eq!(get(&c, "1").unwrap().unwrap().state, "denied");
        assert_eq!(count_waiting(&c, "a").unwrap(), 0);
    }

    #[test]
    fn a_delete_takes_the_requests_the_allowed_things_and_the_work_copy() {
        let (_dir, c) = db();
        add(&c, "1", "a", 1, "{}", "2").unwrap();
        allow(&c, "a", "[\"k\"]", "t", "x").unwrap();
        allow(&c, "a", "[\"k\"]", "t", "x").unwrap();
        assert_eq!(allowed(&c, "a").unwrap().len(), 1);
        let w = Work {
            path: "/w".into(),
            branch: "b".into(),
            base: "c".into(),
            not_in_copy: 2,
        };
        set_work(&c, "a", Some(&w), "x").unwrap();
        assert_eq!(work(&c, "a").unwrap(), Some(w));
        rows::delete(&c, "a").unwrap();
        assert!(get(&c, "1").unwrap().is_none());
        assert!(allowed(&c, "a").unwrap().is_empty());
        assert!(work(&c, "a").unwrap().is_none());
    }
}
