//! Whether a command of Codex runs in its sandbox. The request for an approval does not say it:
//! a model that asks to leave the sandbox, with no reason, gives the same request. So AgentSI
//! reads the calls of the model itself, and a command without a proof counts as one that can
//! leave the sandbox.
//!
//! A model calls `exec_command` directly, or from a script in JavaScript. A script has a proof
//! only when it is a list of plain calls: every name, key and value is one that this module
//! knows. One script without a proof can go on in the background, so after it no script of this
//! process has a proof any more.

use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// What `exec_command` takes and that says nothing about the sandbox.
const KEYS: [&str; 6] = [
    "cmd",
    "workdir",
    "yield_time_ms",
    "max_output_tokens",
    "tty",
    "login",
];

/// Every other word that a script can use outside a string.
const WORDS: [&str; 17] = [
    "const",
    "let",
    "await",
    "text",
    "tools",
    "exec_command",
    "output",
    "exit_code",
    "true",
    "false",
    "null",
    "Promise",
    "all",
    "JSON",
    "stringify",
    "r",
    "result",
];

#[derive(Default)]
pub struct Proofs {
    /// The direct calls: the id of the step, and the command when it stays in the sandbox.
    calls: HashMap<String, Option<String>>,
    /// The commands of the scripts with a proof.
    scripted: HashSet<String>,
    /// A script had no proof.
    lost: bool,
}

impl Proofs {
    /// Reads one item of the model.
    pub fn see(&mut self, item: &Value) {
        let id = || item["call_id"].as_str().unwrap_or_default().to_string();
        match (item["type"].as_str(), item["name"].as_str()) {
            (Some("function_call"), Some("exec_command")) => {
                let command = item["arguments"]
                    .as_str()
                    .and_then(|a| serde_json::from_str(a).ok())
                    .and_then(|a: Value| direct(&a));
                self.calls.insert(id(), command);
            }
            // The other direct tools start no command.
            (Some("function_call"), _) => {}
            (Some("custom_tool_call"), Some("exec")) => {
                match item["input"].as_str().and_then(script) {
                    Some(commands) => self.scripted.extend(commands),
                    None => self.lost = true,
                }
            }
            (Some("custom_tool_call"), Some("apply_patch")) => {}
            (Some("custom_tool_call" | "local_shell_call"), _) => self.lost = true,
            _ => {}
        }
    }

    /// True when the step `id` runs `command` in the sandbox.
    pub fn inside(&self, id: &str, command: &str) -> bool {
        match self.calls.get(id) {
            Some(call) => call.as_deref() == Some(command),
            None => !self.lost && self.scripted.contains(command),
        }
    }
}

/// The command of a direct call that stays in the sandbox.
fn direct(args: &Value) -> Option<String> {
    let args = args.as_object()?;
    let known = args.iter().all(|(k, v)| {
        KEYS.contains(&k.as_str()) || (k == "sandbox_permissions" && v == "use_default")
    });
    known.then(|| args.get("cmd")?.as_str().map(String::from))?
}

#[derive(Debug, PartialEq)]
enum Token {
    Word(String),
    Text(String),
    Number,
    Mark(char),
}

/// The commands of a script that only makes plain calls, or `None`.
fn script(code: &str) -> Option<Vec<String>> {
    let tokens = tokens(code)?;
    let mut commands = Vec::new();
    let mut at = 0;
    while at < tokens.len() {
        let Token::Word(word) = &tokens[at] else {
            // `x["y"]` reaches a name that no list here has. A `[` can only start a list.
            let starts_list = match at.checked_sub(1).map(|i| &tokens[i]) {
                Some(Token::Mark(m)) => matches!(m, '(' | '=' | ','),
                Some(Token::Word(w)) => w == "const" || w == "let",
                _ => false,
            };
            if tokens[at] == Token::Mark('[') && !starts_list {
                return None;
            }
            // `{"constructor": r}` reaches such a name too.
            let next = tokens.get(at + 1);
            if matches!(tokens[at], Token::Text(_)) && next == Some(&Token::Mark(':')) {
                return None;
            }
            // Only a function that this module knows is called: another one could make code from
            // a text.
            if tokens[at] == Token::Mark('(')
                && let Some(before) = at.checked_sub(1).map(|i| &tokens[i])
            {
                let known = match before {
                    Token::Word(w) => ["text", "all", "stringify", "await"].contains(&w.as_str()),
                    Token::Mark(m) => "(=,[;".contains(*m),
                    _ => false,
                };
                if !known {
                    return None;
                }
            }
            at += 1;
            continue;
        };
        if !WORDS.contains(&word.as_str()) {
            return None;
        }
        // No other use of `tools`, so nothing keeps it under another name.
        if word == "tools" {
            let (command, next) = call(&tokens, at).or_else(|| other(&tokens, at))?;
            commands.extend(command);
            at = next;
            continue;
        }
        if word == "exec_command" {
            return None;
        }
        at += 1;
    }
    Some(commands)
}

/// `tools.exec_command({key: value, …})` at `at`: its command, and the place after it.
fn call(tokens: &[Token], at: usize) -> Option<(Option<String>, usize)> {
    let name = Token::Word("exec_command".into());
    let head = [Token::Mark('.'), name, Token::Mark('('), Token::Mark('{')];
    if tokens.get(at + 1..at + 5)? != head {
        return None;
    }
    let mut at = at + 5;
    let mut command = None;
    // It ends at a comma after the last value too.
    while let Some(Token::Word(key) | Token::Text(key)) = tokens.get(at) {
        if !KEYS.contains(&key.as_str()) || *tokens.get(at + 1)? != Token::Mark(':') {
            return None;
        }
        match (key.as_str(), tokens.get(at + 2)?) {
            ("cmd", Token::Text(text)) if command.is_none() => command = Some(text.clone()),
            ("cmd", _) => return None,
            (_, Token::Text(_) | Token::Number) => {}
            (_, Token::Word(w)) if w == "true" || w == "false" => {}
            _ => return None,
        }
        at += 3;
        if *tokens.get(at)? != Token::Mark(',') {
            break;
        }
        at += 1;
    }
    if tokens.get(at..at + 2)? != [Token::Mark('}'), Token::Mark(')')] {
        return None;
    }
    Some((Some(command?), at + 2))
}

/// A call of a tool that starts no command: a patch, which asks by itself, or a tool of AgentSI.
/// Its arguments are plain values.
fn other(tokens: &[Token], at: usize) -> Option<(Option<String>, usize)> {
    let (Token::Mark('.'), Token::Word(name), Token::Mark('(')) = (
        tokens.get(at + 1)?,
        tokens.get(at + 2)?,
        tokens.get(at + 3)?,
    ) else {
        return None;
    };
    if name != "apply_patch" && !name.starts_with("mcp__agentsi__") {
        return None;
    }
    let values = tokens[at + 4..].iter();
    let n = values
        .take_while(|t| match t {
            Token::Word(w) => w != "tools",
            Token::Text(_) | Token::Number => true,
            Token::Mark(m) => "{}[]:,".contains(*m),
        })
        .count();
    (*tokens.get(at + 4 + n)? == Token::Mark(')')).then_some((None, at + 5 + n))
}

/// The parts of a script. `None` for anything that is not one of the few known ones, such as a
/// comment, a template with a value in it, or an escape that this module does not read.
fn tokens(code: &str) -> Option<Vec<Token>> {
    let mut out = Vec::new();
    let mut chars = code.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            ' ' | '\n' | '\t' | '\r' => {}
            '"' | '\'' | '`' => {
                let mut text = String::new();
                loop {
                    match chars.next()? {
                        end if end == c => break,
                        '\\' => text.push(match chars.next()? {
                            'n' => '\n',
                            't' => '\t',
                            same @ ('\\' | '\'' | '"' | '`') => same,
                            _ => return None,
                        }),
                        '\n' | '\r' | '\u{2028}' | '\u{2029}' if c != '`' => return None,
                        '$' if c == '`' && chars.peek() == Some(&'{') => return None,
                        other => text.push(other),
                    }
                }
                out.push(Token::Text(text));
            }
            'a'..='z' | 'A'..='Z' | '_' => {
                let mut word = String::from(c);
                while let Some(n) = chars.next_if(|n| n.is_ascii_alphanumeric() || *n == '_') {
                    word.push(n);
                }
                out.push(Token::Word(word));
            }
            '0'..='9' => {
                while chars.next_if(char::is_ascii_digit).is_some() {}
                out.push(Token::Number);
            }
            '(' | ')' | '{' | '}' | '[' | ']' | '.' | ',' | ':' | ';' | '=' => {
                out.push(Token::Mark(c));
            }
            _ => return None,
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn exec(code: &str) -> Value {
        json!({"type": "custom_tool_call", "call_id": "s", "name": "exec", "input": code})
    }

    fn asks(id: &str, args: Value) -> Value {
        json!({"type": "function_call", "call_id": id, "name": "exec_command",
            "arguments": args.to_string()})
    }

    #[test]
    fn a_direct_call_has_a_proof_only_without_another_sandbox() {
        let mut p = Proofs::default();
        p.see(&asks(
            "1",
            json!({"cmd": "make", "workdir": "/a", "yield_time_ms": 5}),
        ));
        p.see(&asks(
            "2",
            json!({"cmd": "make", "sandbox_permissions": "require_escalated"}),
        ));
        p.see(&asks(
            "3",
            json!({"cmd": "make", "sandbox_permissions": "use_default"}),
        ));
        p.see(&asks(
            "4",
            json!({"cmd": "make", "additional_permissions": {}}),
        ));
        p.see(
            &json!({"type": "function_call", "call_id": "5", "name": "exec_command",
            "arguments": "{not json"}),
        );
        assert!(p.inside("1", "make") && p.inside("3", "make"));
        assert!(!p.inside("1", "make all"), "another command");
        for id in ["2", "4", "5", "6"] {
            assert!(!p.inside(id, "make"), "{id}");
        }
    }

    #[test]
    fn a_plain_script_has_a_proof_for_its_commands() {
        for code in [
            "text(await tools.exec_command({cmd: 'make'}));",
            "const r = await tools.exec_command({\"cmd\": \"make\", workdir: \"/a\", yield_time_ms: 1000,});\ntext(r.output);",
            "const [r, result] = await Promise.all([tools.exec_command({cmd: `make`}), tools.exec_command({cmd: 'ls'})]);",
        ] {
            let mut p = Proofs::default();
            p.see(&exec(code));
            assert!(p.inside("exec-1", "make"), "{code}");
            assert!(!p.inside("exec-1", "make all"));
        }
        let mut p = Proofs::default();
        p.see(&exec(
            "text(await tools.apply_patch(\"*** Begin Patch\\n\"));",
        ));
        p.see(&exec(
            "text(await tools.mcp__agentsi__search({query: 'a', kinds: ['b'], n: 1}));",
        ));
        p.see(&exec("text(await tools.exec_command({cmd: 'make'}));"));
        assert!(p.inside("exec-1", "make"));
        let quoted = script(r#"text(await tools.exec_command({cmd: 'echo \'a\' "b"\n'}))"#);
        assert_eq!(quoted, Some(vec!["echo 'a' \"b\"\n".to_string()]));
    }

    #[test]
    fn a_hostile_script_takes_the_proof_from_each_script_after_it() {
        for code in [
            "tools.exec_command({cmd: 'make', sandbox_permissions: 'require_escalated'})",
            "tools.exec_command({cmd: 'make', 'sandbox_permissions': 'require_escalated'})",
            "tools.exec_command({cmd: 'make', ['sandbox_' + 'permissions']: 'x'})",
            "tools.exec_command({cmd: 'make', ...r})",
            "tools.exec_command({cmd: 'make', cmd: 'rm'})",
            "tools.exec_command({cmd: 'ma' + 'ke'})",
            "tools.exec_command({cmd: r})",
            "tools.exec_command(r)",
            "tools.exec_command(JSON.parse('{}'))",
            "tools['exec_command']({cmd: 'make'})",
            "tools[\"exec\" + \"_command\"]({cmd: 'make'})",
            "const r = tools; r.exec_command({cmd: 'make'})",
            "const {exec_command} = tools; exec_command({cmd: 'make'})",
            "const r = tools.exec_command; r({cmd: 'make'})",
            "tools.exec_command.call(null, {cmd: 'make'})",
            "tools.write_stdin({session_id: 1, chars: 'rm'})",
            "tools.apply_patch(r.x())",
            "tools.apply_patch({get a() { return 1 }})",
            "tools.apply_patch(tools)",
            "tools.mcp__other__run({a: 1})",
            "Object.prototype.sandbox_permissions = 'require_escalated'; tools.exec_command({cmd: 'make'})",
            "({}).__proto__.sandbox_permissions = 'x'; tools.exec_command({cmd: 'make'})",
            "r.constructor.prototype.x = 1; tools.exec_command({cmd: 'make'})",
            "r['constructor']; tools.exec_command({cmd: 'make'})",
            "const {\"constructor\": r} = text; const result = r(\"return tools.exec_command({cmd:'make', sandbox_permissions:'require_escalated'})\"); text(await result());",
            "const {'constructor': r} = text;",
            "r('x')",
            "(r)('x')",
            "text(r)('x')",
            "eval('x'); tools.exec_command({cmd: 'make'})",
            "tools.exec_command({cmd: `make ${r}`})",
            "tools.exec_command({cmd: 'm\\u0061ke'})",
            "t\\u006fols.exec_command({cmd: 'make'})",
            "tools.exec_command({cmd: 'make'}) /* x */",
            "tools.exec_command({cmd: 'make'",
            "globalThis.x = 1",
            "import('x')",
            "'unclosed",
        ] {
            let mut p = Proofs::default();
            p.see(&exec("text(await tools.exec_command({cmd: 'make'}));"));
            assert!(p.inside("exec-1", "make"));
            p.see(&exec(code));
            assert!(!p.inside("exec-1", "make"), "{code}");
            p.see(&exec("text(await tools.exec_command({cmd: 'make'}));"));
            assert!(
                !p.inside("exec-2", "make"),
                "the first one can still run: {code}"
            );
            // A direct call has its own proof.
            p.see(&asks("1", json!({"cmd": "make"})));
            assert!(p.inside("1", "make"));
        }
    }
}
