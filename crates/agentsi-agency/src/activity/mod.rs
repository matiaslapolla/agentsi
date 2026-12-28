//! The activity record of a project: what goes in, and each thing once.
//! Spec: `docs/specs/redesign-l1-activity.md`.
//!
//! An item is recorded only when its time is after the first read of its source and after the
//! newest entry that the record dropped at its limit ([`store::KEEP`]). So a first read adds no
//! history, and a dropped entry never comes back.

pub mod git;
pub mod github;

use crate::clock;
use agentsi_proto::activity_api::{ActivityEntry, ActivityRef, ActivityType, Actor, ActorKind};
use agentsi_store::activity as store;
use agentsi_store::{Result, read};
use rusqlite::Connection;
use serde_json::Value;
use std::collections::BTreeMap;

/// The most characters of the text of an entry.
const TEXT_MAX: usize = 200;

/// One line: no line break, at most [`TEXT_MAX`] characters.
pub fn short(text: &str) -> String {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty());
    let line = line.unwrap_or_default();
    match line.char_indices().nth(TEXT_MAX) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line.to_string(),
    }
}

/// An entry of the store as the protocol gives it. `None` for a type or a reference that this
/// program does not know.
pub fn entry(e: store::Entry) -> Option<ActivityEntry> {
    let actor = match (e.actor, e.actor_kind.as_deref()) {
        (Some(name), Some("agent")) => Some(Actor {
            kind: ActorKind::Agent,
            name,
        }),
        (Some(name), _) => Some(Actor {
            kind: ActorKind::Person,
            name,
        }),
        (None, _) => None,
    };
    Some(ActivityEntry {
        id: e.id,
        kind: ActivityType::parse(&e.kind)?,
        open: serde_json::from_str(&e.reference).ok()?,
        product: e.product,
        at: e.at,
        actor,
        text: e.text,
        state: e.state,
    })
}

/// What one entry says.
#[derive(Debug, Clone)]
pub struct Item {
    pub kind: ActivityType,
    pub key: String,
    pub at_ms: i64,
    pub actor: Option<Actor>,
    pub text: String,
    pub state: Option<String>,
    pub open: ActivityRef,
}

/// The reference as the store holds it.
pub fn reference(open: &ActivityRef) -> String {
    serde_json::to_string(open).unwrap_or_default()
}

impl Item {
    pub fn row(&self) -> store::New {
        store::New {
            at: clock::iso(self.at_ms),
            kind: self.kind.as_str(),
            key: self.key.clone(),
            actor: self
                .actor
                .as_ref()
                .map(|a| (a.name.clone(), a.kind.as_str())),
            text: short(&self.text),
            state: self.state.clone(),
            reference: reference(&self.open),
        }
    }
}

/// Records each item once and drops what is past the limit. Gives the new entries.
pub fn add(c: &Connection, product: &str, items: &[Item]) -> Result<Vec<ActivityEntry>> {
    let mut out = Vec::new();
    for item in items {
        out.extend(store::add(c, product, &item.row())?.and_then(entry));
    }
    if !out.is_empty() {
        store::prune(c, product, store::KEEP)?;
    }
    Ok(out)
}

/// The time of the first read that the state `key` holds. Without one, `now_ms` is kept.
fn since(c: &Connection, product: &str, key: &str, now_ms: i64) -> Result<i64> {
    if let Some(ms) = store::state(c, product, key)?.and_then(|v| v.parse().ok()) {
        return Ok(ms);
    }
    store::set_state(c, product, key, &now_ms.to_string())?;
    Ok(now_ms)
}

/// The newest time that the record of a project dropped, or 0.
fn floor(c: &Connection, product: &str) -> Result<i64> {
    Ok(store::state(c, product, store::FLOOR)?
        .and_then(|v| clock::parse_iso_ms(&v))
        .unwrap_or(0))
}

/// Records the tickets, stories, meetings and decisions of a project that changed. `started_ms` is when
/// the core started to watch: it is the first read of a project that has none yet. `owner` is
/// the name of the owner block.
pub fn sync(
    c: &Connection,
    product: &str,
    owner: &str,
    started_ms: i64,
) -> Result<Vec<ActivityEntry>> {
    let first = since(c, product, "since", started_ms)?;
    let cutoff = first.max(floor(c, product)? + 1);
    let base = baseline(c, product, first)?;
    let mut items = tickets(c, product, owner, &base, cutoff)?;
    items.extend(stories(c, product, owner, &base, cutoff)?);
    items.extend(meetings(c, product, cutoff)?);
    items.extend(decisions(c, product, owner, cutoff)?);
    add(c, product, &items)
}

/// Where each ticket and story stood at the first read, by its reference. Kept once.
fn baseline(c: &Connection, product: &str, first: i64) -> Result<BTreeMap<String, String>> {
    if let Some(kept) = store::state(c, product, "base")? {
        return Ok(serde_json::from_str(&kept).unwrap_or_default());
    }
    let mut base = BTreeMap::new();
    let mut stmt =
        c.prepare("select id, state from tickets where product = ?1 and updated_at < ?2")?;
    let rows = stmt.query_map(rusqlite::params![product, clock::iso(first)], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })?;
    for row in rows {
        let (id, state) = row?;
        base.insert(reference(&ActivityRef::Ticket { id }), state);
    }
    for story in read::stories(c, product)? {
        let updated = story["updated_at"].as_str().and_then(clock::parse_iso_ms);
        if let Some(id) = story["id"].as_str()
            && updated.is_some_and(|ms| ms < first)
        {
            let open = ActivityRef::Story { id: id.to_string() };
            base.insert(reference(&open), phase(&story).to_string());
        }
    }
    let kept = serde_json::to_string(&base).unwrap_or_default();
    store::set_state(c, product, "base", &kept)?;
    Ok(base)
}

/// The state that the record knows of `open`: of its newest entry, else of the first read.
fn last_state(
    c: &Connection,
    product: &str,
    base: &BTreeMap<String, String>,
    open: &ActivityRef,
) -> Result<Option<String>> {
    let open = reference(open);
    Ok(match store::latest_of(c, product, &open)? {
        Some(entry) => entry.state,
        None => base.get(&open).cloned(),
    })
}

fn person(name: &str) -> Actor {
    Actor {
        kind: ActorKind::Person,
        name: name.to_string(),
    }
}

fn agent(name: &str) -> Actor {
    Actor {
        kind: ActorKind::Agent,
        name: name.to_string(),
    }
}

fn tickets(
    c: &Connection,
    product: &str,
    owner: &str,
    base: &BTreeMap<String, String>,
    cutoff: i64,
) -> Result<Vec<Item>> {
    let mut stmt = c.prepare(
        "select id, title, state, created_at, updated_at, updated_by from tickets \
         where product = ?1 and updated_at >= ?2 order by updated_at",
    )?;
    let rows: Vec<[String; 6]> = stmt
        .query_map(rusqlite::params![product, clock::iso(cutoff)], |r| {
            Ok([
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
            ])
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut items = Vec::new();
    for [id, title, state, created, updated, by] in rows {
        let open = ActivityRef::Ticket { id: id.clone() };
        let last = last_state(c, product, base, &open)?;
        let new = clock::parse_iso_ms(&created).is_some_and(|ms| ms >= cutoff);
        let verb = match &last {
            Some(s) if *s == state => continue,
            // An edit of an open ticket from before the record is no news.
            None if !new && state == "open" => continue,
            None if new && state == "open" => "added",
            Some(_) if state == "open" => "reopened",
            _ => state.as_str(),
        };
        let by: Value = serde_json::from_str(&by).unwrap_or_default();
        let actor = match by["by"].as_str() {
            Some("agent") => by["id"].as_str().map(agent),
            // The id of a session names no one.
            Some("session") => Some(agent("Claude")),
            Some("owner") => Some(person(owner)),
            _ => None,
        };
        items.push(Item {
            kind: ActivityType::Ticket,
            key: format!("ticket:{id}:{state}:{updated}"),
            at_ms: clock::parse_iso_ms(&updated).unwrap_or(cutoff),
            actor,
            text: format!("{id} {verb}: {title}"),
            state: Some(state),
            open,
        });
    }
    Ok(items)
}

/// Where a story stands, as one word.
fn phase(story: &Value) -> &str {
    let text = |v: &Value| v.as_str().map(str::to_string);
    match (
        story["status"].as_str(),
        text(&story["session"]["state"]).as_deref(),
        story["approval"].as_str(),
    ) {
        (Some("implemented"), ..) => "implemented",
        (Some("discarded"), ..) => "discarded",
        (_, Some("ready"), _) => "ready",
        (_, Some("failed"), _) => "failed",
        (_, Some(_), _) => "running",
        (_, None, Some("approved")) => "approved",
        (_, None, Some("changes_requested")) => "changes_requested",
        _ => "proposed",
    }
}

fn stories(
    c: &Connection,
    product: &str,
    owner: &str,
    base: &BTreeMap<String, String>,
    cutoff: i64,
) -> Result<Vec<Item>> {
    let mut items = Vec::new();
    for story in read::stories(c, product)? {
        let (Some(id), Some(updated)) = (story["id"].as_str(), story["updated_at"].as_str()) else {
            continue;
        };
        let Some(at_ms) = clock::parse_iso_ms(updated).filter(|ms| *ms >= cutoff) else {
            continue;
        };
        let phase = phase(&story);
        let open = ActivityRef::Story { id: id.to_string() };
        if last_state(c, product, base, &open)?.as_deref() == Some(phase) {
            continue;
        }
        let role = story["owner_role"].as_str().filter(|r| !r.is_empty());
        let actor = match phase {
            "running" | "ready" | "failed" => role.map(agent),
            "proposed" => match story["proposed_by"].as_str() {
                Some("owner") => Some(person(owner)),
                other => other.map(agent),
            },
            _ => Some(person(owner)),
        };
        let title = story["title"].as_str().unwrap_or_default();
        items.push(Item {
            kind: ActivityType::Story,
            key: format!("story:{id}:{phase}:{updated}"),
            at_ms,
            actor,
            text: format!("{id} {}: {title}", phase.replace('_', " ")),
            state: Some(phase.to_string()),
            open,
        });
    }
    Ok(items)
}

fn meetings(c: &Connection, product: &str, cutoff: i64) -> Result<Vec<Item>> {
    let mut stmt = c.prepare(
        "select id, question, status, created_at, thread from minutes \
         where product = ?1 and created_at >= ?2 order by created_at",
    )?;
    let rows = stmt.query_map(rusqlite::params![product, clock::iso(cutoff)], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, Option<String>>(1)?,
            r.get::<_, Option<String>>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, Option<String>>(4)?,
        ))
    })?;
    let mut items = Vec::new();
    for row in rows {
        let (id, question, status, created, thread) = row?;
        items.push(Item {
            kind: ActivityType::Meeting,
            key: format!("meeting:{id}"),
            at_ms: clock::parse_iso_ms(&created).unwrap_or(cutoff),
            actor: None,
            text: format!("Meeting: {}", question.unwrap_or_default()),
            state: status,
            open: ActivityRef::Meeting {
                minutes: id,
                thread,
            },
        });
    }
    Ok(items)
}

/// The decisions of the meetings, and each verdict of the owner. A decision has the time of its
/// verdict, of the undo, or of its meeting.
fn decisions(c: &Connection, product: &str, owner: &str, cutoff: i64) -> Result<Vec<Item>> {
    let mut stmt = c.prepare(
        "select d.id, d.text, coalesce(d.status, 'pending'), coalesce(d.decided_at, m.created_at),
           d.decided_at is not null, d.agent, d.minutes_id, m.thread
         from decisions d left join minutes m on m.id = d.minutes_id
         where d.product = ?1 and coalesce(d.decided_at, m.created_at) >= ?2 order by 4, d.id",
    )?;
    let rows = stmt.query_map(rusqlite::params![product, clock::iso(cutoff)], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, Option<String>>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, bool>(4)?,
            r.get::<_, Option<String>>(5)?,
            r.get::<_, Option<String>>(6)?,
            r.get::<_, Option<String>>(7)?,
        ))
    })?;
    let mut items = Vec::new();
    for row in rows {
        let (id, text, status, at, touched, by, minutes, thread) = row?;
        let (verb, actor) = match (status.as_str(), touched) {
            ("pending", false) => ("proposed", by.as_deref().map(agent)),
            ("pending", true) => ("open again", Some(person(owner))),
            (status, _) => (status, Some(person(owner))),
        };
        items.push(Item {
            kind: ActivityType::Decision,
            key: format!("decision:{id}:{status}:{at}"),
            at_ms: clock::parse_iso_ms(&at).unwrap_or(cutoff),
            actor,
            text: format!("Decision {verb}: {}", text.unwrap_or_default()),
            open: ActivityRef::Decision {
                id,
                minutes,
                thread,
            },
            state: Some(status),
        });
    }
    Ok(items)
}

#[cfg(test)]
mod tests;
