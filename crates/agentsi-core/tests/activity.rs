//! The activity record on a real core: commits from the git watcher, across a restart; the
//! `activity.*` methods and events; the line of a project; the checks through a fake `gh`;
//! and a core at rest that wakes for nothing.

mod common;

use common::framed::Framed;
use common::{CoreProc, TempDir, wait_within};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(30);
/// The gap between two lines, and between two reads of a running check.
const LINE_MS: u64 = 1500;
const GH_MS: u64 = 300;

const GH: &str = r#"#!/bin/sh
dir=$(dirname "$0")/../gh
mode=$(cat "$dir/mode")
# The line comes after the mode is read, so a test can change the mode once it sees it.
echo "$1 $2" >> "$dir/calls"
case "$mode" in
  nologin) echo "To get started with GitHub CLI, please run:  gh auth login" >&2; exit 4 ;;
  offline) echo "error connecting to api.github.com" >&2; exit 1 ;;
  slow) exec sleep 8 ;;
esac
if [ "$1" = run ]; then cat "$dir/runs.json"; else cat "$dir/pulls.json"; fi
"#;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .env("GIT_AUTHOR_NAME", "Ada")
        .env("GIT_AUTHOR_EMAIL", "ada@example.com")
        .env("GIT_COMMITTER_NAME", "Ada")
        .env("GIT_COMMITTER_EMAIL", "ada@example.com")
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn which(program: &str) -> PathBuf {
    std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .map(|d| d.join(program))
        .find(|p| p.is_file())
        .unwrap()
}

struct World {
    dir: TempDir,
    root: PathBuf,
    home: PathBuf,
    repo: PathBuf,
    bin: PathBuf,
    line_ms: PathBuf,
    gh_ms: PathBuf,
}

impl World {
    fn new() -> World {
        let dir = TempDir::new();
        let base = dir.0.canonicalize().unwrap();
        let (root, home, repo, bin, gh) = (
            base.join("root"),
            base.join("home"),
            base.join("repo"),
            base.join("bin"),
            base.join("gh"),
        );
        for d in [&root, &home, &repo, &bin, &gh] {
            std::fs::create_dir_all(d).unwrap();
        }
        git(&repo, &["init", "-q", "-b", "main"]);
        git(&repo, &["config", "commit.gpgsign", "false"]);
        git(&repo, &["commit", "-q", "--allow-empty", "-m", "history"]);
        let registry = json!({"products": [
            {"id": "p", "name": "P", "paths": [repo], "status": "active", "roles": ["pm"]}]});
        std::fs::write(root.join("agentsi.config.json"), registry.to_string()).unwrap();
        for program in ["git", "sh", "cat", "dirname", "sleep"] {
            symlink(which(program), bin.join(program)).unwrap();
        }
        std::fs::write(gh.join("mode"), "ok").unwrap();
        std::fs::write(gh.join("runs.json"), "[]").unwrap();
        std::fs::write(gh.join("pulls.json"), "[]").unwrap();
        World {
            root,
            home,
            repo,
            bin,
            line_ms: PathBuf::from(LINE_MS.to_string()),
            gh_ms: PathBuf::from(GH_MS.to_string()),
            dir,
        }
    }

    fn install_gh(&self) {
        let path = self.bin.join("gh");
        std::fs::write(&path, GH).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn gh(&self) -> PathBuf {
        self.bin.parent().unwrap().join("gh")
    }

    fn gh_mode(&self, mode: &str) {
        std::fs::write(self.gh().join("mode"), mode).unwrap();
    }

    /// One run of CI on the head of the repo.
    fn gh_run(&self, status: &str, conclusion: &str) {
        let runs = json!([{"headSha": git(&self.repo, &["rev-parse", "HEAD"]), "headBranch": "main",
            "status": status, "conclusion": conclusion, "displayTitle": "Retry",
            "url": "https://github.com/o/r/actions/runs/1",
            "updatedAt": agentsi_agency::clock::iso(agentsi_agency::clock::now_ms())}]);
        std::fs::write(self.gh().join("runs.json"), runs.to_string()).unwrap();
    }

    fn calls(&self) -> usize {
        std::fs::read_to_string(self.gh().join("calls")).map_or(0, |t| t.lines().count())
    }

    fn start(&self) -> (CoreProc, Framed) {
        let core = CoreProc::start_with(
            &self.dir,
            &[
                ("AGENTSI_HOME", &self.root),
                ("HOME", &self.home),
                ("XDG_CONFIG_HOME", &self.home),
                ("PATH", &self.bin),
                ("GIT_CONFIG_GLOBAL", Path::new("/dev/null")),
                ("GIT_CONFIG_SYSTEM", Path::new("/dev/null")),
                ("AGENTSI_ACTIVITY_LINE_MS", &self.line_ms),
                ("AGENTSI_GH_EVERY_MS", &self.gh_ms),
            ],
        );
        let mut client = Framed::connect(&core.socket.path);
        client.ok("core.subscribe", json!({"topics": ["activity"]}));
        client.ok("activity.lines", json!({}));
        // The first read of the repo keeps its refs and records nothing.
        let db = self.root.join("agentsi.db");
        wait_within("the first read of the repo", WAIT, || {
            rusqlite::Connection::open(&db)
                .and_then(|c| {
                    c.query_row(
                        "select count(*) from activity_state where key like 'git:%'",
                        [],
                        |r| r.get::<_, i64>(0),
                    )
                })
                .is_ok_and(|n| n == 1)
        });
        (core, client)
    }

    fn commit(&self, subject: &str) {
        git(
            &self.repo,
            &["commit", "-q", "--allow-empty", "-m", subject],
        );
    }
}

fn list(client: &mut Framed, params: Value) -> Value {
    client.ok("activity.list", params)
}

fn texts(page: &Value) -> Vec<String> {
    page["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["text"].as_str().unwrap().to_string())
        .collect()
}

/// The next `activity.entry` of a type.
fn entry(client: &mut Framed, kind: &str) -> Value {
    loop {
        let entry = client.next_event("activity.entry")["entry"].clone();
        if entry["type"] == kind {
            return entry;
        }
    }
}

#[test]
fn commits_tickets_and_agents_make_one_record_across_a_restart() {
    let w = World::new();
    let (core, mut client) = w.start();
    assert!(texts(&list(&mut client, json!({"product": "p"}))).is_empty());

    w.commit("Cap the retries");
    let commit = entry(&mut client, "commit");
    assert_eq!(commit["text"], "Cap the retries");
    assert_eq!(commit["actor"], json!({"kind": "person", "name": "Ada"}));
    assert_eq!(commit["open"]["kind"], "commit");

    client.ok(
        "ticket.add",
        json!({"product": "p", "kind": "todo", "title": "Retry twice",
               "author": {"by": "agent", "id": "dev"}}),
    );
    assert_eq!(
        entry(&mut client, "ticket")["text"],
        "C001 added: Retry twice"
    );

    let terminal = client.ok(
        "terminal.create",
        json!({"cwd": w.repo, "argv": ["sleep", "60"], "product": "p"}),
    )["id"]
        .clone();
    client.ok(
        "hook.event",
        json!({"terminal": terminal, "session": "", "event": "PermissionRequest",
               "payload": {"tool_name": "Bash"}}),
    );
    let agent = entry(&mut client, "agent");
    assert_eq!(agent["text"], "Claude needs you: Bash");
    assert_eq!(agent["open"], json!({"kind": "terminal", "id": terminal}));
    loop {
        if client.next_event("activity.line")["fact"] == "needs_you" {
            break;
        }
    }
    let line = client.ok("activity.lines", json!({}))["lines"][0].clone();
    assert_eq!(line["text"], "1 agent needs you");

    // Filters and pages.
    let page = list(
        &mut client,
        json!({"product": "p", "types": ["commit", "ticket"]}),
    );
    assert_eq!(texts(&page), ["C001 added: Retry twice", "Cap the retries"]);
    assert_eq!(page["agents"], json!(["Claude", "dev"]));
    let page = list(&mut client, json!({"product": "p", "agent": "dev"}));
    assert_eq!(texts(&page), ["C001 added: Retry twice"]);
    let first = list(&mut client, json!({"product": "p", "limit": 2}));
    let second = list(
        &mut client,
        json!({"product": "p", "limit": 2, "before": first["next"]}),
    );
    assert_eq!(texts(&second), ["Cap the retries"]);
    assert_eq!(second["next"], Value::Null);
    let unknown = client.call("activity.list", json!({"product": "nope"}));
    assert_eq!(unknown["error"]["data"]["kind"], "not_found");

    // A commit made while no core runs comes once, and nothing comes a second time.
    drop(client);
    drop(core);
    w.commit("While away");
    let core = CoreProc::start_with(
        &w.dir,
        &[
            ("AGENTSI_HOME", &w.root),
            ("HOME", &w.home),
            ("PATH", &w.bin),
            ("GIT_CONFIG_GLOBAL", Path::new("/dev/null")),
        ],
    );
    let mut client = Framed::connect(&core.socket.path);
    wait_within("the commit of the time away", WAIT, || {
        texts(&list(
            &mut client,
            json!({"product": "p", "types": ["commit"]}),
        )) == ["While away", "Cap the retries"]
    });
    std::thread::sleep(Duration::from_secs(3));
    let page = list(&mut client, json!({"product": "p"}));
    assert_eq!(texts(&page).len(), 4, "{page}");
    assert_eq!(w.calls(), 0);
}

#[test]
fn the_line_changes_at_most_once_in_the_gap() {
    let w = World::new();
    let (_core, mut client) = w.start();
    w.commit("one");
    assert_eq!(client.next_event("activity.line")["text"], "one");
    let at = Instant::now();
    w.commit("two");
    entry(&mut client, "commit");
    let next = client.next_event("activity.line");
    assert_eq!(next["text"], "two");
    // The first event reached the test a moment after the core sent it.
    assert!(
        at.elapsed() >= Duration::from_millis(LINE_MS - 200),
        "{:?}",
        at.elapsed()
    );
}

fn github_event(client: &mut Framed) -> String {
    client.next_event("activity.github")["state"]
        .as_str()
        .unwrap()
        .to_string()
}

#[test]
fn a_check_is_read_while_it_runs_and_the_switch_stops_each_call() {
    let w = World::new();
    w.install_gh();
    git(
        &w.repo,
        &["remote", "add", "origin", "https://github.com/o/r.git"],
    );
    w.gh_run("in_progress", "");
    let (_core, mut client) = w.start();
    assert_eq!(w.calls(), 0, "nothing opened yet");

    let opened = client.ok("activity.open", json!({"product": "p"}));
    assert_eq!(opened["github"], "unchecked");
    let ci = entry(&mut client, "ci");
    assert_eq!(ci["state"], "pending");
    wait_within("reads while the check runs", WAIT, || w.calls() >= 6);

    w.gh_run("completed", "failure");
    let failed = entry(&mut client, "ci");
    assert_eq!(
        (&failed["state"], &failed["id"]),
        (&json!("failed"), &ci["id"])
    );
    loop {
        if client.next_event("activity.line")["fact"] == "failed" {
            break;
        }
    }
    std::thread::sleep(Duration::from_millis(3 * GH_MS));
    let rest = w.calls();
    std::thread::sleep(Duration::from_millis(5 * GH_MS));
    assert_eq!(w.calls(), rest, "no check runs, so nothing is asked");

    let off = client.ok("activity.settings", json!({"github": false}));
    assert_eq!(off["github"], false);
    assert_eq!(github_event(&mut client), "off");
    assert_eq!(
        client.ok("activity.open", json!({"product": "p"}))["github"],
        "off"
    );
    std::thread::sleep(Duration::from_millis(3 * GH_MS));
    assert_eq!(w.calls(), rest);
}

#[test]
fn a_push_reads_the_checks() {
    let w = World::new();
    w.install_gh();
    let origin = w.dir.0.join("origin.git");
    git(&w.dir.0, &["init", "-q", "--bare", "origin.git"]);
    git(
        &w.repo,
        &["remote", "add", "origin", origin.to_str().unwrap()],
    );
    let (_core, mut client) = w.start();
    w.commit("Push me");
    entry(&mut client, "commit");
    assert_eq!(w.calls(), 0, "a commit asks nothing");
    git(&w.repo, &["push", "-q", "origin", "main"]);
    // At once, and once more because the head has no check yet.
    wait_within("the reads after the push", WAIT, || w.calls() == 4);
    std::thread::sleep(Duration::from_millis(5 * GH_MS));
    assert_eq!(w.calls(), 4);
}

#[test]
fn a_missing_gh_login_remote_or_network_is_a_state_that_comes_once() {
    let w = World::new();
    let (_core, mut client) = w.start();
    let open = |client: &mut Framed| client.ok("activity.open", json!({"product": "p"}));
    open(&mut client);
    assert_eq!(github_event(&mut client), "no_remote");

    git(
        &w.repo,
        &["remote", "add", "origin", "https://github.com/o/r.git"],
    );
    open(&mut client);
    assert_eq!(github_event(&mut client), "no_gh");

    w.install_gh();
    w.gh_mode("nologin");
    open(&mut client);
    assert_eq!(github_event(&mut client), "no_login");
    open(&mut client);
    open(&mut client);
    wait_within("the two reads", WAIT, || w.calls() == 3);
    w.gh_mode("offline");
    open(&mut client);
    // The next event is the next state: the two opens before it said nothing again.
    assert_eq!(github_event(&mut client), "offline");
    let asked = w.calls();
    std::thread::sleep(Duration::from_millis(3 * GH_MS));
    assert_eq!(w.calls(), asked, "a failure is not tried again by itself");
}

#[test]
fn a_slow_gh_blocks_no_request() {
    let w = World::new();
    w.install_gh();
    w.gh_mode("slow");
    git(
        &w.repo,
        &["remote", "add", "origin", "https://github.com/o/r.git"],
    );
    let (_core, mut client) = w.start();
    client.ok("activity.open", json!({"product": "p"}));
    wait_within("gh runs", WAIT, || w.calls() == 1);
    let at = Instant::now();
    client.ok("activity.open", json!({"product": "p"}));
    client.ok("activity.list", json!({"product": "p"}));
    client.ok("activity.settings", json!({"github": false}));
    assert!(at.elapsed() < Duration::from_secs(4), "{:?}", at.elapsed());
}

/// How often each thread of a process has gone to sleep, by its name and id: one more for
/// each wake.
fn switches(pid: i32) -> BTreeMap<String, u64> {
    std::fs::read_dir(format!("/proc/{pid}/task"))
        .unwrap()
        .filter_map(|task| {
            let path = task.ok()?.path();
            let status = std::fs::read_to_string(path.join("status")).ok()?;
            let of = |key: &str| {
                let line = status.lines().find_map(|l| l.strip_prefix(key))?;
                Some(line.trim().to_string())
            };
            let name = format!("{} {}", of("Name:")?, path.file_name()?.to_str()?);
            Some((name, of("voluntary_ctxt_switches:")?.parse().ok()?))
        })
        .collect()
}

#[test]
fn a_core_at_rest_wakes_for_nothing() {
    let w = World::new();
    w.install_gh();
    git(
        &w.repo,
        &["remote", "add", "origin", "https://github.com/o/r.git"],
    );
    let (core, mut client) = w.start();
    client.ok("core.subscribe", json!({"topics": ["git", "files"]}));
    client.ok("activity.open", json!({"product": "p"}));
    client.ok("files.list", json!({"product": "p", "path": ""}));
    w.commit("work");
    entry(&mut client, "commit");
    // Past the 10 s that an idle thread of the blocking pool lives.
    std::thread::sleep(Duration::from_secs(13));
    let before = switches(core.pid());
    std::thread::sleep(Duration::from_secs(4));
    let woke: Vec<(String, u64)> = switches(core.pid())
        .into_iter()
        .map(|(name, n)| {
            let more = n - before.get(&name).copied().unwrap_or(0);
            (name, more)
        })
        .filter(|(_, more)| *more > 0)
        .collect();
    assert!(
        woke.is_empty(),
        "threads that woke in 4 s at rest: {woke:?}"
    );
}

#[test]
fn a_folder_that_becomes_a_repo_later_is_recorded() {
    let w = World::new();
    let later = w.dir.0.canonicalize().unwrap().join("work/later");
    let registry = json!({"products": [
        {"id": "p", "name": "P", "paths": [w.repo], "status": "active", "roles": ["pm"]},
        {"id": "q", "name": "Q", "paths": [later], "status": "active", "roles": ["pm"]}]});
    std::fs::write(w.root.join("agentsi.config.json"), registry.to_string()).unwrap();
    let (_core, mut client) = w.start();
    std::fs::create_dir_all(&later).unwrap();
    git(&later, &["init", "-q", "-b", "main"]);
    git(&later, &["config", "commit.gpgsign", "false"]);
    let db = w.root.join("agentsi.db");
    wait_within("the first read of the new repo", WAIT, || {
        rusqlite::Connection::open(&db)
            .and_then(|c| {
                c.query_row(
                    "select count(*) from activity_state where product = 'q' and key like 'git:%'",
                    [],
                    |r| r.get::<_, i64>(0),
                )
            })
            .is_ok_and(|n| n == 1)
    });
    git(
        &later,
        &["commit", "-q", "--allow-empty", "-m", "First of Q"],
    );
    assert_eq!(entry(&mut client, "commit")["text"], "First of Q");
}
