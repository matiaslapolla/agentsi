//! `@all` in a conversation on a real core with a fake `claude`: the answers one by one, the
//! card, a failure, a stop, a crash, the follow-up, the brief, and what the owner then decides
//! and changes. No test runs the real `claude`.

mod common;

use common::framed::Framed;
use common::{CoreProc, TempDir, cell, wait_within};
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// A fake `claude`. One call of a meeting has its prompt on stdin: a file `hold-<who>` makes it
/// wait, and `fail-<who>` makes it fail. Its prompt goes to `prompt-<who>`. With
/// `--input-format` it is the program of a conversation, whose messages go to `chat`.
const FAKE: &str = r##"#!/bin/sh
dir="$(dirname "$0")"
if [ "$1" = auth ]; then echo '{"loggedIn": true}'; exit 0; fi
if [ "$1" = --version ]; then echo '2.1.358 (Claude Code)'; exit 0; fi
case " $* " in
*" --input-format "*)
  echo '{"type":"system","subtype":"init","session_id":"s","model":"claude-fake-1"}'
  while IFS= read -r line; do
    printf '%s\n' "$line" >> "$dir/chat"
    echo '{"type":"assistant","message":{"content":[{"type":"text","text":"Follow-up"}]}}'
    echo '{"type":"result","is_error":false,"total_cost_usd":0.01,"duration_ms":5}'
  done
  exit 0;;
esac
case " $* " in *" --json-schema "*) schema=1;; esac
prompt=$(cat)
case "$prompt" in
*"You are the pm of"*) who=pm;;
*"You are the dev of"*) who=dev;;
*"You are the qa of"*) who=qa;;
*) who=synthesis;;
esac
printf '%s' "$prompt" > "$dir/prompt-$who"
while [ -e "$dir/hold-$who" ]; do sleep 0.02; done
if [ -e "$dir/fail-$who" ]; then echo "no luck for $who" >&2; exit 1; fi
if [ $who = synthesis ] && rm "$dir/fail-once" 2>/dev/null; then echo "no card today" >&2; exit 1; fi
if [ -z "$schema" ]; then
  echo '{"type":"result","subtype":"success","total_cost_usd":0.125,"duration_ms":10,"result":"Plain."}'; exit 0
fi
if [ $who = synthesis ]; then out=$(cat "$dir/synthesis.json"); else
  out='{"answer":"View of '$who'.","priorities":[{"title":"T","why":"W","sources":[{"type":"path","ref":"README.md"}]},{"title":"U","why":"W","sources":[{"type":"path","ref":"gone.md"}]}],"concerns":["A risk"],"memory_notes":["Fact of '$who'"]}'
fi
printf '{"type":"result","subtype":"success","total_cost_usd":0.125,"duration_ms":10,"structured_output":%s}\n' "$out"
"##;

fn synthesis(decisions: usize) -> Value {
    let source = json!([{"type": "path", "ref": "README.md"}]);
    let decision = |i: usize| {
        json!({"text": format!("Do thing {i}"), "why": "It helps", "action": "Do it",
               "agent": "dev", "sources": source, "priorities": []})
    };
    json!({
        "summary": "The team agrees.",
        "priorities": [{"title": "T", "why": "W", "sources": source, "owner_role": "dev"}],
        "disagreements": [{"topic": "When", "positions": [
            {"role": "dev", "view": "Now"}, {"role": "qa", "view": "Later"}]}],
        "decisions": (1..=decisions).map(decision).collect::<Vec<_>>(),
    })
}

struct World {
    dir: TempDir,
    home: PathBuf,
    bin: PathBuf,
}

impl World {
    /// `alpha` has a brief already when `brief` is true, so its first meeting starts at once.
    fn new(brief: bool) -> World {
        let dir = TempDir::new();
        let (home, repo, bin) = (dir.0.join("root"), dir.0.join("repo"), dir.0.join("bin"));
        for d in [&home, &repo, &bin, &dir.0.join("user")] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::write(repo.join("README.md"), "r").unwrap();
        let registry = json!({"owner": {"name": "Ada", "language": "English"}, "products": [
            {"id": "alpha", "name": "Alpha", "paths": [repo], "status": "active",
             "roles": ["pm", "dev", "qa"]}]});
        std::fs::write(home.join("agentsi.config.json"), registry.to_string()).unwrap();
        let fake = bin.join("claude");
        std::fs::write(&fake, FAKE).unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(bin.join("synthesis.json"), synthesis(2).to_string()).unwrap();
        let w = World { dir, home, bin };
        if brief {
            w.sql(
                r#"insert into briefs values ('alpha', '{"product": {"what": "A thing"},
                   "objectives": [], "north_stars": [], "roles": {}}')"#,
            );
        }
        w
    }

    fn sql(&self, sql: &str) {
        agentsi_store::db::open_writer(&self.home.join("agentsi.db"))
            .unwrap()
            .execute_batch(sql)
            .unwrap();
    }

    fn start(&self) -> (CoreProc, Framed) {
        self.start_with_places("6")
    }

    fn start_with_places(&self, places: &str) -> (CoreProc, Framed) {
        let path = format!("{}:/usr/bin:/bin", self.bin.display());
        let user = self.dir.0.join("user");
        let env: [(&str, &Path); 5] = [
            ("AGENTSI_THREADS_MAX", Path::new(places)),
            ("AGENTSI_HOME", self.home.as_path()),
            ("HOME", user.as_path()),
            ("PATH", Path::new(&path)),
            ("AGENTSI_CLI_BIN", Path::new("/bin/true")),
        ];
        let core = CoreProc::start_with(&self.dir, &env);
        let mut c = Framed::connect(&core.socket.path);
        c.ok("core.subscribe", json!({"topics": ["threads"]}));
        (core, c)
    }

    fn put(&self, name: &str) {
        std::fs::write(self.bin.join(name), "").unwrap();
    }

    fn take(&self, name: &str) {
        std::fs::remove_file(self.bin.join(name)).unwrap();
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.bin.join(name)).unwrap_or_default()
    }

    fn waits_for(&self, name: &str) {
        within(name, || self.bin.join(name).exists());
    }
}

fn within(what: &str, ok: impl FnMut() -> bool) {
    wait_within(what, Duration::from_secs(30), ok);
}

fn new_thread(c: &mut Framed) -> String {
    let r = c.ok("threads.create", json!({"product": "alpha"}));
    r["thread"]["id"].as_str().unwrap().to_string()
}

fn send(c: &mut Framed, id: &str, text: &str) -> Value {
    c.ok("threads.send", json!({"thread": id, "text": text}))
}

fn get(c: &mut Framed, id: &str) -> Value {
    c.ok("threads.get", json!({"thread": id}))
}

fn until(c: &mut Framed, id: &str, want: &str) {
    within(&format!("{id} is {want}"), || {
        get(c, id)["thread"]["state"] == want
    });
}

fn all(thread: &Value, kind: &str) -> Vec<Value> {
    let items = thread["items"].as_array().unwrap();
    items
        .iter()
        .filter(|i| i["item"]["kind"] == kind)
        .cloned()
        .collect()
}

fn kinds(thread: &Value) -> Vec<String> {
    let items = thread["items"].as_array().unwrap();
    items
        .iter()
        .map(|i| i["item"]["kind"].as_str().unwrap().to_string())
        .collect()
}

fn run(thread: &Value) -> Value {
    all(thread, "meeting")[0]["item"]["run"].clone()
}

fn error(reply: &Value) -> &str {
    reply["error"]["data"]["kind"].as_str().unwrap_or("none")
}

#[test]
fn each_agent_answers_as_it_is_ready_and_a_card_follows() {
    let w = World::new(true);
    std::fs::write(w.bin.join("synthesis.json"), synthesis(5).to_string()).unwrap();
    for who in ["pm", "dev", "qa", "synthesis"] {
        w.put(&format!("hold-{who}"));
    }
    let (_core, mut c) = w.start();
    c.ok("core.subscribe", json!({"topics": ["threads", "activity"]}));
    let id = new_thread(&mut c);
    let seq = send(&mut c, &id, "@all What do we do next?")["seq"].clone();
    // The three run at the same time.
    for who in ["pm", "dev", "qa"] {
        w.waits_for(&format!("prompt-{who}"));
    }
    assert!(
        w.read("prompt-dev")
            .contains("# Question\nWhat do we do next?")
    );
    let t = get(&mut c, &id);
    assert_eq!(t["thread"]["state"], "working");
    assert_eq!(t["thread"]["title"], "What do we do next?");
    assert_eq!(kinds(&t), ["owner", "meeting"]);

    // One answer comes while the others still work.
    w.take("hold-dev");
    within("dev answered", || {
        all(&get(&mut c, &id), "answer").len() == 1
    });
    let t = get(&mut c, &id);
    let a = &all(&t, "answer")[0];
    assert_eq!(
        (&a["by"]["agent"], &a["by"]["provider"]["name"]),
        (&json!("dev"), &json!("Claude"))
    );
    assert!(a["by"]["model"].is_string());
    assert_eq!(a["turn"], seq);
    assert_eq!(
        (&a["item"]["text"], &a["item"]["cost_usd"]),
        (&json!("View of dev."), &json!(0.125))
    );
    let marked: Vec<&Value> = a["item"]["claims"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| &x["unsourced"])
        .collect();
    assert_eq!(
        marked,
        [false, true],
        "a claim with no source that is there has a mark"
    );
    let states = |t: &Value| -> Vec<String> {
        let agents = run(t)["agents"].as_array().unwrap().clone();
        agents
            .iter()
            .map(|m| m["state"].as_str().unwrap().into())
            .collect()
    };
    assert_eq!(states(&t), ["working", "answered", "working"]);

    w.take("hold-pm");
    w.take("hold-qa");
    w.waits_for("prompt-synthesis");
    within("the card is written", || {
        run(&get(&mut c, &id))["state"] == "summing"
    });
    w.take("hold-synthesis");
    until(&mut c, &id, "idle");
    let t = get(&mut c, &id);
    assert_eq!(
        kinds(&t),
        [
            "owner", "meeting", "answer", "answer", "answer", "card", "end"
        ]
    );
    assert_eq!(run(&t)["state"], "done");
    let card = &all(&t, "card")[0]["item"]["card"];
    assert_eq!(card["summary"], "The team agrees.");
    assert_eq!(card["decisions"].as_array().unwrap().len(), 3);
    assert_eq!(card["decisions_total"], 5);
    let d = &card["decisions"][0];
    assert_eq!(
        (&d["by"]["agent"], &d["unsourced"], &d["status"]),
        (&json!("dev"), &json!(false), &json!("pending"))
    );
    assert_eq!(card["disagreements"][0]["positions"][1]["agent"], "qa");
    assert_eq!(card["failures"], json!([]));
    assert_eq!(card["cost_usd"], 0.5);
    assert_eq!(all(&t, "end")[0]["item"]["cost_usd"], 0.5);

    // One call gives all the decisions, and the minutes know their conversation.
    let minutes = card["minutes"].as_str().unwrap().to_string();
    let whole = c.ok("meeting.card", json!({"minutes": minutes}));
    assert_eq!(whole["card"]["decisions"].as_array().unwrap().len(), 5);
    assert_eq!((&whole["thread"], &whole["turn"]), (&json!(id), &seq));
    let m = c.ok("minutes.get", json!({"id": minutes}));
    assert_eq!((&m["thread"], &m["turn"]), (&json!(id), &seq));
    assert_eq!(m["roles"].as_array().unwrap().len(), 3);
    let found = c.ok("threads.search", json!({"query": "team agrees"}));
    assert_eq!(found["threads"][0]["thread"]["id"], json!(id));
    let found = c.ok(
        "knowledge.search",
        json!({"product": "alpha", "query": "agrees", "limit": 5}),
    );
    assert_eq!(found["hits"][0]["ref"], json!(minutes));

    // The owner decides, and the card in the conversation follows.
    let first = d["id"].as_i64().unwrap();
    c.ok(
        "decision.decide",
        json!({"decision": first, "status": "rejected", "reason": "No"}),
    );
    let card = &all(&get(&mut c, &id), "card")[0]["item"]["card"];
    assert_eq!(
        (
            &card["decisions"][0]["status"],
            &card["decisions"][0]["reason"]
        ),
        (&json!("rejected"), &json!("No"))
    );

    // The record has the meeting and its decisions, and no "answered in the chat".
    within("the record has the verdict", || {
        let r = c.ok(
            "activity.list",
            json!({"product": "alpha", "types": ["decision"]}),
        );
        r["entries"].as_array().unwrap().len() == 6
    });
    let r = c.ok("activity.list", json!({"product": "alpha"}));
    let entries = r["entries"].as_array().unwrap();
    assert_eq!(entries[0]["text"], "Decision rejected: Do thing 1");
    assert_eq!(entries[0]["open"]["thread"], json!(id));
    let count = |kind: &str| entries.iter().filter(|e| e["type"] == kind).count();
    assert_eq!((count("meeting"), count("agent")), (1, 0));
}

#[test]
fn the_agent_in_charge_knows_the_answers_and_the_card_at_the_next_message_and_only_once() {
    let w = World::new(true);
    let (_core, mut c) = w.start();
    let id = new_thread(&mut c);
    send(&mut c, &id, "Hello");
    until(&mut c, &id, "idle");
    send(&mut c, &id, "@all What now?");
    // A message during the meeting waits for its end.
    let r = send(&mut c, &id, "Why the first one?");
    assert!(r["queued"].is_i64(), "{r}");
    within("the follow-up is answered", || {
        all(&get(&mut c, &id), "reply").len() == 2 && get(&mut c, &id)["thread"]["state"] == "idle"
    });
    let chat = w.read("chat");
    let lines: Vec<&str> = chat.lines().collect();
    assert_eq!(lines.len(), 2, "the meeting itself is no message: {chat}");
    for part in [
        "Why the first one?",
        "View of qa.",
        "The team agrees.",
        "Do thing 2",
        "gone.md (not found)",
    ] {
        assert!(lines[1].contains(part), "{part} in {}", lines[1]);
    }
    send(&mut c, &id, "Thanks");
    within("the next answer", || w.read("chat").lines().count() == 3);
    assert!(
        !w.read("chat")
            .lines()
            .last()
            .unwrap()
            .contains("View of qa.")
    );
}

#[test]
fn the_others_go_on_without_an_agent_that_fails_and_with_none_there_is_no_card() {
    let w = World::new(true);
    w.put("fail-qa");
    let (_core, mut c) = w.start();
    let id = new_thread(&mut c);
    send(&mut c, &id, "@all What now?");
    until(&mut c, &id, "idle");
    let t = get(&mut c, &id);
    let card = &all(&t, "card")[0]["item"]["card"];
    assert_eq!(all(&t, "answer").len(), 2);
    assert_eq!(card["missing"][0]["agent"], "qa");
    assert!(
        card["missing"][0]["reason"]
            .as_str()
            .unwrap()
            .contains("no luck for qa")
    );
    assert_eq!(
        card["failures"],
        json!([]),
        "a missing agent is no fault of the sources"
    );
    assert!(!w.read("prompt-synthesis").contains("# Repair"));

    w.put("fail-pm");
    w.put("fail-dev");
    let id = new_thread(&mut c);
    send(&mut c, &id, "@all What now?");
    until(&mut c, &id, "failed");
    let t = get(&mut c, &id);
    assert_eq!(kinds(&t), ["owner", "meeting", "end"]);
    assert_eq!(run(&t)["state"], "failed");
    let why = run(&t)["message"].as_str().unwrap().to_string();
    assert!(
        why.contains("No agent answered.") && why.contains("no luck for dev"),
        "{why}"
    );
    assert_eq!(cell(&w.home, "select count(*) || '' from minutes"), "1");
}

#[test]
fn another_agent_writes_the_card_when_the_agent_in_charge_cannot() {
    let w = World::new(true);
    let (_core, mut c) = w.start();
    // It answers, and its call for the card fails. Then it does not even answer.
    for (step, broken) in ["fail-once", "fail-pm"].into_iter().enumerate() {
        w.put(broken);
        let id = new_thread(&mut c);
        send(&mut c, &id, "@all What now?");
        until(&mut c, &id, "idle");
        let t = get(&mut c, &id);
        assert_eq!(run(&t)["state"], "done", "{broken}");
        let card = &all(&t, "card")[0]["item"]["card"];
        assert_eq!(card["summary"], "The team agrees.");
        assert_eq!(card["missing"].as_array().unwrap().len(), step);
    }
}

#[test]
fn a_crash_after_the_minutes_and_before_the_card_gives_the_card_at_the_next_start() {
    let w = World::new(true);
    let (core, mut c) = w.start();
    let id = new_thread(&mut c);
    send(&mut c, &id, "@all What now?");
    until(&mut c, &id, "idle");
    let before = all(&get(&mut c, &id), "card")[0]["item"].clone();
    drop(c);
    drop(core);
    w.sql(
        "delete from thread_items where kind in ('card', 'end');
         update thread_items set body = json_set(body, '$.run.state', 'summing', '$.run.minutes', null)
           where kind = 'meeting';",
    );
    let (_core, mut c) = w.start();
    let t = get(&mut c, &id);
    assert_eq!(run(&t)["state"], "done");
    assert_eq!(all(&t, "card")[0]["item"], before);
    assert_eq!(all(&t, "end")[0]["item"]["cost_usd"], 0.5);
    assert_eq!(cell(&w.home, "select count(*) || '' from minutes"), "1");

    // The minutes stay when the conversation goes, with no link to it.
    c.ok("threads.delete", json!({"thread": id}));
    assert_eq!(
        cell(
            &w.home,
            "select count(*) || '' from minutes where thread is null and turn is null"
        ),
        "1"
    );
}

#[test]
fn a_stop_keeps_what_came_and_writes_no_card() {
    let w = World::new(true);
    w.put("hold-qa");
    let (_core, mut c) = w.start();
    let id = new_thread(&mut c);
    send(&mut c, &id, "@all What now?");
    within("two answers", || {
        all(&get(&mut c, &id), "answer").len() == 2
    });
    assert_eq!(c.ok("threads.stop", json!({"thread": id}))["stopped"], true);
    until(&mut c, &id, "idle");
    let t = get(&mut c, &id);
    assert_eq!(kinds(&t), ["owner", "meeting", "answer", "answer", "end"]);
    assert_eq!(run(&t)["state"], "stopped");
    assert_eq!(run(&t)["agents"][2]["state"], "stopped");
    let end = &all(&t, "end")[0]["item"];
    assert_eq!(
        (&end["stopped"], &end["cost_usd"]),
        (&json!(true), &json!(0.25))
    );
    assert_eq!(cell(&w.home, "select count(*) || '' from minutes"), "0");
    // The agent in charge knows what came.
    send(&mut c, &id, "And now?");
    until(&mut c, &id, "idle");
    assert!(w.read("chat").contains("View of dev."));
}

#[test]
fn the_end_of_a_meeting_gives_its_place_to_the_next_one() {
    let w = World::new(true);
    let (_core, mut c) = w.start_with_places("1");
    let id = new_thread(&mut c);
    for stop in [false, true] {
        w.put("hold-pm");
        send(&mut c, &id, "@all What next?");
        until(&mut c, &id, "working");
        let next = new_thread(&mut c);
        send(&mut c, &next, "hello");
        assert_eq!(get(&mut c, &next)["thread"]["state"], "waiting");
        if stop {
            c.ok("threads.stop", json!({"thread": id}));
        } else {
            w.take("hold-pm");
        }
        within("the next one has an answer", || {
            all(&get(&mut c, &next), "reply").len() == 1
        });
    }
}

#[test]
fn a_crash_and_a_stop_of_the_core_leave_no_meeting_that_waits() {
    for crash in [true, false] {
        let w = World::new(true);
        w.put("hold-qa");
        let (mut core, mut c) = w.start();
        let id = new_thread(&mut c);
        send(&mut c, &id, "@all What now?");
        within("two answers", || {
            all(&get(&mut c, &id), "answer").len() == 2
        });
        if crash {
            let mut child = core.child.take().unwrap();
            child.kill().unwrap();
            child.wait().unwrap();
            assert_eq!(
                cell(
                    &w.home,
                    "select json_extract(body, '$.run.state') from thread_items where kind = 'meeting'"
                ),
                "answering"
            );
            // The fake agent has no parent that kills it.
            w.take("hold-qa");
        }
        drop(c);
        drop(core);
        let (_core, mut c) = w.start();
        within("the meeting is closed", || {
            run(&get(&mut c, &id))["state"] == "interrupted"
        });
        let t = get(&mut c, &id);
        assert_eq!(
            kinds(&t),
            ["owner", "meeting", "answer", "answer", "end"],
            "crash: {crash}"
        );
        assert_eq!(t["thread"]["state"], "idle");
        assert_eq!(all(&t, "end")[0]["item"]["cost_usd"], 0.25);
        // The conversation goes on.
        send(&mut c, &id, "And now?");
        until(&mut c, &id, "idle");
        assert!(w.read("chat").contains("View of dev."));
    }
}

#[test]
fn a_delete_during_a_meeting_ends_it_and_nothing_comes_back() {
    let w = World::new(true);
    w.put("hold-qa");
    let (_core, mut c) = w.start();
    let id = new_thread(&mut c);
    send(&mut c, &id, "@all What now?");
    w.waits_for("prompt-qa");
    c.ok("threads.delete", json!({"thread": id}));
    assert_eq!(
        cell(&w.home, "select count(*) || '' from thread_items"),
        "0"
    );
    let id = new_thread(&mut c);
    w.take("hold-qa");
    send(&mut c, &id, "@all What now?");
    until(&mut c, &id, "idle");
    assert_eq!(cell(&w.home, "select count(*) || '' from minutes"), "1");
}

#[test]
fn a_meeting_that_waits_in_the_queue_is_still_a_meeting() {
    let w = World::new(true);
    w.put("hold-qa");
    let (_core, mut c) = w.start();
    let id = new_thread(&mut c);
    send(&mut c, &id, "@all One?");
    let r = c.call("threads.send", json!({"thread": id, "text": "@all"}));
    assert_eq!(error(&r), "invalid", "it would stop the queue");
    assert!(send(&mut c, &id, "@all Two?")["queued"].is_i64());
    w.take("hold-qa");
    within("two cards", || all(&get(&mut c, &id), "card").len() == 2);
    until(&mut c, &id, "idle");
    assert_eq!(w.read("chat"), "", "no agent got the words as a message");

    for (text, attachments) in [
        ("@all", json!([])),
        (
            "@all look",
            json!([{"kind": "image", "id": "x", "name": "a"}]),
        ),
    ] {
        let r = c.call(
            "threads.send",
            json!({"thread": id, "text": text, "attachments": attachments}),
        );
        assert!(["invalid", "not_found"].contains(&error(&r)), "{r}");
    }
    until(&mut c, &id, "idle");
}

#[test]
fn the_first_meeting_asks_for_the_brief_one_time() {
    let w = World::new(false);
    let (_core, mut c) = w.start();
    let id = new_thread(&mut c);
    send(&mut c, &id, "@all What now?");
    let t = get(&mut c, &id);
    assert_eq!(kinds(&t), ["owner", "brief"]);
    assert_eq!(t["thread"]["state"], "idle", "nothing waits in the core");
    let ask = &all(&t, "brief")[0];
    assert_eq!(ask["item"]["ask"]["questions"].as_array().unwrap().len(), 3);
    let seq = ask["seq"].clone();
    let answer = |answers: Value| json!({"thread": id, "seq": seq, "answers": answers});
    let r = c.call(
        "meeting.brief",
        answer(json!({"what": "A mail client", "audience": " ", "goal": "g"})),
    );
    assert_eq!(error(&r), "invalid", "{r}");
    assert_eq!(
        kinds(&get(&mut c, &id)),
        ["owner", "brief"],
        "nothing changed"
    );

    c.ok(
        "meeting.brief",
        answer(json!({"what": "A mail client", "audience": "Us", "goal": "Ten users"})),
    );
    until(&mut c, &id, "idle");
    let t = get(&mut c, &id);
    assert_eq!(all(&t, "brief")[0]["item"]["ask"]["state"], "answered");
    assert_eq!(all(&t, "card").len(), 1);
    assert_eq!(all(&t, "card")[0]["turn"], all(&t, "owner")[0]["seq"]);
    assert!(w.read("prompt-dev").contains("A mail client"));
    let r = c.call("meeting.brief", answer(Value::Null));
    assert_eq!(error(&r), "conflict", "{r}");

    // With a skip, there is no brief, and the next meeting does not ask again.
    let w = World::new(false);
    let (_core, mut c) = w.start();
    let id = new_thread(&mut c);
    send(&mut c, &id, "@all What now?");
    let seq = all(&get(&mut c, &id), "brief")[0]["seq"].clone();
    c.ok("meeting.brief", json!({"thread": id, "seq": seq}));
    until(&mut c, &id, "idle");
    assert_eq!(
        all(&get(&mut c, &id), "brief")[0]["item"]["ask"]["state"],
        "skipped"
    );
    assert_eq!(cell(&w.home, "select count(*) || '' from briefs"), "0");
    send(&mut c, &id, "@all And then?");
    within("the second card", || {
        all(&get(&mut c, &id), "card").len() == 2
    });
}

/// Each path that gives a prompt the memory of an agent, or that writes it.
#[test]
fn an_agent_with_no_learning_reads_and_writes_no_memory_until_it_is_on_again() {
    let w = World::new(true);
    w.sql(
        "insert into memory (product, agent, id, position, text, kind, helpful, harmful, source, created_at) values
           ('alpha', 'dev', 'm-1', 0, 'Zebra rule', 'fact', 0, 0, 'old', '2026-10-01T00:00:00.000Z'),
           ('alpha', 'qa', 'm-2', 0, 'Yak rule', 'fact', 0, 0, 'old', '2026-10-01T00:00:00.000Z');",
    );
    let (_core, mut c) = w.start();
    let who = json!({"product": "alpha", "agent": "dev"});
    let learned =
        |c: &mut Framed| c.ok("learning.get", json!({"product": "alpha", "agent": "dev"}));
    let set = |c: &mut Framed, on: bool| {
        c.ok(
            "learning.set",
            json!({"product": "alpha", "agent": "dev", "on": on}),
        )
    };
    let tool = |c: &mut Framed| {
        let r = c.ok(
            "knowledge.role_memory",
            json!({"product": "alpha", "role": "dev"}),
        );
        r.to_string().contains("Zebra")
    };
    let search = |c: &mut Framed| {
        let r = c.ok(
            "knowledge.search",
            json!({"product": "alpha", "query": "Zebra", "kind": "memory", "limit": 5}),
        );
        !r["hits"].as_array().unwrap().is_empty()
    };
    let ask = |c: &mut Framed| {
        c.ok(
            "meeting.ask",
            json!({"product": "alpha", "role": "dev", "question": "q"}),
        );
        w.read("prompt-dev").contains("Zebra")
    };
    let meet = |c: &mut Framed| {
        let id = new_thread(c);
        send(c, &id, "@all What now?");
        until(c, &id, "idle");
        w.read("prompt-dev").contains("Zebra")
    };

    let trial = |c: &mut Framed| {
        let dev = c.ok("agents.get", json!({"id": "dev"}));
        c.ok(
            "agents.try",
            json!({"product": "alpha", "id": "dev", "question": "q",
                "content": {"name": dev["name"], "prompt": dev["prompt"]}}),
        );
        w.read("prompt-dev").contains("Zebra")
    };

    set(&mut c, false);
    let r = learned(&mut c);
    assert_eq!(
        (&r["on"], r["items"].as_array().unwrap().len()),
        (&json!(false), 1)
    );
    assert!(r["off_since"].is_string());
    assert!(
        !tool(&mut c) && !search(&mut c),
        "no tool of a conversation gives it"
    );
    assert!(
        !ask(&mut c) && !trial(&mut c) && !meet(&mut c),
        "no prompt has it"
    );
    assert!(w.read("prompt-qa").contains("Yak rule"), "the others learn");
    assert_eq!(
        learned(&mut c)["items"].as_array().unwrap().len(),
        1,
        "no new memory"
    );
    let r = c.ok("learning.get", json!({"product": "alpha", "agent": "qa"}));
    assert_eq!(r["items"].as_array().unwrap().len(), 2);

    set(&mut c, true);
    assert!(tool(&mut c) && search(&mut c) && ask(&mut c) && trial(&mut c) && meet(&mut c));
    let r = c.ok("learning.get", who);
    let items = r["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["text"], "Fact of dev");
    assert_eq!(items[0]["from"][0]["kind"], "meeting");
    assert_eq!(items[0]["from"][0]["text"], "What now?");
    assert!(items[0]["from"][0]["thread"].is_string());
    assert_eq!(
        r["decisions"]["pending"], 4,
        "two meetings with two decisions each"
    );
}

#[test]
fn the_owner_edits_and_deletes_what_an_agent_learned() {
    let w = World::new(true);
    let (_core, mut c) = w.start();
    let id = new_thread(&mut c);
    send(&mut c, &id, "@all What now?");
    until(&mut c, &id, "idle");
    let of = |more: Value| {
        let mut params = json!({"product": "alpha", "agent": "dev"});
        params
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        params
    };
    let r = c.ok("learning.get", of(json!({})));
    let item = r["items"][0]["id"].clone();
    let r = c.ok(
        "learning.edit",
        of(json!({"item": item, "text": "  A better\nfact "})),
    );
    assert_eq!(r["items"][0]["text"], "A better fact");
    assert_eq!(r["items"][0]["edited"]["before"], "Fact of dev");
    assert_eq!(r["items"][0]["edited"]["author"], "owner");
    let r = c.call("learning.edit", of(json!({"item": item, "text": " "})));
    assert_eq!(error(&r), "invalid");

    // The next meeting notes the old fact again, and it stays away.
    send(&mut c, &id, "@all And then?");
    within("the second card", || {
        all(&get(&mut c, &id), "card").len() == 2
    });
    until(&mut c, &id, "idle");
    let r = c.ok("learning.get", of(json!({})));
    assert_eq!(r["items"].as_array().unwrap().len(), 1, "{r}");

    let r = c.ok("learning.delete", of(json!({"item": item})));
    assert_eq!(r["items"], json!([]));
    assert_eq!(r["changes"].as_array().unwrap().len(), 2);
    assert_eq!(r["changes"][0]["after"], Value::Null);
    let r = c.call("learning.delete", of(json!({"item": item})));
    assert_eq!(error(&r), "conflict");
    let r = c.call(
        "learning.get",
        json!({"product": "alpha", "agent": "ghost"}),
    );
    assert_eq!(error(&r), "not_found");
}

#[test]
fn the_daily_backup_holds_the_meeting_the_verdicts_and_the_learning() {
    let w = World::new(true);
    let (core, mut c) = w.start();
    let id = new_thread(&mut c);
    send(&mut c, &id, "@all What now?");
    until(&mut c, &id, "idle");
    c.ok(
        "decision.decide",
        json!({"decision": 1, "status": "approved", "reason": "Yes"}),
    );
    c.ok(
        "learning.set",
        json!({"product": "alpha", "agent": "qa", "on": false}),
    );
    let r = c.ok("learning.get", json!({"product": "alpha", "agent": "dev"}));
    let item = r["items"][0]["id"].clone();
    c.ok(
        "learning.delete",
        json!({"product": "alpha", "agent": "dev", "item": item}),
    );
    drop(c);
    drop(core);
    let conn = agentsi_store::db::open_writer(&w.home.join("agentsi.db")).unwrap();
    agentsi_store::backup::backup(&conn, &w.home, 7, std::time::SystemTime::now()).unwrap();
    let backups = std::fs::read_dir(w.home.join("backups")).unwrap();
    let path = backups
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|e| e == "db"))
        .unwrap();
    let copy = rusqlite::Connection::open(path).unwrap();
    for (sql, want) in [
        (
            "select count(*) from thread_items where kind in ('meeting', 'answer', 'card')",
            5,
        ),
        (
            "select count(*) from decisions where agent = 'dev' and reason = 'Yes'",
            1,
        ),
        ("select count(*) from minutes where thread is not null", 1),
        ("select count(*) from memory_changes", 1),
        ("select count(*) from learning_off", 1),
    ] {
        let n: i64 = copy.query_row(sql, [], |r| r.get(0)).unwrap();
        assert_eq!(n, want, "{sql}");
    }
}

#[test]
fn an_archive_of_a_decision_in_its_delay_sends_the_card_again() {
    let w = World::new(true);
    let (core, mut c) = w.start();
    let id = new_thread(&mut c);
    send(&mut c, &id, "@all What now?");
    until(&mut c, &id, "idle");
    c.ok(
        "decision.decide",
        json!({"decision": 1, "status": "approved", "delay_ms": 60_000}),
    );
    let mut waits = |want: bool| loop {
        let entry = c.next_event("threads.item")["entry"].clone();
        let card = &entry["item"]["card"];
        if card.is_object() && card["decisions"][0]["waiting"].is_object() == want {
            return;
        }
    };
    waits(true);
    let mut other = Framed::connect(&core.socket.path);
    other.ok(
        "archive.archive",
        json!({"product": "alpha", "kind": "decision", "id": "1"}),
    );
    waits(false);
}

#[test]
fn a_note_of_a_newer_conversation_reaches_the_agent_also_with_a_meeting_between() {
    let w = World::new(true);
    let (_core, mut c) = w.start();
    let id = new_thread(&mut c);
    send(&mut c, &id, "@all What now?");
    until(&mut c, &id, "idle");
    // The note of a verdict goes to the newest conversation.
    new_thread(&mut c);
    c.ok(
        "decision.decide",
        json!({"decision": 1, "status": "approved"}),
    );
    send(&mut c, &id, "@all And then?");
    until(&mut c, &id, "idle");
    send(&mut c, &id, "Go on");
    until(&mut c, &id, "idle");
    let chat = w.read("chat");
    assert!(chat.contains("The owner approved decision 1."), "{chat}");
}
