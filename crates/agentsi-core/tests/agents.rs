//! The agent tree of a terminal on a real core: the Claude Code hooks of the fixtures make
//! the tree, the tokens come from the transcript, and a prompt and the exit clear it.

mod common;

use common::framed::Framed;
use common::{CoreProc, TempDir, wait_until};
use serde_json::{Value, json};
use std::path::PathBuf;

const EXPLORE: &str = "a3f9c2107be4d5a61";
const GENERAL: &str = "a8d41e6c2f0b9735e";
const NESTED: &str = "a51b7c9e3d2f4a086";

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/agents")
}

/// The hook events of the session fixture, in order. The stop of the general-purpose agent
/// names the transcript fixture. The other transcripts do not exist.
fn session() -> Vec<(String, Value)> {
    let text = std::fs::read_to_string(fixtures().join("session.json")).unwrap();
    let events: Vec<Value> = serde_json::from_str(&text).unwrap();
    events
        .into_iter()
        .map(|mut e| {
            let mut payload = e["payload"].take();
            if payload["hook_event_name"] == "SubagentStop" && payload["agent_id"] == GENERAL {
                payload["agent_transcript_path"] = json!(fixtures().join("agent-transcript.jsonl"));
            }
            (e["event"].as_str().unwrap().to_string(), payload)
        })
        .collect()
}

fn terminal(c: &mut Framed, argv: &[&str]) -> String {
    c.ok(
        "terminal.create",
        json!({"cwd": std::env::temp_dir(), "argv": argv}),
    )["id"]
        .as_str()
        .unwrap()
        .to_string()
}

fn hook(c: &mut Framed, terminal: &str, event: &str, payload: Value) {
    let session = payload["session_id"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    c.ok(
        "hook.event",
        json!({"terminal": terminal, "session": session, "event": event, "payload": payload}),
    );
}

fn tree(c: &mut Framed, terminal: &str) -> Vec<Value> {
    let trees = c.ok("terminal.agents", json!({}))["trees"].clone();
    trees
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == terminal)
        .map(|t| t["agents"].as_array().unwrap().clone())
        .unwrap_or_default()
}

/// Id, parent, agent type, task and state of each record.
fn rows(agents: &[Value]) -> Vec<[String; 5]> {
    agents
        .iter()
        .map(|a| {
            ["id", "parent", "agent_type", "task", "state"]
                .map(|k| a[k].as_str().unwrap_or_default().to_string())
        })
        .collect()
}

fn row(id: &str, parent: &str, agent_type: &str, task: &str, state: &str) -> [String; 5] {
    [id, parent, agent_type, task, state].map(String::from)
}

#[test]
fn the_hooks_of_a_session_make_a_tree_with_the_parents_states_and_tasks() {
    let dir = TempDir::new();
    let core = CoreProc::start(&dir);
    let mut c = Framed::connect(&core.socket.path);
    c.ok("core.subscribe", json!({"topics": ["terminal"]}));
    let id = terminal(&mut c, &["sleep", "30"]);
    let events = session();
    let starts = events
        .iter()
        .rposition(|(e, _)| e == "SubagentStart")
        .unwrap();
    for (event, payload) in &events[..=starts] {
        hook(&mut c, &id, event, payload.clone());
    }
    let working = vec![
        row(EXPLORE, "", "Explore", "Find the hook bridge", "working"),
        row(
            GENERAL,
            "",
            "general-purpose",
            "Review the token sum",
            "working",
        ),
        row(
            NESTED,
            GENERAL,
            "Explore",
            "Read the transcript format",
            "working",
        ),
    ];
    assert_eq!(rows(&tree(&mut c, &id)), working);
    let event = c.next_event("terminal.agents");
    assert_eq!(event["id"], id.as_str());
    assert!(!event["agents"].as_array().unwrap().is_empty());

    for (event, payload) in &events[starts + 1..] {
        hook(&mut c, &id, event, payload.clone());
    }
    let agents = tree(&mut c, &id);
    let done: Vec<[String; 5]> = working
        .into_iter()
        .map(|[a, p, t, k, _]| [a, p, t, k, "done".into()])
        .collect();
    assert_eq!(rows(&agents), done);
    for a in &agents {
        assert_eq!(a["app"], "claude-code");
        let started = a["started_ms"].as_u64().unwrap();
        assert!(
            started > 0 && a["ended_ms"].as_u64().unwrap() >= started,
            "{a}"
        );
    }
    // The program itself is no record: its state stays the terminal state.
    let t = &c.ok("terminal.list", json!({}))["terminals"][0];
    assert_eq!(t["state"], "done");
}

#[test]
fn a_stop_gives_the_sum_of_the_usage_tokens_of_its_transcript_and_no_cost() {
    let dir = TempDir::new();
    let core = CoreProc::start(&dir);
    let mut c = Framed::connect(&core.socket.path);
    let id = terminal(&mut c, &["sleep", "30"]);
    for (event, payload) in session() {
        hook(&mut c, &id, &event, payload);
    }
    let mut general = || {
        let agents = tree(&mut c, &id);
        agents.into_iter().find(|a| a["id"] == GENERAL).unwrap()
    };
    wait_until("the tokens of the general-purpose agent", || {
        !general()["tokens"].is_null()
    });
    // msg_01SumReviewA counts once, with its last line; msg_01SumReviewB adds to it.
    assert_eq!(
        general()["tokens"],
        json!({"input_tokens": 8, "output_tokens": 161, "cache_read": 19200, "cache_write": 1500})
    );
    for a in tree(&mut c, &id) {
        let keys: Vec<&String> = a.as_object().unwrap().keys().collect();
        assert!(!keys.iter().any(|k| k.contains("cost")), "{keys:?}");
        if a["id"] != GENERAL {
            assert!(a["tokens"].is_null(), "no transcript, no tokens: {a}");
        }
    }
}

#[test]
fn a_prompt_clears_the_finished_records_and_the_exit_clears_the_tree() {
    let dir = TempDir::new();
    let core = CoreProc::start(&dir);
    let mut c = Framed::connect(&core.socket.path);
    let id = terminal(&mut c, &["sleep", "3"]);
    for (event, payload) in session() {
        hook(&mut c, &id, &event, payload);
    }
    assert_eq!(tree(&mut c, &id).len(), 3);
    let base = json!({"session_id": "s1", "hook_event_name": "UserPromptSubmit", "prompt": "next"});
    hook(&mut c, &id, "UserPromptSubmit", base);
    assert!(tree(&mut c, &id).is_empty());

    hook(
        &mut c,
        &id,
        "SubagentStart",
        json!({"session_id": "s1", "agent_id": "a1", "agent_type": "Explore"}),
    );
    hook(
        &mut c,
        &id,
        "SubagentStart",
        json!({"session_id": "s1", "agent_id": "a2", "agent_type": "Explore"}),
    );
    hook(
        &mut c,
        &id,
        "SubagentStop",
        json!({"session_id": "s1", "agent_id": "a1", "agent_type": "Explore", "agent_transcript_path": ""}),
    );
    hook(&mut c, &id, "UserPromptSubmit", json!({"session_id": "s1"}));
    let left = rows(&tree(&mut c, &id));
    assert_eq!(left, vec![row("a2", "", "Explore", "", "working")]);

    wait_until("the program stops and its tree clears", || {
        let t = &c.ok("terminal.list", json!({}))["terminals"][0];
        t["running"] == false && tree(&mut c, &id).is_empty()
    });
}
