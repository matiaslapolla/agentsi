//! Many conversations on a real core with a fake `claude`: how they are made, found and
//! deleted, several at the same time, the queue, the stop, the resume, `@name`, and what goes
//! with a message. No test runs the real `claude`.

mod common;

use agentsi_proto::base64;
use common::framed::Framed;
use common::{CoreProc, TempDir, cell, wait_until, wait_within};
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// A fake `claude`. Each process writes its files with the number of its start. A word in the
/// message says what it does: `stream` writes a part and then waits for an interrupt, `deaf`
/// does the same and takes no interrupt, `step` uses a tool, `crash` stops the program. A file
/// `lost` makes the program refuse `--resume`.
const FAKE: &str = r#"#!/bin/sh
dir="$(dirname "$0")"
if [ "$1" = auth ]; then cat "$dir/auth"; exit 0; fi
if [ "$1" = --version ]; then echo '2.1.358 (Claude Code)'; exit 0; fi
n=1; while ! mkdir "$dir/run-$n" 2>/dev/null; do n=$((n + 1)); done
run="$dir/run-$n"
printf '%s\n' "$@" > "$run/args"
echo "$$" > "$run/pid"
resume=
while [ $# -gt 0 ]; do
  case "$1" in
    --session-id|--resume) id="$2"; [ "$1" = --session-id ] || resume=1;;
  esac
  shift
done
if [ -n "$resume" ] && [ -f "$dir/lost" ]; then
  echo "No conversation found with session ID: $id" >&2; exit 1
fi
echo "{\"type\":\"system\",\"subtype\":\"init\",\"session_id\":\"$id\",\"model\":\"claude-fake-1\"}"
delta() { echo "{\"type\":\"stream_event\",\"event\":{\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"$1\"}}}"; }
say() { echo "{\"type\":\"assistant\",\"message\":{\"content\":[{\"type\":\"text\",\"text\":\"$1\"}]}}"; }
end() { echo '{"type":"result","is_error":false,"total_cost_usd":0.01,"duration_ms":5}'; }
turn=0
while IFS= read -r line; do
  printf '%s\n' "$line" >> "$run/stdin"
  case "$line" in
    *control_request*)
      [ -z "$streams" ] || say "Half an ans"
      streams=
      echo '{"type":"result","is_error":true,"terminal_reason":"aborted_streaming","total_cost_usd":0.01,"duration_ms":5}'
      continue;;
    *crash*) echo 'it broke' >&2; exit 3;;
    *deaf*) delta "Half an "; delta "answer"; sleep 60;;
    *stream*) delta "Half "; delta "an ans"; streams=1; continue;;
    *step*)
      echo '{"type":"assistant","message":{"content":[{"type":"tool_use","id":"s1","name":"Read","input":{"file_path":"a.md"}}]}}'
      echo '{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"s1","content":"the text of a.md"}]}}';;
  esac
  turn=$((turn + 1))
  delta "Answer $turn"
  say "Answer $turn"
  end
done
"#;

struct World {
    dir: TempDir,
    home: PathBuf,
    repo: PathBuf,
    bin: PathBuf,
}

impl World {
    fn new() -> World {
        let dir = TempDir::new();
        let (home, repo, bin) = (dir.0.join("root"), dir.0.join("repo"), dir.0.join("bin"));
        for d in [&home, &repo, &bin, &dir.0.join("user")] {
            std::fs::create_dir_all(d).unwrap();
        }
        let registry = json!({"owner": {"name": "Ada", "language": "English"}, "products": [
            {"id": "alpha", "name": "Alpha", "paths": [repo], "status": "active", "roles": ["pm", "dev"]},
            {"id": "beta", "name": "Beta", "paths": [repo], "status": "active", "roles": ["pm"]}]});
        std::fs::write(home.join("agentsi.config.json"), registry.to_string()).unwrap();
        let fake = bin.join("claude");
        std::fs::write(&fake, FAKE).unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(bin.join("auth"), r#"{"loggedIn": true}"#).unwrap();
        World {
            dir,
            home,
            repo,
            bin,
        }
    }

    fn start(&self, more: &[(&str, &str)]) -> (CoreProc, Framed) {
        let path = format!("{}:/usr/bin:/bin", self.bin.display());
        let user = self.dir.0.join("user");
        let mut env: Vec<(&str, &Path)> = vec![
            ("AGENTSI_HOME", self.home.as_path()),
            ("HOME", user.as_path()),
            ("PATH", Path::new(&path)),
            ("AGENTSI_CLI_BIN", Path::new("/bin/true")),
        ];
        env.extend(more.iter().map(|(k, v)| (*k, Path::new(*v))));
        let core = CoreProc::start_with(&self.dir, &env);
        let mut c = Framed::connect(&core.socket.path);
        c.ok("core.subscribe", json!({"topics": ["threads"]}));
        (core, c)
    }

    fn file(&self, run: u32, name: &str) -> String {
        std::fs::read_to_string(self.bin.join(format!("run-{run}/{name}"))).unwrap_or_default()
    }

    fn pid(&self, run: u32) -> i32 {
        self.file(run, "pid").trim().parse().unwrap()
    }

    fn starts(&self) -> usize {
        (1..)
            .take_while(|n| self.bin.join(format!("run-{n}")).exists())
            .count()
    }

    /// The text of the last message that the process `run` got.
    fn last_message(&self, run: u32) -> String {
        let stdin = self.file(run, "stdin");
        let line: Value = serde_json::from_str(stdin.lines().last().unwrap()).unwrap();
        line["message"]["content"].as_str().unwrap().to_string()
    }

    /// Runs SQL on the database while no core has it.
    fn sql(&self, sql: &str) {
        agentsi_store::db::open_writer(&self.home.join("agentsi.db"))
            .unwrap()
            .execute_batch(sql)
            .unwrap();
    }
}

fn new_thread(c: &mut Framed, product: &str, agent: &str) -> String {
    let r = c.ok(
        "threads.create",
        json!({"product": product, "agent": agent}),
    );
    r["thread"]["id"].as_str().unwrap().to_string()
}

fn send(c: &mut Framed, id: &str, text: &str) -> Value {
    c.ok("threads.send", json!({"thread": id, "text": text}))
}

fn get(c: &mut Framed, id: &str) -> Value {
    c.ok("threads.get", json!({"thread": id}))
}

fn state(c: &mut Framed, id: &str) -> String {
    get(c, id)["thread"]["state"].as_str().unwrap().to_string()
}

fn until(c: &mut Framed, id: &str, want: &str) {
    wait_within(&format!("{id} is {want}"), Duration::from_secs(15), || {
        state(c, id) == want
    });
}

/// Sends a message and waits for its answer.
fn say(c: &mut Framed, id: &str, text: &str) {
    send(c, id, text);
    until(c, id, "idle");
}

fn kinds(thread: &Value) -> Vec<String> {
    let items = thread["items"].as_array().unwrap();
    items
        .iter()
        .map(|i| i["item"]["kind"].as_str().unwrap().to_string())
        .collect()
}

/// The texts of the items of one kind.
fn texts(thread: &Value, kind: &str) -> Vec<String> {
    let items = thread["items"].as_array().unwrap();
    items
        .iter()
        .filter(|i| i["item"]["kind"] == kind)
        .map(|i| i["item"]["text"].as_str().unwrap().to_string())
        .collect()
}

fn queue(thread: &Value) -> Vec<String> {
    let queue = thread["queue"].as_array().unwrap();
    queue
        .iter()
        .map(|q| q["text"].as_str().unwrap().to_string())
        .collect()
}

fn kind(reply: &Value) -> &str {
    reply["error"]["data"]["kind"].as_str().unwrap_or("none")
}

fn ids(list: &Value) -> Vec<String> {
    let threads = list["threads"].as_array().unwrap();
    threads
        .iter()
        .map(|t| t["id"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn a_project_has_many_conversations_with_a_title_an_archive_and_a_search() {
    let w = World::new();
    let (_core, mut c) = w.start(&[]);
    let a = new_thread(&mut c, "alpha", "pm");
    assert_eq!(
        new_thread(&mut c, "alpha", "pm"),
        a,
        "an empty one is used again"
    );
    say(
        &mut c,
        &a,
        "## Fix the *retry* rule\nIt reads the limit twice.",
    );
    let b = new_thread(&mut c, "alpha", "dev");
    let other = new_thread(&mut c, "beta", "pm");
    say(&mut c, &b, "Hello");
    let view = &get(&mut c, &a)["thread"];
    assert_eq!(view["title"], "Fix the *retry* rule");
    assert_eq!(view["agent"]["id"], "pm");
    assert_eq!(view["agent"]["provider"]["name"], "Claude");
    assert_eq!(view["state"], "idle");

    let alpha = json!({"product": "alpha"});
    assert_eq!(
        ids(&c.ok("threads.list", alpha.clone())),
        [b.clone(), a.clone()],
        "the newest message first"
    );
    let page = c.ok("threads.list", json!({"limit": 2}));
    assert_eq!(ids(&page).len(), 2);
    let rest = c.ok("threads.list", json!({"limit": 2, "before": page["next"]}));
    assert_eq!((ids(&rest).len(), &rest["next"]), (1, &Value::Null));
    let dev = c.ok("threads.list", json!({"agent": "dev"}));
    assert_eq!(ids(&dev), std::slice::from_ref(&b));

    let r = c.ok(
        "threads.rename",
        json!({"thread": a, "title": "  Retry\nrule "}),
    );
    assert_eq!(r["thread"]["title"], "Retry rule");
    for bad in ["", "  ", &"x".repeat(121)] {
        let r = c.call("threads.rename", json!({"thread": a, "title": bad}));
        assert_eq!(kind(&r), "invalid", "{r}");
    }

    let r = c.ok("threads.archive", json!({"thread": a}));
    assert!(r["thread"]["archived_at"].is_string());
    assert_eq!(
        ids(&c.ok("threads.list", alpha.clone())),
        std::slice::from_ref(&b)
    );
    let archive = c.ok(
        "threads.list",
        json!({"product": "alpha", "archived": true}),
    );
    assert_eq!(ids(&archive), std::slice::from_ref(&a));
    let r = c.call("threads.send", json!({"thread": a, "text": "x"}));
    assert_eq!(kind(&r), "conflict", "{r}");

    // The search covers the archive and each project.
    let r = c.ok("threads.search", json!({"query": "limit twi"}));
    assert_eq!(r["threads"][0]["thread"]["id"], a.as_str());
    assert_eq!(r["threads"][0]["in_title"], false);
    let found = &r["threads"][0]["messages"][0];
    assert_eq!((&found["seq"], &found["owner"]), (&json!(1), &json!(true)));
    let hits: Vec<&str> = found["parts"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["hit"] == true)
        .map(|p| p["text"].as_str().unwrap())
        .collect();
    assert_eq!(hits, ["limit", "twice"]);
    let r = c.ok("threads.search", json!({"query": "answer"}));
    assert_eq!(r["threads"].as_array().unwrap().len(), 2, "{r}");
    let none = json!({"query": "answer", "product": "beta"});
    assert_eq!(c.ok("threads.search", none)["threads"], json!([]));

    c.ok("threads.restore", json!({"thread": a}));
    assert_eq!(ids(&c.ok("threads.list", alpha)).len(), 2);
    c.ok("threads.delete", json!({"thread": a}));
    assert_eq!(c.next_event("threads.removed")["thread"], a.as_str());
    for (method, params) in [
        ("threads.get", json!({"thread": a})),
        ("threads.send", json!({"thread": a, "text": "x"})),
        ("threads.delete", json!({"thread": a})),
    ] {
        assert_eq!(kind(&c.call(method, params)), "not_found", "{method}");
    }
    let r = c.ok("threads.search", json!({"query": "limit"}));
    assert_eq!(r["threads"], json!([]));
    assert_eq!(get(&mut c, &other)["items"], json!([]));
    let r = c.call(
        "threads.create",
        json!({"product": "alpha", "agent": "nobody"}),
    );
    assert_eq!(kind(&r), "unavailable", "{r}");
}

#[test]
fn conversations_run_at_the_same_time_and_a_crash_of_one_touches_no_other() {
    let w = World::new();
    let (_core, mut c) = w.start(&[]);
    let a = new_thread(&mut c, "alpha", "pm");
    send(&mut c, &a, "stream one");
    until(&mut c, &a, "working");
    let b = new_thread(&mut c, "alpha", "pm");
    send(&mut c, &b, "stream two");
    until(&mut c, &b, "working");
    let x = new_thread(&mut c, "beta", "pm");
    send(&mut c, &x, "crash");
    until(&mut c, &x, "failed");
    let failed = get(&mut c, &x);
    assert!(
        failed["thread"]["message"]
            .as_str()
            .unwrap()
            .contains("it broke"),
        "{failed}"
    );
    assert_eq!(kinds(&failed), ["owner", "error"]);
    assert_eq!(w.starts(), 3);
    for id in [&a, &b] {
        assert_eq!(state(&mut c, id), "working");
        c.ok("threads.stop", json!({"thread": id}));
        until(&mut c, id, "idle");
        say(&mut c, id, "go on");
    }
    assert_eq!(w.starts(), 3, "each one kept its process");
    // The next message starts the failed one again.
    say(&mut c, &x, "hello");
    assert_eq!(texts(&get(&mut c, &x), "reply"), ["Answer 1"]);
}

#[test]
fn a_conversation_waits_for_a_place_and_one_at_rest_gives_its_place() {
    let w = World::new();
    let (_core, mut c) = w.start(&[("AGENTSI_THREADS_MAX", "2")]);
    let a = new_thread(&mut c, "alpha", "pm");
    send(&mut c, &a, "stream");
    until(&mut c, &a, "working");
    let b = new_thread(&mut c, "alpha", "pm");
    say(&mut c, &b, "hello");
    // `b` rests, so `d` takes its place.
    let d = new_thread(&mut c, "beta", "pm");
    send(&mut c, &d, "stream");
    until(&mut c, &d, "working");
    assert!(!common::alive(w.pid(2)), "never more than two processes");

    // Now both places work.
    let r = send(&mut c, &b, "second");
    assert_eq!(r["seq"], Value::Null);
    let waiting = get(&mut c, &b);
    assert_eq!(waiting["thread"]["state"], "waiting");
    assert_eq!(queue(&waiting), ["second"]);
    c.ok("threads.stop", json!({"thread": d}));
    wait_within("b takes the place", Duration::from_secs(15), || {
        texts(&get(&mut c, &b), "owner").len() == 2
    });
    until(&mut c, &b, "idle");
    assert!(w.file(4, "args").contains("--resume\n"));

    // An owner who does not wait takes the message back.
    send(&mut c, &d, "stream");
    until(&mut c, &d, "working");
    send(&mut c, &b, "third");
    assert_eq!(state(&mut c, &b), "waiting");
    let r = c.ok("threads.stop", json!({"thread": b}));
    assert_eq!(r["stopped"], true);
    let b = get(&mut c, &b);
    assert_eq!(
        (b["thread"]["state"].as_str(), queue(&b)),
        (Some("idle"), vec!["third".into()])
    );
}

#[test]
fn a_conversation_at_rest_gives_its_process_back_and_the_core_wakes_for_nothing() {
    let w = World::new();
    let (core, mut c) = w.start(&[
        ("AGENTSI_DESK_IDLE_SECS", "17"),
        // The line of the sidebar has a gap of 15 s, and its end is a wake.
        ("AGENTSI_ACTIVITY_LINE_MS", "1"),
    ]);
    let a = new_thread(&mut c, "alpha", "pm");
    say(&mut c, &a, "one");
    let rested = Instant::now();
    let pid = w.pid(1);
    // Past the 10 s that an idle thread of the blocking pool lives.
    std::thread::sleep(Duration::from_secs(12));
    let before = switches(core.pid());
    std::thread::sleep(Duration::from_secs(3));
    let after = switches(core.pid());
    let woke: Vec<_> = after
        .iter()
        .filter(|(name, n)| before.get(*name).is_some_and(|b| b != *n))
        .collect();
    assert!(woke.is_empty(), "with a process at rest: {woke:?}");
    assert!(common::alive(pid));
    wait_within("the process ends", Duration::from_secs(10), || {
        !common::alive(pid)
    });
    assert!(rested.elapsed() >= Duration::from_secs(16));
    say(&mut c, &a, "two");
    let id = arg(&w.file(1, "args"), "--session-id");
    assert_eq!(arg(&w.file(2, "args"), "--resume"), id);
}

/// How often each thread of a process has gone to sleep.
fn switches(pid: i32) -> std::collections::BTreeMap<String, String> {
    std::fs::read_dir(format!("/proc/{pid}/task"))
        .unwrap()
        .filter_map(|task| {
            let path = task.ok()?.path();
            let status = std::fs::read_to_string(path.join("status")).ok()?;
            let of = |key: &str| {
                Some(
                    status
                        .lines()
                        .find_map(|l| l.strip_prefix(key))?
                        .trim()
                        .to_string(),
                )
            };
            let name = format!("{} {}", of("Name:")?, path.file_name()?.to_str()?);
            Some((name, of("voluntary_ctxt_switches:")?))
        })
        .collect()
}

fn arg(args: &str, flag: &str) -> String {
    let mut lines = args.lines().skip_while(|l| *l != flag).skip(1);
    lines
        .next()
        .unwrap_or_else(|| panic!("no {flag} in {args}"))
        .to_string()
}

#[test]
fn a_message_during_a_run_waits_and_the_owner_edits_the_queue() {
    let w = World::new();
    let (_core, mut c) = w.start(&[]);
    let a = new_thread(&mut c, "alpha", "pm");
    send(&mut c, &a, "stream");
    until(&mut c, &a, "working");
    let mut queued: Vec<i64> = Vec::new();
    for text in ["one", "two", "three", "four"] {
        let r = send(&mut c, &a, text);
        assert_eq!(r["seq"], Value::Null, "{r}");
        queued.push(r["queued"].as_i64().unwrap());
    }
    assert_eq!(get(&mut c, &a)["thread"]["queued"], 4);
    let r = c.ok(
        "threads.queue_edit",
        json!({"thread": a, "id": queued[1], "text": "two, better"}),
    );
    assert_eq!(r["queue"][1]["text"], "two, better");
    c.ok(
        "threads.queue_order",
        json!({"thread": a, "ids": [queued[2], queued[1]]}),
    );
    let r = c.ok(
        "threads.queue_remove",
        json!({"thread": a, "id": queued[3]}),
    );
    assert_eq!(queue(&r), ["three", "two, better", "one"]);
    let r = c.call(
        "threads.queue_remove",
        json!({"thread": a, "id": queued[3]}),
    );
    assert_eq!(kind(&r), "not_found", "{r}");

    // A stop keeps the queue, and the queue waits for the owner.
    c.ok("threads.stop", json!({"thread": a}));
    until(&mut c, &a, "idle");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(queue(&get(&mut c, &a)), ["three", "two, better", "one"]);
    c.ok("threads.queue_run", json!({"thread": a, "id": queued[1]}));
    wait_until("the queue is sent", || {
        let t = get(&mut c, &a);
        queue(&t).is_empty() && t["thread"]["state"] == "idle"
    });
    let t = get(&mut c, &a);
    assert_eq!(
        texts(&t, "owner"),
        ["stream", "two, better", "three", "one"]
    );
    assert_eq!(
        texts(&t, "reply")[1..],
        ["Answer 1", "Answer 2", "Answer 3"]
    );
    assert_eq!(w.starts(), 1);

    // "Send now": the run stops for a message of the queue.
    send(&mut c, &a, "stream again");
    until(&mut c, &a, "working");
    let r = send(&mut c, &a, "now");
    c.ok("threads.queue_run", json!({"thread": a, "id": r["queued"]}));
    wait_until("the message follows the stop", || {
        texts(&get(&mut c, &a), "owner").len() == 6
    });
    until(&mut c, &a, "idle");

    send(&mut c, &a, "stream");
    until(&mut c, &a, "working");
    send(&mut c, &a, "x");
    let r = c.ok("threads.queue_clear", json!({"thread": a}));
    assert_eq!(r["queue"], json!([]));
}

#[test]
fn a_restart_keeps_the_queue_and_the_draft_of_each_conversation() {
    let w = World::new();
    let (a, b) = {
        let (_core, mut c) = w.start(&[]);
        let a = new_thread(&mut c, "alpha", "pm");
        send(&mut c, &a, "stream");
        until(&mut c, &a, "working");
        send(&mut c, &a, "later");
        let b = new_thread(&mut c, "alpha", "pm");
        c.ok("threads.draft", json!({"thread": a, "text": "half a tho"}));
        c.ok(
            "threads.draft",
            json!({"thread": b, "text": "", "attachments": [{"kind": "file", "path": "gone.rs"}]}),
        );
        (a, b)
    };
    let (_core, mut c) = w.start(&[]);
    let t = get(&mut c, &a);
    assert_eq!(queue(&t), ["later"]);
    assert_eq!(t["draft"]["text"], "half a tho");
    assert_eq!(t["thread"]["state"], "idle", "nothing starts by itself");
    assert_eq!(
        texts(&t, "reply"),
        ["Half an ans"],
        "the core ended in the run"
    );
    assert_eq!(
        get(&mut c, &b)["draft"]["attachments"][0]["path"],
        "gone.rs"
    );
    assert_ne!(
        new_thread(&mut c, "alpha", "pm"),
        b,
        "a draft is not nothing"
    );
    // The next message goes first, and the queue follows it.
    say(&mut c, &a, "hello");
    wait_until("the queue follows", || {
        texts(&get(&mut c, &a), "owner") == ["stream", "hello", "later"]
    });
    assert_eq!(
        get(&mut c, &a)["draft"],
        json!({"text": ""}),
        "a send empties it"
    );
}

#[test]
fn a_stop_keeps_the_text_the_process_and_the_session() {
    let w = World::new();
    let (_core, mut c) = w.start(&[]);
    let a = new_thread(&mut c, "alpha", "pm");
    send(&mut c, &a, "stream");
    wait_until("the text streams", || {
        get(&mut c, &a)["live"]["text"] == "Half an ans"
    });
    // A client that reads in the middle knows which parts it has.
    let first = c.next_event("threads.delta");
    let second = c.next_event("threads.delta");
    assert_eq!(
        (&first["offset"], &first["text"]),
        (&json!(0), &json!("Half "))
    );
    assert_eq!(
        (&second["offset"], &second["text"]),
        (&json!(5), &json!("an ans"))
    );
    let live = &get(&mut c, &a)["live"]["by"];
    assert_eq!(
        (&live["name"], &live["model"]),
        (&json!("Product manager"), &json!("claude-fake-1"))
    );

    let r = c.ok("threads.stop", json!({"thread": a}));
    assert_eq!(r["stopped"], true);
    until(&mut c, &a, "idle");
    let t = get(&mut c, &a);
    assert_eq!(t["live"], Value::Null);
    assert_eq!(kinds(&t), ["owner", "reply", "end"]);
    assert_eq!(
        t["items"][1]["item"],
        json!({"kind": "reply", "text": "Half an ans", "partial": true})
    );
    assert_eq!(t["items"][2]["item"]["stopped"], true);
    assert_eq!(c.ok("threads.stop", json!({"thread": a}))["stopped"], false);
    say(&mut c, &a, "go on");
    assert_eq!(w.starts(), 1);
}

#[test]
fn a_program_that_does_not_stop_is_killed_and_the_next_one_resumes() {
    let w = World::new();
    let (_core, mut c) = w.start(&[]);
    let a = new_thread(&mut c, "alpha", "pm");
    send(&mut c, &a, "deaf");
    wait_until("the text streams", || {
        get(&mut c, &a)["live"]["text"] == "Half an answer"
    });
    send(&mut c, &a, "stays");
    c.ok("threads.stop", json!({"thread": a}));
    assert_eq!(state(&mut c, &a), "stopping");
    until(&mut c, &a, "idle");
    assert!(!common::alive(w.pid(1)));
    let t = get(&mut c, &a);
    assert_eq!(kinds(&t), ["owner", "reply", "end"], "a stop is no error");
    assert_eq!(texts(&t, "reply"), ["Half an answer"]);
    assert_eq!(queue(&t), ["stays"]);
    c.ok("threads.queue_run", json!({"thread": a}));
    wait_until("the next one answers", || {
        texts(&get(&mut c, &a), "reply").len() == 2
    });
    let id = arg(&w.file(1, "args"), "--session-id");
    assert_eq!(arg(&w.file(2, "args"), "--resume"), id);
    assert_eq!(w.last_message(2), "stays");
}

#[test]
fn a_session_that_the_provider_lost_starts_again_with_the_last_messages() {
    let w = World::new();
    let (a, first) = {
        let (_core, mut c) = w.start(&[]);
        let a = new_thread(&mut c, "alpha", "pm");
        say(&mut c, &a, "Remember 42");
        (a, arg(&w.file(1, "args"), "--session-id"))
    };
    std::fs::write(w.bin.join("lost"), "").unwrap();
    let (_core, mut c) = w.start(&[]);
    say(&mut c, &a, "Which number?");
    let t = get(&mut c, &a);
    assert_eq!(
        kinds(&t),
        ["owner", "reply", "end", "owner", "info", "reply", "end"]
    );
    assert_eq!(arg(&w.file(2, "args"), "--resume"), first);
    let new = arg(&w.file(3, "args"), "--session-id");
    assert_ne!(new, first);
    let got = w.last_message(3);
    assert!(
        got.contains("<message from=\"owner\">\nRemember 42"),
        "{got}"
    );
    assert!(got.contains("<message from=\"pm\">\nAnswer 1"), "{got}");
    assert!(got.ends_with("\n\nWhich number?"), "{got}");
    // The tools of `agentsi mcp` still find the conversation.
    let session = format!("\"AGENTSI_DESK_SESSION\":\"{first}\"");
    assert!(w.file(3, "args").contains(&session));
    // A command still wakes the second process.
    send(&mut c, &a, "stream");
    until(&mut c, &a, "working");
    c.ok("threads.stop", json!({"thread": a}));
    until(&mut c, &a, "idle");
}

#[test]
fn a_name_in_a_message_opens_a_conversation_with_a_link_in_both() {
    let w = World::new();
    let (_core, mut c) = w.start(&[]);
    let a = new_thread(&mut c, "alpha", "pm");
    say(&mut c, &a, "The retry rule fails");
    let r = send(&mut c, &a, "@dev why does it fail?");
    let opened = r["opened"].as_array().unwrap();
    assert_eq!(opened.len(), 1, "{r}");
    assert_eq!(opened[0]["error"], Value::Null);
    let child = opened[0]["thread"]["id"].as_str().unwrap().to_string();
    assert_eq!(opened[0]["thread"]["agent"]["id"], "dev");
    assert_eq!(opened[0]["thread"]["parent"], a.as_str());
    until(&mut c, &child, "idle");

    let parent = get(&mut c, &a);
    assert_eq!(kinds(&parent), ["owner", "reply", "end", "owner", "link"]);
    let link = &parent["items"][4]["item"];
    assert_eq!(
        (&link["way"], &link["thread"]),
        (&json!("opened"), &json!(child))
    );
    let t = get(&mut c, &child);
    assert_eq!(kinds(&t), ["link", "owner", "reply", "end"]);
    let link = &t["items"][0]["item"];
    assert_eq!((&link["way"], &link["thread"]), (&json!("from"), &json!(a)));
    assert_eq!(link["name"], "Product manager");
    assert_eq!(t["items"][2]["by"]["agent"], "dev");
    // The agent knows what the owner talks about, and is not the front desk.
    let got = w.last_message(2);
    assert!(got.contains("The retry rule fails"), "{got}");
    assert!(got.ends_with("@dev why does it fail?"), "{got}");
    assert!(!w.file(2, "args").contains("# The front desk"));
    assert!(w.file(1, "args").contains("# The front desk"));

    // The agent in charge hears of it with the next message, and its own name opens nothing.
    let r = send(&mut c, &a, "@pm and now?");
    assert_eq!(r["opened"], json!([]));
    until(&mut c, &a, "idle");
    let got = w.last_message(1);
    assert!(
        got.contains("The owner asked Developer in another conversation"),
        "{got}"
    );
}

#[test]
fn a_named_agent_that_cannot_run_gets_the_message_as_its_draft() {
    let w = World::new();
    std::fs::write(w.bin.join("auth"), r#"{"loggedIn": false}"#).unwrap();
    let (_core, mut c) = w.start(&[]);
    let a = new_thread(&mut c, "alpha", "pm");
    let r = send(&mut c, &a, "@dev look");
    let opened = &r["opened"][0];
    assert!(
        opened["error"].as_str().unwrap().contains("not signed in"),
        "{r}"
    );
    assert_eq!(opened["thread"]["state"], "auth");
    let id = opened["thread"]["id"].as_str().unwrap();
    assert_eq!(get(&mut c, id)["draft"]["text"], "@dev look");
    assert_eq!(w.starts(), 0);
    let r = c.call("threads.send", json!({"thread": a, "text": "hi"}));
    assert_eq!(kind(&r), "unavailable", "{r}");
    assert_eq!(
        kinds(&get(&mut c, &a)),
        ["owner", "link"],
        "nothing is stored"
    );
}

#[test]
fn files_tickets_skills_and_images_go_with_a_message() {
    let w = World::new();
    let put = |path: &str, text: &str| {
        let path = w.repo.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    put("src/retry.rs", "x");
    put(".env", "KEY=1");
    put("config/prod.pem", "x");
    put(
        ".claude/skills/review/SKILL.md",
        "---\ndescription: Reads a diff\n---\nRead it twice.",
    );
    std::fs::write(w.dir.0.join("outside.txt"), "x").unwrap();
    let link = |to: PathBuf, from: &str| {
        std::os::unix::fs::symlink(to, w.repo.join(from)).unwrap();
    };
    link(w.dir.0.join("outside.txt"), "leak.txt");
    link(w.repo.join(".env"), "notes.txt");
    let (_core, mut c) = w.start(&[]);
    let a = new_thread(&mut c, "alpha", "pm");
    let ticket = c.ok(
        "ticket.add",
        json!({"product": "alpha", "kind": "todo", "title": "Cap the retries",
               "author": {"by": "owner", "id": ""}}),
    );
    let ticket = ticket["ticket"]["id"].as_str().unwrap().to_string();

    let file = |path: &str| json!({"kind": "file", "path": path});
    for (bad, want) in [
        (file("../outside.txt"), "invalid"),
        (file("/etc/passwd"), "invalid"),
        (file("leak.txt"), "invalid"),
        (file(".env"), "invalid"),
        (file("notes.txt"), "invalid"),
        (file("config/prod.pem"), "invalid"),
        (file(".git/config"), "invalid"),
        (file("src"), "invalid"),
        (file("gone.rs"), "not_found"),
        (json!({"kind": "ticket", "id": "C999"}), "not_found"),
        (json!({"kind": "skill", "name": "../../x"}), "not_found"),
        (
            json!({"kind": "image", "id": "x", "name": "x"}),
            "not_found",
        ),
    ] {
        let r = c.call(
            "threads.send",
            json!({"thread": a, "text": "x", "attachments": [bad]}),
        );
        assert_eq!(kind(&r), want, "{bad}: {r}");
    }
    let r = c.call("threads.send", json!({"thread": a, "text": "  "}));
    assert_eq!(kind(&r), "invalid", "{r}");
    assert_eq!(w.starts(), 0);

    let add = |c: &mut Framed, bytes: &[u8]| {
        c.call(
            "threads.image_add",
            json!({"thread": a, "name": "/home/ada/shot.png", "data": base64::encode(bytes)}),
        )
    };
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let r = add(&mut c, &png);
    let image = r["result"]["attachment"].clone();
    assert_eq!(image["name"], "shot.png", "no path of the owner: {r}");
    assert_eq!(kind(&add(&mut c, b"<svg/>")), "invalid");
    png.resize(5 * 1024 * 1024 + 1, 0);
    let r = add(&mut c, &png);
    assert!(
        r["error"]["message"].as_str().unwrap().contains("5 MB"),
        "{r}"
    );
    png.pop();
    assert_eq!(kind(&add(&mut c, &png)), "none", "5 MB are fine");
    let r = c.ok("threads.image", json!({"thread": a, "id": image["id"]}));
    assert_eq!(
        (&r["mime"], &r["data"]),
        (&json!("image/png"), &json!("iVBORw0KGgo="))
    );

    let attachments = json!([
        file("src/retry.rs"),
        {"kind": "ticket", "id": ticket},
        {"kind": "skill", "name": "review"},
        image,
    ]);
    c.ok(
        "threads.send",
        json!({"thread": a, "text": "Look", "attachments": attachments}),
    );
    until(&mut c, &a, "idle");
    let t = get(&mut c, &a);
    assert_eq!(t["items"][0]["item"]["attachments"], attachments);
    assert_eq!(t["thread"]["title"], "Look");
    let line: Value = serde_json::from_str(w.file(1, "stdin").trim()).unwrap();
    let content = &line["message"]["content"];
    assert_eq!(content[0]["source"]["data"], "iVBORw0KGgo=");
    let text = content[1]["text"].as_str().unwrap();
    for part in [
        "Look\n",
        "- src/retry.rs",
        "Cap the retries",
        "Read it twice.",
    ] {
        assert!(text.contains(part), "{part} in {text}");
    }
}

#[test]
fn the_composer_lists_files_tickets_agents_and_skills() {
    let w = World::new();
    for n in 0..300 {
        let dir = w.repo.join(format!("src/m{}", n % 10));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("part_{n}.rs")), "x").unwrap();
    }
    std::fs::write(w.repo.join(".env"), "x").unwrap();
    let skill = w.dir.0.join("user/.claude/skills/ship");
    std::fs::create_dir_all(&skill).unwrap();
    std::fs::write(skill.join("SKILL.md"), "---\ndescription: Ships it\n---\nx").unwrap();
    let (_core, mut c) = w.start(&[]);
    for title in ["Cap the retries", "Write docs"] {
        c.ok(
            "ticket.add",
            json!({"product": "alpha", "kind": "todo", "title": title,
                   "author": {"by": "owner", "id": ""}}),
        );
    }
    let mut suggest = |kind: &str, query: &str| -> Value {
        let params = json!({"product": "alpha", "kind": kind, "query": query, "limit": 5});
        c.ok("threads.suggest", params)["items"].clone()
    };
    assert_eq!(
        suggest("file", "part_299"),
        json!([{"kind": "file", "path": "src/m9/part_299.rs"}])
    );
    assert_eq!(suggest("file", "part").as_array().unwrap().len(), 5);
    assert_eq!(suggest("file", ".env"), json!([]));
    let found = suggest("ticket", "retr");
    assert_eq!(found[0]["title"], "Cap the retries");
    assert_eq!(found.as_array().unwrap().len(), 1);
    assert_eq!(suggest("ticket", "").as_array().unwrap().len(), 2);
    let found = suggest("agent", "dev");
    assert_eq!(
        (&found[0]["id"], &found[0]["name"]),
        (&json!("dev"), &json!("Developer"))
    );
    assert_eq!(
        suggest("skill", "sh"),
        json!([{"kind": "skill", "name": "ship", "description": "Ships it", "from": "owner"}])
    );
}

#[test]
fn a_step_and_a_change_of_the_model_show_who_answered() {
    let w = World::new();
    let (_core, mut c) = w.start(&[]);
    let a = new_thread(&mut c, "alpha", "pm");
    say(&mut c, &a, "step");
    let t = get(&mut c, &a);
    assert_eq!(kinds(&t), ["owner", "step", "reply", "end"]);
    let step = &t["items"][1]["item"];
    assert_eq!(
        (&step["title"], &step["status"]),
        (&json!("Read: a.md"), &json!("done"))
    );
    assert_eq!(
        (&step["step"], &step["has_output"]),
        (&json!("read"), &json!(true))
    );
    assert_eq!(t["items"][2]["turn"], 1);
    let r = c.ok("threads.item", json!({"thread": a, "seq": 2}));
    assert_eq!(r["output"], "the text of a.md");
    let by = &t["items"][2]["by"];
    assert_eq!(
        by["provider"],
        json!({"id": "claude", "name": "Claude", "experimental": false})
    );
    assert_eq!(by["model"], "claude-fake-1");

    let r = c.ok("threads.configure", json!({"thread": a, "model": "haiku"}));
    assert_eq!(r["thread"]["model"], "haiku");
    assert_eq!(r["thread"]["agent"]["model"], "haiku");
    let r = c.call("threads.configure", json!({"thread": a, "model": "gpt-6"}));
    assert_eq!(kind(&r), "invalid", "{r}");
    let b = new_thread(&mut c, "alpha", "pm");
    say(&mut c, &a, "two");
    assert_eq!(arg(&w.file(2, "args"), "--model"), "haiku");
    say(&mut c, &b, "one");
    assert_ne!(
        arg(&w.file(3, "args"), "--model"),
        "haiku",
        "for one conversation"
    );
}

#[test]
fn a_change_of_the_project_reaches_each_conversation_at_its_next_message() {
    let w = World::new();
    let (_core, mut c) = w.start(&[]);
    let a = new_thread(&mut c, "alpha", "pm");
    say(&mut c, &a, "one");
    let b = new_thread(&mut c, "alpha", "pm");
    say(&mut c, &b, "one");
    let r = c.ok(
        "decision.add",
        json!({"product": "alpha", "text": "Pick a name", "why": "w"}),
    );
    assert!(r.is_object());
    assert_eq!(kinds(&get(&mut c, &b)).last().unwrap(), "note");
    assert_eq!(kinds(&get(&mut c, &a)).last().unwrap(), "end");
    for (id, run) in [(&a, 1), (&b, 2)] {
        say(&mut c, id, "two");
        let got = w.last_message(run);
        assert!(got.starts_with("Desk notes:\n- "), "{got}");
        say(&mut c, id, "three");
        assert_eq!(w.last_message(run), "three", "one time");
    }
}

#[test]
fn an_item_of_an_unknown_kind_shows_as_text() {
    let w = World::new();
    let a = {
        let (_core, mut c) = w.start(&[]);
        let a = new_thread(&mut c, "alpha", "pm");
        say(&mut c, &a, "one");
        a
    };
    w.sql(&format!(
        r#"insert into thread_items (thread, seq, kind, body, at) values
             ('{a}', 4, 'poll', '{{"kind":"poll","text":"Which one?"}}', 't'),
             ('{a}', 5, 'view', '{{"kind":"view","view":{{"kind":"map","title":"Rome"}}}}', 't');"#
    ));
    let (_core, mut c) = w.start(&[]);
    let t = get(&mut c, &a);
    assert_eq!(kinds(&t)[3..], ["text", "text"]);
    assert_eq!(texts(&t, "text")[0], "Which one?");
}

#[test]
fn the_views_of_an_old_conversation_still_read() {
    let w = World::new();
    let a = {
        let (_core, mut c) = w.start(&[]);
        let a = new_thread(&mut c, "alpha", "pm");
        say(&mut c, &a, "one");
        a
    };
    let old = [
        json!({"kind": "view", "view": {"kind": "priorities", "minutes_id": "m1"}}),
        json!({"kind": "view", "view": {"kind": "diff", "story_id": "S001"}}),
        json!({"kind": "view", "checked": [0, 1],
               "view": {"kind": "checklist", "title": "Launch", "items": ["tag", "post", "mail"]}}),
        json!({"kind": "view", "view": {"kind": "page", "title": "Report", "html": "<h1>Hi</h1>"}}),
    ];
    for (n, body) in old.iter().enumerate() {
        w.sql(&format!(
            "insert into thread_items (thread, seq, kind, body, at) values ('{a}', {}, 'view', '{body}', 't')",
            n + 4
        ));
    }
    let (_core, mut c) = w.start(&[]);
    let items = get(&mut c, &a)["items"].clone();
    for (n, body) in old[..3].iter().enumerate() {
        assert_eq!(&items[n + 3]["item"], body);
    }
    assert_eq!(
        items[6]["item"],
        json!({"kind": "view", "view": {"kind": "page", "title": "Report", "html": ""},
               "html_len": 11})
    );
    let r = c.ok("threads.item", json!({"thread": a, "seq": 7}));
    assert_eq!(r["entry"]["item"]["view"]["html"], "<h1>Hi</h1>");
}

#[test]
fn a_program_that_does_not_read_still_stops() {
    let w = World::new();
    std::fs::write(w.bin.join("claude"), FAKE.replace("turn=0", "sleep 60")).unwrap();
    let (_core, mut c) = w.start(&[]);
    let a = new_thread(&mut c, "alpha", "pm");
    // Larger than a pipe holds.
    send(&mut c, &a, &"long ".repeat(39_000));
    until(&mut c, &a, "working");
    let at = Instant::now();
    c.ok("threads.delete", json!({"thread": a}));
    assert!(at.elapsed() < Duration::from_secs(3), "{:?}", at.elapsed());
    assert!(!common::alive(w.pid(1)));
}

#[test]
fn a_message_right_after_a_run_is_not_lost_when_others_wait() {
    let w = World::new();
    let (_core, mut c) = w.start(&[("AGENTSI_THREADS_MAX", "1")]);
    let a = new_thread(&mut c, "alpha", "pm");
    send(&mut c, &a, "stream");
    until(&mut c, &a, "working");
    let b = new_thread(&mut c, "alpha", "pm");
    let d = new_thread(&mut c, "beta", "pm");
    for round in 1..6 {
        send(&mut c, &b, "hello");
        send(&mut c, &d, "hello");
        c.ok("threads.stop", json!({"thread": a}));
        while state(&mut c, &a) != "idle" {}
        send(&mut c, &a, "stream");
        wait_within("all of them had a turn", Duration::from_secs(15), || {
            [(&a, round + 1), (&b, round), (&d, round)]
                .iter()
                .all(|(id, n)| texts(&get(&mut c, id), "owner").len() == *n)
        });
        until(&mut c, &a, "working");
        for id in [&a, &b, &d] {
            assert!(!kinds(&get(&mut c, id)).contains(&"error".into()));
        }
    }
}

/// A core with `places` places and four conversations that wrote nothing. The first message of
/// the second one takes until [`World::release`] to prepare, when a test holds it: it has a work
/// copy, and this `git` waits.
fn four(places: &str) -> (World, CoreProc, Framed, [String; 4]) {
    let w = World::new();
    let git = w.bin.join("git");
    let fake = r#"#!/bin/sh
dir="$(dirname "$0")"
case " $* " in *" --show-prefix "*)
  if mv "$dir/hold" "$dir/held" 2>/dev/null; then while [ -e "$dir/held" ]; do sleep 0.02; done; fi;;
esac
exit 1
"#;
    std::fs::write(&git, fake).unwrap();
    std::fs::set_permissions(&git, std::fs::Permissions::from_mode(0o755)).unwrap();
    let made = {
        let (_core, mut c) = w.start(&[]);
        [
            ("alpha", "pm"),
            ("alpha", "dev"),
            ("beta", "pm"),
            ("beta", "dev"),
        ]
        .map(|(product, agent)| new_thread(&mut c, product, agent))
    };
    w.sql(&format!(
        "insert into thread_work values ('{}', '/gone', 'b', 'c', 0, 't');",
        made[1]
    ));
    let (core, c) = w.start(&[("AGENTSI_THREADS_MAX", places)]);
    (w, core, c, made)
}

impl World {
    /// The turn of the second conversation of [`four`] stops before it has a place.
    fn hold(&self) {
        std::fs::write(self.bin.join("hold"), "").unwrap();
    }

    fn is_held(&self) {
        wait_until("its turn came", || self.bin.join("held").exists());
    }

    fn release(&self) {
        std::fs::remove_file(self.bin.join("held")).unwrap();
    }
}

/// Starts an answer that ends only with a stop.
fn works(c: &mut Framed, id: &str) {
    send(c, id, "stream");
    until(c, id, "working");
}

/// Sends a message to a conversation that must wait for a place.
fn waits(c: &mut Framed, id: &str, text: &str) {
    send(c, id, text);
    assert_eq!(state(c, id), "waiting");
}

fn stop(c: &mut Framed, id: &str) {
    c.ok("threads.stop", json!({"thread": id}));
}

/// Waits until a conversation has `n` answers.
fn answers(c: &mut Framed, id: &str, n: usize) {
    wait_within(
        &format!("{id} has {n} answers"),
        Duration::from_secs(15),
        || texts(&get(c, id), "reply").len() == n,
    );
}

#[test]
fn a_new_message_takes_no_place_before_those_that_wait() {
    let (w, _core, mut c, [a, b, d, _]) = four("1");
    works(&mut c, &a);
    waits(&mut c, &b, "from b");
    waits(&mut c, &d, "from d");
    w.hold();
    stop(&mut c, &a);
    // The place is free, and `b` prepares to take it.
    w.is_held();
    until(&mut c, &a, "idle");
    waits(&mut c, &a, "again");
    w.release();
    answers(&mut c, &a, 2);
    let got: Vec<String> = (2..=4).map(|run| w.last_message(run)).collect();
    assert_eq!(got, ["from b", "from d", "again"]);
}

/// Holds the end of a program: after its SIGKILL, its parent waits for it until [`Held::go`].
#[cfg(target_os = "linux")]
struct Held(i32);

#[cfg(target_os = "linux")]
impl Held {
    fn new(pid: i32) -> Held {
        let none = std::ptr::null_mut::<libc::c_void>();
        // SAFETY: a program of this test. Only this thread traces it.
        let r = unsafe { libc::ptrace(libc::PTRACE_SEIZE, pid, none, none) };
        assert_eq!(r, 0, "{}", std::io::Error::last_os_error());
        Held(pid)
    }

    fn go(self) {
        // SAFETY: takes the end of the program that this thread traces.
        let r = unsafe { libc::waitpid(self.0, std::ptr::null_mut(), libc::__WALL) };
        assert_eq!(r, self.0, "{}", std::io::Error::last_os_error());
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_new_message_does_not_wait_for_the_end_of_a_process_that_others_wait_for() {
    let (w, _core, mut c, [a, b, _, _]) = four("1");
    works(&mut c, &a);
    waits(&mut c, &b, "from b");
    let end = Held::new(w.pid(1));
    stop(&mut c, &a);
    until(&mut c, &a, "idle");
    let asked = Instant::now();
    waits(&mut c, &a, "again");
    assert!(
        asked.elapsed() < Duration::from_secs(5),
        "it is in the line at once"
    );
    end.go();
    answers(&mut c, &a, 2);
    assert_eq!(w.last_message(2), "from b");
    assert_eq!(w.last_message(3), "again");
}

#[cfg(target_os = "linux")]
#[test]
fn a_process_that_does_not_end_in_time_still_gives_its_place_later() {
    let (w, _core, mut c, [a, b, d, _]) = four("1");
    say(&mut c, &a, "hello");
    let end = Held::new(w.pid(1));
    // It takes the place of `a`, and gives up after `END_WAIT`.
    waits(&mut c, &b, "from b");
    waits(&mut c, &d, "from d");
    assert_eq!(w.starts(), 1);
    end.go();
    answers(&mut c, &d, 1);
    assert_eq!(w.last_message(2), "from b");
    assert_eq!(w.last_message(3), "from d");
}

#[cfg(target_os = "linux")]
#[test]
fn a_message_after_a_crash_keeps_its_turn_when_the_process_is_gone() {
    let (w, _core, mut c, [a, b, d, _]) = four("2");
    works(&mut c, &a);
    works(&mut c, &d);
    waits(&mut c, &b, "from b");
    w.hold();
    stop(&mut c, &a);
    w.is_held();
    stop(&mut c, &d);
    until(&mut c, &d, "idle");
    let end = Held::new(w.pid(2));
    // SAFETY: the program that this test started.
    unsafe { libc::kill(w.pid(2), libc::SIGKILL) };
    wait_until("the core sees the crash", || {
        kinds(&get(&mut c, &d)).contains(&"error".into())
    });
    waits(&mut c, &d, "again");
    end.go();
    answers(&mut c, &d, 2);
    w.release();
    answers(&mut c, &b, 1);
}

#[test]
fn each_end_of_a_process_gives_the_place_to_the_next_one() {
    let (w, _core, mut c, [a, b, d, e]) = four("1");
    works(&mut c, &a);
    waits(&mut c, &b, "stream");
    waits(&mut c, &d, "stream");
    waits(&mut c, &e, "hello");
    stop(&mut c, &a);
    until(&mut c, &b, "working");
    c.ok("threads.delete", json!({"thread": b}));
    until(&mut c, &d, "working");
    // SAFETY: the program that this test started.
    unsafe { libc::kill(w.pid(3), libc::SIGKILL) };
    answers(&mut c, &e, 1);
    assert_eq!(state(&mut c, &d), "failed");
}

#[test]
fn a_turn_that_the_owner_takes_back_goes_to_the_next_one() {
    for method in ["threads.stop", "threads.delete"] {
        let (w, _core, mut c, [a, b, d, _]) = four("1");
        works(&mut c, &a);
        waits(&mut c, &b, "from b");
        waits(&mut c, &d, "from d");
        w.hold();
        stop(&mut c, &a);
        w.is_held();
        c.ok(method, json!({"thread": b}));
        w.release();
        answers(&mut c, &d, 1);
        assert_eq!(w.starts(), 2, "{method}");
        if method == "threads.stop" {
            let b = get(&mut c, &b);
            assert_eq!(b["thread"]["state"], "idle");
            assert_eq!(queue(&b), ["from b"]);
        }
    }
}

#[test]
fn a_turn_with_nothing_to_send_goes_to_the_next_one() {
    let (w, _core, mut c, [a, b, d, _]) = four("1");
    works(&mut c, &a);
    waits(&mut c, &b, "from b");
    waits(&mut c, &d, "from d");
    c.ok("threads.queue_clear", json!({"thread": b}));
    stop(&mut c, &a);
    answers(&mut c, &d, 1);
    assert_eq!(state(&mut c, &b), "idle");

    // A meeting that asks for the brief first starts no program.
    works(&mut c, &a);
    let first = send(&mut c, &b, "from b")["queued"].clone();
    send(&mut c, &b, "@all What next?");
    c.ok("threads.queue_remove", json!({"thread": b, "id": first}));
    waits(&mut c, &d, "again");
    stop(&mut c, &a);
    answers(&mut c, &d, 2);
    let b = get(&mut c, &b);
    assert_eq!(b["thread"]["state"], "idle");
    assert!(kinds(&b).contains(&"brief".into()), "{b}");
    assert_eq!(w.starts(), 4);
}

#[test]
fn a_queue_that_needs_another_process_goes_behind_those_that_wait() {
    let (w, _core, mut c, [a, b, _, _]) = four("1");
    works(&mut c, &a);
    waits(&mut c, &b, "from b");
    let r = send(&mut c, &a, "again");
    c.ok("threads.configure", json!({"thread": a, "model": "haiku"}));
    c.ok("threads.queue_run", json!({"thread": a, "id": r["queued"]}));
    answers(&mut c, &a, 2);
    assert_eq!(w.last_message(2), "from b");
    assert_eq!(w.last_message(3), "again");
    assert_eq!(arg(&w.file(3, "args"), "--model"), "haiku");
}

#[test]
fn a_turn_that_takes_long_to_prepare_holds_one_place_and_no_other() {
    let (w, _core, mut c, [a, b, d, e]) = four("2");
    works(&mut c, &a);
    works(&mut c, &d);
    waits(&mut c, &b, "from b");
    w.hold();
    stop(&mut c, &a);
    w.is_held();
    stop(&mut c, &d);
    until(&mut c, &d, "idle");
    // Its own process is at rest, so it needs no turn.
    send(&mut c, &d, "more");
    answers(&mut c, &d, 2);
    assert_eq!(w.starts(), 2);
    // A new one takes the place of the process at rest, and not the one that `b` has.
    works(&mut c, &e);
    waits(&mut c, &d, "last");
    assert_eq!(state(&mut c, &b), "waiting");
    w.release();
    answers(&mut c, &d, 3);
    assert_eq!(w.last_message(4), "from b");
    assert_eq!(w.last_message(5), "last");
}

#[test]
fn a_core_that_stops_starts_none_of_those_that_wait() {
    let (w, mut core, mut c, [a, b, d, e]) = four("2");
    works(&mut c, &a);
    works(&mut c, &e);
    waits(&mut c, &b, "from b");
    waits(&mut c, &d, "from d");
    w.hold();
    stop(&mut c, &a);
    w.is_held();
    // SAFETY: the core that this test started.
    unsafe { libc::kill(core.pid(), libc::SIGTERM) };
    // The core ends each process when it stops, and `b` is still in its turn.
    wait_until("the core stops", || !common::alive(w.pid(2)));
    w.release();
    let child = core.child.as_mut().unwrap();
    wait_within("the core is gone", Duration::from_secs(15), || {
        child.try_wait().unwrap().is_some()
    });
    drop(core);
    assert_eq!(w.starts(), 2);
    let (_core, mut c) = w.start(&[]);
    assert_eq!(queue(&get(&mut c, &b)), ["from b"]);
    assert_eq!(queue(&get(&mut c, &d)), ["from d"]);
}

#[test]
fn a_conversation_that_cannot_run_gives_its_turn_to_the_next_one() {
    let w = World::new();
    std::fs::write(w.repo.join("a.md"), "x").unwrap();
    let (_core, mut c) = w.start(&[("AGENTSI_THREADS_MAX", "1")]);
    let a = new_thread(&mut c, "alpha", "pm");
    send(&mut c, &a, "stream");
    until(&mut c, &a, "working");
    let b = new_thread(&mut c, "alpha", "pm");
    let d = new_thread(&mut c, "beta", "pm");
    let file = json!([{"kind": "file", "path": "a.md"}]);
    c.ok(
        "threads.send",
        json!({"thread": b, "text": "read", "attachments": file}),
    );
    send(&mut c, &d, "hello");
    std::fs::remove_file(w.repo.join("a.md")).unwrap();
    c.ok("threads.stop", json!({"thread": a}));
    until(&mut c, &b, "failed");
    assert_eq!(queue(&get(&mut c, &b)), ["read"], "the message stays");
    wait_until("the next one runs", || {
        texts(&get(&mut c, &d), "reply").len() == 1
    });
}

#[test]
fn a_crash_of_the_core_leaves_no_step_open_and_a_stop_is_no_answer() {
    let w = World::new();
    let a = {
        let (_core, mut c) = w.start(&[]);
        let a = new_thread(&mut c, "alpha", "pm");
        send(&mut c, &a, "stream");
        until(&mut c, &a, "working");
        c.ok("threads.stop", json!({"thread": a}));
        until(&mut c, &a, "idle");
        say(&mut c, &a, "one");
        let entries = |c: &mut Framed| {
            let r = c.ok("activity.list", json!({"product": "alpha"}));
            r["entries"].as_array().unwrap().clone()
        };
        wait_until("the record has the answer", || !entries(&mut c).is_empty());
        let all = entries(&mut c);
        assert_eq!(all.len(), 1, "{all:?}");
        assert_eq!(all[0]["text"], "Claude answered in the chat");
        assert_eq!(all[0]["open"], json!({"kind": "chat", "thread": a}));
        a
    };
    w.sql(&format!(
        r#"insert into thread_items (thread, seq, kind, body, at) values ('{a}', 90, 'step',
             '{{"kind":"step","step":"read","title":"Read: a","status":"running"}}', 't');"#
    ));
    let (_core, mut c) = w.start(&[]);
    let t = get(&mut c, &a);
    let last = t["items"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(last["item"]["status"], "stopped");
}

#[test]
fn a_conversation_starts_no_trigger() {
    let w = World::new();
    let (_core, mut c) = w.start(&[("AGENTSI_TRIGGERS_QUIET_MS", "100")]);
    c.ok(
        "agents.create",
        json!({"id": "watcher", "content": {"name": "Watcher", "prompt": "Watch.",
            "access": "read", "triggers": [{"kind": "commit"}, {"kind": "ticket"},
                {"kind": "ci", "result": "any"}]}}),
    );
    c.ok(
        "triggers.set",
        json!({"product": "alpha", "agent": "watcher", "on": true}),
    );
    for agent in ["watcher", "pm"] {
        let id = new_thread(&mut c, "alpha", agent);
        say(&mut c, &id, "Open a ticket for the retry rule.");
        say(&mut c, &id, "Take a step.");
    }
    std::thread::sleep(Duration::from_secs(1));
    for table in ["trigger_events", "trigger_runs"] {
        let sql = format!("select count(*) || '' from {table}");
        assert_eq!(cell(&w.home, &sql), "0", "{table}");
    }
    assert_eq!(w.starts(), 2, "one program for each conversation");
}
