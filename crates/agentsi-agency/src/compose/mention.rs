//! The names after `@` in a message.

use regex::Regex;
use std::sync::LazyLock;

/// Someone that a message names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mention {
    /// The id of an agent.
    Agent(String),
    /// `@all`: a meeting of the agents of the project, in this conversation.
    All,
}

/// Who `text` names, each one once and in order. `agents` has the id and the name of each one.
/// `attached` has the words after `@` that name an attachment.
///
/// A name counts at the start of a word only, so an address such as `ada@dev` names nobody. The
/// longest name wins, so `@dev.api` is not `@dev`.
pub fn mentions(text: &str, agents: &[(String, String)], attached: &[&str]) -> Vec<Mention> {
    let lower = text.to_lowercase();
    let mut names: Vec<(String, Mention)> = vec![("all".into(), Mention::All)];
    for (id, name) in agents {
        for word in [id, name] {
            names.push((word.to_lowercase(), Mention::Agent(id.clone())));
        }
    }
    names.sort_by_key(|(word, _)| std::cmp::Reverse(word.len()));
    let mut found = Vec::new();
    for (at, _) in lower.match_indices('@') {
        let before = lower[..at].chars().next_back();
        if before.is_some_and(|c| c.is_alphanumeric() || "._-/@`".contains(c)) {
            continue;
        }
        let rest = &lower[at + 1..];
        let is_word =
            |word: &str| !word.is_empty() && rest.starts_with(word) && ends(&rest[word.len()..]);
        if attached.iter().any(|a| is_word(&a.to_lowercase())) {
            continue;
        }
        if let Some((_, who)) = names.iter().find(|(word, _)| is_word(word))
            && !found.contains(who)
        {
            found.push(who.clone());
        }
    }
    found
}

/// The text with no `@all`: what the agents of a meeting are asked.
pub fn without_all(text: &str) -> String {
    static ALL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(^|[^\p{Alphabetic}\p{N}._\-/@`])@all($|[^\p{Alphabetic}\p{N}\-_/])")
            .expect("the pattern is valid")
    });
    let text = ALL.replace_all(text, "$1$2");
    text.trim_start_matches(|c: char| c.is_whitespace() || ",:;.".contains(c))
        .trim_end()
        .to_string()
}

/// The word before `rest` is complete. A dot ends it only at the end of a sentence.
fn ends(rest: &str) -> bool {
    let mut chars = rest.chars();
    match chars.next() {
        None => true,
        Some('.') => chars.next().is_none_or(|c| !c.is_alphanumeric()),
        Some(c) => !(c.is_alphanumeric() || "-_/".contains(c)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(text: &str) -> Vec<Mention> {
        let agents = [
            ("dev", "Developer"),
            ("dev.api", "API developer"),
            ("release-watcher", "Release watcher"),
        ]
        .map(|(id, name)| (id.to_string(), name.to_string()));
        mentions(text, &agents, &["docs/dev", "qa"])
    }

    #[test]
    fn a_message_names_agents_by_id_or_by_name() {
        let agent = |id: &str| Mention::Agent(id.into());
        for (text, want) in [
            ("@dev look at this", vec![agent("dev")]),
            ("Ask @dev.api, please", vec![agent("dev.api")]),
            ("Ask @dev. Then stop.", vec![agent("dev")]),
            (
                "(@Release Watcher) and @DEV",
                vec![agent("release-watcher"), agent("dev")],
            ),
            ("@dev and @developer", vec![agent("dev")]),
            ("@all What now?", vec![Mention::All]),
        ] {
            assert_eq!(named(text), want, "{text}");
        }
        for nobody in [
            "ada@dev",
            "@devops",
            "@dev/readme.md",
            "@dev.rs",
            "@docs/dev",
            "@qa",
            "@ dev",
            "`@dev`",
            "@allow",
            "@",
        ] {
            assert_eq!(named(nobody), [], "{nobody}");
        }
    }

    #[test]
    fn a_meeting_is_asked_the_question_with_no_all() {
        for (text, want) in [
            ("@all What now?", "What now?"),
            ("@ALL, what now?", "what now?"),
            ("What do you think, @all?", "What do you think, ?"),
            ("@all: write to ada@all.com", "write to ada@all.com"),
            ("@allow it", "@allow it"),
            ("@all", ""),
            ("@all\n\nOne\nTwo", "One\nTwo"),
        ] {
            assert_eq!(without_all(text), want, "{text}");
        }
    }
}
