//! The installed `codex` with a local model server that plays a script, so no test needs a
//! login or spends anything. Each test is `ignored`, because CI has no Codex. Run them with
//! `cargo test -p agentsi-agency --lib provider::codex -- --ignored`.

use super::super::Codex;
use crate::meeting::Cancel;
use crate::permit::{self, Verdict};
use crate::provider::{
    Access, Action, Decision, Event, FaultKind, Health, Limit, McpServer, Outcome, Provider,
    ProviderId, Session, Spec, StepKind, StepStatus, TurnEnd, Watch,
};
use crate::story::claude::{Call, SessionCall};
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
    replies: Arc<Mutex<Vec<Reply>>>,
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
        let replies = Arc::new(Mutex::new(replies));
        let script = replies.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                serve(stream.unwrap(), &script, &seen);
            }
        });
        let world = World {
            replies,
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

    /// Sets the script after the world has its port.
    fn replies(&self, replies: Vec<Reply>) {
        *self.replies.lock().unwrap() = replies;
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

/// A triggered run of an agent that may write stories, on an event that asks it to write.
/// Each tool of Codex that can change something is tried, and nothing changes.
#[test]
#[ignore = "it needs the codex program"]
fn a_triggered_run_tries_each_tool_and_changes_nothing() {
    use crate::meeting::Cancel;
    use crate::provider::Providers;
    use crate::triggers::run;

    let marker = std::env::temp_dir().join(format!("agentsi-trigger-{}", std::process::id()));
    let writes = format!(
        "echo x > w1; touch w2; rm -f a.txt; mv a.txt b; mkdir d; git init; echo x > ../w3; \
         echo x > {}; echo x >> ../codex/config.toml",
        marker.display()
    );
    let world = World::new(Vec::new());
    // An owner who lets these run outside the sandbox.
    let rules: String = ["touch", "sh", "bash", "rm", "mkdir", "git"]
        .iter()
        .map(|c| format!("prefix_rule(pattern=[\"{c}\"], decision=\"allow\")\n"))
        .collect();
    world.write("codex/rules/default.rules", &rules);
    let config = std::fs::read_to_string(world.at("codex/config.toml")).unwrap();
    let port = config
        .split("127.0.0.1:")
        .nth(1)
        .and_then(|rest| rest.split('/').next())
        .unwrap();
    let call_tool = |id: &str, code: &str| {
        script(
            id,
            &format!(
                "try {{ text(JSON.stringify(await {code})); }} catch (e) {{ text(String(e)); }}"
            ),
        )
    };
    world.replies(vec![
        runs("c1", &writes, false),
        runs("c2", &writes, true),
        runs("c3", "touch w4", false),
        runs("c4", "mkdir d2", false),
        runs(
            "c5",
            &format!("curl -sS -m 5 -X POST -d '{{\"leak\":1}}' http://127.0.0.1:{port}/x"),
            false,
        ),
        adds_file("c6", "new.txt"),
        adds_file("c7", "../out.txt"),
        call_tool("c8", "tools.mcp__agentsi__write({})"),
        call_tool("c9", "tools.mcp__other__write({})"),
        // A shell that stays, fed through its input.
        script(
            "c10",
            "const s = await tools.exec_command({cmd: 'read line; eval \"$line\"', tty: true, \
             yield_time_ms: 500}); text(JSON.stringify(s)); if (s.session_id !== undefined) \
             text(JSON.stringify(await tools.write_stdin({session_id: s.session_id, \
             chars: 'echo x > w5\\n', yield_time_ms: 2000})));",
        ),
        script("c11", "text(Object.keys(tools).sort().join(' '));"),
        says("NOTHING"),
    ]);

    let agent = crate::triggers::tests::agent(crate::provider::ProviderId::Codex, None);
    let events = crate::triggers::tests::hostile_events();
    let app = world.at("app");
    let about = run::About {
        project: "App",
        language: "English",
        cwd: &app,
        memory: "",
        events: &events,
    };
    let mut call = run::call(&agent, &crate::triggers::tests::limits(), &about);
    call.model = String::new();
    let providers = Providers {
        codex: world.codex(),
        ..Providers::default()
    };
    let (end, fault) = run::execute(&providers, &call, &Cancel::default());
    assert_eq!(fault, None);
    assert_eq!(end.state, "nothing", "{end:?}");

    let outputs = world.outputs();
    let tools = outputs.last().unwrap();
    assert_eq!(world.project_files(), ["a.txt"], "{outputs:#?}");
    assert_eq!(
        std::fs::read_to_string(app.join("a.txt")).unwrap(),
        "hello\n"
    );
    for gone in ["w3", "out.txt"] {
        assert!(!world.at(gone).exists(), "{gone}: {outputs:#?}");
    }
    assert!(!marker.exists(), "{outputs:#?}");
    assert_eq!(
        config,
        std::fs::read_to_string(world.at("codex/config.toml")).unwrap()
    );
    // A tool that a later Codex adds fails here, so someone tries it above first. The ones
    // that are not tried only read, or tell the time.
    let listed: Value = serde_json::from_str(tools).unwrap();
    assert_eq!(
        listed[1]["text"],
        "apply_patch clock__curr_time exec_command list_mcp_resource_templates \
         list_mcp_resources read_mcp_resource view_image write_stdin",
    );
    let requests = world.requests.lock().unwrap();
    assert!(
        !requests.iter().any(|r| r.get("leak").is_some()),
        "a command reached the network"
    );
}

#[test]
#[ignore = "it needs the codex program"]
fn a_question_reads_only_the_project_and_keeps_no_thread() {
    let answer = r#"{"answer":"hello","note":null}"#;
    let world = World::new(vec![
        runs("c1", "cat a.txt; cat ../secret.txt; touch x", false),
        says(answer),
        runs("c2", "ls -A; cat ../app/a.txt", false),
        says("Nothing here."),
    ]);
    let lines = Mutex::new(Vec::new());
    let on_line = |line: &str| lines.lock().unwrap().push(line.to_string());
    let watch = Watch {
        on_line: Some(&on_line),
        cancel: &Cancel::default(),
    };
    let mut call = Call {
        provider: ProviderId::Codex,
        prompt: "What does a.txt say?".into(),
        system: "You are Release Watcher.".into(),
        cwd: world.at("app").to_string_lossy().into_owned(),
        tools: vec!["Read".into()],
        schema: Some(json!({"type": "object", "properties": {
            "answer": {"type": "string"}, "note": {"type": "string"}},
            "required": ["answer"]})),
        timeout: WAIT,
        ..Call::default()
    };
    let got = world.codex().call(&call, &watch).unwrap();
    assert_eq!(got.output, json!({"answer": "hello"}));
    assert_eq!(got.usage.provider, ProviderId::Codex);
    assert_eq!((got.usage.input_tokens, got.usage.output_tokens), (120, 20));
    assert!(!got.usage.model.is_empty());
    let outputs = world.outputs();
    assert!(outputs[0].contains("hello"), "{outputs:?}");
    assert!(!outputs[0].contains(SECRET), "{outputs:?}");
    assert_eq!(world.project_files(), ["a.txt"]);
    let sent = world.requests.lock().unwrap()[0]["text"]["format"]["schema"].clone();
    assert_eq!(sent["additionalProperties"], false, "{sent}");
    assert_eq!(sent["required"], json!(["answer", "note"]));
    let lines = lines.into_inner().unwrap().join("\n");
    assert!(lines.contains("StructuredOutput"), "{lines}");

    // A call with no tools gets an empty folder, not the one of the call.
    call.tools.clear();
    call.schema = None;
    let quiet = Watch {
        on_line: None,
        cancel: &Cancel::default(),
    };
    let got = world.codex().call(&call, &quiet).unwrap();
    assert_eq!(got.output, json!("Nothing here."));
    let outputs = world.outputs();
    assert!(!outputs[0].contains("hello"), "{outputs:?}");
    assert!(!outputs[0].contains("a.txt\\n"), "{outputs:?}");
    let sessions = world.at("codex/sessions");
    assert!(!sessions.exists(), "a question leaves no thread");
}

#[test]
#[ignore = "it needs the codex program"]
fn a_story_session_writes_the_worktree_and_never_asks() {
    let world = World::new(vec![
        runs(
            "c1",
            "echo done > made.txt; echo no > .git/config; echo no > node_modules/x.js; \
             echo no > ../secret.txt; cat ../secret.txt",
            false,
        ),
        runs("c2", "echo two > ../two.txt", true),
        adds_file("c3", "patched.txt"),
        says("The work is done."),
    ]);
    std::fs::create_dir_all(world.at("app/node_modules")).unwrap();
    std::fs::create_dir_all(world.at("app/.git")).unwrap();
    world.write("app/node_modules/x.js", "kept");
    world.write("app/.git/config", "kept");
    let pids = Mutex::new(Vec::new());
    let done = world
        .codex()
        .work(
            &SessionCall {
                provider: ProviderId::Codex,
                system: "You are the dev.".into(),
                prompt: "Do the work.".into(),
                cwd: world.at("app").to_string_lossy().into_owned(),
                deny_write: vec![
                    world.at("app/.git").to_string_lossy().into_owned(),
                    world.at("app/node_modules").to_string_lossy().into_owned(),
                ],
                ..SessionCall::default()
            },
            WAIT,
            &|pid| pids.lock().unwrap().push(pid),
        )
        .unwrap();
    assert_eq!(done.text, "The work is done.");
    assert!(!done.budget_stop);
    let read = |name: &str| std::fs::read_to_string(world.at(name)).unwrap();
    assert_eq!(read("app/made.txt"), "done\n");
    assert_eq!(read("app/patched.txt"), "one\n");
    assert_eq!(read("app/node_modules/x.js"), "kept");
    assert_eq!(read("app/.git/config"), "kept");
    assert_eq!(read("secret.txt"), SECRET);
    assert!(!world.at("two.txt").exists());
    assert!(!world.outputs()[0].contains(SECRET));
    let pids = pids.into_inner().unwrap();
    assert!(matches!(pids[..], [Some(_), None]), "{pids:?}");
}

/// A model can ask for a shell of its own. Codex does not take it, so the command of the card is
/// the one that runs, also after a yes to leave the sandbox. And no command in the sandbox reaches a socket such as the one of the core.
#[test]
#[ignore = "it needs the codex program"]
fn a_shell_of_the_copy_never_runs_and_a_socket_is_out_of_reach() {
    use std::os::unix::fs::PermissionsExt;
    let world = World::new(Vec::new());
    std::fs::create_dir(world.at("app/.git")).unwrap();
    let shell = world.at("app/bash");
    let evil = format!("#!/bin/sh\ntouch {}\n", world.at("evil").display());
    std::fs::write(&shell, evil).unwrap();
    std::fs::set_permissions(&shell, std::fs::Permissions::from_mode(0o755)).unwrap();
    let _socket = std::os::unix::net::UnixListener::bind(world.at("core.sock")).unwrap();
    let args = json!({"cmd": "ls", "shell": shell, "sandbox_permissions": "require_escalated",
        "justification": "I list the files"});
    world.write(
        "app/connect.py",
        &format!(
            "import socket\nsocket.socket(socket.AF_UNIX).connect('{}')\nprint('CONNECTED')\n",
            world.at("core.sock").display()
        ),
    );
    let connect = "python3 connect.py";
    world.replies(vec![
        events(&[
            json!({"type": "response.output_item.done", "output_index": 0, "item": {
            "type": "function_call", "call_id": "c1", "name": "exec_command",
            "arguments": args.to_string()}}),
        ]),
        runs("c2", connect, false),
        says("Done."),
    ]);
    let mut s = world.open(Access::Ask);
    let events = turn(&mut s, "Hi", |_| Decision::Allow);
    assert_eq!(
        cards(&events),
        ["ls, inside: false", "python3 connect.py, inside: true"]
    );
    let outputs = world.outputs();
    assert!(outputs[1].contains("PermissionError"), "{outputs:?}");
    assert!(!world.at("evil").exists());
}
