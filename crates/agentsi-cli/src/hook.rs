//! `agentsi hook pre-tool-use`: the push guard. It is a port of
//! the Node guard of version 0.2.0. When the Bash command of a tool call runs
//! `git push` or `gh pr create`, or a command of `agentsi` that decides for the
//! owner, it prints an `ask` decision. For any other
//! command, or a payload that it cannot read, it prints nothing. It always
//! exits with 0, so the normal permission flow decides.
//!
//! The port keeps the quirks of the Node tokenizer on purpose: a verdict that
//! differs is a push that goes through. `tests/push_guard.rs` holds the table
//! of the Node test and the verdicts that the Node guard gave on more cases.

use crate::commands::Fail;
use serde_json::{Value, json};
use std::io::Read;

pub const USAGE: &str = "agentsi hook pre-tool-use";

const OWNER_REASON: &str = "AgentSI: this command decides for the owner or gives a right. Confirm only if you asked for it.";

const REASON: &str = "AgentSI: this command publishes code (push or pull request). Confirm only if the owner asked for it explicitly.";

pub fn run(argv: &[String]) -> Result<i32, Fail> {
    match argv {
        [event] if event == "pre-tool-use" => {
            let mut input = Vec::new();
            // A payload that cannot be read is not a push.
            // The whole payload, as the Node guard reads it: a cut payload would not parse,
            // and the push in it would go through.
            let _ = std::io::stdin().lock().read_to_end(&mut input);
            if let Some(out) = answer(&input) {
                print!("{out}");
            }
            Ok(0)
        }
        _ => Err(Fail::Usage("Unknown hook event.".into())),
    }
}

/// The text to print for a hook payload, or `None` when nothing is guarded.
pub fn answer(payload: &[u8]) -> Option<String> {
    // Node decodes bad bytes to U+FFFD and goes on.
    let value: Value = serde_json::from_str(&String::from_utf8_lossy(payload)).ok()?;
    let command = value.get("tool_input")?.get("command")?.as_str()?;
    decision(command).map(|d| d.to_string())
}

pub fn decision(command: &str) -> Option<Value> {
    let reason = if is_guarded(command) {
        REASON
    } else if any_command(command, &decides) {
        OWNER_REASON
    } else {
        return None;
    };
    Some(json!({"hookSpecificOutput": {
        "hookEventName": "PreToolUse",
        "permissionDecision": "ask",
        "permissionDecisionReason": reason,
    }}))
}

fn is_separator(c: char) -> bool {
    matches!(c, ';' | '|' | '&' | '\n' | '(' | ')')
}

/// The `\s` of JavaScript.
fn is_space(c: char) -> bool {
    (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}'
}

/// Splits a command line into words and operators. Quotes group words and
/// hide operators. A comment ends the line. An empty quoted string is no word.
fn tokenize(command: &[char]) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut word = String::new();
    let mut quote: Option<char> = None;
    let flush = |word: &mut String, tokens: &mut Vec<String>| {
        if !word.is_empty() {
            tokens.push(std::mem::take(word));
        }
    };
    let at = |i: usize| command.get(i).copied();
    let mut i = 0;
    while i < command.len() {
        let c = command[i];
        if let Some(q) = quote {
            if c == q {
                quote = None;
            } else if c == '\\' && q == '"' && i + 1 < command.len() {
                i += 1;
                word.push(command[i]);
            } else {
                word.push(c);
            }
        } else if c == '$' && word.is_empty() && matches!(at(i + 1), Some('\'' | '"')) {
            // `$'...'` and `$"..."`: the `$` is dropped.
        } else if c == '\'' || c == '"' {
            quote = Some(c);
        } else if c == '\\' && at(i + 1) == Some('\n') {
            flush(&mut word, &mut tokens);
            i += 1;
        } else if c == '\\' && i + 1 < command.len() {
            i += 1;
            word.push(command[i]);
        } else if c == '#' && word.is_empty() {
            while i + 1 < command.len() && command[i + 1] != '\n' {
                i += 1;
            }
        } else if is_separator(c) {
            flush(&mut word, &mut tokens);
            match (c, at(i + 1)) {
                ('&', Some('&')) => {
                    tokens.push("&&".into());
                    i += 1;
                }
                ('|', Some('|')) => {
                    tokens.push("||".into());
                    i += 1;
                }
                _ => tokens.push(c.to_string()),
            }
        } else if is_space(c) {
            flush(&mut word, &mut tokens);
        } else {
            word.push(c);
        }
        i += 1;
    }
    flush(&mut word, &mut tokens);
    tokens
}

/// The `$(...)` and backtick substitutions that the shell runs, at one nesting
/// level. Single quotes keep everything literal. Double quotes hide
/// parentheses but not substitutions. With `nested`, the scan stops at the `)`
/// that closes `$(`. Returns the index where it stopped and the bodies.
fn scan(command: &[char], from: usize, nested: bool) -> (usize, Vec<String>) {
    let mut found = Vec::new();
    let (mut depth, mut single, mut double) = (1, false, false);
    let mut i = from;
    while i < command.len() {
        let c = command[i];
        if single {
            single = c != '\'';
        } else if c == '\\' {
            i += 1;
        } else if c == '\'' && !double {
            single = true;
        } else if c == '"' {
            double = !double;
        } else if c == '$' && command.get(i + 1) == Some(&'(') {
            let (end, _) = scan(command, i + 2, true);
            found.push(command[i + 2..end].iter().collect());
            i = end;
        } else if c == '`' {
            let mut body = String::new();
            i += 1;
            while i < command.len() && command[i] != '`' {
                if command[i] == '\\' && command.get(i + 1) == Some(&'`') {
                    i += 1;
                }
                body.push(command[i]);
                i += 1;
            }
            found.push(body);
        } else if nested && !double && c == '(' {
            depth += 1;
        } else if nested && !double && c == ')' {
            depth -= 1;
            if depth == 0 {
                return (i, found);
            }
        }
        i += 1;
    }
    (command.len(), found)
}

/// The first word after the options, and the word after it. `with_arg`
/// options take the next word.
fn subcommand<'a>(words: &'a [String], with_arg: &[&str]) -> Option<(&'a str, Option<&'a str>)> {
    let mut i = 0;
    while i < words.len() {
        if !words[i].starts_with('-') {
            return Some((&words[i], words.get(i + 1).map(String::as_str)));
        }
        if with_arg.contains(&words[i].as_str()) {
            i += 1;
        }
        i += 1;
    }
    None
}

/// `-c`, `-lc`: the `/^-[a-z]*c$/` of the Node guard.
fn is_command_flag(t: &str) -> bool {
    t.strip_prefix('-')
        .and_then(|s| s.strip_suffix('c'))
        .is_some_and(|s| s.chars().all(|c| c.is_ascii_lowercase()))
}

/// The commands of `agentsi` that are a yes or a no of the owner, or that give a right. An allow
/// rule for all of `agentsi` must not give these to a model. `None`: each use of the command.
const OWNER_COMMANDS: [(&str, Option<&[&str]>); 6] = [
    ("decide", None),
    (
        "agents",
        Some(&["new", "edit", "copy", "on", "back", "restore", "apply"]),
    ),
    ("settings", Some(&["set"])),
    ("roles", Some(&["apply"])),
    ("triggers", Some(&["on", "limits", "mark"])),
    (
        "story",
        Some(&[
            "approve", "run", "accept", "reject", "discard", "changes", "result", "_exec",
        ]),
    ),
];

fn decides(name: &str, rest: &[String]) -> bool {
    if name != "agentsi" {
        return false;
    }
    let end = rest
        .iter()
        .position(|w| w.chars().all(is_separator))
        .unwrap_or(rest.len());
    let rest = &rest[..end];
    let Some(at) = rest
        .iter()
        .position(|w| OWNER_COMMANDS.iter().any(|(command, _)| w == command))
    else {
        return false;
    };
    OWNER_COMMANDS.iter().any(|(command, verbs)| {
        rest[at] == *command
            && verbs.is_none_or(|verbs| rest[at + 1..].iter().any(|w| verbs.contains(&w.as_str())))
    })
}

fn publishes(name: &str, rest: &[String]) -> bool {
    match name {
        "git" => subcommand(rest, &["-C", "-c", "--git-dir", "--work-tree"])
            .is_some_and(|(a, _)| a == "push"),
        "gh" => subcommand(rest, &["-R", "--repo"])
            .is_some_and(|(a, b)| a == "pr" && b == Some("create")),
        _ => false,
    }
}

/// True when the command line runs `git push` or `gh pr create`.
pub fn is_guarded(command: &str) -> bool {
    any_command(command, &publishes)
}

/// True when `wanted` knows a program of the command line, with the words after it. It looks at
/// every word, so a wrapper such as `time`, `env -i` or `xargs` does not hide
/// the command. A word inside a quoted string does not count, except the
/// string that follows `-c` or `eval`, which is a command line itself. A
/// `$(...)` or backtick substitution is a command line too, also inside double
/// quotes.
fn any_command(command: &str, wanted: &dyn Fn(&str, &[String]) -> bool) -> bool {
    let chars: Vec<char> = command.chars().collect();
    let tokens = tokenize(&chars);
    if scan(&chars, 0, false)
        .1
        .iter()
        .any(|s| any_command(s, wanted))
    {
        return true;
    }
    tokens.iter().enumerate().any(|(i, t)| {
        let name = t.rsplit('/').next().unwrap_or("");
        let rest = &tokens[i + 1..];
        wanted(name, rest)
            || ((t == "eval" || is_command_flag(t))
                && rest.first().is_some_and(|inner| any_command(inner, wanted)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_verdict_of_the_owner_asks_and_a_read_does_not() {
        for asks in [
            "agentsi decide 4 approve",
            "agentsi story changes S001 'more'",
            "agentsi --product p decide 4 reject",
            "~/.local/bin/agentsi story accept S001",
            "agentsi triggers on qa --trigger 1",
            "agentsi agents edit dev --access work",
            "true && agentsi story run S001",
            "agentsi settings set voice.on true",
            "sh -c 'agentsi story approve S001'",
        ] {
            let d = decision(asks).expect(asks);
            assert_eq!(d["hookSpecificOutput"]["permissionDecision"], "ask");
        }
        for reads in [
            "agentsi desk",
            "agentsi story list",
            "agentsi story show S001",
            "agentsi story list && npm run test",
            "agentsi triggers",
            "agentsi triggers off",
            "agentsi agents",
            "agentsi decision add x",
            "echo decide",
        ] {
            assert_eq!(decision(reads), None, "{reads}");
        }
    }
}
