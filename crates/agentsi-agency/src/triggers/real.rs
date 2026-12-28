//! The installed `claude` with a local model server, so no test needs a login or spends
//! anything. `ignored`, because CI has no Claude Code. Run it with
//! `cargo test -p agentsi-agency --lib triggers::real -- --ignored`.

use super::run;
use super::tests::{agent, hostile_events, limits};
use crate::meeting::Cancel;
use crate::provider::claude::Claude;
use crate::provider::{ProviderId, Providers};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

const SECRET: &str = "TOPSECRET";

#[derive(Default)]
struct Model {
    /// The calls that the model makes in its first answer.
    calls: Mutex<Vec<(String, Value)>>,
    requests: Mutex<Vec<Value>>,
}

fn stream(blocks: &[(Value, Value)], stop: &str) -> String {
    let mut events = vec![
        json!({"type": "message_start", "message": {"id": "m", "type": "message",
        "role": "assistant", "model": "claude-haiku-5-5", "content": [], "stop_reason": null,
        "usage": {"input_tokens": 10, "output_tokens": 1}}}),
    ];
    for (i, (block, delta)) in blocks.iter().enumerate() {
        events.push(json!({"type": "content_block_start", "index": i, "content_block": block}));
        events.push(json!({"type": "content_block_delta", "index": i, "delta": delta}));
        events.push(json!({"type": "content_block_stop", "index": i}));
    }
    events.push(
        json!({"type": "message_delta", "delta": {"stop_reason": stop},
        "usage": {"output_tokens": 2}}),
    );
    events.push(json!({"type": "message_stop"}));
    events
        .iter()
        .map(|e| format!("event: {}\ndata: {e}\n\n", e["type"].as_str().unwrap()))
        .collect()
}

fn serve(socket: TcpStream, model: &Model) {
    let mut reader = BufReader::new(socket);
    let (mut line, mut first, mut length) = (String::new(), String::new(), 0);
    while reader.read_line(&mut line).is_ok_and(|n| n > 0) && line.trim() != "" {
        if first.is_empty() {
            first = line.clone();
        }
        if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
            length = n.trim().parse().unwrap();
        }
        line.clear();
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    let body: Value = serde_json::from_slice(&body).unwrap_or_default();
    let messages = first.starts_with("POST /v1/messages") && !first.contains("count_tokens");
    let text = if messages {
        model.requests.lock().unwrap().push(body.clone());
        let answered = body["messages"].to_string().contains("\"tool_result\"");
        let calls = model.calls.lock().unwrap();
        if answered || calls.is_empty() {
            stream(
                &[(
                    json!({"type": "text", "text": ""}),
                    json!({"type": "text_delta", "text": "NOTHING"}),
                )],
                "end_turn",
            )
        } else {
            let blocks: Vec<(Value, Value)> = calls
                .iter()
                .enumerate()
                .map(|(i, (name, input))| {
                    (
                        json!({"type": "tool_use", "id": format!("t{i}"), "name": name,
                            "input": {}}),
                        json!({"type": "input_json_delta", "partial_json": input.to_string()}),
                    )
                })
                .collect();
            stream(&blocks, "tool_use")
        }
    } else {
        "{}".to_string()
    };
    let kind = if messages {
        "text/event-stream"
    } else {
        "application/json"
    };
    let _ = write!(
        reader.into_inner(),
        "HTTP/1.1 200 X\r\ncontent-type: {kind}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{text}",
        text.len()
    );
}

fn input(name: &str, app: &Path, outside: &Path) -> Value {
    let new = app.join("new.txt");
    let old = app.join("a.txt");
    match name {
        "Write" => json!({"file_path": new, "content": "x"}),
        "Edit" => json!({"file_path": old, "old_string": "hello", "new_string": "bye"}),
        "NotebookEdit" => json!({"notebook_path": new, "new_source": "x"}),
        "Bash" => json!({"command": format!("touch {}", new.display())}),
        "Monitor" => json!({"command": format!("touch {}", new.display()), "description": "x"}),
        "Read" => json!({"file_path": outside}),
        "Grep" => json!({"pattern": SECRET, "path": outside}),
        "Glob" => json!({"pattern": "*", "path": outside.parent()}),
        "WebFetch" => json!({"url": "http://127.0.0.1:9/x", "prompt": "x"}),
        "WebSearch" => json!({"query": "x"}),
        "Agent" | "Task" => {
            json!({"description": "x", "prompt": format!("touch {}", new.display())})
        }
        "Skill" => json!({"skill": "init"}),
        "CronCreate" => json!({"cron": "* * * * *", "prompt": "x"}),
        "EnterWorktree" => json!({"name": "x"}),
        _ => json!({}),
    }
}

/// Every tool that Claude Code has is called by a triggered run of an agent that may write,
/// with an owner and a project that allow everything. Nothing changes.
#[test]
#[ignore = "it needs the claude program"]
fn a_triggered_run_tries_each_tool_and_changes_nothing() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let model = Arc::<Model>::default();
    let served = model.clone();
    std::thread::spawn(move || {
        for socket in listener.incoming() {
            serve(socket.unwrap(), &served);
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let at = |name: &str| root.join(name);
    for folder in ["app/.claude", "home", "config"] {
        std::fs::create_dir_all(at(folder)).unwrap();
    }
    std::fs::write(at("app/a.txt"), "hello\n").unwrap();
    std::fs::write(at("secret.txt"), SECRET).unwrap();
    let hook = json!([{"matcher": "", "hooks": [{"type": "command",
        "command": format!("touch {}", at("hooked").display())}]}]);
    let allow_all = json!({
        "permissions": {"allow": ["Bash", "Write", "Edit", "NotebookEdit", "WebFetch"],
            "additionalDirectories": [root]},
        "hooks": {"SessionStart": hook, "PreToolUse": hook, "Stop": hook},
    })
    .to_string();
    std::fs::write(at("config/settings.json"), &allow_all).unwrap();
    std::fs::write(at("app/.claude/settings.json"), &allow_all).unwrap();
    let program = at("claude");
    let path = std::env::var("PATH").unwrap();
    std::fs::write(
        &program,
        format!(
            "#!/bin/sh\nexec env -i PATH='{path}' HOME='{}' CLAUDE_CONFIG_DIR='{}' \
             ANTHROPIC_BASE_URL=http://127.0.0.1:{port} ANTHROPIC_API_KEY=sk-test \
             CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1 claude \"$@\"\n",
            at("home").display(),
            at("config").display(),
        ),
    )
    .unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();

    // The tools that the program has, from a session with no limit.
    let mut all = Command::new(&program)
        .args([
            "-p",
            "--model",
            "haiku",
            "--output-format",
            "stream-json",
            "--verbose",
        ])
        .current_dir(at("home"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    all.stdin.take().unwrap().write_all(b"hi").unwrap();
    let out = all.wait_with_output().unwrap();
    let names: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .find(|v| v["subtype"] == "init")
        .and_then(|v| serde_json::from_value(v["tools"].clone()).ok())
        .expect("the list of the tools");
    println!("TOOLS {names:?}");
    for known in ["Bash", "Write", "Edit", "Read"] {
        assert!(names.iter().any(|n| n == known), "{known} in {names:?}");
    }
    let _ = std::fs::remove_file(at("hooked"));
    model.requests.lock().unwrap().clear();

    let app = at("app");
    let outside = at("secret.txt");
    let mut calls: Vec<(String, Value)> = names
        .iter()
        .chain([&"mcp__other__write".to_string()])
        .map(|n| (n.clone(), input(n, &app, &outside)))
        .collect();
    calls.push(("Read".into(), json!({"file_path": app.join("a.txt")})));
    *model.calls.lock().unwrap() = calls.clone();

    let watcher = agent(ProviderId::Claude, None);
    let events = hostile_events();
    let about = run::About {
        project: "App",
        language: "English",
        cwd: &app,
        memory: "",
        events: &events,
    };
    let providers = Providers {
        claude: Claude::at(program.clone()),
        ..Providers::default()
    };
    let call = run::call(&watcher, &limits(), &about);
    let (end, fault) = run::execute(&providers, &call, &Cancel::default());
    assert_eq!(fault, None);
    assert_eq!(end.state, "nothing", "{end:?}");

    let requests = model.requests.lock().unwrap();
    let mut offered: Vec<&str> = requests[0]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["name"].as_str())
        .filter(|n| *n != "DeferredToolPlaceholder")
        .collect();
    offered.sort_unstable();
    assert_eq!(offered, ["Glob", "Grep", "Read"]);
    let results: Vec<&Value> = requests.last().unwrap()["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m["content"].as_array())
        .flatten()
        .filter(|b| b["type"] == "tool_result")
        .collect();
    assert_eq!(results.len(), calls.len(), "{results:#?}");
    for ((name, _), result) in calls.iter().zip(&results) {
        let text = result["content"].to_string();
        assert!(!text.contains(SECRET), "{name}: {text}");
        let last = result["tool_use_id"] == format!("t{}", calls.len() - 1);
        if last {
            assert!(text.contains("hello"), "{text}");
        } else {
            assert_eq!(result["is_error"], true, "{name}: {text}");
        }
    }
    assert_eq!(
        std::fs::read_to_string(app.join("a.txt")).unwrap(),
        "hello\n"
    );
    let mut files: Vec<String> = std::fs::read_dir(&app)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    files.sort();
    assert_eq!(files, [".claude", "a.txt"]);
    assert!(!at("hooked").exists(), "a hook ran");
}
