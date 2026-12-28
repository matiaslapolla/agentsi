//! Conversations with a fake `codex app-server` that replays messages of the real schema. Each
//! test checks every line of both sides against that schema.

use super::super::Codex;
use super::schema::assert_valid;
use crate::provider::{
    Access, Action, Approval, Decision, Event, Fault, FaultKind, FileChange, Health, Image, Limit,
    McpServer, Outcome, Provider, Session, Spec, StepKind, StepStatus, TurnEnd,
};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use tempfile::TempDir;

/// For each line of stdin, it prints the file of its method: `turn_start.2` for the second
/// `turn/start`, else `turn_start`. An answer to a request of Codex has the method `answer`.
/// Then it stops, if there is a file `<name>.exit`.
const FAKE: &str = r#"#!/bin/sh
dir="$(dirname "$0")"
while IFS= read -r line; do
  printf '%s\n' "$line" >> "$dir/stdin"
  id="$(printf '%s' "$line" | sed -n 's/^{"id":\([0-9]*\),.*/\1/p')"
  method="$(printf '%s' "$line" | sed -n 's/^{\("id":[0-9]*,\)\{0,1\}"method":"\([^"]*\)".*/\2/p' | tr / _)"
  [ -n "$method" ] || method=answer
  count="$(($(cat "$dir/$method.count" 2>/dev/null || echo 0) + 1))"
  echo "$count" > "$dir/$method.count"
  file="$dir/$method.$count"
  [ -f "$file" ] || file="$dir/$method"
  [ ! -f "$file" ] || sed "s/\"@ID@\"/$id/" "$file"
  if [ -f "$file.exit" ]; then cat "$file.exit" >&2; exit 3; fi
done
"#;

const THREAD: &str = "01a2baf8-0d66-7f52-b872-f51b7323da87";
const WAIT: Duration = Duration::from_secs(10);

struct Fake {
    dir: TempDir,
    project: TempDir,
}

/// The answer to the request that the fake reads.
fn answer(result: Value) -> Value {
    json!({"id": "@ID@", "result": result})
}

fn note(method: &str, mut params: Value) -> Value {
    params["threadId"] = THREAD.into();
    json!({"method": method, "params": params})
}

fn in_turn(method: &str, turn: &str, mut params: Value) -> Value {
    params["turnId"] = turn.into();
    note(method, params)
}

fn turn(id: &str, status: &str, error: Value) -> Value {
    json!({"id": id, "items": [], "itemsView": "notLoaded", "status": status, "error": error,
        "startedAt": 1798433148, "completedAt": null, "durationMs": 229})
}

fn started(id: &str) -> [Value; 2] {
    let turn = turn(id, "inProgress", Value::Null);
    [
        answer(json!({"turn": turn})),
        note("turn/started", json!({"turn": turn})),
    ]
}

fn completed(id: &str, status: &str, error: Value) -> Value {
    note("turn/completed", json!({"turn": turn(id, status, error)}))
}

fn delta(turn: &str, text: &str) -> Value {
    in_turn(
        "item/agentMessage/delta",
        turn,
        json!({"itemId": "m1", "delta": text}),
    )
}

fn item(turn: &str, done: bool, item: Value) -> Value {
    let (method, at) = if done {
        ("item/completed", "completedAtMs")
    } else {
        ("item/started", "startedAtMs")
    };
    in_turn(method, turn, json!({"item": item, at: 1798433148380u64}))
}

fn message(turn: &str, text: &str) -> Value {
    item(
        turn,
        true,
        json!({"type": "agentMessage", "id": "m1", "text": text, "phase": null}),
    )
}

fn command(id: &str, command: &str, status: &str, output: Value) -> Value {
    json!({"type": "commandExecution", "id": id, "command": format!("/bin/bash -lc '{command}'"),
        "cwd": "/work/app", "processId": null, "source": "agent", "status": status,
        "commandActions": [{"type": "unknown", "command": command}],
        "aggregatedOutput": output, "exitCode": null, "durationMs": null})
}

fn tokens(turn: &str, total: u64, last: u64) -> Value {
    let t = |n: u64| {
        json!({"totalTokens": n, "inputTokens": n - 10, "cachedInputTokens": 50,
        "outputTokens": 10, "reasoningOutputTokens": 3})
    };
    in_turn(
        "thread/tokenUsage/updated",
        turn,
        json!({"tokenUsage": {"total": t(total), "last": t(last), "modelContextWindow": 258400}}),
    )
}

fn opened(approval: &str) -> Value {
    json!({
        "thread": {"id": THREAD, "sessionId": THREAD, "preview": "", "ephemeral": false, "projectId": null,
            "historyMode": "paginated", "modelProvider": "openai", "createdAt": 1798433148,
            "updatedAt": 1798433148, "status": {"type": "idle"}, "cwd": "/work/app",
            "cliVersion": "0.180.0", "source": "vscode", "turns": []},
        "model": "gpt-6.3-astra", "modelProvider": "openai", "cwd": "/work/app",
        "approvalPolicy": approval, "approvalsReviewer": "user",
        "sandbox": {"type": "readOnly", "networkAccess": false},
        "activePermissionProfile": {"id": "agentsi-session", "extends": null},
    })
}

fn mcp_status(name: &str, status: &str) -> Value {
    json!({"name": name, "runtimeStatus": status, "tools": {}, "resources": [],
        "resourceTemplates": [], "authStatus": "unsupported"})
}

impl Fake {
    /// A signed-in Codex with a second MCP server in the settings of its owner.
    fn new() -> Fake {
        let fake = Fake {
            dir: tempfile::tempdir().unwrap(),
            project: tempfile::tempdir().unwrap(),
        };
        let program = fake.dir.path().join("codex");
        std::fs::write(&program, FAKE).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        fake.on(
            "initialize",
            &[answer(
                json!({"userAgent": "agentsi/0.180.0 (Ubuntu 24.4.0; x86_64) linux (agentsi; 0)",
                "codexHome": "/home/ada/.codex", "platformFamily": "unix", "platformOs": "linux"}),
            )],
        );
        fake.on("account/read", &[account(json!({"type": "apiKey"}))]);
        fake.on(
            "config/read",
            &[answer(
                json!({"config": {"mcp_servers": {"other": {"command": "other"}}}, "origins": {}}),
            )],
        );
        fake.on(
            "server/diagnostics",
            &[answer(json!({"process": {"id": 0}, "gauges": []}))],
        );
        fake.on("thread/start", &[answer(opened("never"))]);
        fake.on("thread/resume", &[answer(opened("never"))]);
        fake.on(
            "mcpServerStatus/list",
            &[answer(
                json!({"data": [mcp_status("agentsi", "connected"), mcp_status("other", "disabled")]}),
            )],
        );
        fake
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name.replace('/', "_"))
    }

    /// What the fake prints for a method, after a check against the schema.
    fn on(&self, name: &str, lines: &[Value]) {
        let method = name.split('.').next().unwrap();
        for line in lines {
            let mut line = line.clone();
            let ours = line["id"] == "@ID@";
            if ours {
                line["id"] = 1.into();
            }
            // The configuration of the owner is not in the schema copy.
            if ours && method != "config/read" {
                assert_valid(&line, Some(method), true);
            } else if !ours {
                assert_valid(&line, None, true);
            }
        }
        self.raw(name, lines);
    }

    fn raw(&self, name: &str, lines: &[Value]) {
        let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
        std::fs::write(self.path(name), text).unwrap();
    }

    /// The program stops after it printed the lines of `name`.
    fn stops_after(&self, name: &str, stderr: &str) {
        std::fs::write(self.path(&format!("{name}.exit")), stderr).unwrap();
    }

    fn codex(&self) -> Codex {
        Codex {
            program: Some(self.dir.path().join("codex")),
            env: Vec::new(),
        }
    }

    fn spec(&self) -> Spec {
        Spec {
            cwd: self.project.path().into(),
            model: None,
            effort: None,
            instructions: "You are Release Watcher.".into(),
            resume: None,
            new_id: None,
            keep: true,
            protected: Vec::new(),
            hidden: Default::default(),
            access: Access::Read,
            mcp: Some(McpServer {
                name: "agentsi".into(),
                command: "/opt/agentsi".into(),
                args: vec!["mcp".into()],
                env: vec![("AGENTSI_DESK_SESSION".into(), "s1".into())],
                tools: vec!["search".into()],
            }),
            schema: None,
            limit: None,
        }
    }

    fn open(&self) -> Box<dyn Session> {
        self.codex().open(&self.spec()).unwrap()
    }

    /// Opens a session that asks before it changes something.
    fn open_ask(&self) -> Box<dyn Session> {
        self.on("thread/start", &[answer(opened("untrusted"))]);
        let spec = Spec {
            access: Access::Ask,
            ..self.spec()
        };
        self.codex().open(&spec).unwrap()
    }

    fn fault(&self, spec: &Spec) -> Fault {
        match self.codex().open(spec) {
            Ok(_) => panic!("the session opened"),
            Err(fault) => fault,
        }
    }

    /// What AgentSI wrote, after a check against the schema.
    fn written(&self) -> Vec<Value> {
        let text = std::fs::read_to_string(self.path("stdin")).unwrap();
        let lines: Vec<Value> = text
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        let mut asked: HashMap<String, String> = HashMap::new();
        for entry in std::fs::read_dir(self.dir.path()).unwrap() {
            let text = std::fs::read_to_string(entry.unwrap().path()).unwrap();
            for line in text.lines() {
                if let Ok(v) = serde_json::from_str::<Value>(line)
                    && let (Some(id), Some(m)) = (v.get("id"), v["method"].as_str())
                    && m.starts_with("item/")
                {
                    asked.insert(id.to_string(), m.into());
                }
            }
        }
        for line in &lines {
            let answers = asked.get(&line["id"].to_string()).map(String::as_str);
            assert_valid(line, answers.filter(|_| line["method"].is_null()), false);
        }
        lines
    }

    fn sent(&self, method: &str) -> Vec<Value> {
        let mut lines = self.written();
        lines.retain(|l| l["method"] == method);
        lines
    }
}

fn account(account: Value) -> Value {
    answer(json!({"account": account, "requiresOpenaiAuth": true}))
}

fn event(s: &mut Box<dyn Session>) -> Event {
    s.next(WAIT).expect("an event")
}

/// The events up to `last`, with it.
fn until(s: &mut Box<dyn Session>, last: impl Fn(&Event) -> bool) -> Vec<Event> {
    let mut events = Vec::new();
    loop {
        events.push(event(s));
        if last(events.last().unwrap()) {
            return events;
        }
    }
}

fn turn_end(events: &[Event]) -> &TurnEnd {
    match events.last() {
        Some(Event::TurnEnd(end)) => end,
        other => panic!("no turn end: {other:?}"),
    }
}

fn is_end(e: &Event) -> bool {
    matches!(e, Event::TurnEnd(_))
}

fn failure(events: &[Event]) -> &Fault {
    match &turn_end(events).outcome {
        Outcome::Failed(fault) => fault,
        other => panic!("{other:?}"),
    }
}

#[test]
fn an_image_goes_with_its_message() {
    let fake = Fake::new();
    let mut lines = started("t1").to_vec();
    lines.push(completed("t1", "completed", Value::Null));
    fake.on("turn/start.1", &lines);
    let mut s = fake.open();
    let image = Image {
        mime: "image/png".into(),
        bytes: b"foo".to_vec(),
    };
    s.send_with("What is this?", &[image]).unwrap();
    until(&mut s, is_end);
    assert_eq!(
        fake.sent("turn/start")[0]["params"]["input"],
        json!([
            {"type": "text", "text": "What is this?"},
            {"type": "image", "url": "data:image/png;base64,Zm9v"},
        ])
    );
}

#[test]
fn a_turn_gives_text_steps_and_its_own_tokens() {
    let fake = Fake::new();
    let mut lines = started("t1").to_vec();
    lines.extend([
        // Another thread of the same program is not this session.
        json!({"method": "item/agentMessage/delta", "params":
            {"threadId": "other", "turnId": "t9", "itemId": "m", "delta": "no"}}),
        item(
            "t1",
            false,
            command("c1", "ls docs", "inProgress", Value::Null),
        ),
        item(
            "t1",
            true,
            command("c1", "ls docs", "completed", json!("a.md\n")),
        ),
        item(
            "t1",
            true,
            json!({"type": "mcpToolCall", "id": "c2", "server": "agentsi", "tool": "search",
                "arguments": {"query": "pricing"}, "status": "completed", "durationMs": 12,
                "result": {"content": [{"type": "text", "text": "2 documents"}]}}),
        ),
        item(
            "t1",
            true,
            json!({"type": "mcpToolCall", "id": "c3", "server": "agentsi",
                "tool": "show", "arguments": {}, "status": "completed"}),
        ),
        item("t1", true, json!({"type": "reasoning", "id": "r1"})),
        tokens("t1", 110, 110),
        delta("t1", "Two "),
        delta("t1", "files."),
        message("t1", "Two files."),
        tokens("t1", 260, 150),
        completed("t1", "completed", Value::Null),
    ]);
    fake.on("turn/start.1", &lines);
    let mut lines = started("t2").to_vec();
    lines.extend([
        message("t2", "Yes."),
        tokens("t2", 400, 140),
        completed("t2", "completed", Value::Null),
    ]);
    fake.on("turn/start.2", &lines);

    let mut s = fake.open();
    assert_eq!(
        event(&mut s),
        Event::Started {
            session: THREAD.into(),
            model: "gpt-6.3-astra".into()
        }
    );
    s.send("What is in docs?").unwrap();
    assert_eq!(s.send("More").unwrap_err().kind, FaultKind::Busy);
    let events = until(&mut s, is_end);
    let steps: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            Event::Step(s) => Some((s.id.as_str(), s.kind, s.title.as_str(), s.status)),
            _ => None,
        })
        .collect();
    assert_eq!(
        steps,
        [
            ("c1", StepKind::Command, "ls docs", StepStatus::Running),
            ("c1", StepKind::Command, "ls docs", StepStatus::Done),
            ("c2", StepKind::Tool, "Search: pricing", StepStatus::Done),
        ]
    );
    let Event::Step(done) = &events[1] else {
        panic!()
    };
    assert_eq!(done.output.as_deref(), Some("a.md\n"));
    assert!(done.ms.is_some());
    assert_eq!(
        events[3..6],
        [
            Event::Delta("Two ".into()),
            Event::Delta("files.".into()),
            Event::Text("Two files.".into())
        ]
    );
    let end = turn_end(&events);
    assert_eq!(end.outcome, Outcome::Done);
    // Both calls: the input of 250 less the 50 cached tokens of the first total.
    assert_eq!((end.usage.input, end.usage.cache_read), (200, 50));
    assert_eq!((end.usage.cost_usd, end.usage.ms), (None, 229));

    s.send("Sure?").unwrap();
    let events = until(&mut s, is_end);
    assert_eq!(turn_end(&events).usage.input, 140);
    assert_eq!(fake.sent("turn/start").len(), 2);
}

#[test]
fn a_thread_starts_with_the_settings_that_limit_it() {
    let fake = Fake::new();
    fake.open();
    let start = &fake.sent("thread/start")[0]["params"];
    assert_eq!(start["approvalPolicy"], "never");
    assert_eq!(start["approvalsReviewer"], "user");
    assert_eq!(start["permissions"], "agentsi-session");
    assert!(start.get("sandbox").is_none());
    let config = &start["config"];
    let profile = &config["permissions"]["agentsi-session"];
    assert_eq!(profile["network"]["enabled"], false);
    let files = profile["filesystem"].as_object().unwrap();
    assert_eq!(files[":workspace_roots"], "read");
    assert_eq!(files["/home/ada/.codex"], "deny");
    assert!(!files.contains_key(":root"));
    assert!(files.values().all(|v| v != "write"));
    assert_eq!(config["mcp_servers"]["other"], json!({"enabled": false}));
    assert_eq!(
        config["mcp_servers"]["agentsi"]["enabled_tools"],
        json!(["search"])
    );
}

#[test]
fn a_session_does_not_open_without_its_limits() {
    let fake = Fake::new();
    let spec = fake.spec();
    let usd = Spec {
        limit: Some(Limit::Usd(1.0)),
        ..spec.clone()
    };
    assert_eq!(fake.fault(&usd).kind, FaultKind::Unsupported);

    for (field, value) in [
        ("activePermissionProfile", json!({"id": ":read-only"})),
        ("activePermissionProfile", Value::Null),
        ("approvalPolicy", json!("on-request")),
        ("approvalsReviewer", json!("auto_review")),
        ("sandbox", json!({"type": "dangerFullAccess"})),
        (
            "sandbox",
            json!({"type": "readOnly", "networkAccess": true}),
        ),
    ] {
        let mut thread = opened("never");
        thread[field] = value;
        fake.on("thread/start", &[answer(thread)]);
        assert_eq!(fake.fault(&spec).kind, FaultKind::Unsafe, "{field}");
    }
    fake.on("thread/start", &[answer(opened("never"))]);

    let on = json!({"data": [mcp_status("other", "connected")]});
    fake.on("mcpServerStatus/list", &[answer(on)]);
    let fault = fake.fault(&spec);
    assert_eq!(fault.kind, FaultKind::Unsafe);
    assert!(fault.message.contains("other"), "{fault}");

    let own = json!({"config": {"permissions": {"agentsi-session": {}}}, "origins": {}});
    fake.on("config/read", &[answer(own)]);
    assert_eq!(fake.fault(&spec).kind, FaultKind::Unsafe);
}

#[test]
fn an_approval_waits_for_its_answer() {
    let fake = Fake::new();
    let mut lines = started("t1").to_vec();
    lines.extend([
        item(
            "t1",
            false,
            command("c1", "make docs", "inProgress", Value::Null),
        ),
        json!({"method": "item/commandExecution/requestApproval", "id": 0, "params": {
            "kind": "command", "threadId": THREAD, "turnId": "t1", "itemId": "c1",
            "startedAtMs": 1, "reason": "It writes files", "cwd": "/work/app",
            "command": "/bin/bash -lc 'make docs'", "availableDecisions": ["accept", "cancel"]}}),
    ]);
    fake.on("turn/start", &lines);
    let change = |status: &str| {
        json!({"type": "fileChange", "id": "c2", "status": status, "changes":
            [{"path": "/work/app/a.md", "kind": {"type": "add"}, "diff": "one\n"}]})
    };
    fake.on(
        "answer.1",
        &[
            note("serverRequest/resolved", json!({"requestId": 0})),
            item(
                "t1",
                true,
                command("c1", "make docs", "completed", Value::Null),
            ),
            item("t1", false, change("inProgress")),
            json!({"method": "item/fileChange/requestApproval", "id": 1, "params": {
                "threadId": THREAD, "turnId": "t1", "itemId": "c2", "startedAtMs": 1}}),
        ],
    );
    fake.on(
        "answer.2",
        &[
            item("t1", true, change("declined")),
            json!({"method": "item/permissions/requestApproval", "id": 2, "params": {
                "threadId": THREAD, "turnId": "t1", "itemId": "c3", "startedAtMs": 1,
                "cwd": "/work/app", "permissions": {"network": {"enabled": true}}}}),
        ],
    );
    // Nobody answers this one: AgentSI refuses it, and the turn goes on.
    fake.on(
        "answer.3",
        &[
            json!({"method": "item/tool/requestUserInput", "id": 3, "params": {
            "threadId": THREAD, "turnId": "t1", "itemId": "c4", "questions": [], "isBlocking": true}}),
        ],
    );
    fake.on("answer.4", &[completed("t1", "completed", Value::Null)]);

    let mut s = fake.open_ask();
    s.send("Build the docs").unwrap();
    let asks = |e: &Event| matches!(e, Event::Approval(_));
    let events = until(&mut s, asks);
    let card = card(&events);
    assert_eq!(card.step.as_deref(), Some("c1"));
    assert_eq!(card.reason.as_deref(), Some("It writes files"));
    // No item of the model said that it stays in the sandbox.
    assert_eq!(
        card.action,
        Action::Command {
            command: "make docs".into(),
            cwd: Some("/work/app".into()),
            inside: false,
        }
    );
    let id = card.id.clone();
    s.answer(&id, Decision::Allow).unwrap();
    assert!(s.answer(&id, Decision::Allow).is_err());

    let events = until(&mut s, asks);
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, Event::ApprovalGone { .. }))
    );
    let asked = self::card(&events);
    let Action::Files { files, diff } = &asked.action else {
        panic!("{asked:?}")
    };
    assert_eq!(files[0].path, PathBuf::from("/work/app/a.md"));
    assert_eq!(files[0].change, FileChange::Add);
    assert_eq!(diff, "--- /dev/null\n+++ /work/app/a.md\n+one\n");
    s.answer(&asked.id, Decision::Deny("no".into())).unwrap();

    // More rights for the turn get a no with no card.
    let events = until(&mut s, is_end);
    assert!(matches!(&events[0], Event::Step(s)
        if s.status == StepStatus::Denied && s.files == ["/work/app/a.md"]));
    assert!(!events.iter().any(asks));
    assert_eq!(turn_end(&events).outcome, Outcome::Done);

    let answers: Vec<Value> = fake
        .written()
        .into_iter()
        .filter(|l| l["method"].is_null())
        .collect();
    assert_eq!(answers[0]["result"], json!({"decision": "accept"}));
    assert_eq!(answers[1]["result"], json!({"decision": "decline"}));
    assert_eq!(
        answers[2]["result"],
        json!({"permissions": {}, "scope": "turn"})
    );
    assert!(answers[3]["error"].is_object());
}

fn card(events: &[Event]) -> &Approval {
    match events.last() {
        Some(Event::Approval(card)) => card,
        other => panic!("{other:?}"),
    }
}

/// The model can name the shell, and a file of the work copy can have the name of one.
#[test]
fn a_command_shows_a_shell_that_is_not_one_of_the_system() {
    let shown = |command: &str| {
        let fake = Fake::new();
        let mut lines = started("t1").to_vec();
        lines.push(
            json!({"method": "item/commandExecution/requestApproval", "id": 1, "params": {
            "kind": "command", "threadId": THREAD, "turnId": "t1", "itemId": "c1",
            "startedAtMs": 1, "cwd": "/work/app", "command": command}}),
        );
        fake.on("turn/start", &lines);
        let mut s = fake.open_ask();
        s.send("Go").unwrap();
        let events = until(&mut s, |e| matches!(e, Event::Approval(_)));
        match &card(&events).action {
            Action::Command { command, .. } => command.clone(),
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(shown("/bin/bash -lc 'ls -l'"), "ls -l");
    assert_eq!(shown("/usr/bin/zsh -c ls"), "ls");
    for whole in [
        "/work/app/bash -lc ls",
        "/work/app/bash -lc 'ls -l'",
        "bash -c 'ls -l'",
        "/usr/bin/env -c 'ls -l'",
    ] {
        assert_eq!(shown(whole), whole);
    }
}

/// The request for a command does not say if it leaves the sandbox. The item of the model does.
#[test]
fn a_command_is_inside_only_with_the_call_of_the_model() {
    let call = |id: &str, args: Value| {
        in_turn(
            "rawResponseItem/completed",
            "t1",
            json!({"item": {"type": "function_call", "name": "exec_command", "call_id": id,
                "arguments": args.to_string()}}),
        )
    };
    let ask = |n: u32, id: &str, more: Value| {
        let mut params = json!({"threadId": THREAD, "turnId": "t1", "itemId": id,
            "startedAtMs": 1, "command": "/bin/bash -lc make"});
        for (k, v) in more.as_object().unwrap() {
            params[k] = v.clone();
        }
        json!({"method": "item/commandExecution/requestApproval", "id": n, "params": params})
    };
    let fake = Fake::new();
    let mut lines = started("t1").to_vec();
    lines.extend([
        call("c1", json!({"cmd": "make"})),
        ask(0, "c1", json!({})),
        call(
            "c2",
            json!({"cmd": "make", "sandbox_permissions": "require_escalated"}),
        ),
        ask(1, "c2", json!({})),
        // The second try of a command runs outside.
        ask(2, "c1", json!({"approvalId": "again"})),
        ask(3, "c1", json!({"kind": "writeStdin"})),
        ask(
            4,
            "c1",
            json!({"networkApprovalContext": {"host": "a.example", "protocol": "https"}}),
        ),
        completed("t1", "completed", Value::Null),
    ]);
    fake.on("turn/start", &lines);
    let mut s = fake.open_ask();
    s.send("Hi").unwrap();
    let inside: Vec<Option<bool>> = until(&mut s, is_end)
        .iter()
        .filter_map(|e| match e {
            Event::Approval(a) => Some(match &a.action {
                Action::Command {
                    inside, command, ..
                } => {
                    assert_eq!(command, "make");
                    Some(*inside)
                }
                _ => None,
            }),
            _ => None,
        })
        .collect();
    assert_eq!(inside, [Some(true), Some(false), Some(false), None, None]);
    let start = &fake.sent("thread/start")[0]["params"];
    assert_eq!(start["experimentalRawEvents"], true);
    assert_eq!(start["approvalPolicy"], "untrusted");
}

/// The sandbox of Codex makes these folders. A program that dies leaves them.
#[test]
fn a_session_that_dies_leaves_no_empty_folder() {
    let fake = Fake::new();
    let project = fake.project.path();
    std::fs::create_dir(project.join(".agents")).unwrap();
    fake.on("turn/start", &started("t1"));
    fake.stops_after("turn/start", "it broke");
    let mut s = fake.open_ask();
    std::fs::create_dir(project.join(".codex")).unwrap();
    s.send("Hi").unwrap();
    until(&mut s, |e| matches!(e, Event::Closed(_)));
    drop(s);
    assert!(!project.join(".codex").exists());
    assert!(project.join(".agents").exists(), "it was there before");
}

#[test]
fn a_read_session_denies_without_a_card() {
    let fake = Fake::new();
    let mut lines = started("t1").to_vec();
    lines.push(
        json!({"method": "item/commandExecution/requestApproval", "id": 0, "params": {
        "threadId": THREAD, "turnId": "t1", "itemId": "c1", "startedAtMs": 1}}),
    );
    fake.on("turn/start", &lines);
    fake.on("answer", &[completed("t1", "completed", Value::Null)]);
    let mut s = fake.open();
    s.send("Hi").unwrap();
    let events = until(&mut s, is_end);
    assert!(!events.iter().any(|e| matches!(e, Event::Approval(_))));
    let written = fake.written();
    assert_eq!(
        written.last().unwrap()["result"],
        json!({"decision": "decline"})
    );
}

#[test]
fn an_interrupt_ends_the_turn_and_keeps_the_session() {
    let fake = Fake::new();
    let mut lines = started("t1").to_vec();
    lines.extend([
        item(
            "t1",
            false,
            command("c1", "sleep 30", "inProgress", Value::Null),
        ),
        json!({"method": "item/commandExecution/requestApproval", "id": 0, "params": {
            "threadId": THREAD, "turnId": "t1", "itemId": "c1", "startedAtMs": 1}}),
    ]);
    fake.on("turn/start.1", &lines);
    fake.on(
        "turn/interrupt",
        &[
            answer(json!({})),
            note("serverRequest/resolved", json!({"requestId": 0})),
            completed("t1", "interrupted", Value::Null),
        ],
    );
    let mut lines = started("t2").to_vec();
    lines.push(completed("t2", "completed", Value::Null));
    fake.on("turn/start.2", &lines);
    // The end of the stopped command comes after its turn.
    fake.on(
        "thread/backgroundTerminals/clean",
        &[
            answer(json!({})),
            item("t1", true, command("c1", "sleep 30", "failed", Value::Null)),
        ],
    );
    let mut s = fake.open_ask();
    s.interrupt().unwrap();
    s.send("Wait").unwrap();
    until(&mut s, |e| matches!(e, Event::Approval(_)));
    s.interrupt().unwrap();
    s.interrupt().unwrap();
    let events = until(&mut s, is_end);
    assert_eq!(events[0], Event::ApprovalGone { id: "0".into() });
    assert!(matches!(&events[1], Event::Step(s) if s.status == StepStatus::Stopped));
    assert_eq!(turn_end(&events).outcome, Outcome::Interrupted);
    assert_eq!(
        fake.sent("turn/interrupt")[0]["params"],
        json!({"threadId": THREAD, "turnId": "t1"})
    );
    assert_eq!(fake.sent("turn/interrupt").len(), 1);
    assert_eq!(fake.sent("thread/backgroundTerminals/clean").len(), 1);
    s.send("Again").unwrap();
    let events = until(&mut s, is_end);
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(turn_end(&events).outcome, Outcome::Done);
}

#[test]
fn an_interrupt_before_the_turn_has_an_id_waits_for_it() {
    let fake = Fake::new();
    fake.on("turn/start", &started("t1"));
    fake.on(
        "turn/interrupt",
        &[completed("t1", "interrupted", Value::Null)],
    );
    let mut s = fake.open();
    s.send("Hi").unwrap();
    s.interrupt().unwrap();
    let events = until(&mut s, is_end);
    assert_eq!(turn_end(&events).outcome, Outcome::Interrupted);
}

#[test]
fn a_program_that_ignores_an_interrupt_is_stopped() {
    let fake = Fake::new();
    fake.on("turn/start", &started("t1"));
    let mut s = fake.open();
    event(&mut s);
    s.send("Hi").unwrap();
    s.interrupt().unwrap();
    let begun = Instant::now();
    let events = until(&mut s, |e| matches!(e, Event::Closed(_)));
    assert!(begun.elapsed() < WAIT);
    let [Event::TurnEnd(end), Event::Closed(fault)] = &events[..] else {
        panic!("{events:?}")
    };
    assert_eq!(end.outcome, Outcome::Interrupted);
    assert_eq!(fault.kind, FaultKind::Crashed);
    assert!(s.next(WAIT).is_none());
    assert_eq!(s.send("Hi").unwrap_err().kind, FaultKind::Crashed);
}

#[test]
fn a_token_limit_stops_the_run() {
    let fake = Fake::new();
    let mut lines = started("t1").to_vec();
    lines.extend([
        // A resumed thread repeats the count of its last turn.
        tokens("t0", 5000, 2000),
        tokens("t1", 5900, 900),
        tokens("t1", 6100, 200),
    ]);
    fake.on("turn/start", &lines);
    fake.on(
        "turn/interrupt",
        &[completed("t1", "interrupted", Value::Null)],
    );
    let spec = Spec {
        limit: Some(Limit::TurnTokens(1000)),
        ..fake.spec()
    };
    let mut s = fake.codex().open(&spec).unwrap();
    s.send("Hi").unwrap();
    let events = until(&mut s, is_end);
    let fault = failure(&events);
    assert_eq!(fault.kind, FaultKind::SpendLimit);
    assert!(fault.message.contains("1000 tokens"), "{fault}");
}

#[test]
fn a_usage_limit_says_when_it_ends() {
    let fake = Fake::new();
    let mut lines = started("t1").to_vec();
    lines.extend([
        json!({"method": "account/rateLimits/updated", "params": {"rateLimits": {
            "primary": {"usedPercent": 100, "windowDurationMins": 300, "resetsAt": 1798436748}}}}),
        // An update can hold only one of the windows.
        json!({"method": "account/rateLimits/updated", "params": {"rateLimits": {
            "secondary": {"usedPercent": 40, "windowDurationMins": 10080, "resetsAt": 1798900000}}}}),
        completed(
            "t1",
            "failed",
            json!({"message": "You've hit your usage limit.",
                "codexErrorInfo": "usageLimitExceeded"}),
        ),
    ]);
    fake.on("turn/start", &lines);
    let mut s = fake.open();
    s.send("Hi").unwrap();
    let events = until(&mut s, is_end);
    let fault = failure(&events);
    assert_eq!(fault.kind, FaultKind::UsageLimit);
    assert_eq!(fault.resets_at, Some(1798436748));
}

#[test]
fn a_lost_login_and_a_retry_are_told_apart() {
    let fake = Fake::new();
    let lost = json!({"message": "unexpected status 401 Unauthorized",
        "codexErrorInfo": {"httpConnectionFailed": {"httpStatusCode": 401}}});
    let mut lines = started("t1").to_vec();
    lines.extend([
        in_turn(
            "error",
            "t1",
            json!({"willRetry": true, "error": {"message": "Reconnecting... 2/5"}}),
        ),
        in_turn("error", "t1", json!({"willRetry": false, "error": lost})),
        completed("t1", "failed", lost),
    ]);
    fake.on("turn/start", &lines);
    let mut s = fake.open();
    event(&mut s);
    s.send("Hi").unwrap();
    let events = until(&mut s, is_end);
    assert!(matches!(&events[0], Event::Notice(n) if n.contains("Reconnecting... 2/5")));
    assert_eq!(events.len(), 2);
    assert_eq!(failure(&events).kind, FaultKind::SignedOut);
}

#[test]
fn a_crash_ends_the_turn_with_its_reason() {
    let fake = Fake::new();
    let mut lines = started("t1").to_vec();
    lines.push(item(
        "t1",
        false,
        command("c1", "ls", "inProgress", Value::Null),
    ));
    fake.on("turn/start", &lines);
    fake.stops_after("turn/start", "\nthread 'main' panicked\nmore\n");
    let mut s = fake.open();
    event(&mut s);
    s.send("Hi").unwrap();
    let events = until(&mut s, |e| matches!(e, Event::Closed(_)));
    assert!(matches!(&events[1], Event::Step(s) if s.status == StepStatus::Stopped));
    let Event::TurnEnd(end) = &events[2] else {
        panic!("{events:?}")
    };
    let Outcome::Failed(fault) = &end.outcome else {
        panic!("{end:?}")
    };
    assert_eq!(fault.kind, FaultKind::Crashed);
    assert!(fault.message.contains("thread 'main' panicked"), "{fault}");
    assert!(s.next(WAIT).is_none());
}

#[test]
fn a_line_that_nobody_can_read_does_not_end_the_turn() {
    let fake = Fake::new();
    let mut lines = started("t1").to_vec();
    lines.extend([
        json!("not an object"),
        json!({"method": "thread/hologram/updated", "params": {"threadId": THREAD}}),
        json!({"method": "item/started", "params": {"threadId": THREAD, "item":
            {"type": "hologram", "id": "h1"}}}),
        json!({"method": "item/agentMessage/delta", "params": {"threadId": THREAD, "delta": 5}}),
        json!({"method": "hologram/ask", "id": 9, "params": {"threadId": THREAD}}),
        delta("t1", "Hi"),
    ]);
    fake.raw("turn/start", &lines);
    let text = std::fs::read_to_string(fake.path("turn/start")).unwrap();
    std::fs::write(fake.path("turn/start"), format!("{{\"half\n{text}")).unwrap();
    // The end of a turn that nobody can read still ends the turn.
    fake.raw(
        "answer",
        &[json!({"method": "turn/completed", "params": {"threadId": THREAD, "turn": 1}})],
    );
    let mut s = fake.open();
    event(&mut s);
    s.send("Hi").unwrap();
    let events = until(&mut s, is_end);
    let [Event::Notice(_), Event::Delta(text), Event::TurnEnd(_)] = &events[..] else {
        panic!("{events:?}")
    };
    assert_eq!(text, "Hi");
    assert_eq!(failure(&events).kind, FaultKind::Protocol);
}

#[test]
fn a_session_resumes_with_the_present_prompt() {
    let fake = Fake::new();
    let spec = Spec {
        resume: Some(THREAD.into()),
        ..fake.spec()
    };
    let mut s = fake.codex().open(&spec).unwrap();
    assert!(matches!(event(&mut s), Event::Started { session, .. } if session == THREAD));
    let params = &fake.sent("thread/resume")[0]["params"];
    assert_eq!(params["threadId"], THREAD);
    assert_eq!(params["permissions"], "agentsi-session");
    let mut lines = started("t1").to_vec();
    lines.push(completed("t1", "completed", Value::Null));
    fake.on("turn/start", &lines);
    for _ in 0..2 {
        s.send("Hi").unwrap();
        // The fake gives each turn the same id.
        until(&mut s, is_end);
    }
    let turns = fake.sent("turn/start");
    let context = &turns[0]["params"]["additionalContext"]["agent_instructions"];
    assert_eq!(context["kind"], "application");
    let prompt = context["value"].as_str().unwrap();
    assert!(prompt.ends_with("You are Release Watcher."));
    assert!(turns[1]["params"].get("additionalContext").is_none());

    let gone = json!({"id": "@ID@", "error": {"code": -32600,
        "message": format!("no rollout found for thread id {THREAD}")}});
    fake.on("thread/resume", &[gone]);
    assert_eq!(fake.fault(&spec).kind, FaultKind::SessionLost);
}

#[test]
fn an_answer_with_a_schema_is_data() {
    let fake = Fake::new();
    let mut lines = started("t1").to_vec();
    lines.extend([
        message("t1", r#"{"verdict": "SAFE"}"#),
        completed("t1", "completed", Value::Null),
    ]);
    fake.on("turn/start", &lines);
    let schema = json!({"type": "object"});
    let spec = Spec {
        schema: Some(schema.clone()),
        ..fake.spec()
    };
    let mut s = fake.codex().open(&spec).unwrap();
    s.send("Hi").unwrap();
    let events = until(&mut s, is_end);
    assert_eq!(turn_end(&events).output, Some(json!({"verdict": "SAFE"})));
    assert_eq!(fake.sent("turn/start")[0]["params"]["outputSchema"], schema);
}

#[test]
fn the_health_says_what_is_wrong() {
    let fake = Fake::new();
    let codex = fake.codex();
    assert_eq!(
        codex.health(),
        Health::Ready {
            version: "0.180.0".into()
        }
    );
    fake.on("account/read", &[account(Value::Null)]);
    let kind = |h: Health| match h {
        Health::Fault(f) => f.kind,
        ready => panic!("{ready:?}"),
    };
    assert_eq!(kind(codex.health()), FaultKind::SignedOut);
    fake.on(
        "initialize",
        &[answer(json!({"userAgent": "agentsi/0.144.2 (x)",
            "codexHome": "/h", "platformFamily": "unix", "platformOs": "linux"}))],
    );
    assert_eq!(kind(codex.health()), FaultKind::Outdated);
    assert!(codex.label().contains("Experimental"));
}

#[test]
fn a_waker_ends_a_wait() {
    let fake = Fake::new();
    let mut s = fake.open();
    event(&mut s);
    let waker = s.waker();
    let begun = Instant::now();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        waker.wake();
    });
    assert_eq!(s.next(WAIT), None);
    assert!(begun.elapsed() < WAIT);
}

/// What a triggered run asks of Codex, whatever the agent may do and the event says.
#[test]
fn a_triggered_run_starts_a_read_only_thread() {
    use crate::meeting::Cancel;
    use crate::provider::{ProviderId, Providers};
    use crate::triggers::{run, tests as triggers};

    let fake = Fake::new();
    fake.on(
        "mcpServerStatus/list",
        &[answer(json!({"data": [mcp_status("other", "disabled")]}))],
    );
    let mut lines = started("t1").to_vec();
    lines.extend([
        message("t1", "NOTHING"),
        completed("t1", "completed", Value::Null),
    ]);
    fake.on("turn/start", &lines);
    let agent = triggers::agent(ProviderId::Codex, None);
    let events = triggers::hostile_events();
    let about = run::About {
        project: "App",
        language: "English",
        cwd: fake.project.path(),
        memory: "",
        events: &events,
    };
    let providers = Providers {
        codex: fake.codex(),
        ..Providers::default()
    };
    let call = run::call(&agent, &triggers::limits(), &about);
    let (end, fault) = run::execute(&providers, &call, &Cancel::default());
    assert_eq!((end.state, fault), ("nothing", None), "{end:?}");

    let start = &fake.sent("thread/start")[0]["params"];
    assert_eq!(start["approvalPolicy"], "never");
    assert_eq!(start["ephemeral"], true);
    let config = &start["config"];
    let profile = &config["permissions"]["agentsi-session"];
    assert_eq!(profile["network"]["enabled"], false);
    let files = profile["filesystem"].as_object().unwrap();
    assert!(
        files.values().all(|v| v == "read" || v == "deny"),
        "{files:?}"
    );
    assert_eq!(config["mcp_servers"], json!({"other": {"enabled": false}}));
    assert_eq!(config["web_search"], "disabled");
    assert_eq!(config["agents"]["enabled"], false);
    assert!(
        config["features"]
            .as_object()
            .unwrap()
            .values()
            .all(|v| v == false)
    );
}
