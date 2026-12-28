//! The writes of the owner: the verdicts on decisions and (in `archive`) the archive
//! records.
//!
//! Each write takes a `&Transaction`. The caller commits when the function
//! returns `Ok` and rolls back when it returns `Err`, so a failed write leaves
//! no row (`Store::try_write`). The messages equal the TypeScript messages,
//! because the CLI prints them.

pub mod decide;
pub mod pending;

use std::fmt;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// The product, the minutes or the decision does not exist.
    NotFound(String),
    /// The input is wrong, for example a bad id.
    Invalid(String),
    /// The record is already in the wanted state, or it changed since.
    Conflict(String),
    /// The store cannot be read or written, or the case is not ported yet.
    Unavailable(String),
}

pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotFound(m) | Error::Invalid(m) | Error::Conflict(m) | Error::Unavailable(m) => {
                f.write_str(m)
            }
        }
    }
}

impl std::error::Error for Error {}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Error {
        Error::Unavailable(e.to_string())
    }
}

impl From<agentsi_store::Error> for Error {
    fn from(e: agentsi_store::Error) -> Error {
        Error::Unavailable(e.to_string())
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Error {
        Error::Unavailable(format!("stored JSON does not parse: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive;
    use agentsi_proto::marks_api::{ArchiveKind, Verdict};
    use agentsi_store::Store;
    use rusqlite::Connection;

    const MINUTES: &str = r#"{"id":"m1","product":"p","status":"valid","priorities":[
        {"title":"a","why":"w","owner_role":"pm","objective":"o1","sources":[{"type":"path","ref":"x"}],"mark":null,"is_new":false},
        {"title":"b","why":"w","owner_role":"dev","objective":null,"sources":[]},
        {"title":"c","why":"w","owner_role":"dev","objective":null,"sources":[],"mark":"accepted","is_new":false}],
        "decisions":[{"text":"first","why":"w","priorities":[0,1,2,1,9]},{"text":"second","why":"w"}]}"#;

    fn seed(c: &Connection) {
        c.execute_batch(&format!(
            "insert into minutes (id, product, status, created_at, data) values ('m1', 'p', 'valid', '2026-10-01T10:00:00.000Z', '{}');
             insert into minutes (id, product, status, created_at, data) values ('bad', 'p', 'invalid', '2026-10-02T10:00:00.000Z', '{{\"status\":\"invalid\",\"priorities\":[{{\"title\":\"hidden\"}}]}}');
             insert into priorities (minutes_id, idx, title, mark) values ('m1', 0, 'a', null), ('m1', 1, 'b', null), ('m1', 2, 'c', 'accepted');
             insert into decisions (id, product, minutes_id, text, why, status, kind) values
               (1, 'p', 'm1', 'first', 'w', 'pending', 'minutes'),
               (2, 'p', 'm1', 'second', 'w', 'pending', 'minutes'),
               (3, 'p', null, 'loose', 'w', 'pending', 'product'),
               (4, 'p', 'm1', 'hidden', 'w', 'pending', 'minutes'),
               (5, 'p', null, 'reflect', 'w', 'pending', 'reflection');
             insert into archive_records (product, kind, ref) values ('p', 'decision', '4');",
            MINUTES.replace('\n', "")
        ))
        .unwrap();
    }

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agentsi.db");
        let store = Store::open(&path).unwrap();
        store
            .with_writer(|c| {
                seed(c);
                Ok(())
            })
            .unwrap();
        (dir, store)
    }

    fn cell(store: &Store, sql: &str) -> Option<String> {
        store
            .read(|c| Ok(c.query_row(sql, [], |r| r.get(0))?))
            .unwrap()
    }

    fn decide(store: &Store, id: i64, status: Verdict, reason: Option<&'static str>) {
        store
            .try_write(move |tx| decide::decide(tx, id, status, reason, 1_788_000_000_000))
            .unwrap()
            .unwrap();
    }

    #[test]
    fn pending_lists_what_waits_and_hides_the_archived_and_the_delayed() {
        let (_dir, store) = store();
        let ids = |store: &Store| -> Vec<i64> {
            let found = store.read(|c| Ok(pending::pending(c, "p"))).unwrap();
            found.unwrap().into_iter().map(|d| d.id).collect()
        };
        assert_eq!(ids(&store), [1, 2, 3, 5]);
        store
            .try_write(|tx| decide::delay(tx, 2, Verdict::Approved, None, 5_000))
            .unwrap()
            .unwrap();
        assert_eq!(ids(&store), [1, 3, 5]);
    }

    #[test]
    fn a_verdict_keeps_its_reason_in_the_row_and_in_the_json_and_an_undo_takes_both_back() {
        let (_dir, store) = store();
        let before = cell(&store, "select data from minutes where id = 'm1'");
        decide(&store, 1, Verdict::Rejected, Some("  Too early "));
        assert_eq!(
            cell(&store, "select reason from decisions where id = 1").as_deref(),
            Some("Too early")
        );
        let in_json =
            "select json_extract(data, '$.decisions[0].reason') from minutes where id = 'm1'";
        assert_eq!(cell(&store, in_json).as_deref(), Some("Too early"));
        // A new verdict replaces the old one, with its reason.
        decide(&store, 1, Verdict::Approved, None);
        assert_eq!(cell(&store, in_json), None);
        let waited = store.try_write(|tx| decide::undo(tx, 1, 5)).unwrap();
        assert_eq!(waited, Ok(false));
        assert_eq!(
            cell(&store, "select status from decisions where id = 1").as_deref(),
            Some("pending")
        );
        let json = |text: Option<String>| -> serde_json::Value {
            serde_json::from_str(&text.unwrap()).unwrap()
        };
        assert_eq!(
            json(cell(&store, "select data from minutes where id = 'm1'")),
            json(before)
        );
        let again = store.try_write(|tx| decide::undo(tx, 1, 6)).unwrap();
        assert!(matches!(again, Err(Error::Conflict(_))));
        let info = store.read(|c| Ok(decide::get(c, 1))).unwrap().unwrap();
        assert_eq!(info.decided_at, None, "nobody sees the time of the undo");
    }

    #[test]
    fn a_delayed_verdict_applies_once_and_an_undo_before_it_changes_nothing() {
        let (_dir, store) = store();
        let status = |store: &Store| cell(store, "select status from decisions where id = 3");
        let delay = |ms| {
            store
                .try_write(move |tx| decide::delay(tx, 3, Verdict::Approved, Some("Yes"), ms))
                .unwrap()
                .unwrap()
                .applies_at
                .unwrap()
        };
        let apply = |at: String| {
            store
                .try_write(move |tx| decide::apply_delayed(tx, 3, &at, 9_000))
                .unwrap()
                .unwrap()
        };
        let first = delay(5_000);
        assert_eq!(status(&store).as_deref(), Some("pending"));
        let info = store.read(|c| Ok(decide::get(c, 3))).unwrap().unwrap();
        assert_eq!(info.waiting.unwrap().reason.as_deref(), Some("Yes"));
        assert_eq!(
            store.try_write(|tx| decide::undo(tx, 3, 1)).unwrap(),
            Ok(true)
        );
        assert!(apply(first.clone()).is_none(), "the owner took it back");

        let second = delay(6_000);
        assert!(apply(first).is_none(), "another delay took its place");
        assert!(apply(second.clone()).is_some());
        assert_eq!(status(&store).as_deref(), Some("approved"));
        assert!(apply(second).is_none());
        // A direct verdict ends a delay.
        delay(7_000);
        decide(&store, 3, Verdict::Rejected, None);
        assert_eq!(store.read(|c| Ok(decide::delayed(c))).unwrap().unwrap(), []);
    }

    #[test]
    fn the_share_counts_only_what_the_owner_decided() {
        let (_dir, store) = store();
        store
            .with_writer(|c| {
                c.execute_batch(
                    "update decisions set agent = 'dev' where id <= 4;
                     update decisions set status = 'approved' where id in (1, 2);
                     update decisions set status = 'rejected' where id = 3;",
                )?;
                Ok(())
            })
            .unwrap();
        let shares = store.read(|c| Ok(decide::shares(c, "p")?)).unwrap();
        assert_eq!(
            shares.len(),
            1,
            "a decision with no agent counts for nobody"
        );
        let dev = &shares[0];
        assert_eq!((dev.approved, dev.rejected, dev.pending), (2, 1, 1));
        assert_eq!(dev.share, Some(2.0 / 3.0));
        let qa = store.read(|c| Ok(decide::share_of(c, "p", "qa")?)).unwrap();
        assert_eq!((qa.approved, qa.share), (0, None));
    }

    #[test]
    fn deciding_sets_the_row_and_the_decision_in_the_json_by_position() {
        let (_dir, store) = store();
        let at = 1_788_000_000_000;
        let done = store
            .try_write(move |tx| decide::decide(tx, 2, Verdict::Rejected, None, at))
            .unwrap()
            .unwrap();
        assert_eq!(done.minutes_id.as_deref(), Some("m1"));
        let (status, decided): (String, String) = store
            .read(|c| {
                Ok(c.query_row(
                    "select status, decided_at from decisions where id = 2",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )?)
            })
            .unwrap();
        assert_eq!(status, "rejected");
        let text: String = store
            .read(
                |c| Ok(c.query_row("select data from minutes where id = 'm1'", [], |r| r.get(0))?),
            )
            .unwrap();
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        // Decision 2 is the second decision of m1 (the first has the lower id).
        assert_eq!(v["decisions"][1]["status"], "rejected");
        assert_eq!(v["decisions"][1]["decided_at"], decided.as_str());
        assert!(v["decisions"][0].get("status").is_none());
    }

    #[test]
    fn deciding_refuses_an_unknown_decision_and_a_reflection_with_no_id_and_changes_nothing() {
        let (_dir, store) = store();
        let run = |id| {
            store
                .try_write(move |tx| decide::decide(tx, id, Verdict::Approved, None, 0))
                .unwrap()
                .unwrap_err()
        };
        assert_eq!(run(99), Error::NotFound("Decision 99 not found".into()));
        assert_eq!(
            run(5),
            Error::Unavailable(
                "Decision 5 is a reflection decision without a reflection id".into()
            )
        );
        let pending: i64 = store
            .read(|c| {
                Ok(c.query_row(
                    "select count(*) from decisions where status = 'pending'",
                    [],
                    |r| r.get(0),
                )?)
            })
            .unwrap();
        assert_eq!(pending, 5);
    }

    #[test]
    fn a_decision_whose_minutes_vanished_rolls_back_its_row() {
        let (_dir, store) = store();
        store
            .with_writer(|c| {
                c.execute("update minutes set data = null where id = 'm1'", [])?;
                Ok(())
            })
            .unwrap();
        let err = store
            .try_write(|tx| decide::decide(tx, 1, Verdict::Approved, None, 0))
            .unwrap()
            .unwrap_err();
        assert_eq!(err, Error::NotFound("Minutes \"m1\" not found".into()));
        let status: String = store
            .read(|c| {
                Ok(
                    c.query_row("select status from decisions where id = 1", [], |r| {
                        r.get(0)
                    })?,
                )
            })
            .unwrap();
        assert_eq!(status, "pending");
    }

    #[test]
    fn a_new_decision_is_pending_and_of_kind_product() {
        let (_dir, store) = store();
        let id = store
            .try_write(|tx| {
                decide::add(tx, "p", "Pick a name", "It is open", Some(""), Some("dev"))
            })
            .unwrap()
            .unwrap();
        let row: (String, Option<String>, Option<String>) = store
            .read(|c| {
                Ok(c.query_row(
                    "select kind || '/' || status, minutes_id, action from decisions where id = ?1",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )?)
            })
            .unwrap();
        assert_eq!(row, ("product/pending".into(), None, None));
    }

    #[test]
    fn archive_and_restore_flip_one_record_and_say_when_nothing_changes() {
        let (_dir, store) = store();
        let run = |kind, id: Option<&str>, archive| {
            let id = id.map(String::from);
            store
                .try_write(move |tx| archive::change(tx, "p", kind, id.as_deref(), archive))
                .unwrap()
        };
        run(ArchiveKind::Minutes, Some("m1"), true).unwrap();
        assert_eq!(
            run(ArchiveKind::Minutes, Some("m1"), true)
                .unwrap_err()
                .to_string(),
            "Minutes m1 is already archived."
        );
        run(ArchiveKind::Minutes, Some("m1"), false).unwrap();
        assert_eq!(
            run(ArchiveKind::Minutes, Some("m1"), false)
                .unwrap_err()
                .to_string(),
            "Minutes m1 is not archived."
        );
        assert_eq!(
            run(ArchiveKind::Minutes, Some("nope"), true)
                .unwrap_err()
                .to_string(),
            "No minutes nope for p."
        );
        assert_eq!(
            run(ArchiveKind::Minutes, Some("../x"), true)
                .unwrap_err()
                .to_string(),
            "Bad minutes id \"../x\"."
        );
        run(ArchiveKind::Decision, Some("2"), true).unwrap();
        assert_eq!(
            run(ArchiveKind::Decision, Some("0"), true)
                .unwrap_err()
                .to_string(),
            "Bad decision id \"0\"."
        );
        run(ArchiveKind::Product, None, true).unwrap();
        assert_eq!(
            run(ArchiveKind::Product, None, true)
                .unwrap_err()
                .to_string(),
            "Product p is already archived."
        );
    }
}
