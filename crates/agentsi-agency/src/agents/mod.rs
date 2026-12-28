//! The agents: who they are, their versions and where they are on. Spec:
//! `docs/specs/redesign-a1-agents.md`.
//!
//! An agent belongs to one project, or to all of them. In a project, its own agent with an id
//! hides the one for all. A template is a text to start from, and runs only as a saved agent.
//!
//! Each save is a new row of `agent_versions`, and no row of it changes. The memory of an agent
//! is in `memory`, by project and id. Its voice is in the settings, by id.

pub mod bring;
pub mod check;
pub mod draft;
pub mod roster;
pub mod templates;
pub mod text;

use crate::error::Error as AgencyError;
use agentsi_proto::agents_api::{Access, AgentContent, Author, ProviderId};
use agentsi_proto::roles_api::{RoleDef, RoleSource};
use rusqlite::{Connection, OptionalExtension, Row, params};
use std::collections::BTreeMap;
use std::fmt;

/// The `product` of an agent for all projects.
pub const ALL: &str = "";

/// The agent of the front desk, which also writes the minutes and the stories.
pub const LEAD: &str = "pm";

#[derive(Debug)]
pub enum Error {
    /// The owner asked for something that cannot be. The text says why.
    Invalid(String),
    NotFound(String),
    /// Someone else changed it first, or the id is taken.
    Conflict(String),
    Agency(AgencyError),
}

pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Invalid(m) | Error::NotFound(m) | Error::Conflict(m) => f.write_str(m),
            Error::Agency(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for Error {}

impl From<AgencyError> for Error {
    fn from(e: AgencyError) -> Error {
        Error::Agency(e)
    }
}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Error {
        Error::Agency(e.into())
    }
}

impl From<agentsi_store::Error> for Error {
    fn from(e: agentsi_store::Error) -> Error {
        Error::Agency(e.into())
    }
}

/// One agent with its present version.
#[derive(Debug, Clone, PartialEq)]
pub struct Agent {
    /// The project, or [`ALL`].
    pub product: String,
    pub id: String,
    /// What it comes from: a template, or the agent for all that it extends.
    pub template: Option<String>,
    /// 0 while nobody saved it.
    pub version: u32,
    pub at: String,
    pub author: Author,
    pub archived_at: Option<String>,
    pub content: AgentContent,
}

impl Agent {
    pub fn is_shared(&self) -> bool {
        self.product == ALL
    }

    /// The role that the agent plays, such as `qa` for the agent that writes the tests.
    pub fn role(&self) -> &str {
        self.template
            .as_deref()
            .unwrap_or_else(|| self.id.split('.').next().unwrap_or(&self.id))
    }

    /// The agent for all that a text of this one extends: itself, when it is for all.
    pub fn base(&self) -> &str {
        if self.is_shared() {
            &self.id
        } else {
            self.role()
        }
    }

    /// What a run needs.
    pub fn def(&self) -> RoleDef {
        let c = &self.content;
        RoleDef {
            id: self.id.clone(),
            role: self.role().into(),
            source: if self.is_shared() {
                RoleSource::Global
            } else if self.template.is_some() {
                RoleSource::Overlay
            } else {
                RoleSource::Custom
            },
            model: c.model.clone().unwrap_or_default(),
            effort: c.effort.clone(),
            tools: c.tools.clone(),
            provider: c.provider,
            turn_tokens: c.turn_tokens,
            access: c.access,
            body: c.prompt.clone(),
        }
    }
}

/// One row of `agent_versions`.
#[derive(Debug, Clone, PartialEq)]
pub struct Version {
    pub version: u32,
    pub at: String,
    pub author: Author,
    pub note: Option<String>,
    pub content: AgentContent,
}

fn bad_column<E: std::error::Error + Send + Sync + 'static>(e: E) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
}

const VERSION_COLUMNS: &str = "v.version, v.at, v.author, v.note, v.name, v.purpose, v.provider, \
    v.model, v.effort, v.access, v.tools, v.turn_tokens, v.triggers, v.prompt";

fn version_of(r: &Row) -> rusqlite::Result<Version> {
    let word = |name: &str| r.get::<_, String>(name);
    let tools: Option<String> = r.get("tools")?;
    let author = word("author")?;
    Ok(Version {
        version: r.get("version")?,
        at: r.get("at")?,
        // The checks of the table permit only the words that these know.
        author: Author::ALL
            .into_iter()
            .find(|a| a.key() == author)
            .unwrap_or(Author::Owner),
        note: r.get("note")?,
        content: AgentContent {
            name: r.get("name")?,
            purpose: r.get("purpose")?,
            provider: ProviderId::parse(&word("provider")?).unwrap_or_default(),
            model: r.get("model")?,
            effort: r.get("effort")?,
            access: Access::parse(&word("access")?).unwrap_or_default(),
            tools: tools
                .map(|t| serde_json::from_str(&t))
                .transpose()
                .map_err(bad_column)?,
            turn_tokens: r.get::<_, Option<i64>>("turn_tokens")?.map(|n| n as u64),
            triggers: serde_json::from_str(&word("triggers")?).map_err(bad_column)?,
            prompt: r.get("prompt")?,
        },
    })
}

fn select(c: &Connection, filter: &str, args: &[&str]) -> rusqlite::Result<Vec<Agent>> {
    let mut stmt = c.prepare_cached(&format!(
        "select a.product, a.id, a.template, a.archived_at, {VERSION_COLUMNS}
         from agents a join agent_versions v
           on v.product = a.product and v.agent = a.id and v.version = a.version
         where {filter} order by a.product, a.id"
    ))?;
    stmt.query_map(rusqlite::params_from_iter(args), |r| {
        let v = version_of(r)?;
        Ok(Agent {
            product: r.get("product")?,
            id: r.get("id")?,
            template: r.get("template")?,
            version: v.version,
            at: v.at,
            author: v.author,
            archived_at: r.get("archived_at")?,
            content: v.content,
        })
    })?
    .collect()
}

/// The agent of exactly this place, also an archived one.
pub fn find(c: &Connection, product: &str, id: &str) -> rusqlite::Result<Option<Agent>> {
    Ok(select(c, "a.product = ?1 and a.id = ?2", &[product, id])?.pop())
}

/// [`find`], or an error that names the agent.
pub fn get(c: &Connection, product: &str, id: &str) -> Result<Agent> {
    find(c, product, id)?.ok_or_else(|| {
        Error::NotFound(match product {
            ALL => format!("There is no agent \"{id}\" for all projects."),
            _ => format!("The project {product} has no agent \"{id}\" of its own."),
        })
    })
}

/// Every agent, also the archived ones.
pub fn all(c: &Connection) -> rusqlite::Result<Vec<Agent>> {
    select(c, "1", &[])
}

/// The agents of one place, by id.
pub fn of(c: &Connection, product: &str) -> rusqlite::Result<Vec<Agent>> {
    select(c, "a.product = ?1", &[product])
}

/// The agent for all with this id, unless it is archived.
pub fn shared(c: &Connection, id: &str) -> rusqlite::Result<Option<Agent>> {
    Ok(find(c, ALL, id)?.filter(|a| a.archived_at.is_none()))
}

/// The agent that answers to `id` in a project. The error is for the owner.
pub fn resolve(c: &Connection, product: &str, id: &str) -> Result<Agent> {
    if !crate::roster::is_agent_id(id) {
        return Err(Error::Invalid(format!("Invalid agent id \"{id}\"")));
    }
    if let Some(own) = find(c, product, id)?.filter(|a| a.archived_at.is_none()) {
        return Ok(own);
    }
    if let Some(shared) = shared(c, id)? {
        return Ok(shared);
    }
    Err(Error::Invalid(format!(
        "There is no agent \"{id}\" in {product}."
    )))
}

/// The run definition of [`resolve`].
pub fn load(c: &Connection, product: &str, id: &str) -> Result<RoleDef> {
    Ok(resolve(c, product, id)?.def())
}

/// The role that `id` plays in a project. An id that no agent has is its own role.
pub fn role_of(c: &Connection, product: &str, id: &str) -> String {
    resolve(c, product, id).map_or_else(
        |_| id.split('.').next().unwrap_or(id).to_string(),
        |a| a.role().to_string(),
    )
}

/// [`Agent::base`] of the agent that answers to `id` in a project.
pub fn base_of_id(c: &Connection, product: &str, id: &str) -> String {
    resolve(c, product, id).map_or_else(
        |_| id.split('.').next().unwrap_or(id).to_string(),
        |a| a.base().to_string(),
    )
}

/// The agent for all that `agent` extends.
pub fn parent(c: &Connection, agent: &Agent) -> rusqlite::Result<Option<Agent>> {
    match &agent.template {
        Some(t) if !agent.is_shared() => shared(c, t),
        _ => Ok(None),
    }
}

/// The text form of an agent: see [`text`].
pub fn text_of(c: &Connection, agent: &Agent) -> rusqlite::Result<String> {
    let parent = parent(c, agent)?;
    Ok(text::render(agent, parent.as_ref().map(|p| &p.content)))
}

/// What a text that extends `parent` builds on. The part of all stays as the agent has it: it can
/// be older than the present one, or the owner changed it.
pub fn base_of(before: Option<&Agent>, parent: Agent) -> AgentContent {
    let own = before.filter(|b| b.template.as_deref() == Some(parent.id.as_str()));
    match own.map(|b| text::split(b, Some(&parent.content)).0) {
        Some(shared) if !shared.is_empty() => AgentContent {
            prompt: shared.to_string(),
            ..parent.content
        },
        _ => parent.content,
    }
}

/// The agent `id` with another text: what it would be after a save. It writes nothing.
pub fn with_text(c: &Connection, product: &str, id: &str, file: &str) -> Result<Agent> {
    let parts = text::parse(id, file, &mut Vec::new());
    let extends = parts.extends.clone();
    let parent = match &extends {
        Some(t) => Some(shared(c, t)?.ok_or_else(|| {
            Error::Invalid(format!("There is no agent \"{t}\" for all projects."))
        })?),
        None => None,
    };
    let before = find(c, product, id)?.filter(|a| a.archived_at.is_none());
    let (template, version) = match &before {
        Some(b) => (b.template.clone(), b.version),
        None => (extends, 0),
    };
    let base = parent.map(|p| base_of(before.as_ref(), p));
    let mut content = parts.agent(id, base.as_ref(), before.as_ref().map(|b| &b.content));
    if let Some(b) = &before {
        content.name.clone_from(&b.content.name);
        content.purpose.clone_from(&b.content.purpose);
        content.tools.clone_from(&b.content.tools);
    }
    Ok(Agent {
        product: product.into(),
        id: id.into(),
        template,
        version,
        at: String::new(),
        author: Author::Reflection,
        archived_at: None,
        content,
    })
}

/// Saves the text of a reflection as a new version, or as a new agent of the project.
pub fn save_text(c: &Connection, product: &str, id: &str, file: &str, note: &str) -> Result<()> {
    let next = with_text(c, product, id, file)?;
    if next.version > 0 {
        let before = get(c, product, id)?;
        save(c, &before, &next.content, Author::Reflection, Some(note))?;
        return Ok(());
    }
    if let Some(archived) = find(c, product, id)? {
        set_live(c, &archived)?;
        save(c, &archived, &next.content, Author::Reflection, Some(note))?;
        return Ok(());
    }
    let new = New {
        product,
        id,
        template: next.template.as_deref(),
        author: Author::Reflection,
        note: Some(note),
    };
    add(c, &new, &next.content)?;
    Ok(())
}

fn put_version(
    c: &Connection,
    (product, id): (&str, &str),
    version: u32,
    content: &AgentContent,
    author: Author,
    note: Option<&str>,
) -> rusqlite::Result<()> {
    let json = |v: serde_json::Result<String>| v.map_err(bad_column);
    c.execute(
        "insert into agent_versions (product, agent, version, at, author, note, name, purpose,
           provider, model, effort, access, tools, turn_tokens, triggers, prompt)
         values (?1, ?2, ?3, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), ?4, ?5, ?6, ?7, ?8, ?9, ?10,
           ?11, ?12, ?13, ?14, ?15)",
        params![
            product,
            id,
            version,
            author.key(),
            note,
            content.name,
            content.purpose,
            content.provider.key(),
            content.model,
            content.effort,
            content.access.key(),
            content
                .tools
                .as_ref()
                .map(|t| json(serde_json::to_string(t)))
                .transpose()?,
            content.turn_tokens.map(|n| n as i64),
            json(serde_json::to_string(&content.triggers))?,
            content.prompt,
        ],
    )?;
    Ok(())
}

/// A new agent.
#[derive(Debug, Clone)]
pub struct New<'a> {
    /// The project, or [`ALL`].
    pub product: &'a str,
    pub id: &'a str,
    pub template: Option<&'a str>,
    pub author: Author,
    pub note: Option<&'a str>,
}

/// Adds an agent as version 1. The caller checked the content.
pub fn add(c: &Connection, new: &New, content: &AgentContent) -> Result<Agent> {
    if let Some(old) = find(c, new.product, new.id)? {
        return Err(Error::Conflict(match old.archived_at {
            Some(_) => format!(
                "An archived agent has the id \"{}\". Restore it, or take another id.",
                new.id
            ),
            None => format!("An agent \"{}\" exists already.", new.id),
        }));
    }
    put_version(c, (new.product, new.id), 1, content, new.author, new.note)?;
    c.execute(
        "insert into agents (product, id, template, version, created_at)
         values (?1, ?2, ?3, 1, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
        params![new.product, new.id, new.template],
    )?;
    get(c, new.product, new.id)
}

/// Saves `content` as the next version. The present content makes none.
pub fn save(
    c: &Connection,
    agent: &Agent,
    content: &AgentContent,
    author: Author,
    note: Option<&str>,
) -> Result<Agent> {
    if agent.content == *content {
        return Ok(agent.clone());
    }
    let next = agent.version + 1;
    put_version(c, (&agent.product, &agent.id), next, content, author, note)?;
    c.execute(
        "update agents set version = ?3 where product = ?1 and id = ?2",
        params![agent.product, agent.id, next],
    )?;
    get(c, &agent.product, &agent.id)
}

/// Each version of an agent, the newest first.
pub fn versions(c: &Connection, product: &str, id: &str) -> Result<Vec<Version>> {
    let mut stmt = c.prepare_cached(&format!(
        "select {VERSION_COLUMNS} from agent_versions v
         where v.product = ?1 and v.agent = ?2 order by v.version desc"
    ))?;
    Ok(stmt
        .query_map([product, id], version_of)?
        .collect::<rusqlite::Result<_>>()?)
}

/// Saves the content of an earlier version as a new one.
pub fn revert(c: &Connection, agent: &Agent, version: u32) -> Result<Agent> {
    let old = versions(c, &agent.product, &agent.id)?
        .into_iter()
        .find(|v| v.version == version)
        .ok_or_else(|| {
            Error::NotFound(format!(
                "The agent \"{}\" has no version {version}.",
                agent.id
            ))
        })?;
    let note = format!("Back to version {version}");
    save(c, agent, &old.content, Author::Owner, Some(&note))
}

/// Makes the template `id` an agent for all, when no agent has the id yet.
pub fn ensure(c: &Connection, id: &str) -> Result<()> {
    if find(c, ALL, id)?.is_some() {
        return Ok(());
    }
    if let Some(content) = templates::get(id) {
        let new = New {
            product: ALL,
            id,
            template: Some(id),
            author: Author::Template,
            note: None,
        };
        add(c, &new, content)?;
    }
    Ok(())
}

pub(crate) fn set_archived(
    c: &Connection,
    agent: &Agent,
    was_on: &BTreeMap<String, String>,
) -> Result<()> {
    c.execute(
        "update agents set archived_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), was_on = ?3
         where product = ?1 and id = ?2",
        params![
            agent.product,
            agent.id,
            serde_json::to_string(was_on).map_err(bad_column)?
        ],
    )?;
    Ok(())
}

/// Gives the projects where the agent was on, each with its line in the brief.
pub(crate) fn set_live(c: &Connection, agent: &Agent) -> Result<BTreeMap<String, String>> {
    let was_on: Option<String> = c
        .query_row(
            "select was_on from agents where product = ?1 and id = ?2",
            [&agent.product, &agent.id],
            |r| r.get(0),
        )
        .optional()?;
    c.execute(
        "update agents set archived_at = null, was_on = '{}' where product = ?1 and id = ?2",
        [&agent.product, &agent.id],
    )?;
    Ok(was_on
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default())
}

#[cfg(test)]
mod tests;
