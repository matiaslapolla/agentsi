//! The reflection decision: `settleReflection`, `applyProposal` and `targetHash` of
//! `reflection-decision.ts`. A target keeps the form of a file path of the versions before
//! 0.3.0, but the overlays and the global roles are rows.

use super::text;
use crate::meeting::log::sha256;
use crate::roles::files::RoleFiles;
use agentsi_store::read;
use agentsi_store::reflection::{write_overlay, write_reflections};
use regex::Regex;
use rusqlite::{Connection, Transaction, params};
use serde_json::{Value, json};
use std::sync::LazyLock;

static OVERLAY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^workspace/([^/]+)/agents/([^/]+)\.md$").unwrap());
static GLOBAL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^plugin/agents/([a-z][a-z-]*)\.md$").unwrap());

/// The overlay that a target names. Overlays are rows, not files.
fn overlay_of(target: &str) -> Option<(String, String)> {
    let m = OVERLAY.captures(target)?;
    Some((m[1].to_string(), m[2].to_string()))
}

/// sha256 of the text of the target, or `None` when it does not exist.
pub fn target_hash(c: &Connection, target: &str) -> agentsi_store::Result<Option<String>> {
    if let Some((product, agent)) = overlay_of(target) {
        return Ok(read::overlay(c, &product, &agent)?.map(|t| sha256(&t)));
    }
    let role = GLOBAL.captures(target).map(|m| m[1].to_string());
    Ok(match RoleFiles::load(c)? {
        RoleFiles::Stored(files) => role.and_then(|r| files.get(&r).map(|t| sha256(t))),
        _ => None,
    })
}

/// A proposal may only write the overlay of its agent in its product, or a global role file.
fn allowed_target(product: &str, target: &str, agent: &str) -> bool {
    target == format!("workspace/{product}/agents/{agent}.md") || GLOBAL.is_match(target)
}

/// The insert of the decision of a pending proposal. Returns its id.
pub fn record_decision(
    tx: &Transaction,
    product: &str,
    reflection_id: &str,
    decision_text: &str,
    why: &str,
) -> rusqlite::Result<i64> {
    tx.query_row(
        "insert into decisions (product, kind, reflection_id, text, why)
         values (?1, 'reflection', ?2, ?3, ?4) returning id",
        params![product, reflection_id, decision_text, why],
        |r| r.get(0),
    )
}

/// How a reflection decision ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Settled {
    Approved,
    Rejected,
    /// The target changed since the proposal, so nothing was applied.
    Stale,
    /// The reflection has no proposal, so the decision can never be applied.
    MissingProposal(String),
    /// The proposal was settled in another way, or may not write its target.
    Refused(String),
}

fn set_status(
    tx: &Transaction,
    product: &str,
    mut entries: Vec<Value>,
    index: usize,
    status: &str,
) -> agentsi_store::Result<()> {
    entries[index]["proposal"]["status"] = json!(status);
    write_reflections(tx, product, &entries)
}

/// Settles the pending proposal of one reflection, in the transaction of the caller.
/// Approval first checks that the target still has the hash that it had when the
/// proposal was made. Settling again with the same verdict returns the earlier
/// outcome, so a retry works.
pub fn settle(
    tx: &Transaction,
    product: &str,
    reflection_id: &str,
    approve: bool,
) -> agentsi_store::Result<Settled> {
    let entries = read::reflections(tx, product)?;
    let found = entries.iter().position(|e| {
        text(e, "id") == reflection_id && e.get("proposal").is_some_and(|p| !p.is_null())
    });
    let Some(index) = found else {
        return Ok(Settled::MissingProposal(format!(
            "Reflection \"{reflection_id}\" has no proposal in {product}."
        )));
    };
    let proposal = entries[index]["proposal"].clone();
    let status = text(&proposal, "status");
    let verdict = if approve { "approved" } else { "rejected" };
    if status == verdict {
        return Ok(if approve {
            Settled::Approved
        } else {
            Settled::Rejected
        });
    }
    if status == "stale" && approve {
        return Ok(Settled::Stale);
    }
    if status != "pending" {
        return Ok(Settled::Refused(format!(
            "The proposal of \"{reflection_id}\" is already {status}."
        )));
    }
    if !approve {
        set_status(tx, product, entries, index, "rejected")?;
        return Ok(Settled::Rejected);
    }

    let target = text(&proposal, "target");
    if !allowed_target(product, target, text(&proposal, "agent")) {
        return Ok(Settled::Refused(format!(
            "The proposal of \"{reflection_id}\" targets \"{target}\", which it may not write."
        )));
    }
    let wanted = proposal.get("target_hash").and_then(Value::as_str);
    if target_hash(tx, target)?.as_deref() != wanted {
        set_status(tx, product, entries, index, "stale")?;
        return Ok(Settled::Stale);
    }

    let content = text(&proposal, "content");
    if let Some((owner, agent)) = overlay_of(target) {
        write_overlay(tx, &owner, &agent, content)?;
    } else if let Some(role) = GLOBAL.captures(target) {
        tx.execute(
            "insert into role_files (name, body, updated_at)
             values (?1, ?2, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
             on conflict (name) do update set body = excluded.body, updated_at = excluded.updated_at",
            [&role[1], content],
        )?;
    }
    set_status(tx, product, entries, index, "approved")?;
    Ok(Settled::Approved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use agentsi_store::db::open_writer;

    fn entry(status: &str, target: &str, hash: Value) -> Value {
        json!({"id": "r-1", "created_at": "t", "status": "applied", "proposal": {
            "agent": "dev", "target": target, "status": status, "target_hash": hash,
            "content": "---\nextends: dev\n---\nNew.\n",
        }})
    }

    struct Db {
        _dir: tempfile::TempDir,
        conn: Connection,
    }

    fn db() -> Db {
        let dir = tempfile::tempdir().unwrap();
        let conn = open_writer(&dir.path().join("agentsi.db")).unwrap();
        Db { _dir: dir, conn }
    }

    const OVERLAY_TARGET: &str = "workspace/p/agents/dev.md";

    #[test]
    fn approval_writes_the_overlay_and_marks_the_proposal() {
        let mut d = db();
        let tx = d.conn.transaction().unwrap();
        write_reflections(&tx, "p", &[entry("pending", OVERLAY_TARGET, Value::Null)]).unwrap();
        let got = settle(&tx, "p", "r-1", true).unwrap();
        assert_eq!(got, Settled::Approved);
        let body = read::overlay(&tx, "p", "dev").unwrap().unwrap();
        assert!(body.contains("New."));
        let stored = read::reflections(&tx, "p").unwrap();
        assert_eq!(stored[0]["proposal"]["status"], "approved");
    }

    #[test]
    fn a_target_that_changed_makes_the_proposal_stale_and_applies_nothing() {
        let mut d = db();
        let tx = d.conn.transaction().unwrap();
        write_overlay(&tx, "p", "dev", "someone wrote this").unwrap();
        write_reflections(&tx, "p", &[entry("pending", OVERLAY_TARGET, Value::Null)]).unwrap();
        assert_eq!(settle(&tx, "p", "r-1", true).unwrap(), Settled::Stale);
        let body = read::overlay(&tx, "p", "dev").unwrap().unwrap();
        assert_eq!(body, "someone wrote this");
        assert_eq!(
            read::reflections(&tx, "p").unwrap()[0]["proposal"]["status"],
            "stale"
        );
        assert_eq!(settle(&tx, "p", "r-1", true).unwrap(), Settled::Stale);
    }

    #[test]
    fn a_rejection_writes_no_overlay_and_a_retry_gives_the_same_outcome() {
        let mut d = db();
        let tx = d.conn.transaction().unwrap();
        write_reflections(&tx, "p", &[entry("pending", OVERLAY_TARGET, Value::Null)]).unwrap();
        assert_eq!(settle(&tx, "p", "r-1", false).unwrap(), Settled::Rejected);
        assert!(read::overlay(&tx, "p", "dev").unwrap().is_none());
        assert_eq!(settle(&tx, "p", "r-1", false).unwrap(), Settled::Rejected);
        let other = settle(&tx, "p", "r-1", true).unwrap();
        assert_eq!(
            other,
            Settled::Refused("The proposal of \"r-1\" is already rejected.".into())
        );
    }

    #[test]
    fn a_reflection_without_a_proposal_is_reported() {
        let mut d = db();
        let tx = d.conn.transaction().unwrap();
        write_reflections(&tx, "p", &[json!({"id": "r-1", "proposal": null})]).unwrap();
        for id in ["r-1", "r-9"] {
            assert_eq!(
                settle(&tx, "p", id, true).unwrap(),
                Settled::MissingProposal(format!("Reflection \"{id}\" has no proposal in p."))
            );
        }
    }

    #[test]
    fn a_proposal_may_write_only_its_overlay_or_a_global_role() {
        let mut d = db();
        let tx = d.conn.transaction().unwrap();
        for target in [
            "workspace/q/agents/dev.md",
            "workspace/p/agents/qa.md",
            "packages/core/src/check.ts",
            "plugin/agents/../../x.md",
            "plugin/skills/agentsi/SKILL.md",
            "plugin/agents/_shared.md",
            "plugin/agents/dev.txt",
            "plugin/agents/sub/dev.md",
            "../outside.md",
            "/etc/x.md",
        ] {
            write_reflections(&tx, "p", &[entry("pending", target, Value::Null)]).unwrap();
            let got = settle(&tx, "p", "r-1", true).unwrap();
            assert!(matches!(got, Settled::Refused(_)), "{target}: {got:?}");
        }
    }

    #[test]
    fn approval_of_a_global_role_changes_its_row() {
        let mut d = db();
        let tx = d.conn.transaction().unwrap();
        let target = "plugin/agents/dev.md";
        assert_eq!(target_hash(&tx, target).unwrap(), None, "a builtin role");
        tx.execute(
            "insert into role_files (name, body, updated_at) values ('dev', 'old', 'x')",
            [],
        )
        .unwrap();
        let hash = target_hash(&tx, target).unwrap();
        assert_eq!(hash, Some(sha256("old")));
        write_reflections(&tx, "p", &[entry("pending", target, json!(hash))]).unwrap();
        assert_eq!(settle(&tx, "p", "r-1", true).unwrap(), Settled::Approved);
        let files = RoleFiles::load(&tx).unwrap();
        assert!(files.read("dev").unwrap().contains("New."));
    }

    #[test]
    fn a_decision_row_has_the_kind_and_the_reflection() {
        let mut d = db();
        let tx = d.conn.transaction().unwrap();
        let id = record_decision(&tx, "p", "r-1", "Change it", "Why").unwrap();
        let got: (String, String, String) = tx
            .query_row(
                "select kind, reflection_id, status from decisions where id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(got, ("reflection".into(), "r-1".into(), "pending".into()));
    }
}
