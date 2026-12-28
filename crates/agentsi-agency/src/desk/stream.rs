//! Reads one stdout line of the desk process: a text delta, the items of an assistant
//! message, or the end of a reply.

use super::args::MCP_SERVER;
use agentsi_proto::desk_session_api::DeskItem;
use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::path::Path;

/// The first Claude Code whose resumed `claude -p` counts on from the saved total.
const RESTORES_TOTAL: [u32; 3] = [2, 1, 277];

/// What one stream line gives.
#[derive(Debug, Clone, PartialEq)]
pub enum Out {
    /// The next text of the reply that streams.
    Delta(String),
    /// An item to store: `reply`, `tool` or `end`.
    Item(DeskItem),
    /// Claude Code could not authenticate. An `end` item follows.
    AuthError,
}

/// Reads the lines of one process.
#[derive(Debug, Default)]
pub struct Reader {
    /// The last running total of the process. `result` lines give a total, not a turn cost.
    total_usd: f64,
}

impl Reader {
    /// A reader for a process that is about to start. `claude` is its version, and `config` is
    /// the configuration folder of Claude Code. Call it before the start.
    pub fn for_session(claude: Option<[u32; 3]>, config: &Path, session: &str) -> Reader {
        let total_usd = if claude >= Some(RESTORES_TOTAL) {
            saved_total(config, session)
        } else {
            0.0
        };
        Reader { total_usd }
    }

    /// The items of one stream-json line. A line that is not JSON, or of another type, gives
    /// none.
    pub fn read(&mut self, line: &str) -> Vec<Out> {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            return Vec::new();
        };
        match v["type"].as_str() {
            Some("stream_event") => delta(&v["event"]).into_iter().collect(),
            Some("assistant") => assistant(&v),
            Some("result") => {
                let cost = self.turn_cost(v["total_cost_usd"].as_f64().unwrap_or(0.0));
                result(&v, cost)
            }
            _ => Vec::new(),
        }
    }

    /// The cost since the last total. A failed turn can give a zero total, which says nothing.
    /// Any other total below the last one means that the count started again at zero.
    fn turn_cost(&mut self, total: f64) -> f64 {
        if total <= 0.0 {
            return 0.0;
        }
        let last = std::mem::replace(&mut self.total_usd, total);
        if total < last { total } else { total - last }
    }
}

/// The total that a resume restores: the last `cost-state` entry of the transcript, or zero.
/// Claude Code writes one when it ends by itself, and none when the core kills it. The format
/// is internal to Claude Code, so an entry that does not read counts as none.
fn saved_total(config: &Path, session: &str) -> f64 {
    let Ok(projects) = std::fs::read_dir(config.join("projects")) else {
        return 0.0;
    };
    let name = format!("{session}.jsonl");
    projects
        .flatten()
        .find_map(|p| std::fs::File::open(p.path().join(&name)).ok())
        .into_iter()
        .flat_map(|f| BufReader::new(f).lines().map_while(Result::ok))
        .filter(|l| l.contains("\"cost-state\""))
        .filter_map(|l| serde_json::from_str::<Value>(&l).ok())
        .filter(|v| v["type"] == "cost-state")
        .filter_map(|v| v["totalCostUSD"].as_f64())
        .last()
        .unwrap_or(0.0)
}

fn delta(event: &Value) -> Option<Out> {
    if event["type"] != "content_block_delta" || event["delta"]["type"] != "text_delta" {
        return None;
    }
    let text = event["delta"]["text"].as_str()?;
    (!text.is_empty()).then(|| Out::Delta(text.to_string()))
}

fn assistant(v: &Value) -> Vec<Out> {
    let mut out = Vec::new();
    if v["error"].as_str() == Some("authentication_failed") {
        out.push(Out::AuthError);
    }
    let blocks = v["message"]["content"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    for b in blocks {
        match b["type"].as_str() {
            Some("text") => {
                let text = b["text"].as_str().unwrap_or_default();
                if !text.trim().is_empty() {
                    out.push(Out::Item(DeskItem::Reply {
                        text: text.to_string(),
                    }));
                }
            }
            Some("tool_use") => {
                let name = b["name"].as_str().unwrap_or("tool");
                if !is_show_tool(name) {
                    out.push(Out::Item(DeskItem::Tool {
                        line: tool_line(name, &b["input"]),
                    }));
                }
            }
            _ => {}
        }
    }
    out
}

fn result(v: &Value, cost_usd: f64) -> Vec<Out> {
    let failed = v["is_error"].as_bool() == Some(true);
    let error = failed.then(|| crate::story::claude::error_text(v));
    let mut out = Vec::new();
    if error.as_deref().is_some_and(is_auth_error) {
        out.push(Out::AuthError);
    }
    out.push(Out::Item(DeskItem::End {
        cost_usd,
        duration_ms: v["duration_ms"].as_f64().unwrap_or(0.0).max(0.0).round() as u64,
        error,
    }));
    out
}

/// A `show_*` tool of the AgentSI server. Its view item comes from `desk.show`, so its
/// tool use makes no item.
pub fn is_show_tool(name: &str) -> bool {
    name.strip_prefix(&format!("mcp__{MCP_SERVER}__"))
        .is_some_and(|t| t.starts_with("show_"))
}

/// One line for a tool use, as the meeting screen writes it: `Read: docs/a.md`. A tool of the
/// AgentSI server shows its words: `mcp__agentsi__pending_decisions` gives `Pending decisions`.
pub fn tool_line(name: &str, input: &Value) -> String {
    let name = match name.strip_prefix(&format!("mcp__{MCP_SERVER}__")) {
        Some(tool) => words(tool),
        None => name.to_string(),
    };
    let arg = ["file_path", "pattern", "query", "path"]
        .iter()
        .find_map(|k| input.get(*k).and_then(Value::as_str));
    match arg {
        Some(arg) => format!("{name}: {arg}"),
        None => name.to_string(),
    }
}

/// `pending_decisions` gives `Pending decisions`.
fn words(tool: &str) -> String {
    let text = tool.replace('_', " ");
    let mut chars = text.chars();
    chars.next().map_or(String::new(), |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// True for the error text of a reply that Claude Code could not authenticate.
pub fn is_auth_error(text: &str) -> bool {
    let t = text.to_lowercase();
    [
        "/login",
        "invalid api key",
        "authentication_error",
        "authentication failed",
        "oauth token",
        "not logged in",
    ]
    .iter()
    .any(|k| t.contains(k))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn read_line(line: &str) -> Vec<Out> {
        Reader::default().read(line)
    }

    /// The costs that `reader` gives for these running totals.
    fn costs(mut reader: Reader, totals: &[f64]) -> Vec<f64> {
        totals
            .iter()
            .flat_map(|t| reader.read(&json!({"type": "result", "total_cost_usd": t}).to_string()))
            .filter_map(|o| match o {
                Out::Item(DeskItem::End { cost_usd, .. }) => Some(cost_usd),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_turn_costs_the_difference_of_the_totals_and_never_less_than_zero() {
        assert_eq!(
            costs(Reader::default(), &[0.25, 0.75, 0.75]),
            [0.25, 0.5, 0.0]
        );
        // A failed turn with a zero total does not lose the last total.
        assert_eq!(
            costs(Reader::default(), &[0.25, 0.0, 0.75]),
            [0.25, 0.0, 0.5]
        );
        // The count started again.
        assert_eq!(
            costs(Reader::default(), &[0.75, 0.25, 0.5]),
            [0.75, 0.25, 0.25]
        );
    }

    #[test]
    fn a_resumed_process_counts_from_the_total_that_claude_code_saved() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("projects/-work-alpha");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(
            project.join("s1.jsonl"),
            "{\"type\":\"cost-state\",\"totalCostUSD\":0.25}\n\
             {\"type\":\"user\",\"message\":\"\\\"cost-state\\\"\"}\n\
             {\"type\":\"cost-state\",\"totalCostUSD\":0.5}\n\
             {\"type\":\"cost-state\"\n",
        )
        .unwrap();
        let reader = |claude, session| Reader::for_session(claude, dir.path(), session);
        let new = Some([2, 1, 277]);
        assert_eq!(costs(reader(new, "s1"), &[0.75, 1.0]), [0.25, 0.25]);
        assert_eq!(costs(reader(new, "s2"), &[0.75, 1.0]), [0.75, 0.25]);
        // An older `claude -p` starts at zero after a resume.
        for old in [Some([2, 1, 276]), None] {
            assert_eq!(costs(reader(old, "s1"), &[0.75, 1.0]), [0.75, 0.25]);
        }
    }

    #[test]
    fn a_text_delta_streams_and_other_events_do_not() {
        let line = json!({"type": "stream_event", "event": {"type": "content_block_delta",
            "index": 0, "delta": {"type": "text_delta", "text": "Hel"}}});
        assert_eq!(read_line(&line.to_string()), [Out::Delta("Hel".into())]);
        let tool = json!({"type": "stream_event", "event": {"type": "content_block_delta",
            "delta": {"type": "input_json_delta", "partial_json": "{"}}});
        assert!(read_line(&tool.to_string()).is_empty());
        assert!(read_line(r#"{"type":"system","subtype":"init"}"#).is_empty());
        assert!(read_line("not json").is_empty());
    }

    #[test]
    fn an_assistant_message_gives_a_reply_and_tool_lines_but_no_show_tool() {
        let line = json!({"type": "assistant", "message": {"content": [
            {"type": "text", "text": "Two decisions wait."},
            {"type": "tool_use", "name": "Read", "input": {"file_path": "docs/a.md"}},
            {"type": "tool_use", "name": "mcp__agentsi__pending_decisions", "input": {}},
            {"type": "tool_use", "name": "mcp__agentsi__search", "input": {"query": "pricing"}},
            {"type": "tool_use", "name": "mcp__agentsi__show_decisions", "input": {"ids": [1]}},
            {"type": "text", "text": "  "},
        ]}});
        assert_eq!(
            read_line(&line.to_string()),
            [
                Out::Item(DeskItem::Reply {
                    text: "Two decisions wait.".into()
                }),
                Out::Item(DeskItem::Tool {
                    line: "Read: docs/a.md".into()
                }),
                Out::Item(DeskItem::Tool {
                    line: "Pending decisions".into()
                }),
                Out::Item(DeskItem::Tool {
                    line: "Search: pricing".into()
                }),
            ]
        );
    }

    #[test]
    fn a_result_ends_the_reply_with_its_cost_and_error() {
        let ok = json!({"type": "result", "subtype": "success", "is_error": false,
            "total_cost_usd": 0.0123, "duration_ms": 4200.4, "result": "x"});
        assert_eq!(
            read_line(&ok.to_string()),
            [Out::Item(DeskItem::End {
                cost_usd: 0.0123,
                duration_ms: 4200,
                error: None
            })]
        );
        let failed = json!({"type": "result", "subtype": "error_during_execution",
            "is_error": true, "errors": ["boom"]});
        assert_eq!(
            read_line(&failed.to_string()),
            [Out::Item(DeskItem::End {
                cost_usd: 0.0,
                duration_ms: 0,
                error: Some("claude error (error_during_execution): boom".into())
            })]
        );
    }

    #[test]
    fn an_auth_failure_is_marked() {
        let result = json!({"type": "result", "subtype": "success", "is_error": true,
            "result": "Invalid API key · Please run /login"});
        let out = read_line(&result.to_string());
        assert_eq!(out[0], Out::AuthError);
        assert!(matches!(out[1], Out::Item(DeskItem::End { .. })));
        let message = json!({"type": "assistant", "error": "authentication_failed",
            "message": {"content": [{"type": "text", "text": "Not logged in"}]}});
        assert_eq!(read_line(&message.to_string())[0], Out::AuthError);
        assert!(!is_auth_error(
            "claude error (error_max_turns): too many turns"
        ));
    }
}
