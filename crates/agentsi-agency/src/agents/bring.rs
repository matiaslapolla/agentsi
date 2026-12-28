//! The roles of the versions before 0.3.0 become agents, once. Each agent gives a model the same
//! prompt, the same model and the same tools as its role did. The memory and the voice keep
//! their keys, so they need no copy.
//!
//! The old texts stay in `role_files` and `agent_overlays`. A role that did not work before, for
//! example an overlay of a role that is gone, becomes an archived agent, so its text is not lost.

use super::text::{self, Parts};
use super::{ALL, Agent, New, Result, add, ensure, find, set_archived, shared, templates};
use crate::meeting::log::sha256;
use crate::roster::is_agent_id;
use agentsi_proto::agents_api::{AgentContent, Author};
use rusqlite::{Connection, OptionalExtension};
use serde_json::json;
use std::collections::BTreeMap;

/// Makes the agents. A second run brings the ones that the first one could not read, and leaves
/// each agent that somebody changed since. Gives the lines for the owner.
pub fn run(c: &Connection) -> Result<Vec<String>> {
    forget_untouched(c)?;
    let files = pairs(c, "select name, body from role_files order by name")?;
    let files: BTreeMap<String, String> = files.into_iter().collect();
    // An owner with no role files had the five of the program, and so has a new installation. A
    // file of the owner that could not be read must not take one of them away.
    let unread = unread(c)?;
    for id in templates::IDS {
        if files.is_empty() || unread.contains(&format!("/{id}.md (")) {
            ensure(c, id)?;
        }
    }
    for (name, body) in &files {
        // A name with `_` was never a role: it is a note of the owner.
        if !name.starts_with('_') {
            let parts = text::parse(name, body, &mut Vec::new());
            let content = parts.whole(name);
            let template = templates::is_template(name).then_some(name.as_str());
            put(c, ALL, name, template, &content, is_agent_id(name))?;
        }
    }
    let mut notes = Vec::new();
    let mut stmt =
        c.prepare("select product, agent, body from agent_overlays order by product, agent")?;
    let overlays = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<Vec<(String, String, String)>>>()?;
    for (product, id, body) in &overlays {
        let parts = text::parse(id, body, &mut Vec::new());
        let (content, extends) = merge(c, id, parts)?;
        let works = is_agent_id(id) && content.is_some();
        let content = content.unwrap_or_else(|| {
            let parts = text::parse(id, body, &mut Vec::new());
            parts.whole(id)
        });
        let template = extends.as_deref().filter(|_| works);
        put(c, product, id, template, &content, works)?;
        if !works {
            notes.push(format!(
                "The role {id} of {product} did not work before, so it is an archived agent now. Its text is in it."
            ));
        }
    }
    keep_proposals(c, &files, &overlays)?;
    Ok(notes)
}

fn pairs(c: &Connection, sql: &str) -> rusqlite::Result<Vec<(String, String)>> {
    c.prepare(sql)?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect()
}

/// Deletes the agents of an earlier run that nobody saved since.
fn forget_untouched(c: &Connection) -> Result<()> {
    c.execute_batch(
        "delete from agents where version = 1 and exists (select 1 from agent_versions v
           where v.product = agents.product and v.agent = agents.id
             and v.author in ('migration', 'template')
             and (agents.archived_at is null or v.note is not null));
         delete from agent_versions where not exists (select 1 from agents a
           where a.product = agent_versions.product and a.id = agent_versions.agent);",
    )?;
    Ok(())
}

/// The note about the role files that could not be read. Empty when all of them were.
fn unread(c: &Connection) -> rusqlite::Result<String> {
    let note: Option<Option<String>> = c
        .query_row(
            "select note from imports where source = 'roles' and state = 'failed'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    Ok(note.flatten().unwrap_or_default())
}

/// The content of an overlay, and the role that it extends. `None`: that role is gone.
fn merge(c: &Connection, id: &str, parts: Parts) -> Result<(Option<AgentContent>, Option<String>)> {
    let Some(extends) = parts.extends.clone() else {
        return Ok((Some(parts.whole(id)), None));
    };
    // The agents for all are there already, and nobody could change one in this transaction.
    // After an earlier run, the owner can have changed one: then its present text counts.
    let parent = shared(c, &extends)?.map(|a| a.content);
    let content = parent.map(|p| parts.agent(id, Some(&p), None));
    Ok((content, Some(extends)))
}

fn put(
    c: &Connection,
    product: &str,
    id: &str,
    template: Option<&str>,
    content: &AgentContent,
    works: bool,
) -> Result<()> {
    // The owner changed it after an earlier run.
    if find(c, product, id)?.is_some() {
        return Ok(());
    }
    let new = New {
        product,
        id,
        template,
        author: Author::Migration,
        note: (!works).then_some("The role did not work before"),
    };
    let agent: Agent = add(c, &new, content)?;
    if !works {
        set_archived(c, &agent, &[])?;
    }
    Ok(())
}

/// A proposal that waits for the owner names the hash of the text that it changes. The text has
/// a new form now, so the hash follows it, when the text did not change since the proposal.
fn keep_proposals(
    c: &Connection,
    files: &BTreeMap<String, String>,
    overlays: &[(String, String, String)],
) -> Result<()> {
    let waiting = c
        .prepare(
            "select product, id, json_extract(entry, '$.proposal.target'),
                    json_extract(entry, '$.proposal.target_hash') from reflections
             where json_extract(entry, '$.proposal.status') = 'pending'
               and json_extract(entry, '$.proposal.target') is not null",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<rusqlite::Result<Vec<(String, String, String, Option<String>)>>>()?;
    for (product, reflection, target, hash) in waiting {
        let old = files
            .iter()
            .map(|(name, body)| (format!("plugin/agents/{name}.md"), body))
            .chain(
                overlays
                    .iter()
                    .map(|(p, a, body)| (format!("workspace/{p}/agents/{a}.md"), body)),
            )
            .find(|(path, _)| *path == target)
            .map(|(_, body)| sha256(body));
        if old.is_none() || old != hash {
            continue;
        }
        let new = crate::reflect::target_hash(c, &target)?;
        c.execute(
            "update reflections set entry = json_set(entry, '$.proposal.target_hash', json(?3))
             where product = ?1 and id = ?2",
            [&product, &reflection, &json!(new).to_string()],
        )?;
    }
    Ok(())
}
