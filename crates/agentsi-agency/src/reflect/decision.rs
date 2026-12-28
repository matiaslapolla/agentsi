//! The reflection decision: `settleReflection`, `applyProposal` and `targetHash` of
//! `reflection-decision.ts`. A target keeps the form of a file path of the versions before
//! 0.3.0: `workspace/<product>/agents/<id>.md` is the agent of a project, and
//! `plugin/agents/<id>.md` is the agent for all projects.

use super::text;
use crate::agents;
use crate::meeting::log::sha256;
use agentsi_store::read;
use agentsi_store::reflection::write_reflections;
use regex::Regex;
use rusqlite::{Connection, Transaction, params};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::LazyLock;

static OVERLAY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^workspace/([^/]+)/agents/([^/]+)\.md$").unwrap());
static GLOBAL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^plugin/agents/([a-z][a-z-]*)\.md$").unwrap());

/// The project and the id of the agent that a target names. The project is empty for the agent
/// for all.
fn agent_of(target: &str) -> Option<(String, String)> {
    if let Some(m) = OVERLAY.captures(target) {
        return Some((m[1].to_string(), m[2].to_string()));
    }
    let m = GLOBAL.captures(target)?;
    Some((agents::ALL.into(), m[1].to_string()))
}

/// sha256 of the text of the target, or `None` when it does not exist.
pub fn target_hash(c: &Connection, target: &str) -> agentsi_store::Result<Option<String>> {
    let Some((product, id)) = agent_of(target) else {
        return Ok(None);
    };
    let agent = agents::find(c, &product, &id)?.filter(|a| a.archived_at.is_none());
    Ok(agent
        .map(|a| agents::text_of(c, &a))
        .transpose()?
        .map(|t| sha256(&t)))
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

/// What an undo of a settled proposal did.
#[derive(Debug, PartialEq, Eq)]
pub enum Reopened {
    Pending,
    /// The agent changed since, or the approval made the agent.
    Refused(String),
}

/// Takes the verdict on a proposal back. After an approval, the agent gets the text that it had
/// before as a new version, so the proposal can be approved again.
pub fn reopen(
    tx: &Transaction,
    product: &str,
    reflection_id: &str,
) -> agentsi_store::Result<Reopened> {
    let entries = read::reflections(tx, product)?;
    let Some(index) = entries
        .iter()
        .position(|e| text(e, "id") == reflection_id && e["proposal"].is_object())
    else {
        return Ok(Reopened::Refused(format!(
            "Reflection \"{reflection_id}\" has no proposal in {product}."
        )));
    };
    let proposal = entries[index]["proposal"].clone();
    match text(&proposal, "status") {
        "rejected" => {}
        "approved" => {
            let Some((owner, id)) = agent_of(text(&proposal, "target")) else {
                return Ok(Reopened::Refused("The proposal names no agent.".into()));
            };
            let changed = || {
                Reopened::Refused(format!(
                    "The agent \"{id}\" changed after this decision. Go back to a version of it \
                     in place of the undo."
                ))
            };
            let note = format!("Reflection {reflection_id}");
            let agent = agents::find(tx, &owner, &id)?.filter(|a| a.archived_at.is_none());
            let made = tx
                .prepare(
                    "select version from agent_versions where product = ?1 and agent = ?2
                       and author = 'reflection' and note = ?3 order by version desc limit 1",
                )?
                .query_map(params![owner, id, note], |r| r.get::<_, u32>(0))?
                .next()
                .transpose()?;
            let (Some(agent), Some(made)) = (agent, made) else {
                return Ok(changed());
            };
            if agent.version != made {
                return Ok(changed());
            }
            let undone = if proposal["target_hash"].is_null() {
                // The approval made this agent. The one for all answers again.
                agents::set_archived(tx, &agent, &BTreeMap::new())
            } else {
                agents::revert(tx, &agent, made - 1).map(drop)
            };
            match undone {
                Ok(()) => {}
                Err(agents::Error::Agency(e)) => {
                    return Err(agentsi_store::Error::Other(e.to_string()));
                }
                Err(e) => return Ok(Reopened::Refused(e.to_string())),
            }
        }
        status => {
            return Ok(Reopened::Refused(format!(
                "The proposal of \"{reflection_id}\" is {status}, so there is nothing to undo."
            )));
        }
    }
    set_status(tx, product, entries, index, "pending")?;
    Ok(Reopened::Pending)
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

    if let Some((owner, id)) = agent_of(target) {
        let content = text(&proposal, "content");
        let note = format!("Reflection {reflection_id}");
        if let Err(e) = agents::save_text(tx, &owner, &id, content, &note) {
            return match e {
                agents::Error::Agency(e) => Err(agentsi_store::Error::Other(e.to_string())),
                e => Ok(Settled::Refused(format!(
                    "The proposal of \"{reflection_id}\" cannot be saved. {e}"
                ))),
            };
        }
    }
    set_status(tx, product, entries, index, "approved")?;
    Ok(Settled::Approved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use agentsi_proto::agents_api::Author;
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
        agents::bring::run(&conn).unwrap();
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
        let agent = agents::get(&tx, "p", "dev").unwrap();
        assert!(agent.content.prompt.ends_with("## This product\n\nNew."));
        assert_eq!((agent.version, agent.author), (1, Author::Reflection));
        let stored = read::reflections(&tx, "p").unwrap();
        assert_eq!(stored[0]["proposal"]["status"], "approved");
    }

    #[test]
    fn a_target_that_changed_makes_the_proposal_stale_and_applies_nothing() {
        let mut d = db();
        let tx = d.conn.transaction().unwrap();
        agents::save_text(&tx, "p", "dev", "someone wrote this", "x").unwrap();
        write_reflections(&tx, "p", &[entry("pending", OVERLAY_TARGET, Value::Null)]).unwrap();
        assert_eq!(settle(&tx, "p", "r-1", true).unwrap(), Settled::Stale);
        let agent = agents::get(&tx, "p", "dev").unwrap();
        assert_eq!(agent.content.prompt, "someone wrote this");
        assert_eq!(agent.version, 1);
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
        assert!(agents::find(&tx, "p", "dev").unwrap().is_none());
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
    fn approval_of_an_agent_for_all_makes_its_next_version() {
        let mut d = db();
        let tx = d.conn.transaction().unwrap();
        let target = "plugin/agents/dev.md";
        let hash = target_hash(&tx, target).unwrap();
        assert!(hash.is_some());
        write_reflections(&tx, "p", &[entry("pending", target, json!(hash))]).unwrap();
        assert_eq!(settle(&tx, "p", "r-1", true).unwrap(), Settled::Approved);
        let agent = agents::get(&tx, agents::ALL, "dev").unwrap();
        assert_eq!(agent.version, 2);
        assert!(agent.content.prompt.contains("New."));
        assert!(target_hash(&tx, target).unwrap() != hash);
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
