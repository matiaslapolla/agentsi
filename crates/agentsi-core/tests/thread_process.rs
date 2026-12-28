//! The process of one conversation, on a real core with a fake `claude` on its PATH: two messages
//! to one process, a resume after a restart, a desk note, the limit of an answer, a crash,
//! `signed_out`, the model, and what the agent shows with `threads.show`. No test runs the real
//! `claude`.

mod common;

use common::framed::Framed;
use common::{CoreProc, TempDir, cell, wait_until};
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

/// A fake `claude`. `auth status` prints `$dir/auth`. Else it counts its starts, keeps its
/// arguments and answers each stdin line. A line with `hang` never ends its reply, and a line
/// with `slow` ends it after two seconds, and a line with `crash` stops the program. Like Claude
/// Code, it gives a running total as the cost, from `$dir/saved` cents on a resume, and it keeps
/// the first system prompt of the session unless the snapshot is off. `prompt-<n>` is the prompt
/// that the model gets.
const FAKE: &str = r#"#!/bin/sh
dir="$(dirname "$0")"
if [ "$1" = auth ]; then cat "$dir/auth"; exit 0; fi
if [ "$1" = --version ]; then cat "$dir/version"; exit 0; fi
n=$(cat "$dir/starts" 2>/dev/null || echo 0); n=$((n + 1)); echo "$n" > "$dir/starts"
printf '%s\n' "$@" > "$dir/args-$n"
echo "$$" >> "$dir/pids"
cents=0; snapshot=on
while [ $# -gt 0 ]; do
  case "$1" in
    --system-prompt) prompt="$2";;
    --system-prompt-snapshot) snapshot="$2";;
    --resume) cents=$(cat "$dir/saved" 2>/dev/null || echo 0);;
  esac
  shift
done
if [ "$snapshot" = on ]; then
  [ -f "$dir/recorded" ] || printf '%s' "$prompt" > "$dir/recorded"
  prompt=$(cat "$dir/recorded")
fi
printf '%s' "$prompt" > "$dir/prompt-$n"
echo '{"type":"system","subtype":"init"}'
while IFS= read -r line; do
  printf '%s\n' "$line" >> "$dir/stdin"
  case "$line" in
    *hang*) sleep 60;;
    *slow*) sleep 2;;
    *crash*) echo 'it broke' >&2; exit 3;;
  esac
  echo '{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"Hi"}}}'
  echo '{"type":"assistant","message":{"content":[{"type":"text","text":"Hi"},{"type":"tool_use","name":"mcp__agentsi__show","input":{"view":{"kind":"decisions","ids":[1]}}}]}}'
  cents=$((cents + 1))
  printf '{"type":"result","is_error":false,"total_cost_usd":%d.%02d,"duration_ms":5}\n' $((cents / 100)) $((cents % 100))
done
"#;

struct World {
    home: PathBuf,
    bin: PathBuf,
}

fn setup(dir: &TempDir, auth: &str) -> World {
    let home = dir.0.join("root");
    let repo = dir.0.join("repo");
    let bin = dir.0.join("bin");
    for d in [&home, &repo, &bin] {
        std::fs::create_dir_all(d).unwrap();
    }
    let registry = format!(
        r#"{{"owner":{{"name":"Ada","language":"English"}},"products":[
  {{"id":"alpha","name":"Alpha","paths":[{:?}],"status":"active","roles":["pm"]}},
  {{"id":"beta","name":"Beta","paths":[{:?}],"status":"active","roles":["pm"]}}]}}"#,
        repo, repo
    );
    std::fs::write(home.join("agentsi.config.json"), registry).unwrap();
    let conn = agentsi_store::db::open_writer(&home.join("agentsi.db")).unwrap();
    conn.execute_batch(
        "insert into products (id, name, status) values ('alpha', 'Alpha', 'active');
         insert into decisions (id, product, minutes_id, text, why, status, kind, action)
           values (1, 'alpha', null, 'Ship it', 'It is ready', 'pending', 'product', 'Run the release'),
                  (2, 'alpha', null, 'Old one', 'w', 'pending', 'product', null);
         insert into archive_records values ('alpha', 'decision', '2');
         insert into products (id, name, status) values ('beta', 'Beta', 'active');
         insert into minutes (id, product, question, status, created_at, data) values
           ('m1', 'alpha', 'What now?', 'valid', '2026-11-02T10:00:00.000Z',
            '{\"id\":\"m1\",\"question\":\"What now?\",\"priorities\":[{\"title\":\"P0\",\"why\":\"w\",\"sources\":[]}]}'),
           ('mb', 'beta', 'Other?', 'valid', '2026-11-02T10:00:00.000Z', '{\"id\":\"mb\"}');
         insert into priorities (minutes_id, idx, title, why) values ('m1', 0, 'P0', 'w');
         insert into stories (product, id, data) values ('alpha', 'S001', '{\"id\":\"S001\"}');
         insert into briefs (product, data) values ('alpha',
           '{\"product\":{\"what\":\"A desk\",\"audience\":\"Owners\",\"stage\":\"building\"},\"objectives\":[{\"id\":\"o1\",\"text\":\"Reach ten owners\",\"signal\":\"sign-ups\",\"due\":\"2026-12-31\"}]}');",
    )
    .unwrap();
    let fake = bin.join("claude");
    std::fs::write(&fake, FAKE).unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(bin.join("auth"), auth).unwrap();
    std::fs::write(bin.join("version"), "2.1.358 (Claude Code)\n").unwrap();
    World { home, bin }
}

const READY: &str = r#"{"loggedIn": true, "authMethod": "claude.ai"}"#;

fn start(dir: &TempDir, w: &World, more: &[(&str, &str)]) -> CoreProc {
    let path = format!("{}:/usr/bin:/bin", w.bin.display());
    let mut env: Vec<(&str, &Path)> = vec![
        ("AGENTSI_HOME", w.home.as_path()),
        ("PATH", Path::new(&path)),
        ("AGENTSI_CLI_BIN", Path::new("/bin/true")),
    ];
    env.extend(more.iter().map(|(k, v)| (*k, Path::new(*v))));
    // `start_with` borrows the paths only while it spawns.
    CoreProc::start_with(dir, &env)
}

/// A core with one conversation of `alpha` with `pm`.
struct Talk {
    _core: CoreProc,
    c: Framed,
    id: String,
}

fn talk(dir: &TempDir, w: &World, more: &[(&str, &str)]) -> Talk {
    let core = start(dir, w, more);
    let mut c = Framed::connect(&core.socket.path);
    c.ok("core.subscribe", json!({"topics": ["threads"]}));
    let r = c.ok("threads.create", json!({"product": "alpha"}));
    let id = r["thread"]["id"].as_str().unwrap().to_string();
    Talk { _core: core, c, id }
}

impl Talk {
    fn send(&mut self, text: &str) -> Value {
        self.c
            .ok("threads.send", json!({"thread": self.id, "text": text}))
    }

    fn get(&mut self) -> Value {
        self.c.ok("threads.get", json!({"thread": self.id}))
    }

    fn until(&mut self, state: &str) {
        wait_until(state, || self.get()["thread"]["state"] == state);
    }

    /// Sends a message and waits for the end of its answer.
    fn say(&mut self, text: &str) {
        self.send(text);
        self.until("idle");
    }

    fn kinds(&mut self) -> Vec<String> {
        let items = self.get()["items"].as_array().unwrap().clone();
        let kind = |i: &Value| i["item"]["kind"].as_str().unwrap().to_string();
        items.iter().map(kind).collect()
    }

    fn configure(&mut self, model: Value, effort: Value) -> Value {
        let params = json!({"thread": self.id, "model": model, "effort": effort});
        self.c.ok("threads.configure", params)["thread"].clone()
    }

    fn approve(&mut self) {
        let params = json!({"decision": 1, "status": "approved"});
        self.c.ok("decision.decide", params);
    }

    /// The session of the agent for `agentsi mcp`.
    fn session(&self, w: &World) -> String {
        cell(
            &w.home,
            &format!(
                "select session from thread_agents where thread = '{}'",
                self.id
            ),
        )
    }
}

fn kind(reply: &Value) -> &str {
    reply["error"]["data"]["kind"].as_str().unwrap_or("none")
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

fn starts(w: &World) -> String {
    read(&w.bin.join("starts")).trim().to_string()
}

/// The process of the start `n`.
fn pid(w: &World, n: usize) -> i32 {
    let pids = read(&w.bin.join("pids"));
    pids.lines().nth(n - 1).unwrap().parse().unwrap()
}

/// What the agent got with the last message.
fn last_message(w: &World) -> String {
    let stdin = read(&w.bin.join("stdin"));
    let last: Value = serde_json::from_str(stdin.lines().last().unwrap()).unwrap();
    last["message"]["content"].as_str().unwrap().to_string()
}

#[test]
fn a_second_message_goes_to_the_same_claude_process() {
    let dir = TempDir::new();
    let w = setup(&dir, READY);
    let mut t = talk(&dir, &w, &[]);
    assert_eq!(t.send("What waits for me?")["seq"], 1);
    t.until("idle");
    assert_eq!(t.send("And then?")["seq"], 4);
    t.until("idle");

    assert_eq!(starts(&w), "1");
    assert_eq!(read(&w.bin.join("pids")).lines().count(), 1);
    let stdin = read(&w.bin.join("stdin"));
    assert_eq!(stdin.lines().count(), 2);
    assert!(stdin.contains("\"content\":\"And then?\""), "{stdin}");

    // The use of `show` is no step: its item comes from `threads.show`.
    assert_eq!(
        t.kinds(),
        ["owner", "reply", "end", "owner", "reply", "end"]
    );
    let all = t.get();
    assert_eq!(
        all["items"][1]["item"],
        json!({"kind": "reply", "text": "Hi"})
    );
    assert_eq!(all["items"][2]["item"]["cost_usd"], 0.01);
    let session = t.session(&w);
    let args = read(&w.bin.join("args-1"));
    assert!(
        args.contains(&format!("--session-id\n{session}\n")),
        "{args}"
    );
    for banned in ["--bare", "Bash", "Edit", "Write"] {
        assert!(!args.contains(banned), "{banned}");
    }
    assert!(args.contains(&format!("\"AGENTSI_DESK_SESSION\":\"{session}\"")));

    let params = json!({"thread": t.id, "before": 4, "limit": 2});
    let page = t.c.ok("threads.get", params);
    let items = page["items"].as_array().unwrap();
    let seqs: Vec<i64> = items.iter().map(|i| i["seq"].as_i64().unwrap()).collect();
    assert_eq!(seqs, [2, 3]);
    let r = t.c.call("threads.create", json!({"product": "nope"}));
    assert_eq!(kind(&r), "not_found", "{r}");
}

#[test]
fn the_system_prompt_of_the_process_holds_the_objectives_of_the_brief() {
    let dir = TempDir::new();
    let w = setup(&dir, READY);
    talk(&dir, &w, &[]).say("Which objectives?");
    let args = read(&w.bin.join("args-1"));
    assert!(
        args.contains(
            "<objective id=\"o1\" due=\"2026-12-31\" signal=\"sign-ups\">Reach ten owners</objective>"
        ),
        "{args}"
    );
}

#[test]
fn after_a_core_restart_the_process_resumes_the_same_session() {
    let dir = TempDir::new();
    let w = setup(&dir, READY);
    let (id, session) = {
        let mut t = talk(&dir, &w, &[]);
        t.say("one");
        (t.id.clone(), t.session(&w))
    };
    wait_until("the first process stops with its core", || {
        !common::alive(pid(&w, 1))
    });
    let mut t = talk(&dir, &w, &[]);
    t.id = id;
    assert_eq!(t.session(&w), session);
    t.say("two");
    let args = read(&w.bin.join("args-2"));
    assert!(args.contains(&format!("--resume\n{session}\n")), "{args}");
    assert!(!args.contains("--session-id"));
}

/// The costs of the stored `end` items, in cents.
fn cents(t: &mut Talk) -> Vec<i64> {
    let all = t.get();
    let items = all["items"].as_array().unwrap();
    items
        .iter()
        .filter_map(|i| i["item"]["cost_usd"].as_f64())
        .map(|usd| (usd * 100.0).round() as i64)
        .collect()
}

#[test]
fn each_turn_stores_its_own_cost_and_not_the_running_total() {
    let dir = TempDir::new();
    let w = setup(&dir, READY);
    let config = dir.0.join("claude-config");
    let mut t = talk(&dir, &w, &[("CLAUDE_CONFIG_DIR", config.to_str().unwrap())]);
    t.say("one");
    t.say("two");
    assert_eq!(cents(&mut t), [1, 1]);

    // Another model ends the process. The core killed it, so Claude Code saved no total: the
    // count starts at zero.
    t.configure(json!("sonnet"), Value::Null);
    t.say("three");
    assert_eq!(cents(&mut t), [1, 1, 1]);

    // A process that ended by itself saved its total, and the next one counts from there.
    t.configure(json!("haiku"), Value::Null);
    let project = config.join("projects/-repo");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(
        project.join(format!("{}.jsonl", t.session(&w))),
        "{\"type\":\"cost-state\",\"totalCostUSD\":0.4}\n",
    )
    .unwrap();
    std::fs::write(w.bin.join("saved"), "40").unwrap();
    t.say("four");
    t.say("five");
    assert_eq!(cents(&mut t), [1, 1, 1, 1, 1]);
    assert_eq!(starts(&w), "3");
}

/// Two processes of one session, with another brief before the second. Gives the prompt that
/// the model gets from the second one, and its arguments.
fn resumed_with_a_new_brief(version: &str) -> (String, String) {
    let dir = TempDir::new();
    let w = setup(&dir, READY);
    std::fs::write(w.bin.join("version"), version).unwrap();
    let mut t = talk(&dir, &w, &[]);
    t.say("one");
    agentsi_store::db::open_writer(&w.home.join("agentsi.db"))
        .unwrap()
        .execute_batch(
            "update briefs set data = replace(data, 'Reach ten owners', 'Reach fifty owners')",
        )
        .unwrap();
    t.say("two");
    (read(&w.bin.join("prompt-2")), read(&w.bin.join("args-2")))
}

#[test]
fn a_resumed_session_gets_the_present_system_prompt() {
    let (prompt, args) = resumed_with_a_new_brief("2.1.257 (Claude Code)");
    assert!(args.contains("--resume\n"), "{args}");
    assert!(prompt.contains("Reach fifty owners"), "{prompt}");
    assert!(!prompt.contains("Reach ten owners"), "{prompt}");
}

#[test]
fn an_older_claude_runs_without_the_snapshot_flag() {
    for version in ["2.1.256 (Claude Code)", "no version"] {
        let (_, args) = resumed_with_a_new_brief(version);
        assert!(args.contains("--resume\n"), "{args}");
        assert!(!args.contains("--system-prompt-snapshot"), "{args}");
    }
}

#[test]
fn an_owner_decision_reaches_the_next_message_as_a_desk_note() {
    let dir = TempDir::new();
    let w = setup(&dir, READY);
    let mut t = talk(&dir, &w, &[]);
    // No message yet: a write makes no note.
    t.configure(json!("sonnet"), Value::Null);
    let decision = json!({"product": "alpha", "text": "Pick a name", "why": "w"});
    t.c.ok("decision.add", decision);
    t.say("one");
    assert_eq!(t.kinds(), ["owner", "reply", "end"]);
    assert_eq!(last_message(&w), "one");

    t.approve();
    while t.c.next_event("threads.item")["entry"]["item"]
        != json!({"kind": "note", "text": "The owner approved decision 1."})
    {}
    t.say("two");
    assert_eq!(
        last_message(&w),
        "Desk notes:\n- The owner approved decision 1.\n\ntwo"
    );
    assert_eq!(
        t.kinds(),
        ["owner", "reply", "end", "note", "owner", "reply", "end"]
    );
    assert_eq!(t.get()["items"][4]["item"]["text"], "two");
}

#[test]
fn a_desk_note_stays_unsent_when_the_process_does_not_start() {
    let dir = TempDir::new();
    let w = setup(&dir, READY);
    let mut t = talk(&dir, &w, &[]);
    t.say("one");
    // The next message starts a new process.
    t.configure(json!("sonnet"), Value::Null);
    t.approve();

    // A program that the kernel cannot run: the start fails.
    let fake = w.bin.join("claude");
    std::fs::write(&fake, "#!/nonexistent/interpreter\n").unwrap();
    t.send("two");
    t.until("failed");
    assert_eq!(t.kinds()[3..], ["note", "owner", "error"]);

    std::fs::write(&fake, FAKE).unwrap();
    t.say("three");
    assert_eq!(
        last_message(&w),
        "Desk notes:\n- The owner approved decision 1.\n\nthree"
    );
}

#[test]
fn an_answer_that_runs_too_long_ends_with_an_error() {
    let dir = TempDir::new();
    let w = setup(&dir, READY);
    let mut t = talk(&dir, &w, &[("AGENTSI_DESK_REPLY_SECS", "2")]);
    t.send("hang now");
    wait_until("the limit ends the answer", || {
        t.kinds() == ["owner", "error"]
    });
    wait_until("the process is gone", || !common::alive(pid(&w, 1)));
    t.until("idle");
}

#[test]
fn a_crash_gives_a_failed_state_and_the_next_message_starts_a_new_process() {
    let dir = TempDir::new();
    let w = setup(&dir, READY);
    let mut t = talk(&dir, &w, &[]);
    t.send("crash now");
    t.until("failed");
    let view = t.get()["thread"].clone();
    assert!(
        view["message"].as_str().unwrap().contains("it broke"),
        "{view}"
    );
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_eq!(starts(&w), "1", "no restart by itself");
    t.say("hello");
    assert_eq!(starts(&w), "2");
}

#[test]
fn a_signed_out_login_says_what_to_do_and_starts_no_process() {
    let dir = TempDir::new();
    let w = setup(&dir, r#"{"loggedIn": false}"#);
    let mut t = talk(&dir, &w, &[]);
    let params = json!({"thread": t.id, "text": "hi"});
    let r = t.c.call("threads.send", params);
    assert_eq!(kind(&r), "unavailable", "{r}");
    let all = t.get();
    assert_eq!(all["thread"]["state"], "auth");
    let message = all["thread"]["message"].as_str().unwrap();
    assert!(message.contains("claude auth login"), "{message}");
    assert!(!w.bin.join("starts").exists());
    assert_eq!(all["items"], json!([]));

    // The next message checks the login again.
    std::fs::write(w.bin.join("auth"), READY).unwrap();
    t.say("hi");
    assert_eq!(t.kinds(), ["owner", "reply", "end"]);
}

#[test]
fn a_product_clear_stops_its_process_before_it_deletes_the_rows() {
    let dir = TempDir::new();
    let w = setup(&dir, READY);
    let mut t = talk(&dir, &w, &[]);
    t.say("one");
    let items = json!([{"item": "product", "product": "alpha"}]);
    let plan = t.c.ok("data.clear_plan", json!({"items": items}));
    let params = json!({"items": items, "plan_id": plan["plan_id"]});
    t.c.ok("data.clear", params);
    wait_until("the process is gone", || !common::alive(pid(&w, 1)));
    let rows =
        "select ((select count(*) from thread_items) + (select count(*) from threads)) || ''";
    assert_eq!(cell(&w.home, rows), "0");
}

/// The value after `flag` in the keep file of the arguments of a start, or `None`.
fn arg_after(args: &str, flag: &str) -> Option<String> {
    let mut lines = args.lines().skip_while(|l| *l != flag).skip(1);
    lines.next().map(String::from)
}

#[test]
fn a_model_makes_the_next_process_run_it_with_the_same_session() {
    let dir = TempDir::new();
    let w = setup(&dir, READY);
    let mut t = talk(&dir, &w, &[]);
    let view = t.get()["thread"].clone();
    assert_eq!(
        (&view["model"], &view["effort"]),
        (&Value::Null, &Value::Null)
    );
    let own = view["agent"]["model"].as_str().unwrap().to_string();
    t.say("one");
    let session = t.session(&w);
    let first = read(&w.bin.join("args-1"));
    assert_eq!(arg_after(&first, "--model"), Some(own.clone()));

    // An idle process ends at once, and the next message resumes the session.
    let view = t.configure(json!("sonnet"), json!("high"));
    assert_eq!(
        (&view["model"], &view["effort"]),
        (&json!("sonnet"), &json!("high"))
    );
    wait_until("the idle process ends", || !common::alive(pid(&w, 1)));
    t.say("two");
    let second = read(&w.bin.join("args-2"));
    assert_eq!(arg_after(&second, "--model").as_deref(), Some("sonnet"));
    assert_eq!(arg_after(&second, "--effort").as_deref(), Some("high"));
    assert_eq!(arg_after(&second, "--resume"), Some(session.clone()));
    assert!(!second.contains("--session-id"));

    // The same choice again keeps the warm process.
    t.configure(json!("sonnet"), json!("high"));
    t.say("again");
    assert_eq!(starts(&w), "2");

    // A null goes back to the model of the agent.
    let view = t.configure(Value::Null, Value::Null);
    assert_eq!(
        (&view["model"], &view["effort"]),
        (&Value::Null, &Value::Null)
    );
    t.say("three");
    let third = read(&w.bin.join("args-3"));
    assert_eq!(arg_after(&third, "--model"), Some(own));
    assert_eq!(arg_after(&third, "--resume"), Some(session));
}

#[test]
fn a_model_while_an_answer_runs_keeps_the_answer_and_counts_for_the_next_message() {
    let dir = TempDir::new();
    let w = setup(&dir, READY);
    let mut t = talk(&dir, &w, &[]);
    t.send("slow one");
    let view = t.configure(json!("haiku"), Value::Null);
    let state = view["state"].as_str().unwrap();
    assert!(["starting", "working"].contains(&state), "{view}");
    t.until("idle");
    assert_eq!(t.kinds(), ["owner", "reply", "end"]);
    assert_eq!(starts(&w), "1");

    // The process still runs the old model, so the next message replaces it.
    t.say("two");
    assert_eq!(starts(&w), "2");
    let second = read(&w.bin.join("args-2"));
    assert_eq!(arg_after(&second, "--model").as_deref(), Some("haiku"));
    assert_eq!(arg_after(&second, "--resume"), Some(t.session(&w)));
}

#[test]
fn a_wrong_model_is_refused_and_the_choice_stays_after_a_restart() {
    let dir = TempDir::new();
    let w = setup(&dir, READY);
    let id = {
        let mut t = talk(&dir, &w, &[]);
        t.configure(json!("sonnet"), json!("max"));
        for (model, effort, word) in [
            ("gpt-5", "high", "not a model of Claude"),
            ("sonnet", "extreme", "Use one of"),
        ] {
            let params = json!({"thread": t.id, "model": model, "effort": effort});
            let r = t.c.call("threads.configure", params);
            assert_eq!(kind(&r), "invalid", "{r}");
            let message = r["error"]["message"].as_str().unwrap();
            assert!(message.contains(word), "{message}");
        }
        t.id.clone()
    };
    let mut t = talk(&dir, &w, &[]);
    t.id = id;
    let view = t.get()["thread"].clone();
    assert_eq!(
        (&view["model"], &view["effort"]),
        (&json!("sonnet"), &json!("max"))
    );
    t.say("one");
    let args = read(&w.bin.join("args-1"));
    assert_eq!(arg_after(&args, "--model").as_deref(), Some("sonnet"));
    assert_eq!(arg_after(&args, "--effort").as_deref(), Some("max"));
}

// ---- `threads.show` -------------------------------------------------------------------------

/// Shows `view` with the session of the conversation, and gives the answer and the new item.
fn show(t: &mut Talk, session: &str, view: Value) -> (Value, Value) {
    let r =
        t.c.ok("threads.show", json!({"session": session, "view": view}));
    let params = json!({"thread": t.id, "seq": r["seq"]});
    let entry = t.c.ok("threads.item", params)["entry"].clone();
    (r, entry)
}

#[test]
fn a_component_is_an_item_of_the_conversation() {
    let dir = TempDir::new();
    let w = setup(&dir, READY);
    let mut t = talk(&dir, &w, &[]);
    let ticket = t.c.ok(
        "ticket.add",
        json!({"product": "alpha", "kind": "todo", "title": "Tag the release",
               "author": {"by": "owner", "id": ""}}),
    );
    t.say("one");
    let session = t.session(&w);
    for (n, view) in [
        json!({"kind": "decisions", "ids": [1, 2]}),
        json!({"kind": "story", "id": "S001"}),
        json!({"kind": "changes"}),
        json!({"kind": "changes", "story": "S001"}),
        json!({"kind": "tickets", "ids": [ticket["ticket"]["id"]]}),
        json!({"kind": "table", "title": "T", "columns": ["a"], "rows": [["1"]]}),
        json!({"kind": "file", "path": "docs/gone.md"}),
    ]
    .into_iter()
    .enumerate()
    {
        let (r, entry) = show(&mut t, &session, view.clone());
        assert_eq!(r, json!({"seq": n + 4, "as_text": null}));
        assert_eq!(entry["item"], json!({"kind": "view", "view": view}));
        assert_eq!(entry["by"]["agent"], "pm");
        assert_eq!(entry["turn"], 1);
    }
    while t.c.next_event("threads.item")["entry"]["item"]["view"]["kind"] != "file" {}
}

#[test]
fn data_that_is_no_component_and_a_thing_that_is_missing_show_as_text() {
    let dir = TempDir::new();
    let w = setup(&dir, READY);
    let mut t = talk(&dir, &w, &[]);
    t.c.ok(
        "ticket.add",
        json!({"product": "beta", "kind": "todo", "title": "Of another project",
               "author": {"by": "owner", "id": ""}}),
    );
    t.say("one");
    let session = t.session(&w);
    for (view, why, text) in [
        (
            json!({"kind": "table", "title": "T", "columns": ["a", "b"],
                   "rows": [["1", "2"], ["1", "2", "3"]]}),
            "Row 2 has 3 cells",
            "\"3\"",
        ),
        (
            json!({"kind": "map", "place": "Rome"}),
            "does not exist",
            "Rome",
        ),
        (
            json!({"kind": "page", "title": "P", "html": "<p>"}),
            "does not exist",
            "<p>",
        ),
        (
            json!("Two builds failed."),
            "does not exist",
            "Two builds failed.",
        ),
        (Value::Null, "does not exist", "null"),
        (
            json!({"kind": "decisions", "ids": [1, 77]}),
            "no decision with the id 77.",
            "77",
        ),
        (
            json!({"kind": "story", "id": "S999"}),
            "no story with the id S999.",
            "S999",
        ),
        (
            json!({"kind": "changes", "story": "S404"}),
            "no story with the id S404.",
            "S404",
        ),
        (
            json!({"kind": "tickets", "ids": ["C001", "C999"]}),
            "no ticket with the id C001, C999.",
            "C999",
        ),
    ] {
        let (r, entry) = show(&mut t, &session, view.clone());
        assert!(r["as_text"].as_str().unwrap().contains(why), "{view}: {r}");
        assert_eq!(entry["item"]["kind"], "text", "{view}");
        assert_eq!(entry["by"]["agent"], "pm");
        let shown = entry["item"]["text"].as_str().unwrap();
        assert!(shown.contains(text), "{view}: {shown}");
    }
}

#[test]
fn an_unknown_session_shows_nothing() {
    let dir = TempDir::new();
    let w = setup(&dir, READY);
    let mut t = talk(&dir, &w, &[]);
    t.say("one");
    let r = t.c.call(
        "threads.show",
        json!({"session": "nope", "view": {"kind": "changes"}}),
    );
    assert_eq!(kind(&r), "not_found", "{r}");
    assert_eq!(t.kinds(), ["owner", "reply", "end"]);
}

#[test]
fn decision_get_gives_the_decisions_of_the_product_that_exist() {
    let dir = TempDir::new();
    let w = setup(&dir, READY);
    let mut t = talk(&dir, &w, &[]);
    let r = t.c.ok(
        "decision.get",
        json!({"product": "alpha", "ids": [2, 1, 99]}),
    );
    assert_eq!(
        r["decisions"],
        json!([
            {"id": 2, "kind": "product", "minutes_id": null, "text": "Old one", "why": "w",
             "action": null, "status": "pending", "archived": true, "agent": null, "reason": null,
             "decided_at": null, "waiting": null},
            {"id": 1, "kind": "product", "minutes_id": null, "text": "Ship it",
             "why": "It is ready", "action": "Run the release", "status": "pending",
             "archived": false, "agent": null, "reason": null, "decided_at": null,
             "waiting": null},
        ])
    );
    let r =
        t.c.call("decision.get", json!({"product": "nope", "ids": [1]}));
    assert_eq!(kind(&r), "not_found", "{r}");
}
