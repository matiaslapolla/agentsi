//! Where an agent is on. The roster of a project has the ids of the agents that take part in
//! its meetings, in their order.

use super::{Agent, Error, LEAD, Result, ensure, resolve, set_archived, set_live};
use crate::registry::{self, Registry};
use rusqlite::Connection;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// Checks the roster of a project and writes it, with the brief: an agent that leaves loses its
/// entry in the brief, and one that joins gets an empty one.
pub fn write(c: &Connection, product: &str, roster: &[String]) -> Result<()> {
    if roster.is_empty() {
        return Err(Error::Invalid("A roster needs one agent at least.".into()));
    }
    let mut seen = BTreeSet::new();
    if let Some(twice) = roster.iter().find(|id| !seen.insert(id.as_str())) {
        return Err(Error::Invalid(format!(
            "Agent \"{twice}\" is repeated in the roster."
        )));
    }
    for id in roster {
        // An owner with own role files can lack a template.
        if resolve(c, product, id).is_err() {
            ensure(c, id)?;
        }
        resolve(c, product, id)?;
    }
    if let Some(mut brief) = agentsi_store::read::brief(c, product)?
        && let Some(roles) = brief.get_mut("roles").and_then(Value::as_object_mut)
    {
        let before = roles.len();
        roles.retain(|k, _| roster.contains(k));
        let mut changed = roles.len() != before;
        for id in roster {
            if !roles.contains_key(id) {
                roles.insert(id.clone(), Value::String(String::new()));
                changed = true;
            }
        }
        if changed {
            c.execute(
                "update briefs set data = ?2 where product = ?1",
                [product, brief.to_string().as_str()],
            )?;
        }
    }
    Ok(registry::set_roster(c, product, roster)?)
}

/// Turns the agent `id` on or off in a project.
pub fn enable(c: &Connection, product: &str, id: &str, on: bool) -> Result<()> {
    let mut roster = Registry::load(c)?.product(product)?.roles.clone();
    if roster.iter().any(|r| r == id) == on {
        return Ok(());
    }
    if on {
        roster.push(id.into());
    } else {
        roster.retain(|r| r != id);
        if roster.is_empty() {
            return Err(Error::Invalid(format!(
                "\"{id}\" is the only agent that is on in {product}. Turn another one on first."
            )));
        }
    }
    write(c, product, &roster)
}

/// The projects where exactly this agent is on: not the ones where another one has its id.
pub fn on_in(c: &Connection, registry: &Registry, agent: &Agent) -> Result<Vec<String>> {
    let mut on = Vec::new();
    for p in &registry.products {
        if !p.roles.contains(&agent.id) {
            continue;
        }
        let same = resolve(c, &p.id, &agent.id)
            .is_ok_and(|a| a.product == agent.product && agent.archived_at.is_none());
        if same {
            on.push(p.id.clone());
        }
    }
    Ok(on)
}

/// Archives an agent and turns it off where it is on. In a project, the agent for all with the
/// same id is off then too, so nobody takes the place of the archived one unseen.
pub fn archive(c: &Connection, agent: &Agent) -> Result<Agent> {
    if agent.archived_at.is_some() {
        return Ok(agent.clone());
    }
    let registry = Registry::load(c)?;
    if agent.id == LEAD {
        let fallback = !agent.is_shared() && super::shared(c, LEAD)?.is_some();
        let used = registry
            .products
            .iter()
            .any(|p| resolve(c, &p.id, LEAD).is_ok_and(|a| a.product == agent.product));
        if used && !fallback {
            return Err(Error::Invalid(
                "The front desk and the minutes need the agent pm. It can change, but it cannot \
                 be archived."
                    .into(),
            ));
        }
    }
    let mut on = BTreeMap::new();
    for product in on_in(c, &registry, agent)? {
        let brief = agentsi_store::read::brief(c, &product)?;
        let job = brief.and_then(|b| b["roles"][&agent.id].as_str().map(String::from));
        // The front desk goes on with the pm for all, so its roster keeps the id.
        if agent.id != LEAD {
            enable(c, &product, &agent.id, false)?;
        }
        on.insert(product, job.unwrap_or_default());
    }
    set_archived(c, agent, &on)?;
    super::get(c, &agent.product, &agent.id)
}

/// Brings an archived agent back, and turns it on where it was on.
pub fn restore(c: &Connection, agent: &Agent) -> Result<Agent> {
    if agent.archived_at.is_none() {
        return Ok(agent.clone());
    }
    super::check::id(&agent.id)?;
    let was_on = set_live(c, agent)?;
    let known = Registry::load(c)?;
    for (product, job) in &was_on {
        // The project can have an agent of its own with this id since then.
        if known.product(product).is_err()
            || resolve(c, product, &agent.id)?.product != agent.product
        {
            continue;
        }
        enable(c, product, &agent.id, true)?;
        if !job.is_empty() {
            c.execute(
                "update briefs set data = json_set(data, '$.roles.' || json_quote(?2), ?3)
                 where product = ?1 and json_extract(data, '$.roles.' || json_quote(?2)) = ''",
                [product, &agent.id, job],
            )?;
        }
    }
    super::get(c, &agent.product, &agent.id)
}
