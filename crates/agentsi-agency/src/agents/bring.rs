//! The roles of the versions before 0.3.0 become agents, once. Each agent gives a model the same
//! prompt, the same model and the same tools as its role did. The memory and the voice keep
//! their keys, so they need no copy.
//!
//! The old texts stay in `role_files` and `agent_overlays`. A role that did not work before, for
//! example an overlay of a role that is gone, becomes an archived agent, so its text is not lost.

use super::text::{self, Parts};
use super::{
    ALL, Agent, New, Result, add, ensure, find, save, set_archived, set_live, shared, templates,
};
use crate::meeting::log::sha256;
use crate::roster::is_agent_id;
use agentsi_proto::agents_api::{AgentContent, Author};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;
use std::collections::BTreeMap;

/// Makes the agents. A second run brings what the first one could not read, as a new version when
/// the agent is there. It deletes nothing, and leaves each agent that somebody changed since. Gives the lines for the owner.
pub fn run(c: &Connection) -> Result<Vec<String>> {
    let again = !super::all(c)?.is_empty();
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
        // The first run made an agent of each overlay. One that is gone went to all projects.
        if again && find(c, product, id)?.is_none() {
            continue;
        }
        // Only a file that was read since can change the agents that extend it: not the owner's
        // change of the agent for all, and not a template that the owner turned on.
        let parent = extends.as_deref().map(|t| shared(c, t)).transpose()?;
        if again
            && parent
                .flatten()
                .is_some_and(|p| p.author != Author::Migration)
        {
            continue;
        }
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

/// True while the present version is the work of this program and not of the owner.
fn untouched(a: &Agent) -> bool {
    matches!(a.author, Author::Migration | Author::Template)
}

fn put(
    c: &Connection,
    product: &str,
    id: &str,
    template: Option<&str>,
    content: &AgentContent,
    works: bool,
) -> Result<()> {
    if let Some(old) = find(c, product, id)? {
        if !works || !untouched(&old) {
            return Ok(());
        }
        let broken: bool = c.query_row(
            "select note is not null from agent_versions
             where product = ?1 and agent = ?2 and version = ?3",
            params![product, id, old.version],
            |r| r.get(0),
        )?;
        c.execute(
            "update agents set template = ?3 where product = ?1 and id = ?2",
            params![product, id, template],
        )?;
        // An archive with no note is one of the owner, and it stays.
        if broken && old.archived_at.is_some() {
            set_live(c, &old)?;
        }
        save(c, &old, content, Author::Migration, None)?;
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
        set_archived(c, &agent, &BTreeMap::new())?;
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
