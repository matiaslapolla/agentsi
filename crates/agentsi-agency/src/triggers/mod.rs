//! The triggers of the agents: what is watched, what starts a run and what the run reads.
//! Spec: `docs/specs/redesign-t1-triggers.md`.
//!
//! An event is kept once for each agent, by its key, so nothing starts twice. A run is read
//! only whatever the agent and the event say: [`run::call`] is the only place that makes one.
//! The text of a commit, a ticket or a check goes into the run as data.

pub mod clock;
pub mod git;
#[cfg(test)]
mod real;
pub mod run;
#[cfg(test)]
pub(crate) mod tests;

use crate::agents::{self, Agent};
use agentsi_proto::activity_api::{ActivityEntry, ActivityRef, ActivityType, ActorKind};
use agentsi_proto::agents_api::{CiResult, Trigger, Weekday};
use agentsi_proto::triggers_api::Reason;
use agentsi_store::{Result, read, triggers as store};
use rusqlite::Connection;
use serde_json::{Value, json};

/// An event or a schedule that is this old when the core sees it starts nothing.
pub const STALE_MS: i64 = 12 * 60 * 60 * 1000;
/// The most characters of the text of a ticket in a run.
const TICKET_MAX: usize = 8_000;

/// One agent in one project with the triggers that are on.
#[derive(Debug, Clone)]
pub struct Watched {
    pub product: String,
    pub agent: Agent,
    /// Each with the time when it was turned on.
    pub on: Vec<(Trigger, i64)>,
}

/// The canonical text of a trigger in the store.
pub fn text_of(trigger: &Trigger) -> String {
    serde_json::to_string(trigger).unwrap_or_default()
}

/// The agent that `id` names in a project, when it is not archived.
pub fn agent_of(c: &Connection, product: &str, id: &str) -> Option<Agent> {
    agents::resolve(c, product, id).ok()
}

/// Each agent with a trigger that is on. A row whose agent is archived, or no longer has the
/// trigger, or is now another agent, watches nothing.
pub fn watched(c: &Connection) -> Result<Vec<Watched>> {
    let mut found: Vec<Watched> = Vec::new();
    for row in store::on(c)? {
        let known = found
            .last()
            .filter(|w| w.product == row.product && w.agent.id == row.agent);
        if known.is_none() {
            let Some(agent) = agent_of(c, &row.product, &row.agent) else {
                continue;
            };
            found.push(Watched {
                product: row.product.clone(),
                agent,
                on: Vec::new(),
            });
        }
        let Some(last) = found.last_mut() else {
            continue;
        };
        if last.agent.product != row.agent_product {
            continue;
        }
        let trigger = last
            .agent
            .content
            .triggers
            .iter()
            .find(|t| text_of(t) == row.trigger);
        if let Some(trigger) = trigger.cloned() {
            last.on.push((trigger, row.since_ms));
        }
    }
    found.retain(|w| !w.on.is_empty());
    Ok(found)
}

/// Turns off each trigger that its agent no longer has, so the same one that comes back with
/// an old version stays off. Call it after an agent changed.
pub fn prune(c: &Connection) -> Result<()> {
    for row in store::on(c)? {
        let gone = agents::find(c, &row.agent_product, &row.agent)?
            .is_some_and(|a| !a.content.triggers.iter().any(|t| text_of(t) == row.trigger));
        if gone {
            store::turn_off(c, &row.product, &row.agent, Some(&row.trigger))?;
        }
    }
    git::forget_unwatched(c, &watched(c)?)
}

fn day_names(days: &[Weekday]) -> String {
    use Weekday::*;
    let all = [Mon, Tue, Wed, Thu, Fri, Sat, Sun];
    let set: Vec<Weekday> = all.into_iter().filter(|d| days.contains(d)).collect();
    match set[..] {
        [] | [Mon, Tue, Wed, Thu, Fri, Sat, Sun] => "Each day".into(),
        [Mon, Tue, Wed, Thu, Fri] => "Each weekday".into(),
        [Sat, Sun] => "Each weekend day".into(),
        [one] => format!(
            "Each {}",
            match one {
                Mon => "Monday",
                Tue => "Tuesday",
                Wed => "Wednesday",
                Thu => "Thursday",
                Fri => "Friday",
                Sat => "Saturday",
                Sun => "Sunday",
            }
        ),
        _ => set
            .iter()
            .map(|d| format!("{d:?}"))
            .collect::<Vec<_>>()
            .join(", "),
    }
}

/// The condition in plain words.
pub fn words(trigger: &Trigger) -> String {
    match trigger {
        Trigger::Schedule { days, at } => format!("{} at {at}", day_names(days)),
        Trigger::Commit { branch: None } => "A commit on the main branch".into(),
        Trigger::Commit { branch: Some(b) } => format!("A commit on {b}"),
        Trigger::Ci {
            result: CiResult::Failed,
        } => "A check that fails".into(),
        Trigger::Ci {
            result: CiResult::Passed,
        } => "A check that passes".into(),
        Trigger::Ci {
            result: CiResult::Any,
        } => "A check that ends".into(),
        Trigger::Ticket {} => "A ticket that opens".into(),
    }
}

/// Something that happened, for one agent.
#[derive(Debug, Clone)]
pub struct Happened {
    pub key: String,
    pub at_ms: i64,
    pub reason: Reason,
    /// Data from others, or null.
    pub detail: Value,
}

/// Keeps an event of a watched agent. One from before `since_ms` is not its business. One that
/// is older than [`STALE_MS`] starts nothing, and the note of the agent says so. Gives true
/// when the event waits for a run.
pub fn offer(
    c: &Connection,
    watched: &Watched,
    since_ms: i64,
    happened: &Happened,
    now_ms: i64,
) -> Result<bool> {
    // Times of git and GitHub have whole seconds.
    if happened.at_ms < since_ms - since_ms.rem_euclid(1000) {
        return Ok(false);
    }
    let fresh = now_ms - happened.at_ms < STALE_MS;
    let added = store::add_event(
        c,
        &store::NewEvent {
            product: &watched.product,
            agent: &watched.agent.id,
            key: &happened.key,
            at_ms: happened.at_ms,
            reason: &serde_json::to_string(&happened.reason).unwrap_or_default(),
            detail: &happened.detail.to_string(),
        },
        fresh,
    )?;
    if added && !fresh {
        note(
            c,
            &watched.product,
            &watched.agent.id,
            Some("Something happened more than 12 hours before AgentSI saw it, so no run started."),
        )?;
    }
    Ok(added && fresh)
}

/// Why the last event or schedule of an agent started no run, with the date. It stays after a
/// later run, until the owner turns a trigger of the agent on or off.
pub fn note(c: &Connection, product: &str, agent: &str, text: Option<&str>) -> Result<()> {
    let date = clock::Zone::local(&clock::System, crate::clock::now_ms()).date();
    let text = text.map(|t| format!("{date}: {t}"));
    store::set_state(c, product, &format!("note:{agent}"), text.as_deref())
}

pub fn note_of(c: &Connection, product: &str, agent: &str) -> Result<Option<String>> {
    store::state(c, product, &format!("note:{agent}"))
}

/// The switch for all triggers. It is on until the owner turns it off; each trigger is off
/// until the owner turns it on.
pub fn enabled(c: &Connection) -> Result<bool> {
    Ok(store::state(c, "", "enabled")?.as_deref() != Some("off"))
}

fn ticket_detail(c: &Connection, product: &str, id: &str) -> Result<Value> {
    let found = c.query_row(
        "select title, body from tickets where product = ?1 and id = ?2",
        rusqlite::params![product, id],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
    );
    Ok(match found {
        Ok((title, body)) => {
            let body: String = body.chars().take(TICKET_MAX).collect();
            json!({"ticket": id, "title": title, "text": body})
        }
        Err(rusqlite::Error::QueryReturnedNoRows) => json!({"ticket": id}),
        Err(e) => return Err(e.into()),
    })
}

/// Takes the checks and the tickets among new activity entries. Commits come from
/// [`git`], which knows their branch. An entry of an agent starts nothing.
pub fn from_entries(
    c: &Connection,
    product: &str,
    watched: &[Watched],
    entries: &[ActivityEntry],
    now_ms: i64,
) -> Result<()> {
    for entry in entries {
        let at_ms = crate::clock::parse_iso_ms(&entry.at).unwrap_or(now_ms);
        for w in watched.iter().filter(|w| w.product == product) {
            for (trigger, since) in &w.on {
                let state = entry.state.as_deref();
                let happened = match (trigger, entry.kind, &entry.open) {
                    (Trigger::Ci { result }, ActivityType::Ci, ActivityRef::Url { url }) => {
                        let wanted = match result {
                            CiResult::Failed => state == Some("failed"),
                            CiResult::Passed => state == Some("passed"),
                            CiResult::Any => matches!(state, Some("failed" | "passed")),
                        };
                        if !wanted {
                            continue;
                        }
                        Happened {
                            key: format!("ci:{url}:{}", state.unwrap_or_default()),
                            at_ms,
                            reason: Reason::Ci {
                                text: entry.text.clone(),
                            },
                            detail: json!({"check": entry.text, "result": state, "url": url}),
                        }
                    }
                    (Trigger::Ticket {}, ActivityType::Ticket, ActivityRef::Ticket { id }) => {
                        let mine = entry
                            .actor
                            .as_ref()
                            .is_some_and(|a| a.kind == ActorKind::Agent && a.name == w.agent.id);
                        if state != Some("open") || mine {
                            continue;
                        }
                        Happened {
                            key: format!("ticket:{id}:{}", entry.at),
                            at_ms,
                            reason: Reason::Ticket {
                                text: entry.text.clone(),
                            },
                            detail: ticket_detail(c, product, id)?,
                        }
                    }
                    _ => continue,
                };
                offer(c, w, *since, &happened, now_ms)?;
            }
        }
    }
    Ok(())
}

/// The ids of the stories that this agent carries out. Their commits are its own.
pub fn own_stories(c: &Connection, product: &str, agent: &str) -> Result<Vec<String>> {
    Ok(read::stories(c, product)?
        .iter()
        .filter(|s| s["owner_role"].as_str() == Some(agent))
        .filter_map(|s| s["id"].as_str().map(String::from))
        .collect())
}
