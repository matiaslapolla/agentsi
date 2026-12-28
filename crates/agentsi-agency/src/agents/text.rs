//! The text form of an agent: the role file of the versions before 0.3.0, with `key: value`
//! lines and a body. The setup, `agentsi agents apply` and the proposals of a reflection write
//! it, and the database of those versions holds it.
//!
//! A text with `extends` has only what a project adds to an agent for all. The agent that comes
//! out of it has the whole prompt.

use super::Agent;
use super::templates::name_of;
use crate::roster::parse_agent_file;
use agentsi_proto::agents_api::{Access, AgentContent, ProviderId};

/// The built-in tools that an agent can have.
pub const TOOLS: [&str; 4] = ["Read", "Grep", "Glob", "WebSearch"];

/// What stands between the prompt of the agent for all and the text of the project.
pub const PROJECT_PART: &str = "\n\n## This product\n\n";

/// The model of a text that names none.
pub const DEFAULT_MODEL: &str = "sonnet";

/// The parts of a text. `None`: the text does not say.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Parts {
    pub extends: Option<String>,
    pub name: Option<String>,
    pub purpose: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub tools: Option<Vec<String>>,
    pub provider: Option<ProviderId>,
    pub access: Option<Access>,
    pub turn_tokens: Option<u64>,
    pub body: String,
}

/// Keeps the built-in tools, each one once.
fn tools(raw: &str, id: &str, warnings: &mut Vec<String>) -> Vec<String> {
    let mut kept: Vec<String> = Vec::new();
    let mut dropped = Vec::new();
    for tool in raw.split(',').map(str::trim).filter(|t| !t.is_empty()) {
        if !TOOLS.contains(&tool) {
            dropped.push(tool);
        } else if !kept.iter().any(|k| k == tool) {
            kept.push(tool.to_string());
        }
    }
    if !dropped.is_empty() {
        warnings.push(format!(
            "Agent \"{id}\": dropped tools not allowed in meetings: {}",
            dropped.join(", ")
        ));
    }
    kept
}

pub fn parse(id: &str, text: &str, warnings: &mut Vec<String>) -> Parts {
    let (mut keys, body) = parse_agent_file(text);
    let mut take = |key: &str| keys.remove(key).filter(|v| !v.is_empty());
    Parts {
        extends: take("extends"),
        name: take("title"),
        purpose: take("description"),
        model: take("model"),
        effort: take("effort"),
        tools: take("tools").map(|raw| tools(&raw, id, warnings)),
        provider: take("provider").and_then(|v| ProviderId::parse(&v)),
        access: take("access").and_then(|v| Access::parse(&v)),
        turn_tokens: take("turn_tokens").and_then(|v| v.parse().ok()),
        body,
    }
}

impl Parts {
    /// The agent of a text with no `extends`.
    pub fn whole(self, id: &str) -> AgentContent {
        self.agent(id, None, None)
    }

    /// The agent of the text: on top of `parent` when it extends one. `before` is the agent that
    /// it replaces. The provider of that one stays when the text names none, with its model,
    /// because only the owner chooses a provider.
    pub fn agent(
        self,
        id: &str,
        parent: Option<&AgentContent>,
        before: Option<&AgentContent>,
    ) -> AgentContent {
        let base = before.or(parent);
        let provider = self.provider.or(base.map(|b| b.provider));
        let provider = provider.unwrap_or_default();
        let same = base.filter(|b| b.provider == provider);
        let inherited = parent.filter(|p| p.provider == provider);
        let (mut model, mut effort) = (self.model, self.effort);
        if !provider.is_claude() && self.provider.is_none() {
            (model, effort) = same.map_or((None, None), |b| (b.model.clone(), b.effort.clone()));
        }
        // A text cannot say "none", so a value that the owner cleared stays so.
        let cleared = |none: fn(&AgentContent) -> bool| {
            before.is_some_and(|b| b.provider == provider && none(b))
        };
        let default = provider.is_claude().then(|| DEFAULT_MODEL.to_string());
        AgentContent {
            name: self.name.unwrap_or_else(|| name_of(id)),
            purpose: self
                .purpose
                .or_else(|| parent.map(|p| p.purpose.clone()))
                .unwrap_or_default(),
            provider,
            model: model.or(if cleared(|b| b.model.is_none()) {
                None
            } else {
                inherited.and_then(|p| p.model.clone()).or(default)
            }),
            effort: effort.or(if cleared(|b| b.effort.is_none()) {
                None
            } else {
                inherited.and_then(|p| p.effort.clone())
            }),
            access: self
                .access
                .or(base.map(|b| b.access))
                .unwrap_or(Access::Work),
            tools: self.tools.or_else(|| parent.and_then(|p| p.tools.clone())),
            turn_tokens: self.turn_tokens.or(same.and_then(|b| b.turn_tokens)),
            triggers: base.map(|b| b.triggers.clone()).unwrap_or_default(),
            prompt: join(parent.map_or("", |p| &p.prompt), &self.body),
        }
    }
}

pub fn join(shared: &str, own: &str) -> String {
    match (shared.is_empty(), own.is_empty()) {
        (true, _) => own.to_string(),
        (_, true) => shared.to_string(),
        _ => format!("{shared}{PROJECT_PART}{own}"),
    }
}

/// The prompt of an agent in two parts: the one of the agent for all, and the one of the
/// project. An agent of its own has only the second one.
pub fn split<'a>(agent: &'a Agent, parent: Option<&AgentContent>) -> (&'a str, &'a str) {
    let prompt = agent.content.prompt.as_str();
    if agent.template.is_none() || agent.is_shared() {
        return ("", prompt);
    }
    match prompt.split_once(PROJECT_PART) {
        Some(parts) => parts,
        None if parent.is_some_and(|p| p.prompt == prompt) => (prompt, ""),
        None => ("", prompt),
    }
}

/// The text of an agent. `parent` is the agent for all that it extends.
pub fn render(agent: &Agent, parent: Option<&AgentContent>) -> String {
    let c = &agent.content;
    let (shared, own) = split(agent, parent);
    let parent = parent.filter(|_| !shared.is_empty());
    let mut lines = Vec::new();
    if agent.is_shared() {
        lines.push(format!("name: {}", agent.id));
    }
    if let Some(template) = agent.template.as_ref().filter(|_| !shared.is_empty()) {
        lines.push(format!("extends: {template}"));
    }
    if c.name != name_of(&agent.id) {
        lines.push(format!("title: {}", c.name));
    }
    if !c.purpose.is_empty() && parent.is_none_or(|p| p.purpose != c.purpose) {
        lines.push(format!("description: {}", c.purpose));
    }
    let mut own_key = |key: &str, value: Option<&String>, theirs: Option<&String>| {
        if let Some(v) = value.filter(|v| parent.is_none() || Some(*v) != theirs) {
            lines.push(format!("{key}: {v}"));
        }
    };
    own_key(
        "model",
        c.model.as_ref(),
        parent.and_then(|p| p.model.as_ref()),
    );
    own_key(
        "effort",
        c.effort.as_ref(),
        parent.and_then(|p| p.effort.as_ref()),
    );
    let list = |c: &AgentContent| c.tools.as_ref().map(|t| t.join(", "));
    own_key("tools", list(c).as_ref(), parent.and_then(list).as_ref());
    if !c.provider.is_claude() {
        lines.push(format!("provider: {}", c.provider.key()));
    }
    if !c.access.is_work() {
        lines.push(format!("access: {}", c.access.key()));
    }
    if let Some(n) = c.turn_tokens {
        lines.push(format!("turn_tokens: {n}"));
    }
    if lines.is_empty() {
        return own.to_string();
    }
    format!("---\n{}\n---\n{own}", lines.join("\n"))
}
