//! What the owner may save.

use super::text::TOOLS;
use super::{Error, Result};
use crate::provider::{CODEX_TURN_TOKENS_MAX, CODEX_TURN_TOKENS_MIN};
use crate::roster::is_agent_id;
use agentsi_proto::agents_api::{AgentContent, ProviderId, Trigger};
use agentsi_proto::agents_api::{CLAUDE_EFFORTS, CLAUDE_MODELS};
use rusqlite::Connection;

const NAME_MAX: usize = 80;
const PURPOSE_MAX: usize = 300;
const PROMPT_MAX: usize = 100_000;

fn invalid<T>(text: impl Into<String>) -> Result<T> {
    Err(Error::Invalid(text.into()))
}

fn line(what: &str, text: &str, max: usize) -> Result<String> {
    let text = text.trim();
    if text.contains(['\n', '\r']) {
        return invalid(format!("The {what} must be one line."));
    }
    let n = text.chars().count();
    if n > max {
        return invalid(format!(
            "The {what} has {n} characters. The limit is {max}."
        ));
    }
    Ok(text.to_string())
}

pub fn id(id: &str) -> Result<()> {
    if is_agent_id(id) {
        return Ok(());
    }
    invalid(format!(
        "\"{id}\" is not an agent id: use lowercase words joined by single hyphens, such as \
         designer or growth-lead."
    ))
}

/// The word of a model or an effort. It goes to a program as an argument.
fn word(what: &str, text: &str) -> Result<()> {
    let ok = text.starts_with(|c: char| c.is_ascii_alphanumeric())
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.:/@[]".contains(c));
    if ok {
        return Ok(());
    }
    invalid(format!("\"{text}\" is not the name of {what}."))
}

fn time(at: &str) -> bool {
    let part = |t: &str, below: u8| {
        t.len() == 2
            && t.bytes().all(|b| b.is_ascii_digit())
            && t.parse::<u8>().is_ok_and(|n| n < below)
    };
    at.split_once(':')
        .is_some_and(|(h, m)| part(h, 24) && part(m, 60))
}

/// The content as it is stored, or why it cannot be.
pub fn content(c: &AgentContent) -> Result<AgentContent> {
    let mut c = c.clone();
    c.name = line("name", &c.name, NAME_MAX)?;
    if c.name.is_empty() {
        return invalid("Give the agent a name.");
    }
    c.purpose = line("purpose", &c.purpose, PURPOSE_MAX)?;
    c.prompt = c.prompt.trim().to_string();
    if c.prompt.is_empty() {
        return invalid("The prompt cannot be empty.");
    }
    if c.prompt.chars().count() > PROMPT_MAX {
        return invalid(format!(
            "The prompt is too long. The limit is {PROMPT_MAX} characters."
        ));
    }
    let clean = |v: Option<String>| v.map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    c.model = clean(c.model);
    c.effort = clean(c.effort);
    if let Some(model) = &c.model {
        word("a model", model)?;
    }
    if let Some(effort) = &c.effort {
        word("an effort", effort)?;
    }
    if let Some(bad) = c
        .tools
        .iter()
        .flatten()
        .find(|t| !TOOLS.contains(&t.as_str()))
    {
        return invalid(format!(
            "\"{bad}\" is not a tool of an agent. Use {}.",
            TOOLS.join(", ")
        ));
    }
    match c.provider {
        ProviderId::Claude => {
            if c.turn_tokens.is_some() {
                return invalid(
                    "Claude has a limit in dollars, not in tokens. Leave the token limit empty.",
                );
            }
            // The same model on each machine, whatever the default of Claude Code is.
            let model = c
                .model
                .get_or_insert_with(|| super::text::DEFAULT_MODEL.into());
            if model.starts_with("gpt-") {
                return invalid(format!("{model} is not a model of Claude."));
            }
            if let Some(e) = c.effort.as_deref().filter(|e| !CLAUDE_EFFORTS.contains(e)) {
                return invalid(format!(
                    "\"{e}\" is not an effort of Claude. Use one of: {}.",
                    CLAUDE_EFFORTS.join(", ")
                ));
            }
        }
        ProviderId::Codex => {
            let model = c.model.as_deref().unwrap_or_default();
            if model.starts_with("claude") || CLAUDE_MODELS.iter().any(|(id, _)| *id == model) {
                return invalid(format!("{model} is not a model of {}.", c.provider.label()));
            }
            if let Some(n) = c.turn_tokens
                && !(CODEX_TURN_TOKENS_MIN..=CODEX_TURN_TOKENS_MAX).contains(&n)
            {
                return invalid(format!(
                    "The token limit must be from {CODEX_TURN_TOKENS_MIN} to {CODEX_TURN_TOKENS_MAX}."
                ));
            }
        }
    }
    for t in &c.triggers {
        match t {
            Trigger::Schedule { at, .. } if !time(at) => {
                return invalid(format!("\"{at}\" is not a time. Use one such as 09:00."));
            }
            Trigger::Commit { branch: Some(b) } if b.trim().is_empty() || b.contains(' ') => {
                return invalid(format!("\"{b}\" is not a branch."));
            }
            _ => {}
        }
    }
    Ok(c)
}

/// An id that is free in `product`, made from a name: `Release watcher` gives `release-watcher`.
/// An id has only letters.
pub fn free_id(c: &Connection, product: &str, name: &str) -> Result<String> {
    let plain: String = name
        .chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            c => c,
        })
        .collect();
    let words: Vec<&str> = plain
        .split(|c: char| !c.is_ascii_lowercase())
        .filter(|w| !w.is_empty())
        .take(4)
        .collect();
    let base = if words.is_empty() {
        "agent".to_string()
    } else {
        words.join("-")
    };
    let taken = |id: &str| -> Result<bool> {
        Ok(super::templates::is_template(id)
            || super::find(c, product, id)?.is_some()
            || super::find(c, super::ALL, id)?.is_some())
    };
    let mut id = base.clone();
    let mut n = 0u32;
    while taken(&id)? {
        // An id has no digits: `watcher-b`, `watcher-c`, then `watcher-ba`.
        n += 1;
        let mut left = n;
        let mut tail = Vec::new();
        while left > 0 {
            tail.insert(0, (b'a' + (left % 26) as u8) as char);
            left /= 26;
        }
        id = format!("{base}-{}", tail.into_iter().collect::<String>());
    }
    Ok(id)
}
