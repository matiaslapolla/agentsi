//! The verdicts of the owner on a decision: one with an optional reason, one that waits for a
//! delay, and the undo. Spec: `docs/specs/redesign-m1-meetings.md`.

use super::{Error, Result};
use crate::clock;
use crate::reflect::{Reopened, Settled, reopen, settle};
use agentsi_proto::marks_api::{
    DecideResult, DecisionInfo, DecisionShare, Outcome, Verdict, WaitingVerdict,
};
use agentsi_store::read;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::Value;

/// Settles the proposal of a reflection decision, then records what came of it on
/// the decision.
///
/// A reflection with no proposal rejects the decision. The reason travels in the
/// result, not as an error, because an error would roll the row back.
fn settle_reflection(
    tx: &Transaction,
    id: i64,
    product: String,
    reflection: Option<String>,
    status: Verdict,
    reason: Option<&str>,
    now_ms: i64,
) -> Result<DecideResult> {
    let Some(reflection) = reflection else {
        return Err(Error::Unavailable(format!(
            "Decision {id} is a reflection decision without a reflection id"
        )));
    };
    let approve = status == Verdict::Approved;
    let mut refused = None;
    let outcome = match settle(tx, &product, &reflection, approve)? {
        Settled::Approved => Outcome::Approved,
        Settled::Rejected => Outcome::Rejected,
        Settled::MissingProposal(reason) => {
            refused = Some(format!(
                "Decision {id} rejected: {reason} It can never be applied."
            ));
            Outcome::Rejected
        }
        Settled::Stale => Outcome::Stale,
        Settled::Refused(reason) => return Err(Error::Invalid(reason)),
    };
    let name = match outcome {
        Outcome::Approved => "approved",
        Outcome::Rejected => "rejected",
        Outcome::Stale => "stale",
    };
    tx.execute(
        "update decisions set status = ?2, decided_at = ?3, reason = ?4 where id = ?1",
        params![id, name, clock::iso(now_ms), reason],
    )?;
    Ok(DecideResult {
        product,
        minutes_id: None,
        status: outcome,
        action: None,
        refused,
        applies_at: None,
    })
}

/// Puts what the owner decided into the minutes JSON too, where the decision has the position of
/// its row. `None` takes it out.
fn write_json(tx: &Transaction, id: i64, minutes: &str, verdict: Option<[&str; 3]>) -> Result<()> {
    let data: Option<String> = tx
        .query_row(
            "select data from minutes where id = ?1 and data is not null",
            [minutes],
            |r| r.get(0),
        )
        .optional()?;
    let data = data.ok_or_else(|| Error::NotFound(format!("Minutes \"{minutes}\" not found")))?;
    let mut json: Value = serde_json::from_str(&data)?;
    let position: i64 = tx.query_row(
        "select count(*) from decisions where minutes_id = ?1 and id < ?2",
        params![minutes, id],
        |r| r.get(0),
    )?;
    let Some(d) = json
        .get_mut("decisions")
        .and_then(|l| l.get_mut(position as usize))
        .and_then(Value::as_object_mut)
    else {
        return Ok(());
    };
    for key in ["status", "decided_at", "reason"] {
        d.remove(key);
    }
    if let Some([status, at, reason]) = verdict {
        d.insert("status".into(), status.into());
        d.insert("decided_at".into(), at.into());
        if !reason.is_empty() {
            d.insert("reason".into(), reason.into());
        }
    }
    tx.execute(
        "update minutes set data = ?2 where id = ?1",
        params![minutes, serde_json::to_string(&json)?],
    )?;
    Ok(())
}

/// Records `status` for a decision. The `decisions` row and the same decision
/// inside the minutes JSON change in the one transaction of the caller. A
/// reflection decision settles its reflection. A verdict that waits for its delay goes.
pub fn decide(
    tx: &Transaction,
    id: i64,
    status: Verdict,
    reason: Option<&str>,
    now_ms: i64,
) -> Result<DecideResult> {
    let reason = reason.map(str::trim).filter(|r| !r.is_empty());
    let target: Option<(String, String, Option<String>)> = tx
        .query_row(
            "select kind, product, reflection_id from decisions where id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((kind, product, reflection)) = target else {
        return Err(Error::NotFound(format!("Decision {id} not found")));
    };
    forget_delay(tx, id)?;
    if kind == "reflection" {
        return settle_reflection(tx, id, product, reflection, status, reason, now_ms);
    }

    let at = clock::iso(now_ms);
    let (minutes_id, action): (Option<String>, Option<String>) = tx.query_row(
        "update decisions set status = ?2, decided_at = ?3, reason = ?4 where id = ?1
         returning minutes_id, action",
        params![id, status.as_str(), at, reason],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    if let Some(minutes) = &minutes_id {
        let verdict = [status.as_str(), &at, reason.unwrap_or_default()];
        write_json(tx, id, minutes, Some(verdict))?;
    }
    Ok(DecideResult {
        product,
        minutes_id,
        status: match status {
            Verdict::Approved => Outcome::Approved,
            Verdict::Rejected => Outcome::Rejected,
        },
        action,
        refused: None,
        applies_at: None,
    })
}

// ---- The delay ------------------------------------------------------------------------------

fn forget_delay(tx: &Transaction, id: i64) -> Result<bool> {
    Ok(tx.execute("delete from decision_delays where decision = ?1", [id])? == 1)
}

/// Keeps a verdict that applies at `due_ms`, in place of one that waits already. A verdict that
/// cannot apply now is an error at once.
pub fn delay(
    tx: &Transaction,
    id: i64,
    status: Verdict,
    reason: Option<&str>,
    due_ms: i64,
) -> Result<DecideResult> {
    let row = row(tx, id)?;
    tx.execute_batch("savepoint verdict")?;
    let tried = decide(tx, id, status, reason, due_ms);
    tx.execute_batch("rollback to verdict; release verdict")?;
    let refused = tried?.refused;
    let due_at = clock::iso(due_ms);
    tx.execute(
        "insert into decision_delays (decision, status, reason, due_at) values (?1, ?2, ?3, ?4)
         on conflict (decision) do update set status = excluded.status, reason = excluded.reason,
           due_at = excluded.due_at",
        params![
            id,
            status.as_str(),
            reason.map(str::trim).filter(|r| !r.is_empty()),
            due_at
        ],
    )?;
    Ok(DecideResult {
        product: row.product,
        minutes_id: row.minutes_id,
        status: match status {
            Verdict::Approved => Outcome::Approved,
            Verdict::Rejected => Outcome::Rejected,
        },
        action: row.action,
        refused,
        applies_at: Some(due_at),
    })
}

/// The decisions whose verdict waits, with the time when it applies.
pub fn delayed(c: &Connection) -> Result<Vec<(i64, String)>> {
    let mut stmt = c.prepare("select decision, due_at from decision_delays order by due_at")?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Drops a verdict that waits until `due_at` and that cannot apply any more. The decision waits
/// for the owner again.
pub fn drop_delayed(tx: &Transaction, id: i64, due_at: &str) -> Result<Option<read::Decision>> {
    let gone = tx.execute(
        "delete from decision_delays where decision = ?1 and due_at = ?2",
        params![id, due_at],
    )?;
    Ok(if gone == 1 {
        read::decision_by_id(tx, id)?
    } else {
        None
    })
}

/// Applies the verdict of a decision that waits until `due_at`. `None`: the owner took it back
/// or gave another one.
pub fn apply_delayed(
    tx: &Transaction,
    id: i64,
    due_at: &str,
    now_ms: i64,
) -> Result<Option<DecideResult>> {
    let found: Option<(String, Option<String>)> = tx
        .query_row(
            "select status, reason from decision_delays where decision = ?1 and due_at = ?2",
            params![id, due_at],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((status, reason)) = found else {
        return Ok(None);
    };
    decide(tx, id, verdict(&status), reason.as_deref(), now_ms).map(Some)
}

fn verdict(status: &str) -> Verdict {
    match status {
        "approved" => Verdict::Approved,
        _ => Verdict::Rejected,
    }
}

// ---- The undo -------------------------------------------------------------------------------

fn row(c: &Connection, id: i64) -> Result<read::Decision> {
    read::decision_by_id(c, id)?.ok_or_else(|| Error::NotFound(format!("Decision {id} not found")))
}

/// Takes the verdict of a decision back, so it waits again. True when the verdict still waited
/// for its delay, so nothing else changed.
pub fn undo(tx: &Transaction, id: i64, now_ms: i64) -> Result<bool> {
    let row = row(tx, id)?;
    if forget_delay(tx, id)? {
        return Ok(true);
    }
    let status = row.status.as_deref().unwrap_or("pending");
    if status == "pending" {
        return Err(Error::Conflict(format!(
            "Decision {id} waits already. There is nothing to undo."
        )));
    }
    if row.kind == "reflection" {
        let reflection = row.reflection_id.as_deref().unwrap_or_default();
        if let Reopened::Refused(reason) = reopen(tx, &row.product, reflection)? {
            return Err(Error::Conflict(reason));
        }
    }
    // The time of the undo stays, so the activity record tells it.
    tx.execute(
        "update decisions set status = 'pending', reason = null, decided_at = ?2 where id = ?1",
        params![id, clock::iso(now_ms)],
    )?;
    if let Some(minutes) = &row.minutes_id {
        write_json(tx, id, minutes, None)?;
    }
    Ok(false)
}

// ---- Reads ----------------------------------------------------------------------------------

/// The verdict of a decision that waits for its delay.
pub fn waiting(c: &Connection, id: i64) -> rusqlite::Result<Option<WaitingVerdict>> {
    c.prepare_cached("select status, reason, due_at from decision_delays where decision = ?1")?
        .query_row([id], |r| {
            Ok(WaitingVerdict {
                status: verdict(&r.get::<_, String>(0)?),
                reason: r.get(1)?,
                at: r.get(2)?,
            })
        })
        .optional()
}

/// A decision for a client.
pub fn info(c: &Connection, d: read::Decision, archived: bool) -> Result<DecisionInfo> {
    let decided = d.status.as_deref() != Some("pending");
    Ok(DecisionInfo {
        waiting: waiting(c, d.id)?,
        id: d.id,
        kind: d.kind,
        minutes_id: d.minutes_id,
        text: d.text.unwrap_or_default(),
        why: d.why,
        action: d.action,
        status: d.status,
        archived,
        agent: d.agent,
        reason: d.reason,
        decided_at: d.decided_at.filter(|_| decided),
    })
}

/// One decision for a client.
pub fn get(c: &Connection, id: i64) -> Result<DecisionInfo> {
    let row = row(c, id)?;
    let archived = read::archived(c, &row.product)?
        .iter()
        .any(|r| r.kind == "decision" && r.reference == id.to_string());
    info(c, row, archived)
}

/// The share of the decisions of each agent that the owner approved, by the id of the agent.
pub fn shares(c: &Connection, product: &str) -> rusqlite::Result<Vec<DecisionShare>> {
    let mut stmt = c.prepare_cached(
        "select agent, sum(status = 'approved'), sum(status = 'rejected'), sum(status = 'pending')
         from decisions where product = ?1 and agent is not null group by agent order by agent",
    )?;
    stmt.query_map([product], |r| {
        let count = |i: usize| r.get::<_, i64>(i).map(|n| n.max(0) as u64);
        let (approved, rejected) = (count(1)?, count(2)?);
        let decided = approved + rejected;
        Ok(DecisionShare {
            agent: r.get(0)?,
            approved,
            rejected,
            pending: count(3)?,
            share: (decided > 0).then_some(approved as f64 / decided as f64),
        })
    })?
    .collect()
}

/// The share of one agent. With no decision, the counts are 0.
pub fn share_of(c: &Connection, product: &str, agent: &str) -> rusqlite::Result<DecisionShare> {
    let found = shares(c, product)?.into_iter().find(|s| s.agent == agent);
    Ok(found.unwrap_or_else(|| DecisionShare {
        agent: agent.into(),
        ..DecisionShare::default()
    }))
}

/// A pending decision outside any meeting (`kind` product). Returns its id.
pub fn add(
    tx: &Transaction,
    product: &str,
    text: &str,
    why: &str,
    action: Option<&str>,
    agent: Option<&str>,
) -> Result<i64> {
    let action = action.filter(|a| !a.is_empty());
    Ok(tx.query_row(
        "insert into decisions (product, kind, minutes_id, text, why, action, status, agent)
         values (?1, 'product', null, ?2, ?3, ?4, 'pending', ?5) returning id",
        params![product, text, why, action, agent],
        |r| r.get(0),
    )?)
}
