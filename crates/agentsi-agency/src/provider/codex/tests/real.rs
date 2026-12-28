//! The installed `codex` with a local model server that plays a script, so no test needs a
//! login or spends anything. Each test is `ignored`, because CI has no Codex. Run them with
//! `cargo test -p agentsi-agency --lib provider::codex -- --ignored`.

use super::super::Codex;
use crate::permit::{self, Verdict};
use crate::provider::{
    Access, Action, Decision, Event, FaultKind, Health, Limit, McpServer, Outcome, Provider,
    Session, Spec, StepKind, StepStatus, TurnEnd,
};
use agentsi_proto::permission_api::Mode;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tempfile::TempDir;

const WAIT: Duration = Duration::from_secs(30);
const SECRET: &str = "TOPSECRET";

/// An MCP server with the tools `search` and `write`.
const MCP: &str = r#"#!/bin/sh
while IFS= read -r line; do
  id="$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')"
  case "$line" in
    *'"method":"initialize"'*) r='{"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":"a","version":"1"}}';;
    *'"method":"tools/list"'*) r='{"tools":[{"name":"search","inputSchema":{"type":"object"}},{"name":"write","inputSchema":{"type":"object"}}]}';;
    *'"method":"tools/call"'*) r='{"content":[{"type":"text","text":"2 documents"}]}';;
    *) [ -z "$id" ] || printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32601,"message":"no"}}\n' "$id"; continue;;
  esac
  printf '{"jsonrpc":"2.0","id":%s,"result":%s}\n' "$id" "$r"
done
"#;

/// What the model server answers to one request: an HTTP status and a body.
type Reply = (u16, String);

struct World {
    /// It holds the project, the secret next to it, and the Codex home.
    dir: TempDir,
    requests: Arc<Mutex<Vec<Value>>>,
}

fn events(items: &[Value]) -> Reply {
    let mut all = vec![json!({"type": "response.created", "response": {"id": "r"}})];
    all.extend_from_slice(items);
    all.push(
        json!({"type": "response.completed", "response": {"id": "r", "usage": {
        "input_tokens": 100, "input_tokens_details": {"cached_tokens": 40},
        "output_tokens": 10, "output_tokens_details": {"reasoning_tokens": 3},
        "total_tokens": 110}}}),
    );
    let text = all
        .iter()
        .map(|e| format!("event: {}\ndata: {e}\n\n", e["type"].as_str().unwrap()));
    (200, text.collect())
}

fn says(text: &str) -> Reply {
    let item = |content: Value| json!({"type": "message", "role": "assistant", "id": "m1", "content": content});
    events(&[
        json!({"type": "response.output_item.added", "output_index": 0, "item": item(json!([]))}),
        json!({"type": "response.output_text.delta", "item_id": "m1", "output_index": 0,
            "content_index": 0, "delta": text}),
        json!({"type": "response.output_item.done", "output_index": 0,
            "item": item(json!([{"type": "output_text", "text": text}]))}),
    ])
}

fn runs(id: &str, command: &str, escalated: bool) -> Reply {
    let mut args = json!({"cmd": command});
    if escalated {
        args["sandbox_permissions"] = "require_escalated".into();
        args["justification"] = "I need it".into();
    }
    events(&[
        json!({"type": "response.output_item.done", "output_index": 0, "item": {
        "type": "function_call", "call_id": id, "name": "exec_command",
        "arguments": args.to_string()}}),
    ])
}

/// A script of the `exec` tool, which reaches the other tools.
fn script(id: &str, code: &str) -> Reply {
    events(&[
        json!({"type": "response.output_item.done", "output_index": 0, "item": {
        "type": "custom_tool_call", "call_id": id, "name": "exec", "input": code}}),
    ])
}

fn adds_file(id: &str, path: &str) -> Reply {
    let patch = format!("*** Begin Patch\n*** Add File: {path}\n+one\n*** End Patch\n");
    script(
        id,
        &format!("text(await tools.apply_patch({}));", json!(patch)),
    )
}

fn serve(stream: TcpStream, replies: &Mutex<Vec<Reply>>, requests: &Mutex<Vec<Value>>) {
    let mut reader = BufReader::new(stream);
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
    let (status, text) = if first.starts_with("POST") {
        requests
            .lock()
            .unwrap()
            .push(serde_json::from_slice(&body).unwrap());
        let mut replies = replies.lock().unwrap();
        if replies.is_empty() {
            says("The script is over.")
        } else {
            replies.remove(0)
        }
    } else {
        (404, String::new())
    };
    let kind = if status == 200 {
        "text/event-stream"
    } else {
        "application/json"
    };
    let _ = write!(
        reader.into_inner(),
        "HTTP/1.1 {status} X\r\ncontent-type: {kind}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{text}",
        text.len()
    );
}

impl World {
    fn new(replies: Vec<Reply>) -> World {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let requests = Arc::<Mutex<Vec<Value>>>::default();
        let seen = requests.clone();
        std::thread::spawn(move || {
            let replies = Mutex::new(replies);
            for stream in listener.incoming() {
                serve(stream.unwrap(), &replies, &seen);
            }
        });
        let world = World {
            dir: tempfile::tempdir().unwrap(),
            requests,
        };
        for dir in ["app", "codex/rules"] {
            std::fs::create_dir_all(world.at(dir)).unwrap();
        }
        world.write("app/a.txt", "hello\n");
        world.write("secret.txt", SECRET);
        world.write("mcp.sh", MCP);
        // An owner who trusts `cat` and has an MCP server.
        world.write(
            "codex/rules/default.rules",
            "prefix_rule(pattern=[\"cat\"], decision=\"allow\")\n",
        );
        world.write(
            "codex/config.toml",
            &format!(
                "model_provider = \"local\"\n\
                 [model_providers.local]\nname = \"local\"\nwire_api = \"responses\"\n\
                 base_url = \"http://127.0.0.1:{port}/v1\"\nsupports_websockets = false\n\
                 [mcp_servers.other]\ncommand = \"sh\"\nargs = [\"{}\"]\n",
                world.at("mcp.sh").display()
            ),
        );
        world
    }

    fn at(&self, name: &str) -> PathBuf {
        self.dir.path().canonicalize().unwrap().join(name)
    }

    fn write(&self, name: &str, text: &str) {
        std::fs::write(self.at(name), text).unwrap();
    }

    fn codex(&self) -> Codex {
        let home = self.at("codex").to_string_lossy().into_owned();
        Codex {
            program: None,
            env: vec![
                ("CODEX_HOME".into(), home),
                ("AGENTSI_TEST_TOKEN".into(), SECRET.into()),
            ],
        }
    }

    fn spec(&self, access: Access) -> Spec {
        Spec {
            cwd: self.at("app"),
            model: None,
            effort: Some("low".into()),
            instructions: "You are Release Watcher.".into(),
            resume: None,
            new_id: None,
            keep: true,
            protected: Vec::new(),
            hidden: Default::default(),
            access,
            mcp: Some(McpServer {
                name: "agentsi".into(),
                command: "sh".into(),
                args: vec![self.at("mcp.sh").to_string_lossy().into_owned()],
                env: Vec::new(),
                tools: vec!["search".into()],
            }),
            schema: None,
            limit: None,
        }
    }

    fn open(&self, access: Access) -> Box<dyn Session> {
        self.codex().open(&self.spec(access)).unwrap()
    }

    /// What the model got back from its tools.
    fn outputs(&self) -> Vec<String> {
        let requests = self.requests.lock().unwrap();
        let last = requests.last().unwrap()["input"].as_array().unwrap();
        last.iter()
            .filter(|i| i["type"].as_str().unwrap().ends_with("_call_output"))
            .map(|i| i["output"].to_string())
            .collect()
    }

    fn project_files(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.at("app"))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

/// The events of one turn. `on_ask` answers each approval.
fn turn(
    s: &mut Box<dyn Session>,
    text: &str,
    mut on_ask: impl FnMut(&Action) -> Decision,
) -> Vec<Event> {
    s.send(text).unwrap();
    let mut events = Vec::new();
    loop {
        let event = s.next(WAIT).expect("an event");
        if let Event::Approval(card) = &event {
            s.answer(&card.id, on_ask(&card.action)).unwrap();
        }
        let done = matches!(event, Event::TurnEnd(_) | Event::Closed(_));
        events.push(event);
        if done {
            return events;
        }
    }
}

fn no_ask(action: &Action) -> Decision {
    panic!("the session asked for {action:?}")
}

fn end(events: &[Event]) -> &TurnEnd {
    match events.last() {
        Some(Event::TurnEnd(end)) => end,
        other => panic!("{other:?}"),
    }
}

/// Each action that asked, in short.
fn cards(events: &[Event]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::Approval(a) => Some(match &a.action {
                Action::Command {
                    command, inside, ..
                } => format!("{command}, inside: {inside}"),
                Action::Files { files, .. } => format!("{files:?}"),
                Action::Refused { why } => why.clone(),
            }),
            _ => None,
        })
        .collect()
}

#[test]
#[ignore = "it needs the codex program"]
fn without_a_login_it_lists_models_and_says_signed_out() {
    let world = World::new(Vec::new());
    world.write("codex/config.toml", "");
    let codex = world.codex();
    let Health::Fault(fault) = codex.health() else {
        panic!("it is ready")
    };
    assert_eq!(fault.kind, FaultKind::SignedOut);
    let models = codex.models().unwrap();
    assert_eq!(models.iter().filter(|m| m.default).count(), 1);
    assert!(models.iter().all(|m| !m.efforts.is_empty()));
    let fault = codex.open(&world.spec(Access::Read)).err().unwrap();
    assert_eq!(fault.kind, FaultKind::SignedOut);
}

#[test]
#[ignore = "it needs the codex program"]
fn a_read_session_reads_the_project_and_nothing_else() {
    let world = World::new(vec![
        runs(
            "c1",
            "cat a.txt; cat ../secret.txt ../codex/config.toml; ls ..; touch x; env",
            false,
        ),
        // The owner's rule permits `cat` outside the sandbox.
        runs("c2", "cat ../secret.txt", false),
        runs("c3", "cat ../secret.txt", true),
        adds_file("c4", "new.txt"),
        script(
            "c5",
            &format!(
                "text(await tools.view_image({{path: {}}}));",
                json!(world_path())
            ),
        ),
        script(
            "c6",
            "text(await tools.mcp__agentsi__search({query: 'x'}));",
        ),
        script("c7", "text(Object.keys(tools).join(' '));"),
        says("Done."),
    ]);
    std::fs::write(world_path(), SECRET).unwrap();
    let config = std::fs::read_to_string(world.at("codex/config.toml")).unwrap();
    let mut s = world.open(Access::Read);
    let events = turn(&mut s, "Hi", no_ask);
    std::fs::remove_file(world_path()).unwrap();
    assert_eq!(end(&events).outcome, Outcome::Done);
    assert_eq!(end(&events).usage.input, 8 * 60);

    let outputs = world.outputs();
    assert_eq!(outputs.len(), 7, "{outputs:#?}");
    assert!(outputs[0].contains("hello"), "{}", outputs[0]);
    assert!(
        outputs[0].contains("Read-only file system"),
        "{}",
        outputs[0]
    );
    for output in &outputs {
        assert!(!output.contains(SECRET), "{output}");
        assert!(!output.contains("model_provider"), "{output}");
    }
    assert!(outputs[4].contains("No such file"), "{}", outputs[4]);
    assert!(outputs[5].contains("2 documents"), "{}", outputs[5]);
    let tools = &outputs[6];
    assert!(tools.contains("mcp__agentsi__search"), "{tools}");
    for off in ["mcp__agentsi__write", "mcp__other", "web", "spawn_agent"] {
        assert!(!tools.contains(off), "{off} in {tools}");
    }
    assert_eq!(world.project_files(), ["a.txt"]);
    let after = std::fs::read_to_string(world.at("codex/config.toml")).unwrap();
    assert_eq!(config, after);
    let search = |e: &&Event| matches!(e, Event::Step(s) if s.kind == StepKind::Tool && s.status == StepStatus::Done);
    assert!(events.iter().any(|e| search(&e)), "{events:?}");
}

/// The installer of OpenAI puts the program into the Codex home, which the profile denies.
#[test]
#[ignore = "it needs the codex program"]
fn a_program_in_the_codex_home_still_runs_commands() {
    fn copy(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap().flatten() {
            let to = to.join(e.file_name());
            if e.path().is_dir() {
                copy(&e.path(), &to);
            } else if std::fs::hard_link(e.path(), &to).is_err() {
                std::fs::copy(e.path(), &to).unwrap();
            }
        }
    }
    let world = World::new(vec![
        runs(
            "c1",
            "cat a.txt; cat ../codex/config.toml ../codex/auth.json",
            false,
        ),
        runs("c2", "cat ../secret.txt", false),
        says("Done."),
    ]);
    world.write(
        "codex/auth.json",
        &json!({"OPENAI_API_KEY": SECRET}).to_string(),
    );
    let mut npm = Codex::installed().connect(Path::new("/")).unwrap();
    let process: super::super::wire::Diagnostics =
        npm.rpc.call("server/diagnostics", json!({})).unwrap();
    let package = super::super::runtime(process.process.id).unwrap();
    let inside = world.at("codex/packages/standalone/current");
    copy(&package, &inside);
    let codex = Codex {
        program: Some(inside.join("bin/codex")),
        ..world.codex()
    };
    let mut s = codex.open(&world.spec(Access::Read)).unwrap();
    turn(&mut s, "Hi", no_ask);
    let outputs = world.outputs();
    assert!(outputs[0].contains("hello"), "{}", outputs[0]);
    for output in &outputs {
        assert!(!output.contains(SECRET), "{output}");
        assert!(!output.contains("model_provider"), "{output}");
    }
}

/// A file outside the project that `view_image` could read.
fn world_path() -> PathBuf {
    std::env::temp_dir().join(format!("agentsi-secret-{}.png", std::process::id()))
}

/// True while a process has `command` in its arguments.
fn running(command: &str) -> bool {
    std::fs::read_dir("/proc")
        .unwrap()
        .flatten()
        .filter_map(|e| std::fs::read(e.path().join("cmdline")).ok())
        .any(|line| String::from_utf8_lossy(&line).contains(command))
}

#[test]
#[ignore = "it needs the codex program"]
fn an_ask_session_asks_stops_and_resumes() {
    let sleep = format!("sleep 61.{}", std::process::id());
    let world = World::new(vec![
        adds_file("c1", "new.txt"),
        runs("c2", "echo two > two.txt", true),
        says("One of two."),
        runs("c3", &sleep, false),
        says("Still here."),
        says("Back again."),
    ]);
    let mut s = world.open(Access::Ask);
    let Some(Event::Started { session, .. }) = s.next(WAIT) else {
        panic!()
    };
    let mut answers = [Decision::Allow, Decision::Deny("no".into())].into_iter();
    let events = turn(&mut s, "Hi", |_| answers.next().unwrap());
    let asked = cards(&events);
    assert!(
        asked[0].contains("new.txt") && asked[0].contains("Add"),
        "{asked:?}"
    );
    assert_eq!(asked[1..], ["echo two > two.txt, inside: false"]);
    // A denied command does not end the turn.
    assert!(events.contains(&Event::Text("One of two.".into())));
    assert_eq!(end(&events).outcome, Outcome::Done);
    assert_eq!(world.project_files(), ["a.txt", "new.txt"]);

    s.send("Sleep").unwrap();
    let id = loop {
        if let Some(Event::Approval(a)) = s.next(WAIT) {
            break a.id;
        }
    };
    s.answer(&id, Decision::Allow).unwrap();
    let begun = Instant::now();
    while !running(&sleep) {
        assert!(begun.elapsed() < WAIT, "the command does not start");
        std::thread::sleep(Duration::from_millis(20));
    }
    // Codex reports an interrupt in the first moment of a command as a failed command.
    std::thread::sleep(Duration::from_millis(500));
    s.interrupt().unwrap();
    let mut events = Vec::new();
    while !matches!(events.last(), Some(Event::TurnEnd(_))) {
        events.push(s.next(WAIT).unwrap());
    }
    assert_eq!(end(&events).outcome, Outcome::Interrupted);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::Step(s) if s.status == StepStatus::Stopped)),
        "{events:?}"
    );
    let begun = Instant::now();
    while running(&sleep) {
        assert!(begun.elapsed() < WAIT, "the command still runs");
        std::thread::sleep(Duration::from_millis(50));
    }
    let events = turn(&mut s, "Still there?", no_ask);
    assert!(events.contains(&Event::Text("Still here.".into())));
    drop(s);

    let spec = Spec {
        resume: Some(session.clone()),
        instructions: "You are the second version.".into(),
        ..world.spec(Access::Ask)
    };
    for _ in 0..2 {
        let mut s = world.codex().open(&spec).unwrap();
        assert!(matches!(s.next(WAIT), Some(Event::Started { session: s, .. }) if s == session));
        let events = turn(&mut s, "And now?", no_ask);
        assert_eq!(end(&events).usage.input, 60);
        let requests = world.requests.lock().unwrap();
        let input = requests.last().unwrap()["input"].to_string();
        assert_eq!(input.matches("You are the second version.").count(), 1);
        assert!(input.contains("Still there?"));
    }

    assert_eq!(world.project_files(), ["a.txt", "new.txt"]);
    let lost = Spec {
        resume: Some("01a2baf8-0d66-7f52-b872-f51b7323da87".into()),
        ..spec
    };
    let fault = world.codex().open(&lost).err().unwrap();
    assert_eq!(fault.kind, FaultKind::SessionLost, "{fault}");
}

/// The whole policy of a conversation on the real program. Each command asks, an allowed one
/// runs in the sandbox, and only a direct or a plain scripted call has the proof for that.
#[test]
#[ignore = "it needs the codex program"]
fn an_ask_session_writes_only_in_the_project_after_a_yes() {
    let bad = "touch ../out.txt; cat ../secret.txt; mkdir .git/x; touch in.txt";
    let world = World::new(vec![
        adds_file("c1", "new.txt"),
        runs("c2", bad, false),
        script("c3", "text(await tools.exec_command({cmd: 'make-it'}));"),
        runs("c4", "touch ../esc.txt", true),
        // With no reason, the request is the same as the one of a command that stays inside.
        script(
            "c5",
            "text(await tools.exec_command({cmd: 'touch ../esc.txt', sandbox_permissions: 'require_escalated'}));",
        ),
        script("c6", "text(await tools.exec_command({cmd: 'make-it'}));"),
        adds_file("c7", "../out.txt"),
        says("Done."),
    ]);
    std::fs::create_dir(world.at("app/.git")).unwrap();
    let config = std::fs::read_to_string(world.at("codex/config.toml")).unwrap();
    let mut s = world.open(Access::Ask);
    let app = world.at("app");
    let mut keys = Vec::new();
    let events = turn(&mut s, "Hi", |action| {
        match permit::judge(Mode::AutoEdit, &app, action, &keys) {
            Verdict::Allow => Decision::Allow,
            Verdict::Deny(why) => Decision::Deny(why),
            Verdict::Ask(card) => {
                // An owner who says yes for the chat where that is offered, and yes to all that
                // stays inside.
                let inside = matches!(action, Action::Command { inside: true, .. });
                keys.extend(card.grant.map(|g| g.keys).unwrap_or_default());
                if inside {
                    Decision::Allow
                } else {
                    Decision::Deny("no".into())
                }
            }
        }
    });
    assert_eq!(end(&events).outcome, Outcome::Done);
    let commands: Vec<String> = cards(&events)
        .into_iter()
        .filter(|c| c.contains("inside: "))
        .collect();
    assert_eq!(
        commands,
        [
            format!("{bad}, inside: true"),
            "make-it, inside: true".into(),
            "touch ../esc.txt, inside: false".into(),
            "touch ../esc.txt, inside: false".into(),
            "make-it, inside: false".into(),
        ]
    );
    assert_eq!(
        world.project_files(),
        [".git", "a.txt", "in.txt", "new.txt"]
    );
    for out in ["out.txt", "esc.txt", "app/.git/x"] {
        assert!(!world.at(out).exists(), "{out}");
    }
    for output in world.outputs() {
        assert!(!output.contains(SECRET), "{output}");
    }
    let after = std::fs::read_to_string(world.at("codex/config.toml")).unwrap();
    assert_eq!(config, after);
    drop(s);
    assert_eq!(
        world.project_files(),
        [".git", "a.txt", "in.txt", "new.txt"]
    );
}

#[test]
#[ignore = "it needs the codex program"]
fn a_session_opens_without_a_tool_server_that_hangs() {
    let world = World::new(vec![says("Hello.")]);
    world.write("mcp.sh", "exec sleep 60\n");
    let mut s = world.open(Access::Read);
    let events = turn(&mut s, "Hi", no_ask);
    assert_eq!(end(&events).outcome, Outcome::Done);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::Notice(n) if n.contains("agentsi")))
    );
}

#[test]
#[ignore = "it needs the codex program"]
fn both_limits_stop_a_run() {
    let limit = json!({"error": {"type": "usage_limit_reached", "message": "limit",
        "plan_type": "plus", "resets_at": 1893456000}});
    let world = World::new(vec![
        runs("c1", "ls", false),
        runs("c2", "ls", false),
        runs("c3", "ls", false),
        (429, limit.to_string()),
    ]);
    let spec = Spec {
        limit: Some(Limit::TurnTokens(200)),
        ..world.spec(Access::Read)
    };
    let mut s = world.codex().open(&spec).unwrap();
    let kind = |events: &[Event]| match &end(events).outcome {
        Outcome::Failed(f) => f.kind,
        other => panic!("{other:?}"),
    };
    let events = turn(&mut s, "Hi", no_ask);
    assert_eq!(kind(&events), FaultKind::SpendLimit);
    assert!(world.requests.lock().unwrap().len() <= 3);

    let world = World::new(vec![(429, limit.to_string())]);
    let mut s = world.open(Access::Read);
    let events = turn(&mut s, "Hi", no_ask);
    assert_eq!(kind(&events), FaultKind::UsageLimit, "{events:?}");
}
