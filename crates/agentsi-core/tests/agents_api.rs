//! `agents.*` on a real core, with a fake `claude` and a fake `codex` on its PATH: create, edit,
//! versions, archive, draft, try, the state of each provider, and a conversation on Codex.

mod common;

use common::framed::Framed;
use common::{CoreProc, TempDir, cell, wait_until};
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

/// `auth status` prints `$dir/auth`. A call with `-p` keeps its arguments and its prompt, and
/// answers with `$dir/draft` for a draft, else with text.
const CLAUDE: &str = r#"#!/bin/sh
dir="$(dirname "$0")"
if [ "$1" = auth ]; then cat "$dir/auth"; exit 0; fi
if [ "$1" = --version ]; then echo '2.1.358 (Claude Code)'; exit 0; fi
printf '%s\n' "$@" > "$dir/claude-args"
echo x >> "$dir/claude-calls"
cat > "$dir/claude-prompt"
case "$*" in
  *report_when*) printf '{"type":"result","is_error":false,"total_cost_usd":0.02,"structured_output":%s}\n' "$(cat "$dir/draft")";;
  *) echo '{"type":"result","is_error":false,"total_cost_usd":0.03,"result":"It is safe."}';;
esac
"#;

/// Answers each request with the file of its method, as the fake of `agentsi-agency` does.
const CODEX: &str = r#"#!/bin/sh
dir="$(dirname "$0")/codex.d"
echo x >> "$dir/starts"
echo "$$" >> "$dir/pids"
while IFS= read -r line; do
  printf '%s\n' "$line" >> "$dir/stdin"
  id="$(printf '%s' "$line" | sed -n 's/^{"id":\([0-9]*\),.*/\1/p')"
  method="$(printf '%s' "$line" | sed -n 's/^{\("id":[0-9]*,\)\{0,1\}"method":"\([^"]*\)".*/\2/p' | tr / _)"
  [ ! -f "$dir/$method" ] || sed "s/\"@ID@\"/$id/" "$dir/$method"
done
"#;

struct World {
    home: PathBuf,
    bin: PathBuf,
}

fn program(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn setup(dir: &TempDir) -> World {
    let (home, repo, bin) = (dir.0.join("root"), dir.0.join("repo"), dir.0.join("bin"));
    for d in [&home, &repo.join(".github/workflows"), &bin] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(repo.join(".github/workflows/ci.yml"), "").unwrap();
    let registry = json!({"owner": {"name": "Ada", "language": "English"}, "products": [
        {"id": "alpha", "name": "Alpha", "paths": [repo], "status": "active", "roles": ["pm", "dev"]},
        {"id": "beta", "name": "Beta", "paths": [repo], "status": "active", "roles": ["pm"]}]});
    std::fs::write(home.join("agentsi.config.json"), registry.to_string()).unwrap();
    program(&bin.join("claude"), CLAUDE);
    std::fs::write(bin.join("auth"), r#"{"loggedIn":true}"#).unwrap();
    World { home, bin }
}

const THREAD: &str = "01a2baf8-0d66-7f52-b872-f51b7323da87";

fn install_codex(w: &World) {
    let dir = w.bin.join("codex.d");
    std::fs::create_dir_all(&dir).unwrap();
    let on = |method: &str, lines: &[Value]| {
        let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
        std::fs::write(dir.join(method), text).unwrap();
    };
    let answer = |result: Value| json!({"id": "@ID@", "result": result});
    let note = |method: &str, mut params: Value| {
        params["threadId"] = THREAD.into();
        json!({"method": method, "params": params})
    };
    on(
        "initialize",
        &[answer(
            json!({"userAgent": "agentsi/0.180.0 (x)", "codexHome": "/home/ada/.codex"}),
        )],
    );
    on(
        "account_read",
        &[answer(
            json!({"account": {"type": "apiKey"}, "requiresOpenaiAuth": true}),
        )],
    );
    on(
        "model_list",
        &[answer(
            json!({"data": [{"model": "gpt-6", "displayName": "GPT-6",
        "description": "", "hidden": false, "isDefault": true,
        "supportedReasoningEfforts": [{"reasoningEffort": "low"}]}], "nextCursor": null}),
        )],
    );
    on("config_read", &[answer(json!({"config": {}}))]);
    on(
        "server_diagnostics",
        &[answer(json!({"process": {"id": 0}}))],
    );
    let opened = answer(json!({"thread": {"id": THREAD}, "model": "gpt-6",
        "approvalPolicy": "never", "approvalsReviewer": "user",
        "sandbox": {"type": "readOnly", "networkAccess": false},
        "activePermissionProfile": {"id": "agentsi-session"}}));
    on("thread_start", std::slice::from_ref(&opened));
    on("thread_resume", &[opened]);
    on(
        "mcpServerStatus_list",
        &[answer(json!({"data": [], "nextCursor": null}))],
    );
    let turn = |status: &str| json!({"id": "t1", "status": status, "error": null, "durationMs": 5});
    on(
        "turn_start",
        &[
            answer(json!({"turn": turn("inProgress")})),
            note(
                "item/completed",
                json!({"turnId": "t1", "item":
            {"type": "agentMessage", "id": "m1", "text": "From Codex."}}),
            ),
            note(
                "thread/tokenUsage/updated",
                json!({"turnId": "t1", "tokenUsage": {
            "total": {"totalTokens": 110, "inputTokens": 100, "cachedInputTokens": 40, "outputTokens": 10},
            "last": {"totalTokens": 110, "inputTokens": 100, "cachedInputTokens": 40, "outputTokens": 10}}}),
            ),
            note("turn/completed", json!({"turn": turn("completed")})),
        ],
    );
    program(&w.bin.join("codex"), CODEX);
}

fn start(dir: &TempDir, w: &World) -> (CoreProc, Framed) {
    let path = format!("{}:/usr/bin:/bin", w.bin.display());
    let core = CoreProc::start_with(
        dir,
        &[
            ("AGENTSI_HOME", w.home.as_path()),
            ("PATH", Path::new(&path)),
            ("AGENTSI_CLI_BIN", Path::new("/bin/true")),
        ],
    );
    let mut c = Framed::connect(&core.socket.path);
    c.ok("core.subscribe", json!({"topics": ["threads", "data"]}));
    (core, c)
}

fn kind(reply: &Value) -> &str {
    reply["error"]["data"]["kind"].as_str().unwrap_or("none")
}

fn message(reply: &Value) -> &str {
    reply["error"]["message"].as_str().unwrap_or_default()
}

fn ids(list: &Value) -> Vec<&str> {
    let agents = list["agents"].as_array().unwrap();
    agents.iter().map(|a| a["id"].as_str().unwrap()).collect()
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

#[test]
fn the_owner_makes_edits_and_brings_back_an_agent() {
    let dir = TempDir::new();
    let w = setup(&dir);
    let (_core, mut c) = start(&dir, &w);
    let list = c.ok("agents.list", json!({"product": "alpha"}));
    assert_eq!(ids(&list), ["pm", "dev", "social", "qa", "scout"]);
    assert_eq!(list["agents"][3]["on_in"], json!([]));
    assert_eq!(list["agents"][0]["on_in"], json!(["alpha", "beta"]));
    assert_eq!(list["agents"][0]["product"], Value::Null);
    let templates = c.ok("agents.templates", json!({}));
    let names: Vec<&str> = templates["templates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["pm", "social", "dev", "qa", "scout"]);

    let made = c.ok(
        "agents.create",
        json!({"product": "alpha", "on_in": ["alpha"],
            "voice": {"local": "kokoro:am_puck"},
            "content": {"name": "Release watcher", "purpose": "Says if it is safe",
                "prompt": "You watch releases.", "triggers": [{"kind": "ci", "result": "failed"}]}}),
    );
    assert_eq!(made["id"], "release-watcher");
    assert_eq!(
        (&made["version"], &made["model"]),
        (&json!(1), &json!("sonnet"))
    );
    assert_eq!(made["access"], "read");
    assert_eq!(made["voice"]["local"], "kokoro:am_puck");
    assert_eq!(made["provider"]["name"], "Claude");
    assert_eq!(
        c.next_event("data.changed"),
        json!({"product": "alpha", "kind": "roles"})
    );
    let voices = c.ok("models.voices", json!({}));
    assert!(voices.to_string().contains("am_puck"), "{voices}");

    let content = |prompt: &str| json!({"name": "Release watcher", "prompt": prompt});
    let edit = |base: u32, prompt: &str| {
        json!({"product": "alpha", "id": "release-watcher", "base_version": base,
            "content": content(prompt)})
    };
    let two = c.ok("agents.update", edit(1, "Second."));
    assert_eq!(
        (&two["version"], &two["prompt"]),
        (&json!(2), &json!("Second."))
    );
    assert_eq!(two["voice"]["local"], "kokoro:am_puck", "the voice stays");
    let late = c.call("agents.update", edit(1, "Third."));
    assert_eq!(kind(&late), "conflict", "{late}");
    let same = c.ok("agents.update", edit(2, "Second."));
    assert_eq!(same["version"], 2);

    let me = json!({"product": "alpha", "id": "release-watcher"});
    let mut back = me.clone();
    back["version"] = json!(1);
    let three = c.ok("agents.revert", back);
    assert_eq!(three["prompt"], "You watch releases.");
    let versions = c.ok("agents.versions", me.clone());
    let notes: Vec<_> = versions["versions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| (v["version"].as_u64().unwrap(), v["note"].clone()))
        .collect();
    assert_eq!(
        notes,
        [
            (3, json!("Back to version 1")),
            (2, Value::Null),
            (1, Value::Null)
        ]
    );
    assert_eq!(versions["versions"][1]["content"]["prompt"], "Second.");

    let mut copy = me.clone();
    copy["name"] = json!("Watcher of all");
    let copy = c.ok("agents.duplicate", copy);
    assert_eq!(copy["product"], Value::Null);
    assert_eq!(
        (&copy["id"], &copy["version"]),
        (&json!("release-watcher"), &json!(1))
    );
    assert_eq!(copy["on_in"], json!([]));

    c.ok("agents.archive", me.clone());
    let list = c.ok("agents.list", json!({"product": "alpha"}));
    let last = &list["agents"][5];
    assert_eq!(last["id"], "release-watcher");
    assert_eq!(last["name"], "Watcher of all", "off, for all");
    assert_eq!(last["on_in"], json!([]));
    let gone = c.call("agents.update", edit(3, "x"));
    assert_eq!(kind(&gone), "invalid", "{gone}");
    let back = c.ok("agents.restore", me);
    assert_eq!(back["on_in"], json!(["alpha"]));
    let roster = c.ok("roles.list", json!({"product": "alpha"}));
    assert_eq!(roster["roster"][2]["id"], "release-watcher");

    let r = c.call("agents.archive", json!({"id": "pm"}));
    assert_eq!(kind(&r), "invalid", "{r}");
    let r = c.call("agents.get", json!({"product": "nope", "id": "pm"}));
    assert_eq!(kind(&r), "not_found", "{r}");
    let r = c.call(
        "agents.create",
        json!({"product": "alpha", "voice": {"local": "loud"}, "content": content("x")}),
    );
    assert_eq!(kind(&r), "invalid", "{r}");
    let on = c.ok(
        "agents.enable",
        json!({"product": "beta", "id": "qa", "on": true}),
    );
    assert_eq!(&ids(&on)[..2], ["pm", "qa"]);
    assert_eq!(read(&w.bin.join("claude-calls")), "", "nothing was paid");
}

#[test]
fn a_draft_and_a_try_are_paid_and_save_nothing() {
    let dir = TempDir::new();
    let w = setup(&dir);
    std::fs::write(
        w.bin.join("draft"),
        json!({"name": "Release Watcher", "purpose": "Safe or not", "job": "Watch it.",
            "watch": ["ci.yml"], "report_when": ["CI fails"], "format": "SAFE or not",
            "triggers": [{"kind": "ci", "result": "failed"}]})
        .to_string(),
    )
    .unwrap();
    let (_core, mut c) = start(&dir, &w);
    let r = c.ok(
        "agents.draft",
        json!({"product": "alpha", "sentence": "Tell me if a release is safe"}),
    );
    assert_eq!(r["id"], "release-watcher");
    assert_eq!(r["cost"]["cost_usd"], 0.02);
    assert_eq!(
        r["content"]["triggers"],
        json!([{"kind": "ci", "result": "failed"}])
    );
    let prompt = r["content"]["prompt"].as_str().unwrap();
    assert!(prompt.contains("# Report when\n- CI fails"), "{prompt}");
    let asked = read(&w.bin.join("claude-prompt"));
    for fact in [
        "Name: Alpha",
        "CI: ci.yml",
        "Other agent: Developer.",
        "a release is safe",
    ] {
        assert!(asked.contains(fact), "{fact}\n{asked}");
    }
    assert!(read(&w.bin.join("claude-args")).contains("--tools=\n"));

    let mut content = r["content"].clone();
    content["access"] = json!("work");
    let tried = c.ok(
        "agents.try",
        json!({"product": "alpha", "content": content, "question": "Is it safe?"}),
    );
    assert_eq!(tried["answer"], "It is safe.");
    assert_eq!(tried["cost"]["cost_usd"], 0.03);
    let args = read(&w.bin.join("claude-args"));
    assert!(args.contains("You are Release Watcher"), "{args}");
    assert!(args.contains("--tools=Read,Grep,Glob\n"), "{args}");
    assert!(!args.contains("Edit"), "{args}");

    let list = c.ok("agents.list", json!({}));
    assert_eq!(ids(&list).len(), 5, "nothing is saved");
    let made = c.ok(
        "agents.create",
        json!({"product": "alpha", "id": r["id"], "drafted": true, "content": r["content"]}),
    );
    assert_eq!(made["updated_by"], "draft");
    let r = c.call("agents.draft", json!({"product": "alpha", "sentence": " "}));
    assert_eq!(kind(&r), "invalid", "{r}");
}

/// A conversation of `alpha` with `pm`. An empty one is used again.
fn talk(c: &mut Framed) -> String {
    let r = c.ok("threads.create", json!({"product": "alpha"}));
    r["thread"]["id"].as_str().unwrap().to_string()
}

fn get(c: &mut Framed, id: &str) -> Value {
    c.ok("threads.get", json!({"thread": id}))
}

fn say(c: &mut Framed, id: &str, text: &str) {
    c.ok("threads.send", json!({"thread": id, "text": text}));
    wait_until("the answer", || get(c, id)["thread"]["state"] == "idle");
}

/// Waits for the end of the last process that wrote its number into `file`.
fn gone(what: &str, file: &Path) {
    let pid: i32 = read(file).lines().last().unwrap().parse().unwrap();
    wait_until(what, || !common::alive(pid));
}

fn codex_pm(c: &mut Framed) -> Value {
    let pm = c.ok("agents.get", json!({"id": "pm"}));
    c.ok(
        "agents.update",
        json!({"id": "pm", "base_version": pm["version"], "content": {
            "name": pm["name"], "prompt": pm["prompt"], "provider": "codex",
            "turn_tokens": 50000}}),
    )
}

#[test]
fn a_provider_that_cannot_run_says_so_and_the_other_one_never_takes_its_place() {
    let dir = TempDir::new();
    let w = setup(&dir);
    let (_core, mut c) = start(&dir, &w);
    let r = c.ok("agents.providers", json!({}));
    let of = |r: &Value, id: &str| {
        let all = r["providers"].as_array().unwrap().clone();
        all.into_iter().find(|p| p["id"] == id).unwrap()
    };
    let claude = of(&r, "claude");
    assert_eq!(claude["state"]["kind"], "ready");
    assert_eq!(claude["experimental"], false);
    let codex = of(&r, "codex");
    assert_eq!(codex["state"]["kind"], "missing");
    assert_eq!(codex["name"], "OpenAI Codex (Experimental)");
    assert_eq!(codex["experimental"], true);

    let pm = codex_pm(&mut c);
    assert_eq!(pm["provider"]["name"], "OpenAI Codex (Experimental)");
    assert_eq!(pm["state"]["kind"], "missing");
    let id = talk(&mut c);
    let calls: [(&str, Value); 4] = [
        ("threads.send", json!({"thread": id, "text": "Hi"})),
        (
            "meeting.ask",
            json!({"product": "alpha", "role": "pm", "question": "Q"}),
        ),
        (
            "meeting.start",
            json!({"product": "alpha", "question": "Q"}),
        ),
        (
            "agents.draft",
            json!({"product": "alpha", "sentence": "Watch", "provider": "codex"}),
        ),
    ];
    for (method, params) in calls {
        let r = c.call(method, params);
        assert!(message(&r).contains("not installed"), "{method}: {r}");
    }
    assert_eq!(read(&w.bin.join("claude-calls")), "", "Claude never ran");
    let view = &get(&mut c, &id)["thread"];
    assert_eq!(view["state"], "auth");
    assert!(view["message"].as_str().unwrap().contains("Codex"));

    // Too old, then signed out.
    install_codex(&w);
    let hello = |version: &str| {
        let text = json!({"id": "@ID@", "result": {"userAgent": format!("agentsi/{version} (x)"),
            "codexHome": "/home/ada/.codex"}});
        std::fs::write(w.bin.join("codex.d/initialize"), format!("{text}\n")).unwrap();
    };
    hello("0.179.0");
    let recheck = json!({"recheck": true});
    let old = of(&c.ok("agents.providers", recheck.clone()), "codex");
    assert_eq!(old["state"]["kind"], "outdated", "{old}");
    hello("0.180.0");
    let account = w.bin.join("codex.d/account_read");
    let signed_in = read(&account);
    std::fs::write(
        &account,
        "{\"id\":\"@ID@\",\"result\":{\"account\":null,\"requiresOpenaiAuth\":true}}\n",
    )
    .unwrap();
    let out = of(&c.ok("agents.providers", recheck.clone()), "codex");
    assert_eq!(out["state"]["kind"], "signed_out", "{out}");
    std::fs::write(&account, signed_in).unwrap();
    let ready = of(&c.ok("agents.providers", recheck), "codex");
    assert_eq!(ready["state"]["kind"], "ready", "{ready}");
    assert_eq!(ready["models"][0]["id"], "gpt-6");
    let list = c.ok("agents.list", json!({"product": "alpha"}));
    assert_eq!(list["agents"][0]["state"]["kind"], "ready");
}

#[test]
fn a_conversation_and_a_question_run_on_codex_with_a_token_limit() {
    let dir = TempDir::new();
    let w = setup(&dir);
    install_codex(&w);
    let (id, session) = {
        let (_core, mut c) = start(&dir, &w);
        codex_pm(&mut c);
        let r = c.ok(
            "meeting.ask",
            json!({"product": "alpha", "role": "pm", "question": "Q"}),
        );
        assert_eq!(r["answer"], "From Codex.");
        assert_eq!(r["usage"]["provider"], "codex");
        assert_eq!(r["usage"]["cost_usd"], 0.0);
        assert_eq!(r["usage"]["output_tokens"], 10);
        let id = talk(&mut c);
        say(&mut c, &id, "Hi");
        let items = get(&mut c, &id)["items"].clone();
        assert_eq!(items[1]["item"]["text"], "From Codex.");
        assert_eq!(items[2]["item"]["tokens"], 110);
        let r = c.call("threads.configure", json!({"thread": id, "model": "opus"}));
        assert!(message(&r).contains("(Experimental)"), "{r}");
        (id, cell(&w.home, "select session from thread_agents"))
    };
    assert_ne!(session, THREAD, "agentsi mcp has its own id");
    let stdin = read(&w.bin.join("codex.d/stdin"));
    let starts: Vec<Value> = stdin
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .filter(|v: &Value| v["method"] == "thread/start")
        .collect();
    assert_eq!(starts.len(), 2);
    assert_eq!(
        starts[0]["params"]["ephemeral"], true,
        "a question keeps nothing"
    );
    assert_eq!(starts[1]["params"]["ephemeral"], Value::Null);
    let files = &starts[1]["params"]["config"]["permissions"]["agentsi-session"]["filesystem"];
    assert_eq!(files["/home/ada/.codex"], "deny");
    assert_eq!(files[":workspace_roots"], "read");
    assert_eq!(
        cell(&w.home, "select provider_session from thread_agents"),
        THREAD
    );

    // A new core continues the thread. An agent that goes back to Claude starts a new one there.
    let (_core, mut c) = start(&dir, &w);
    say(&mut c, &id, "More");
    assert!(read(&w.bin.join("codex.d/stdin")).contains("\"method\":\"thread/resume\""));
    c.ok("agents.revert", json!({"id": "pm", "version": 1}));
    gone("the process of Codex ends", &w.bin.join("codex.d/pids"));
    c.ok("threads.send", json!({"thread": id, "text": "And now?"}));
    let items = get(&mut c, &id)["items"].clone();
    let note = items
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["item"]["kind"] == "info")
        .unwrap();
    let text = note["item"]["text"].as_str().unwrap();
    assert!(text.starts_with("This agent runs on Claude now."), "{text}");
    wait_until("Claude starts a new conversation", || {
        read(&w.bin.join("claude-args")).contains("--session-id")
    });
}

/// A `claude` that keeps its process, and refuses the id of a session that it had.
const CLAUDE_TALK: &str = r#"#!/bin/sh
dir="$(dirname "$0")"
if [ "$1" = auth ]; then cat "$dir/auth"; exit 0; fi
if [ "$1" = --version ]; then echo '2.1.358 (Claude Code)'; exit 0; fi
echo "$$" >> "$dir/pids"
last=
for a in "$@"; do
  if [ "$last" = --session-id ]; then
    if grep -qx -- "$a" "$dir/had" 2>/dev/null; then echo "Error: Session ID $a is already in use." >&2; exit 1; fi
    echo "$a" >> "$dir/had"
  fi
  if [ "$last" = --resume ]; then echo "$a" >> "$dir/resumed"; fi
  last="$a"
done
while IFS= read -r line; do
  echo '{"type":"assistant","message":{"content":[{"type":"text","text":"From Claude."}]}}'
  echo '{"type":"result","is_error":false,"total_cost_usd":0.03,"result":"From Claude."}'
done
"#;

#[test]
fn a_conversation_goes_to_codex_and_back_to_claude() {
    let dir = TempDir::new();
    let w = setup(&dir);
    install_codex(&w);
    program(&w.bin.join("claude"), CLAUDE_TALK);
    let (_core, mut c) = start(&dir, &w);
    let id = talk(&mut c);
    let ask = |c: &mut Framed, replies: usize| {
        say(c, &id, "Hi");
        let items = get(c, &id)["items"].clone();
        let items = items.as_array().unwrap();
        let count = |kind: &str| items.iter().filter(|i| i["item"]["kind"] == kind).count();
        assert_eq!((count("error"), count("end")), (0, replies), "{items:?}");
    };
    let (claude, codex) = (w.bin.join("pids"), w.bin.join("codex.d/pids"));
    ask(&mut c, 1);
    codex_pm(&mut c);
    gone("the process of Claude ends", &claude);
    ask(&mut c, 2);
    c.ok("agents.revert", json!({"id": "pm", "version": 1}));
    gone("the process of Codex ends", &codex);
    ask(&mut c, 3);
    let had = read(&w.bin.join("had"));
    let had: Vec<&str> = had.lines().collect();
    assert_eq!(had.len(), 2, "each session has an id of its own");
    // A change that stays on Claude goes on with the last conversation.
    let pm = c.ok("agents.get", json!({"id": "pm"}));
    c.ok("agents.revert", json!({"id": "pm", "version": 2}));
    c.ok(
        "agents.revert",
        json!({"id": "pm", "version": pm["version"]}),
    );
    gone("the process of Claude ends", &claude);
    ask(&mut c, 4);
    assert_eq!(read(&w.bin.join("resumed")).trim(), had[1]);
}

#[test]
fn a_run_that_fails_changes_the_state_of_its_provider() {
    let dir = TempDir::new();
    let w = setup(&dir);
    install_codex(&w);
    let (_core, mut c) = start(&dir, &w);
    codex_pm(&mut c);
    c.ok("agents.providers", json!({}));
    let account = w.bin.join("codex.d/account_read");
    std::fs::write(
        &account,
        "{\"id\":\"@ID@\",\"result\":{\"account\":null,\"requiresOpenaiAuth\":true}}\n",
    )
    .unwrap();
    let ask = json!({"product": "alpha", "role": "pm", "question": "Q"});
    assert!(c.call("meeting.ask", ask).get("error").is_some());
    let pm = c.ok("agents.get", json!({"id": "pm"}));
    assert_eq!(pm["state"]["kind"], "signed_out", "{pm}");
}
