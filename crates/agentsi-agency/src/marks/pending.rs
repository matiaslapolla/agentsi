//! The decisions that wait for the owner.

use super::Result;
use agentsi_proto::marks_api::PendingDecisionItem;
use agentsi_store::read;
use rusqlite::Connection;
use std::collections::HashSet;

/// The pending decisions of a project that are not archived and whose verdict does not wait for
/// its delay: those of the oldest minutes first, and those of no minutes last.
pub fn pending(c: &Connection, product: &str) -> Result<Vec<PendingDecisionItem>> {
    let hidden: HashSet<String> = read::archived(c, product)?
        .into_iter()
        .filter(|r| r.kind == "decision")
        .map(|r| r.reference)
        .collect();
    let waiting: HashSet<i64> = c
        .prepare_cached("select decision from decision_delays")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut rows = read::decisions(c, product, Some("pending"))?;
    rows.retain(|d| !hidden.contains(&d.id.to_string()) && !waiting.contains(&d.id));
    rows.sort_by(|a, b| {
        let key = |d: &read::Decision| (d.minutes_id.is_none(), d.minutes_id.clone(), d.id);
        key(a).cmp(&key(b))
    });
    Ok(rows
        .into_iter()
        .map(|d| PendingDecisionItem {
            id: d.id,
            minutes_id: d.minutes_id,
            text: d.text.unwrap_or_default(),
            why: d.why,
            action: d.action,
            agent: d.agent,
        })
        .collect())
}
