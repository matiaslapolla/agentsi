//! The modes, the permission requests and the work copies of conversations, on a real core with
//! a fake `claude` that asks as the real one does. No test runs the real `claude`.

mod common;

use common::framed::Framed;
use common::{CoreProc, TempDir, cell, wait_within};
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// A fake `claude`. `run <command>` asks for a command and runs it after a yes. `out <command>`
/// asks to run it outside the sandbox. `write <file>` asks for a new file. `die` asks and stops.
/// Every start writes its folder and its arguments. A call of a meeting waits for `hold` to go.
const FAKE: &str = r#"#!/bin/sh
dir="$(dirname "$0")"
if [ "$1" = auth ]; then echo '{"loggedIn": true}'; exit 0; fi
if [ "$1" = --version ]; then echo '2.1.358 (Claude Code)'; exit 0; fi
n=1; while ! mkdir "$dir/run-$n" 2>/dev/null; do n=$((n + 1)); done
printf '%s\n' "$@" > "$dir/run-$n/args"
pwd > "$dir/run-$n/cwd"
case " $* " in *" --json-schema "*)
  prompt="$(cat)"
  touch "$dir/run-$n/meeting"
  while [ -e "$dir/hold" ]; do sleep 0.02; done
  source='"sources":[{"type":"path","ref":"a.txt"}]'
  case "$prompt" in
  *"You are the "*" of"*) out='{"answer":"My view.","priorities":[{"title":"T","why":"W",'$source'}],"concerns":[],"memory_notes":[]}';;
  *) out='{"summary":"All agree.","priorities":[{"title":"T","why":"W","owner_role":"dev",'$source'}],"disagreements":[],"decisions":[{"text":"Do it","why":"W","action":"Do it","agent":"dev","priorities":[],'$source'}]}';;
  esac
  printf '{"type":"result","subtype":"success","total_cost_usd":0.125,"duration_ms":10,"structured_output":%s}\n' "$out"
  exit 0;;
esac
echo '{"type":"system","subtype":"init","session_id":"s","model":"claude-fake-1"}'
say() { echo "{\"type\":\"assistant\",\"message\":{\"content\":[{\"type\":\"text\",\"text\":\"$1\"}]}}"; }
end() { echo '{"type":"result","is_error":false,"total_cost_usd":0.01,"duration_ms":5}'; }
q=0
ask() {
  q=$((q + 1))
  echo "{\"type\":\"control_request\",\"request_id\":\"q$q\",\"request\":{\"subtype\":\"can_use_tool\",\"tool_name\":\"$1\",\"input\":$2,\"tool_use_id\":\"t$q\"}}"
}
while IFS= read -r line; do
  # The words of the owner are the last line. The text before them can have quotes.
  text="$(printf '%s' "$line" | sed -n 's/.*\\n\([^"\\]*\)".*/\1/p')"
  [ -n "$text" ] || text="$(printf '%s' "$line" | sed -n 's/.*"content":"\([^"]*\)".*/\1/p')"
  arg="${text#* }"
  case "$text" in
    run*) ask Bash "{\"command\":\"$arg\",\"description\":\"I need it\"}";;
    out*) ask Bash "{\"command\":\"$arg\",\"dangerouslyDisableSandbox\":true}";;
    write*) ask Write "{\"file_path\":\"$arg\",\"content\":\"new\"}";;
    die*) ask Bash "{\"command\":\"make\"}"; sleep 0.3; exit 3;;
    *) say "Hello"; end; continue;;
  esac
  IFS= read -r answer || exit 0
  case "$answer" in
    *'"interrupt"'*) echo '{"type":"result","is_error":true,"terminal_reason":"aborted_tools","duration_ms":5}'; continue;;
    *'"behavior":"allow"'*)
      case "$text" in
        write*) printf 'new' > "$arg";;
        *) sh -c "$arg";;
      esac
      say "Done";;
    *) printf '%s\n' "$answer" >> "$dir/denied"; say "Not done";;
  esac
  end
done
"#;

struct World {
    dir: TempDir,
    home: PathBuf,
    repo: PathBuf,
    bin: PathBuf,
}

fn git(repo: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(repo)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn program(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

impl World {
    /// `None` where no sandbox can start: then no mode that works can run.
    fn new() -> Option<World> {
        if !agentsi_agency::sandbox::works() {
            assert!(std::env::var_os("CI").is_none(), "CI has bubblewrap");
            eprintln!("skipped: bubblewrap cannot start a sandbox here");
            return None;
        }
        let dir = TempDir::new();
        let (home, repo, bin) = (dir.0.join("root"), dir.0.join("repo"), dir.0.join("bin"));
        for d in [&home, &repo, &bin, &dir.0.join("user")] {
            std::fs::create_dir_all(d).unwrap();
        }
        git(&repo, &["init", "-q", "-b", "main"]);
        for (k, v) in [
            ("user.name", "Ada"),
            ("user.email", "ada@example.invalid"),
            ("commit.gpgsign", "false"),
        ] {
            git(&repo, &["config", k, v]);
        }
        std::fs::write(repo.join("a.txt"), "one\n").unwrap();
        std::fs::write(repo.join("package.json"), r#"{"dependencies": {"a": "1"}}"#).unwrap();
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-qm", "start"]);
        let registry = json!({"owner": {"name": "Ada", "language": "English"}, "products": [
            {"id": "alpha", "name": "Alpha", "paths": [repo], "status": "active", "roles": ["pm", "dev"]},
            {"id": "beta", "name": "Beta", "paths": [repo], "status": "active", "roles": ["pm"]},
            {"id": "plain", "name": "Plain", "paths": [bin], "status": "active", "roles": ["pm"]}]});
        std::fs::write(home.join("agentsi.config.json"), registry.to_string()).unwrap();
        program(&bin.join("claude"), FAKE);
        program(&bin.join("socat"), "#!/bin/sh\n");
        Some(World {
            dir,
            home,
            repo,
            bin,
        })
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
        c.ok("core.subscribe", json!({"topics": ["threads", "activity"]}));
        (core, c)
    }

    fn run(&self, n: u32, name: &str) -> String {
        std::fs::read_to_string(self.bin.join(format!("run-{n}/{name}")))
            .unwrap()
            .trim()
            .to_string()
    }

    /// The starts for a meeting so far, each with its arguments and its folder.
    fn meeting_runs(&self) -> Vec<(String, String)> {
        (1..)
            .take_while(|n| self.bin.join(format!("run-{n}")).exists())
            .filter(|n| self.bin.join(format!("run-{n}/meeting")).exists())
            .map(|n| (self.run(n, "args"), self.run(n, "cwd")))
            .collect()
    }

    /// With a brief, the first meeting of the project starts at once.
    fn brief(&self) {
        agentsi_store::db::open_writer(&self.home.join("agentsi.db"))
            .unwrap()
            .execute_batch(
                r#"insert into briefs values ('alpha', '{"product": {"what": "A thing"},
                   "objectives": [], "north_stars": [], "roles": {}}')"#,
            )
            .unwrap();
    }

    /// All that the owner has in the project.
    fn state(&self) -> (String, String, String) {
        (
            git(&self.repo, &["status", "--porcelain"]),
            git(&self.repo, &["rev-parse", "main"]),
            std::fs::read_to_string(self.repo.join("a.txt")).unwrap(),
        )
    }
}

fn thread(c: &mut Framed, product: &str, mode: &str) -> String {
    let r = c.ok("threads.create", json!({"product": product}));
    let id = r["thread"]["id"].as_str().unwrap().to_string();
    c.ok("threads.mode", json!({"thread": id, "mode": mode}));
    id
}

fn send(c: &mut Framed, id: &str, text: &str) {
    c.ok("threads.send", json!({"thread": id, "text": text}));
}

fn view(c: &mut Framed, id: &str) -> Value {
    c.ok("threads.get", json!({"thread": id, "limit": 1}))["thread"].clone()
}

fn until(c: &mut Framed, id: &str, want: &str) {
    wait_within(&format!("{id} is {want}"), Duration::from_secs(15), || {
        view(c, id)["state"] == want
    });
}

fn waiting(c: &mut Framed) -> Vec<Value> {
    let r = c.ok("threads.permissions", json!({}));
    r["permissions"].as_array().unwrap().clone()
}

/// Sends a message, and gives the request that it makes.
fn asks(c: &mut Framed, id: &str, text: &str) -> Value {
    send(c, id, text);
    let mut found = None;
    wait_within(
        &format!("a request for {text}"),
        Duration::from_secs(15),
        || {
            found = waiting(c).into_iter().find(|p| p["thread"] == id);
            found.is_some()
        },
    );
    found.unwrap()
}

fn answer(c: &mut Framed, p: &Value, answer: &str) -> Value {
    c.call(
        "threads.permission_answer",
        json!({"id": p["id"], "answer": answer}),
    )
}

fn kind(reply: &Value) -> &str {
    reply["error"]["data"]["kind"].as_str().unwrap_or("none")
}

/// The requests as the conversation shows them: the title and the state.
fn items(c: &mut Framed, id: &str) -> Vec<(String, String)> {
    let r = c.ok("threads.get", json!({"thread": id}));
    r["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["item"]["kind"] == "permission")
        .map(|i| {
            let p = &i["item"]["permission"];
            let text = |k: &str| p[k].as_str().unwrap().to_string();
            (text("detail"), text("state"))
        })
        .collect()
}

fn copy_of(c: &mut Framed, id: &str) -> PathBuf {
    PathBuf::from(view(c, id)["work"]["path"].as_str().unwrap())
}

#[test]
fn a_conversation_reads_by_default_and_ask_works_in_a_copy() {
    let Some(w) = World::new() else { return };
    let (_core, mut c) = w.start(&[("AGENTSI_ACTIVITY_LINE_MS", "1")]);
    let r = c.ok("threads.create", json!({"product": "alpha"}));
    let id = r["thread"]["id"].as_str().unwrap().to_string();
    assert_eq!(
        r["thread"]["mode"],
        json!({"now": "read", "can": ["read", "ask", "auto_edit"], "why": null})
    );
    send(&mut c, &id, "hi");
    until(&mut c, &id, "idle");
    assert_eq!(w.run(1, "cwd"), w.repo.to_string_lossy());
    assert!(w.run(1, "args").contains("dontAsk"));
    assert_eq!(view(&mut c, &id)["work"], Value::Null);

    std::fs::write(w.repo.join("open.txt"), "x").unwrap();
    let r = c.ok("threads.mode", json!({"thread": id, "mode": "ask"}));
    assert_eq!(r["folder"]["uncommitted"], 1);
    assert_eq!(r["folder"]["branch"], "main");
    assert!(
        r["folder"]["message"]
            .as_str()
            .unwrap()
            .starts_with("1 file ")
    );
    let missing = &r["folder"]["missing_lockfiles"][0];
    assert_eq!(missing["lockfile"], "package-lock.json");
    assert_eq!(missing["command"], "npm install --package-lock-only");
    let before = w.state();
    let p = asks(&mut c, &id, "run make-docs");
    let copy = copy_of(&mut c, &id);
    assert_eq!(Path::new(&w.run(2, "cwd")), copy.canonicalize().unwrap());
    assert!(copy.starts_with(w.dir.0.join("agentsi/xdg-state/agentsi/worktrees/alpha")));
    let args = w.run(2, "args");
    assert!(
        args.contains("--resume\n") && args.contains("stdio"),
        "the session goes on"
    );
    assert_eq!(p["kind"], "command");
    assert_eq!(p["detail"], "make-docs");
    assert_eq!(p["title"], "Run a command in the work copy");
    assert_eq!(p["reason"], "I need it");
    assert_eq!(p["not_in_copy"], 1);
    assert_eq!(p["agent_name"], view(&mut c, &id)["agent"]["name"]);
    assert_eq!(view(&mut c, &id)["permissions"], 1);
    wait_within("the line of the project", Duration::from_secs(5), || {
        let lines = c.ok("activity.lines", json!({}));
        lines.to_string().contains("1 agent needs you")
    });
    let r = answer(&mut c, &p, "deny");
    assert_eq!(r["result"]["permission"]["state"], "denied");
    until(&mut c, &id, "idle");
    assert!(
        std::fs::read_to_string(w.bin.join("denied"))
            .unwrap()
            .contains("The owner said no")
    );
    assert_eq!(view(&mut c, &id)["permissions"], 0);
    assert_eq!(w.state(), before);
}

#[test]
fn allow_in_this_chat_covers_the_same_command_of_the_same_chat_only() {
    let Some(w) = World::new() else { return };
    let (_core, mut c) = w.start(&[]);
    let id = thread(&mut c, "alpha", "auto_edit");
    let p = asks(&mut c, &id, "run touch made");
    assert!(p["in_chat"].as_str().unwrap().ends_with(": touch made"));
    let r = answer(&mut c, &p, "allow_in_chat");
    assert_eq!(r["result"]["permission"]["state"], "allowed_in_chat");
    until(&mut c, &id, "idle");
    let copy = copy_of(&mut c, &id);
    assert!(copy.join("made").exists() && !w.repo.join("made").exists());

    // The same one runs with no question, also in a new process.
    std::fs::remove_file(copy.join("made")).unwrap();
    send(&mut c, &id, "run touch made");
    until(&mut c, &id, "idle");
    assert!(copy.join("made").exists());
    c.ok("threads.configure", json!({"thread": id, "model": "opus"}));
    std::fs::remove_file(copy.join("made")).unwrap();
    send(&mut c, &id, "run touch made");
    until(&mut c, &id, "idle");
    assert!(copy.join("made").exists() && w.bin.join("run-2").exists());
    assert_eq!(waiting(&mut c), [] as [Value; 0]);

    for near in [
        "run touch made other",
        "run touch ./made",
        "run touch made; touch evil",
        "run touch made && git push",
        "out touch made",
    ] {
        let p = asks(&mut c, &id, near);
        answer(&mut c, &p, "deny");
        until(&mut c, &id, "idle");
    }
    // Outside the sandbox there is no yes for the chat.
    let p = asks(&mut c, &id, "out touch made");
    assert_eq!(p["in_chat"], Value::Null);
    assert!(
        p["warnings"][0]
            .as_str()
            .unwrap()
            .contains("outside the sandbox")
    );
    assert_eq!(kind(&answer(&mut c, &p, "allow_in_chat")), "conflict");
    assert_eq!(waiting(&mut c).len(), 1, "it still waits");
    answer(&mut c, &p, "deny");
    until(&mut c, &id, "idle");

    let other = thread(&mut c, "alpha", "ask");
    let p = asks(&mut c, &other, "run touch made");
    answer(&mut c, &p, "deny");
    until(&mut c, &other, "idle");

    let list = c.ok("threads.allowed", json!({"thread": id}));
    assert_eq!(list["allowed"].as_array().unwrap().len(), 1);
    let gone = json!({"thread": id, "id": list["allowed"][0]["id"]});
    c.ok("threads.allowed_remove", gone.clone());
    assert_eq!(kind(&c.call("threads.allowed_remove", gone)), "not_found");
    let p = asks(&mut c, &id, "run touch made");
    answer(&mut c, &p, "deny");
}

#[test]
fn a_push_a_merge_and_a_delete_ask_in_each_mode() {
    let Some(w) = World::new() else { return };
    let (_core, mut c) = w.start(&[]);
    for mode in ["ask", "auto_edit"] {
        let r = c.ok(
            "threads.create",
            json!({"product": "alpha", "agent": if mode == "ask" { "dev" } else { "pm" }}),
        );
        let id = r["thread"]["id"].as_str().unwrap().to_string();
        c.ok("threads.mode", json!({"thread": id, "mode": mode}));
        for command in [
            "run git push",
            "run git merge main",
            "run rm a.txt",
            "run git branch -D x",
        ] {
            for _ in 0..2 {
                let p = asks(&mut c, &id, command);
                assert_eq!(p["in_chat"], Value::Null, "{command}");
                assert_eq!(p["warnings"].as_array().unwrap().len(), 1);
                assert_eq!(kind(&answer(&mut c, &p, "allow_in_chat")), "conflict");
                answer(&mut c, &p, "deny");
                until(&mut c, &id, "idle");
            }
        }
    }
}

#[test]
fn auto_edit_changes_a_file_and_asks_for_the_rest() {
    let Some(w) = World::new() else { return };
    let (_core, mut c) = w.start(&[]);
    let id = thread(&mut c, "alpha", "auto_edit");
    let before = w.state();
    send(&mut c, &id, "write new.txt");
    until(&mut c, &id, "idle");
    let copy = copy_of(&mut c, &id);
    assert!(copy.join("new.txt").exists());
    assert_eq!(waiting(&mut c), [] as [Value; 0]);
    // A file outside the copy gets a no at once, and one that programs obey asks.
    let outside = w.dir.0.join("outside.txt");
    send(&mut c, &id, &format!("write {}", outside.display()));
    until(&mut c, &id, "idle");
    assert!(!outside.exists());
    let p = asks(&mut c, &id, "write CLAUDE.md");
    assert_eq!(
        (p["kind"].as_str(), &p["in_chat"]),
        (Some("edit"), &Value::Null)
    );
    assert!(p["detail"].as_str().unwrap().contains("+new"));
    // The stricter mode counts at once: the request that waits gets a no.
    let r = c.ok("threads.mode", json!({"thread": id, "mode": "read"}));
    assert_eq!(
        (&r["folder"], &r["thread"]["permissions"]),
        (&Value::Null, &json!(0))
    );
    until(&mut c, &id, "idle");
    assert!(!copy.join("CLAUDE.md").exists());
    assert_eq!(kind(&answer(&mut c, &p, "allow")), "conflict");
    assert_eq!(items(&mut c, &id).last().unwrap().1, "denied");
    assert_eq!(w.state(), before);
}

#[test]
fn a_request_survives_the_window_and_ends_with_its_program() {
    let Some(w) = World::new() else { return };
    let (core, mut c) = w.start(&[]);
    let a = thread(&mut c, "alpha", "ask");
    let b = thread(&mut c, "beta", "ask");
    let p = asks(&mut c, &a, "run make");
    asks(&mut c, &b, "run make");
    drop(c);
    let mut c = Framed::connect(&core.socket.path);
    let all = waiting(&mut c);
    assert_eq!(all.len(), 2, "of all projects");
    assert_eq!(all[0]["id"], p["id"], "the oldest first");
    let one = c.ok("threads.permissions", json!({"product": "beta"}));
    assert_eq!(one["permissions"][0]["thread"], b.as_str());

    // A stop of the owner ends the request, and it is no yes.
    c.ok("threads.stop", json!({"thread": a}));
    until(&mut c, &a, "idle");
    let r = answer(&mut c, &p, "allow");
    assert_eq!(kind(&r), "conflict");
    assert_eq!(items(&mut c, &a), [("make".into(), "ended".into())]);

    // So does the end of the program.
    let p = asks(&mut c, &a, "die now");
    until(&mut c, &a, "failed");
    assert_eq!(kind(&answer(&mut c, &p, "allow")), "conflict");
    assert_eq!(waiting(&mut c).len(), 1);

    // And a new core.
    drop(c);
    drop(core);
    let (_core, mut c) = w.start(&[]);
    assert_eq!(waiting(&mut c), [] as [Value; 0]);
    assert_eq!(items(&mut c, &b), [("make".into(), "ended".into())]);
    let r = c.ok("threads.get", json!({"thread": b}));
    let ended = r["items"]
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .find(|i| i["item"]["kind"] == "permission");
    let why = ended.unwrap()["item"]["permission"]["ended"]
        .as_str()
        .unwrap();
    assert!(why.ends_with("nothing was done."), "{why}");
    let p = asks(&mut c, &b, "run make");
    assert_eq!(p["state"], "waiting");
}

#[test]
fn a_request_waits_longer_than_an_answer_may_run() {
    let Some(w) = World::new() else { return };
    let (_core, mut c) = w.start(&[("AGENTSI_DESK_REPLY_SECS", "1")]);
    let id = thread(&mut c, "alpha", "ask");
    let p = asks(&mut c, &id, "run touch made");
    std::thread::sleep(Duration::from_millis(2500));
    assert_eq!(
        waiting(&mut c).len(),
        1,
        "no answer never means yes, and never a stop"
    );
    assert!(!copy_of(&mut c, &id).join("made").exists());
    answer(&mut c, &p, "allow");
    until(&mut c, &id, "idle");
    assert!(copy_of(&mut c, &id).join("made").exists());
}

#[test]
fn an_agent_that_only_reads_stops_a_wider_mode() {
    let Some(w) = World::new() else { return };
    let (_core, mut c) = w.start(&[]);
    let id = thread(&mut c, "alpha", "auto_edit");
    let p = asks(&mut c, &id, "run make");
    // The agent loses its permission during the run.
    let agent = c.ok("agents.get", json!({"id": "pm"}));
    c.ok(
        "agents.update",
        json!({"id": "pm", "base_version": agent["version"], "content":
            {"name": agent["name"], "prompt": agent["prompt"], "access": "read"}}),
    );
    let v = view(&mut c, &id);
    assert_eq!(
        (&v["mode"]["now"], &v["mode"]["can"]),
        (&json!("read"), &json!(["read"]))
    );
    assert!(v["mode"]["why"].as_str().unwrap().contains("only reads"));
    assert_eq!(kind(&answer(&mut c, &p, "allow")), "conflict");
    answer(&mut c, &p, "deny");
    until(&mut c, &id, "idle");
    let r = c.call("threads.mode", json!({"thread": id, "mode": "ask"}));
    assert_eq!(kind(&r), "conflict");
    // A folder with no repo has no copy.
    let r = c.ok("threads.create", json!({"product": "plain"}));
    let plain = r["thread"]["id"].as_str().unwrap().to_string();
    let r = c.call("work.check", json!({"product": "plain"}));
    assert!(
        r["result"]["problem"]
            .as_str()
            .unwrap()
            .contains("no git repository")
    );
    let r = c.call("threads.mode", json!({"thread": plain, "mode": "ask"}));
    assert!(r["error"].is_object(), "{r}");
}

#[test]
fn the_owner_sees_applies_and_discards_the_changes() {
    let Some(w) = World::new() else { return };
    let (_core, mut c) = w.start(&[]);
    let id = thread(&mut c, "alpha", "auto_edit");
    let none = c.ok("threads.changes", json!({"thread": id}));
    assert_eq!(
        (&none["work"], &none["version"]),
        (&Value::Null, &json!(""))
    );
    send(&mut c, &id, "write new.txt");
    until(&mut c, &id, "idle");
    let r = c.ok("threads.changes", json!({"thread": id}));
    assert_eq!(r["files"][0]["path"], "new.txt");
    assert_eq!(r["into"], "main");
    assert!(r["diff"].as_str().unwrap().contains("+new"));
    let apply = |version: &Value| json!({"thread": id, "version": version, "into": "main"});
    assert_eq!(
        kind(&c.call("threads.apply", apply(&json!("old")))),
        "conflict"
    );

    std::fs::write(w.repo.join("new.txt"), "of the owner").unwrap();
    let before = w.state();
    let blocked = c.ok("threads.apply", apply(&r["version"]));
    assert_eq!(
        blocked,
        json!({"result": "not_committed", "files": ["new.txt"]})
    );
    assert_eq!(w.state(), before);
    git(&w.repo, &["add", "-A"]);
    git(&w.repo, &["commit", "-qm", "owner"]);
    let before = w.state();
    let conflict = c.ok("threads.apply", apply(&r["version"]));
    assert_eq!(
        conflict,
        json!({"result": "conflict", "files": ["new.txt"]})
    );
    assert_eq!(w.state(), before);
    git(&w.repo, &["rm", "-q", "new.txt"]);
    git(&w.repo, &["commit", "-qm", "owner takes it back"]);
    let done = c.ok("threads.apply", apply(&r["version"]));
    assert_eq!(done["result"], "applied");
    assert_eq!(
        std::fs::read_to_string(w.repo.join("new.txt")).unwrap(),
        "new"
    );
    assert_eq!(
        git(&w.repo, &["rev-parse", "main"]),
        done["commit"].as_str().unwrap()
    );
    let r = c.ok("threads.changes", json!({"thread": id}));
    assert_eq!(r["files"], json!([]));

    // The conversation goes on in the same copy.
    send(&mut c, &id, "write more.txt");
    until(&mut c, &id, "idle");
    let copy = copy_of(&mut c, &id);
    let r = c.ok("threads.changes", json!({"thread": id}));
    assert_eq!(r["files"].as_array().unwrap().len(), 1);
    let before = w.state();
    let bad = c.call("threads.discard", json!({"thread": id, "version": "old"}));
    assert_eq!(kind(&bad), "conflict");
    assert!(copy.exists());
    let r = c.ok(
        "threads.discard",
        json!({"thread": id, "version": r["version"]}),
    );
    assert_eq!(r["thread"]["work"], Value::Null);
    assert!(!copy.exists());
    assert_eq!(w.state(), before);
    assert_eq!(git(&w.repo, &["branch", "--list", "agentsi/*"]), "");
    send(&mut c, &id, "write again.txt");
    until(&mut c, &id, "idle");
    assert!(copy_of(&mut c, &id).join("again.txt").exists());
}

#[test]
fn no_change_is_lost_with_an_archive_or_a_delete() {
    let Some(w) = World::new() else { return };
    let (_core, mut c) = w.start(&[]);
    let id = thread(&mut c, "alpha", "auto_edit");
    send(&mut c, &id, "hi");
    until(&mut c, &id, "idle");
    let copy = copy_of(&mut c, &id);
    let r = c.ok("threads.archive", json!({"thread": id}));
    assert_eq!(r["work"], json!({"result": "removed"}));
    assert!(!copy.exists() && r["thread"]["work"].is_null());

    c.ok("threads.restore", json!({"thread": id}));
    send(&mut c, &id, "write new.txt");
    until(&mut c, &id, "idle");
    let copy = copy_of(&mut c, &id);
    let r = c.ok("threads.archive", json!({"thread": id}));
    assert_eq!(r["work"]["result"], "kept");
    assert!(
        r["work"]["message"]
            .as_str()
            .unwrap()
            .contains("changes in 1 file")
    );
    assert!(copy.join("new.txt").exists());
    let r = c.call("threads.delete", json!({"thread": id}));
    assert_eq!(kind(&r), "conflict", "{r}");
    assert!(r["error"]["message"].as_str().unwrap().contains("1 file"));
    assert!(copy.join("new.txt").exists());
    let version = c.ok("threads.changes", json!({"thread": id}))["version"].clone();
    let bad = c.call("threads.delete", json!({"thread": id, "discard": "old"}));
    assert_eq!(kind(&bad), "conflict");
    assert!(copy.join("new.txt").exists());
    let r = c.ok("threads.delete", json!({"thread": id, "discard": version}));
    assert_eq!(r["work"], json!({"result": "removed"}));
    assert!(!copy.exists());
    assert_eq!(git(&w.repo, &["worktree", "list"]).lines().count(), 1);

    // Git cannot read a repo with no commit, and that does not hold the conversation back.
    let id = thread(&mut c, "alpha", "auto_edit");
    send(&mut c, &id, "write new.txt");
    until(&mut c, &id, "idle");
    let copy = copy_of(&mut c, &id);
    let branch = view(&mut c, &id)["work"]["branch"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(branch.starts_with("agentsi/write-new-txt-"), "{branch}");
    std::fs::create_dir(copy.join("sub")).unwrap();
    git(&copy.join("sub"), &["init", "-q"]);
    let r = c.ok("threads.delete", json!({"thread": id}));
    assert_eq!(r["work"]["result"], "kept", "{r}");
    assert!(copy.join("new.txt").exists());

    // A copy that nobody can look at stays, and the answer says so.
    let id = thread(&mut c, "alpha", "auto_edit");
    send(&mut c, &id, "write new.txt");
    until(&mut c, &id, "idle");
    let copy = copy_of(&mut c, &id);
    std::fs::rename(&w.repo, w.dir.0.join("moved")).unwrap();
    let r = c.ok("threads.delete", json!({"thread": id}));
    assert_eq!(r["work"]["result"], "kept", "{r}");
    assert!(copy.join("new.txt").exists());
}

/// The states of the meetings of a conversation.
fn meetings(c: &mut Framed, id: &str) -> Vec<String> {
    let r = c.ok("threads.get", json!({"thread": id}));
    let items = r["items"].as_array().unwrap().iter();
    items
        .filter(|i| i["item"]["kind"] == "meeting")
        .map(|i| i["item"]["run"]["state"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn a_meeting_only_reads_in_each_mode_and_makes_no_work_copy() {
    let Some(w) = World::new() else { return };
    w.brief();
    let (_core, mut c) = w.start(&[]);
    let before = w.state();
    for mode in ["read", "ask", "auto_edit"] {
        let id = thread(&mut c, "alpha", mode);
        send(&mut c, &id, "@all What now?");
        until(&mut c, &id, "idle");
        assert_eq!(meetings(&mut c, &id), ["done"], "{mode}");
        assert_eq!(view(&mut c, &id)["work"], Value::Null, "{mode}");
        assert_eq!(view(&mut c, &id)["mode"]["now"], mode);
    }
    assert_eq!(git(&w.repo, &["worktree", "list"]).lines().count(), 1);

    // With a copy that has changes, the agents still read the project folder.
    let id = thread(&mut c, "alpha", "auto_edit");
    send(&mut c, &id, "write new.txt");
    until(&mut c, &id, "idle");
    let copy = copy_of(&mut c, &id);
    send(&mut c, &id, "@all What now?");
    until(&mut c, &id, "idle");
    assert_eq!(meetings(&mut c, &id), ["done"]);
    assert_eq!(copy_of(&mut c, &id), copy);
    send(&mut c, &id, "write more.txt");
    until(&mut c, &id, "idle");
    assert!(copy.join("new.txt").exists() && copy.join("more.txt").exists());

    let runs = w.meeting_runs();
    assert_eq!(runs.len(), 4 * 3, "two agents and the card, each time");
    for (args, cwd) in runs {
        assert_eq!(Path::new(&cwd), w.repo.canonicalize().unwrap());
        let tools = args.lines().find(|a| a.starts_with("--tools=")).unwrap();
        for tool in ["Bash", "Edit", "Write"] {
            assert!(!tools.contains(tool), "{tools}");
        }
        assert!(args.contains("--permission-mode\ndontAsk"), "{args}");
        assert!(!args.contains("--permission-prompt-tool"), "{args}");
    }
    assert_eq!(waiting(&mut c), [] as [Value; 0]);
    assert_eq!(w.state(), before);
}

#[test]
fn a_stop_and_a_delete_reach_a_meeting_and_a_request_that_waits() {
    let Some(w) = World::new() else { return };
    w.brief();
    let (_core, mut c) = w.start(&[]);
    std::fs::write(w.bin.join("hold"), "").unwrap();
    let hold = |n: usize| {
        wait_within("the agents work", Duration::from_secs(15), || {
            w.meeting_runs().len() == n
        });
    };
    let queued = |c: &mut Framed, id: &str| {
        let r = c.ok("threads.get", json!({"thread": id}));
        r["queue"].as_array().unwrap().len()
    };

    // During a request, `@all` waits. The stop ends the request and starts no meeting.
    let id = thread(&mut c, "alpha", "ask");
    let p = asks(&mut c, &id, "run make");
    send(&mut c, &id, "@all What now?");
    assert_eq!(queued(&mut c, &id), 1);
    c.ok("threads.stop", json!({"thread": id}));
    until(&mut c, &id, "idle");
    assert_eq!(items(&mut c, &id), [("make".into(), "ended".into())]);
    assert_eq!(kind(&answer(&mut c, &p, "allow")), "conflict");
    assert_eq!((queued(&mut c, &id), w.meeting_runs().len()), (1, 0));

    // The stop of the meeting that then runs.
    c.ok("threads.queue_run", json!({"thread": id}));
    hold(2);
    c.ok("threads.stop", json!({"thread": id}));
    until(&mut c, &id, "idle");
    assert_eq!(meetings(&mut c, &id), ["stopped"]);

    // A delete that is refused ends the meeting too, and the conversation goes on.
    let work = thread(&mut c, "alpha", "auto_edit");
    send(&mut c, &work, "write new.txt");
    until(&mut c, &work, "idle");
    send(&mut c, &work, "@all What now?");
    hold(4);
    let r = c.call("threads.delete", json!({"thread": work, "discard": "old"}));
    assert_eq!(kind(&r), "conflict", "{r}");
    until(&mut c, &work, "idle");
    assert_eq!(meetings(&mut c, &work), ["stopped"]);
    send(&mut c, &work, "write more.txt");
    until(&mut c, &work, "idle");
    let version = c.ok("threads.changes", json!({"thread": work}))["version"].clone();
    c.ok(
        "threads.delete",
        json!({"thread": work, "discard": version}),
    );

    // A delete with a request, and an `@all` behind it. Then a delete during a meeting.
    asks(&mut c, &id, "run make");
    send(&mut c, &id, "@all And then?");
    c.ok("threads.delete", json!({"thread": id}));
    assert_eq!(waiting(&mut c), [] as [Value; 0]);
    let id = thread(&mut c, "alpha", "ask");
    send(&mut c, &id, "@all What now?");
    hold(6);
    c.ok("threads.delete", json!({"thread": id}));
    std::fs::remove_file(w.bin.join("hold")).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(w.meeting_runs().len(), 6, "nothing went on");
    for table in [
        "threads",
        "thread_items",
        "thread_queue",
        "thread_permissions",
        "thread_work",
        "minutes",
    ] {
        let n = cell(&w.home, &format!("select count(*) || '' from {table}"));
        assert_eq!(n, "0", "{table}");
    }
    assert_eq!(git(&w.repo, &["worktree", "list"]).lines().count(), 1);
}

#[test]
fn the_local_sessions_of_a_project_open_as_a_copy() {
    let Some(w) = World::new() else { return };
    let (_core, mut c) = w.start(&[]);
    let user = w.dir.0.join("user");
    let slug: String = w
        .repo
        .to_string_lossy()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let folder = user.join(".claude/projects").join(slug);
    std::fs::create_dir_all(&folder).unwrap();
    let id = "1b4e28ba-2fa1-41d2-883f-0016d3cca427";
    let line = json!({"type": "user", "cwd": w.repo, "entrypoint": "cli",
        "message": {"role": "user", "content": "Fix the retry rule"}});
    let file = folder.join(format!("{id}.jsonl"));
    std::fs::write(&file, format!("{line}\n")).unwrap();
    let r = c.ok("sessions.list", json!({"product": "alpha"}));
    let s = &r["sessions"][0];
    assert_eq!(
        (s["id"].as_str(), s["title"].as_str()),
        (Some(id), Some("Fix the retry rule"))
    );
    assert_eq!(s["provider"]["name"], "Claude");
    assert_eq!((&r["next"], &r["problems"]), (&Value::Null, &json!([])));
    let resume = |more: Value| {
        let mut p = json!({"product": "alpha", "provider": "claude", "id": id});
        for (k, v) in more.as_object().unwrap() {
            p[k] = v.clone();
        }
        p
    };
    let t = c.ok("sessions.resume", resume(json!({})));
    let argv: Vec<&str> = t["argv"].as_array().unwrap()[1..]
        .iter()
        .map(|a| a.as_str().unwrap())
        .collect();
    assert_eq!(argv, ["--resume", id, "--fork-session"]);
    assert_eq!(
        (t["cwd"].as_str(), t["product"].as_str()),
        (w.repo.to_str(), Some("alpha"))
    );
    let t = c.ok("sessions.resume", resume(json!({"same": true})));
    assert_eq!(t["argv"].as_array().unwrap().len(), 3);
    for bad in [
        json!({"id": "--help"}),
        json!({"provider": "codex"}),
        json!({"product": "none"}),
    ] {
        assert_eq!(kind(&c.call("sessions.resume", resume(bad))), "not_found");
    }
    assert_eq!(std::fs::read_to_string(&file).unwrap(), format!("{line}\n"));
}
