//! Small readers of what Claude Code writes: the saved total of a session, the line of a tool
//! use and the text of a login error.

use super::args::MCP_SERVER;
use agentsi_proto::show_api::TOOL;
use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::path::Path;

/// The total that a resume restores: the last `cost-state` entry of the transcript, or zero.
/// Claude Code writes one when it ends by itself, and none when the core kills it. The format
/// is internal to Claude Code, so an entry that does not read counts as none.
pub fn saved_total(config: &Path, session: &str) -> f64 {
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

/// The tool `show` of the AgentSI server. Its item comes from `threads.show`, so its tool use
/// makes no item.
pub fn is_show_tool(name: &str) -> bool {
    name.strip_prefix(&format!("mcp__{MCP_SERVER}__"))
        .is_some_and(|t| t == TOOL)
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

    #[test]
    fn the_saved_total_is_the_last_one_that_reads() {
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
        assert_eq!(saved_total(dir.path(), "s1"), 0.5);
        assert_eq!(saved_total(dir.path(), "s2"), 0.0);
    }

    #[test]
    fn a_tool_use_is_one_line_and_a_show_tool_is_known() {
        assert_eq!(
            tool_line("Read", &json!({"file_path": "docs/a.md"})),
            "Read: docs/a.md"
        );
        assert_eq!(
            tool_line("mcp__agentsi__pending_decisions", &json!({})),
            "Pending decisions"
        );
        assert_eq!(
            tool_line("mcp__agentsi__search", &json!({"query": "pricing"})),
            "Search: pricing"
        );
        assert!(is_show_tool("mcp__agentsi__show"));
        assert!(!is_show_tool("mcp__agentsi__search"));
    }

    #[test]
    fn an_auth_failure_reads_from_its_text() {
        assert!(is_auth_error("Invalid API key · Please run /login"));
        assert!(!is_auth_error(
            "claude error (error_max_turns): too many turns"
        ));
    }
}
