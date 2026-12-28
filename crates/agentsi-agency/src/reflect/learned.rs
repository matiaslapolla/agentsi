//! What an agent learned, for the owner: each item with the meeting or the decision that it
//! comes from. Spec: `docs/specs/redesign-m1-meetings.md`.

use super::{list, text};
use crate::marks::decide;
use agentsi_proto::learning_api::{
    LearnedChange, LearnedFrom, LearnedItem, LearnedKind, LearningResult,
};
use agentsi_store::learning::{self, Change, Evidence};
use agentsi_store::read::{self, MemoryItem};
use agentsi_store::{Result, meeting};
use rusqlite::{Connection, OptionalExtension};
use serde_json::Value;

fn change(c: Change) -> LearnedChange {
    LearnedChange {
        item: c.item,
        before: c.before,
        after: c.after,
        author: c.author,
        at: c.at,
    }
}

/// The question of minutes and their conversation. `None`: there are no such minutes.
fn minutes_of(c: &Connection, id: &str) -> Result<Option<(String, Option<String>)>> {
    let question: Option<Option<String>> = c
        .prepare_cached("select question from minutes where id = ?1")?
        .query_row([id], |r| r.get(0))
        .optional()?;
    let Some(question) = question else {
        return Ok(None);
    };
    let thread = meeting::thread_of(c, id)?.map(|(thread, _)| thread);
    Ok(Some((question.unwrap_or_default(), thread)))
}

fn from_evidence(c: &Connection, e: &Evidence) -> Result<LearnedFrom> {
    let found = minutes_of(c, &e.reference)?;
    let why = Some(format!("{}: {}", e.kind.replace('_', " "), e.detail));
    let (minutes, question, thread) = match found {
        Some((question, thread)) => (Some(e.reference.clone()), question, thread),
        None => (None, e.reference.clone(), None),
    };
    Ok(if e.kind.starts_with("decision_") {
        LearnedFrom {
            kind: LearnedKind::Decision,
            text: e.detail.clone(),
            minutes,
            thread,
            decision: e.decision,
            why,
        }
    } else {
        LearnedFrom {
            kind: if e.kind == "reverted_reflection" {
                LearnedKind::Reflection
            } else {
                LearnedKind::Meeting
            },
            text: question,
            minutes,
            thread,
            decision: None,
            why,
        }
    })
}

/// Where an item comes from. A lesson of a version before 0.3.0 has no evidence of its own, so
/// it gets the signals of its reflection.
fn sources(
    c: &Connection,
    product: &str,
    agent: &str,
    item: &MemoryItem,
    reflections: &[Value],
) -> Result<Vec<LearnedFrom>> {
    let mut evidence = learning::evidence(c, product, agent, &item.id)?;
    let reflection = reflections.iter().find(|r| text(r, "id") == item.source);
    if evidence.is_empty()
        && let Some(reflection) = reflection
    {
        evidence = list(reflection, "signals")
            .iter()
            .filter(|s| text(s, "agent") == agent)
            .map(|s| Evidence {
                reference: text(s, "ref").into(),
                kind: text(s, "kind").into(),
                detail: text(s, "detail").into(),
                decision: None,
            })
            .collect();
    }
    if !evidence.is_empty() {
        return evidence.iter().map(|e| from_evidence(c, e)).collect();
    }
    let found = minutes_of(c, &item.source)?;
    Ok(vec![LearnedFrom {
        kind: if reflection.is_some() {
            LearnedKind::Reflection
        } else {
            LearnedKind::Meeting
        },
        minutes: found.as_ref().map(|_| item.source.clone()),
        thread: found.as_ref().and_then(|(_, thread)| thread.clone()),
        text: found.map_or_else(|| item.source.clone(), |(question, _)| question),
        decision: None,
        why: None,
    }])
}

/// `learning.get`.
pub fn get(c: &Connection, product: &str, agent: &str) -> Result<LearningResult> {
    let reflections = read::reflections(c, product)?;
    let mut changes = learning::changes(c, product, agent)?;
    changes.reverse();
    let mut items = Vec::new();
    for item in read::memory(c, product, agent)? {
        if item.retired_at.is_some() {
            continue;
        }
        items.push(LearnedItem {
            from: sources(c, product, agent, &item, &reflections)?,
            edited: changes
                .iter()
                .find(|x| x.item == item.id)
                .cloned()
                .map(change),
            id: item.id,
            text: item.text,
            at: item.created_at,
        });
    }
    // Items of one time come in reverse order of position, as in the prompt.
    items.reverse();
    items.sort_by(|a, b| b.at.cmp(&a.at));
    let off_since = learning::off_since(c, product, agent)?;
    Ok(LearningResult {
        product: product.into(),
        agent: agent.into(),
        on: off_since.is_none(),
        off_since,
        items,
        changes: changes.into_iter().map(change).collect(),
        decisions: decide::share_of(c, product, agent)?,
    })
}
