//! The tool `show` of `agentsi mcp` on a real core. With `AGENTSI_DESK_SESSION`, the server lists
//! the tools that read and `show`, and it sends `threads.show`. An agent of a conversation cannot
//! write tickets. Without the variable, the server has the nine other tools.

use agentsi_proto::agents_api::AgentsCreate;
use agentsi_proto::client::Client;
use agentsi_proto::core_api::{Empty, Shutdown};
use agentsi_proto::triggers_api::TriggersSet;
use serde_json::{Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const REGISTRY: &str = r#"{"owner":{"name":"Ada","language":"English"},"products":[
  {"id":"alpha","name":"Alpha","paths":["/work/alpha"],"status":"active","roles":["pm"]}]}"#;

const SESSION: &str = "1b4e28ba-2fa1-41d2-883f-0016d3cca427";

const BASE: [&str; 9] = [
    "search",
    "get_doc",
    "list_minutes",
    "pending_decisions",
    "role_memory",
    "list_tickets",
    "get_ticket",
    "add_ticket",
    "update_ticket",
];

struct Work {
    dir: tempfile::TempDir,
    socket: PathBuf,
    core: PathBuf,
}

impl Drop for Work {
    fn drop(&mut self) {
        if let Ok(mut c) = Client::connect(&self.socket) {
            let _ = c.call::<Shutdown>(&Empty {});
        }
    }
}

fn core_program() -> PathBuf {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("run with cargo"));
    // The build folder may hold a core of another checkout: mark the sources as changed.
    let main = manifest.join("../agentsi-core/src/main.rs");
    let file = std::fs::OpenOptions::new().write(true).open(&main).unwrap();
    file.set_modified(std::time::SystemTime::now()).unwrap();
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let status = Command::new(cargo)
        .args(["build", "-q", "-p", "agentsi-core", "--bins"])
        .status()
        .expect("cargo runs");
    assert!(status.success(), "cargo build -p agentsi-core");
    Path::new(env!("CARGO_BIN_EXE_agentsi"))
        .parent()
        .unwrap()
        .join("agentsi-core")
}

fn root(w: &Work) -> PathBuf {
    w.dir.path().join("root")
}

/// A data root with a decision and two conversations of `alpha`. The session of the test is of
/// the older one.
fn work() -> Work {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("agentsi.config.json"), REGISTRY).unwrap();
    let mut conn = agentsi_store::db::open_writer(&agentsi_store::paths::db_path(&root)).unwrap();
    agentsi_store::db::migrate(&mut conn).unwrap();
    conn.execute_batch(&format!(
        "insert into decisions (id, product, text, why, status, kind) values (1, 'alpha', 'Ship it', 'w', 'pending', 'product');
         insert into threads (id, product, agent, created_at, updated_at) values ('t1', 'alpha', 'pm', '2026-11-09T10:00:00.000Z', '2026-11-09T10:00:00.000Z'),
           ('t2', 'alpha', 'pm', '2026-11-10T10:00:00.000Z', '2026-11-10T10:00:00.000Z');
         insert into thread_agents (thread, agent, session, provider) values ('t1', 'pm', '{SESSION}', 'claude'), ('t2', 'pm', 'newer', 'claude');"
    ))
    .unwrap();
    Work {
        socket: dir.path().join("run/core.sock"),
        core: core_program(),
        dir,
    }
}

/// One MCP session: the requests go in on stdin, and the answers come back by id. The last
/// answer is `tools/list`.
fn session(w: &Work, env: &[(&str, &str)], calls: &[(&str, Value)]) -> Vec<Value> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_agentsi"))
        .arg("mcp")
        .current_dir(w.dir.path())
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", w.dir.path())
        .env("AGENTSI_HOME", root(w))
        .env("AGENTSI_CORE_SOCKET", &w.socket)
        .env("AGENTSI_CORE_BIN", &w.core)
        .envs(env.iter().copied())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = String::from(
        "{\"jsonrpc\":\"2.0\",\"id\":0,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2025-06-18\"}}\n",
    );
    for (k, (name, args)) in calls.iter().enumerate() {
        let request = json!({"jsonrpc": "2.0", "id": k + 1, "method": "tools/call",
                             "params": {"name": name, "arguments": args}});
        input.push_str(&format!("{request}\n"));
    }
    input.push_str("{\"jsonrpc\":\"2.0\",\"id\":999,\"method\":\"tools/list\"}\n");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let mut answers: Vec<Value> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    answers.sort_by_key(|a| a["id"].as_i64().unwrap());
    assert_eq!(answers.len(), calls.len() + 2, "{answers:?}");
    answers
}

fn text(answer: &Value) -> (&str, bool) {
    (
        answer["result"]["content"][0]["text"].as_str().unwrap(),
        answer["result"]["isError"] == true,
    )
}

fn names(list: &Value) -> Vec<&str> {
    list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect()
}

/// The kind and the body of what the agent showed.
fn shown(w: &Work) -> Vec<(String, Value)> {
    let conn = rusqlite::Connection::open(agentsi_store::paths::db_path(&root(w))).unwrap();
    let mut stmt = conn
        .prepare("select kind, body from thread_items where thread = 't1' order by seq")
        .unwrap();
    let rows = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get::<_, String>(1)?)))
        .unwrap();
    rows.map(Result::unwrap)
        .map(|(kind, body)| (kind, serde_json::from_str(&body).unwrap()))
        .collect()
}

#[test]
fn an_agent_shows_a_component_and_bad_data_shows_as_text() {
    let w = work();
    let view = json!({"kind": "decisions", "ids": [1]});
    let a = session(
        &w,
        &[("AGENTSI_DESK_SESSION", SESSION)],
        &[
            ("show", json!({"view": view})),
            ("show", view.clone()),
            ("show", json!({"view": view.to_string()})),
            (
                "show",
                json!({"view": {"kind": "decisions", "ids": [1, 77]}}),
            ),
            ("show", json!({"view": {"kind": "decisions", "ids": "x"}})),
            ("show", json!({"view": {"kind": "map", "place": "Rome"}})),
            (
                "show",
                json!({"view": {"kind": "table", "title": "T", "columns": ["a"], "rows": [["1", "2"]]}}),
            ),
            (
                "add_ticket",
                json!({"product": "alpha", "kind": "todo", "title": "No"}),
            ),
        ],
    );
    for (n, answer) in a[1..4].iter().enumerate() {
        assert_eq!(
            text(answer),
            ("The owner sees it in the conversation.", false),
            "{n}"
        );
    }
    for (answer, why) in a[4..8].iter().zip([
        "no decision with the id 77",
        "The decisions is not valid",
        "\"map\" does not exist",
        "Row 1 has 2 cells",
    ]) {
        let (said, err) = text(answer);
        assert!(!err, "{said}");
        assert!(said.starts_with("The owner sees it as text"), "{said}");
        assert!(said.contains(why), "{said}");
    }
    let (refused, err) = text(&a[8]);
    assert!(err && refused.contains("only reads"), "{refused}");

    let list = names(&a[9]);
    assert_eq!(list[..7], BASE[..7]);
    assert_eq!(list[7..], ["show"]);

    let items = shown(&w);
    let kinds: Vec<&str> = items.iter().map(|(kind, _)| kind.as_str()).collect();
    assert_eq!(
        kinds,
        ["view", "view", "view", "text", "text", "text", "text"]
    );
    for (_, body) in &items[..3] {
        assert_eq!(body, &json!({"kind": "view", "view": view}));
    }
    assert!(items[5].1["text"].as_str().unwrap().contains("Rome"));
    let conn = rusqlite::Connection::open(agentsi_store::paths::db_path(&root(&w))).unwrap();
    let tickets: i64 = conn
        .query_row("select count(*) from tickets", [], |r| r.get(0))
        .unwrap();
    assert_eq!(tickets, 0);
}

#[test]
fn an_unknown_session_is_an_error_and_no_session_lists_no_show() {
    let w = work();
    let show = [("show", json!({"view": {"kind": "decisions", "ids": [1]}}))];
    let a = session(&w, &[("AGENTSI_DESK_SESSION", "not-a-session")], &show);
    let (unknown, err) = text(&a[1]);
    assert!(err && unknown.contains("not-a-session"), "{unknown}");
    assert!(shown(&w).is_empty());

    let b = session(&w, &[], &show);
    assert_eq!(text(&b[1]), ("MCP error -32602: Tool show not found", true));
    assert_eq!(names(&b[2]), BASE);
    let c = session(&w, &[("AGENTSI_DESK_SESSION", " ")], &[]);
    assert_eq!(names(&c[1]), BASE);
}

#[test]
fn the_server_starts_no_trigger_with_each_one_on() {
    let w = work();
    // The first session starts the core.
    session(
        &w,
        &[],
        &[("pending_decisions", json!({"product": "alpha"}))],
    );
    let mut client = Client::connect(&w.socket).unwrap();
    let params = |v: Value| serde_json::from_value(v).unwrap();
    client
        .call::<AgentsCreate>(&params(
            json!({"id": "watcher", "content": {"name": "Watcher",
            "prompt": "Watch.", "access": "read", "triggers": [{"kind": "ticket"},
            {"kind": "commit"}, {"kind": "ci", "result": "any"}]}}),
        ))
        .unwrap();
    client
        .call::<TriggersSet>(
            &serde_json::from_value(json!({"product": "alpha", "agent": "watcher", "on": true}))
                .unwrap(),
        )
        .unwrap();
    let reads = [
        ("search", json!({"product": "alpha", "query": "Ship"})),
        ("list_tickets", json!({"product": "alpha"})),
        ("pending_decisions", json!({"product": "alpha"})),
    ];
    session(&w, &[], &reads);
    session(
        &w,
        &[("AGENTSI_DESK_SESSION", SESSION)],
        &[
            (
                "add_ticket",
                json!({"product": "alpha", "kind": "todo", "title": "t"}),
            ),
            (
                "show",
                json!({"view": {"kind": "tickets", "ids": ["C001"]}}),
            ),
        ],
    );
    std::thread::sleep(std::time::Duration::from_secs(1));
    let db = rusqlite::Connection::open(agentsi_store::paths::db_path(&root(&w))).unwrap();
    for table in ["trigger_events", "trigger_runs"] {
        let rows: i64 = db
            .query_row(&format!("select count(*) from {table}"), [], |r| r.get(0))
            .unwrap();
        assert_eq!(rows, 0, "{table}");
    }
}
