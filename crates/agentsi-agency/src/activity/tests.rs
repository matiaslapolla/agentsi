use super::*;
use agentsi_store::Store as Db;
use agentsi_store::activity as store;
use std::path::{Path, PathBuf};
use std::process::Command;

fn run(dir: &Path, args: &[&str], env: &[(&str, &str)]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .env("GIT_AUTHOR_NAME", "Ada")
        .env("GIT_AUTHOR_EMAIL", "ada@example.com")
        .env("GIT_COMMITTER_NAME", "Ada")
        .env("GIT_COMMITTER_EMAIL", "ada@example.com")
        .envs(env.iter().copied())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn git(dir: &Path, args: &[&str]) -> String {
    run(dir, args, &[])
}

fn commit(dir: &Path, subject: &str) -> String {
    git(dir, &["commit", "-q", "--allow-empty", "-m", subject]);
    git(dir, &["rev-parse", "HEAD"])
}

/// A commit of last year: history that a first read must not add.
fn old_commit(dir: &Path, subject: &str) {
    let then = [
        ("GIT_AUTHOR_DATE", "2025-01-01T00:00:00Z"),
        ("GIT_COMMITTER_DATE", "2025-01-01T00:00:00Z"),
    ];
    run(
        dir,
        &["commit", "-q", "--allow-empty", "-m", subject],
        &then,
    );
}

struct World {
    _dir: tempfile::TempDir,
    root: PathBuf,
    repo: PathBuf,
    db: Db,
}

fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let repo = root.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    old_commit(&repo, "history one");
    old_commit(&repo, "history two");
    let db = Db::open(&root.join("agentsi.db")).unwrap();
    World {
        _dir: dir,
        root,
        repo,
        db,
    }
}

impl World {
    /// One read of the repo, as the watcher does it, and whether it saw a push.
    fn scan_repo(&self, repo: &Path) -> (Vec<String>, bool) {
        let path = repo.to_path_buf();
        let last = self.db.read(|c| git::last(c, "p", &path)).unwrap();
        let now = clock::now_ms();
        let found = git::read(repo, last.as_ref(), now).unwrap();
        let pushed = !found.pushed.is_empty();
        let entries = self
            .db
            .write(move |tx| git::record(tx, "p", &path, &found, now))
            .unwrap();
        (entries.into_iter().map(|e| e.text).collect(), pushed)
    }

    fn scan(&self) -> Vec<String> {
        self.scan_repo(&self.repo).0
    }

    fn all(&self) -> Vec<ActivityEntry> {
        self.db
            .read(|c| store::page(c, "p", &[], None, None, 10_000))
            .unwrap()
            .into_iter()
            .map(|e| entry(e).unwrap())
            .collect()
    }

    fn texts(&self) -> Vec<String> {
        let mut texts: Vec<String> = self.all().into_iter().map(|e| e.text).collect();
        texts.sort();
        texts
    }

    fn sync(&self, started: i64) -> Vec<String> {
        self.db
            .write(move |tx| sync(tx, "p", "Grace", started))
            .unwrap()
            .into_iter()
            .map(|e| e.text)
            .collect()
    }

    fn sql(&self, sql: &str) {
        let sql = sql.to_string();
        self.db
            .write(move |tx| Ok(tx.execute_batch(&sql)?))
            .unwrap();
    }
}

#[test]
fn a_first_read_adds_no_history_and_a_commit_is_recorded_once() {
    let w = world();
    assert!(w.scan().is_empty(), "the first read");
    assert!(w.scan().is_empty());
    let sha = commit(&w.repo, "Cap the retries");
    assert_eq!(w.scan(), ["Cap the retries"]);
    // A second read, as after a restart: the refs of the last read are in the database.
    assert!(w.scan().is_empty());
    let entries = w.all();
    assert_eq!(entries[0].actor.as_ref().unwrap().name, "Ada");
    assert_eq!(entries[0].actor.as_ref().unwrap().kind, ActorKind::Person);
    assert_eq!(
        entries[0].open,
        ActivityRef::Commit {
            repo: w.repo.display().to_string(),
            sha
        }
    );
    // A commit made while no core ran comes with the next read.
    commit(&w.repo, "While away");
    assert_eq!(w.scan(), ["While away"]);
}

#[test]
fn a_rebase_records_nothing_again_and_the_entry_opens_the_new_commit() {
    let w = world();
    w.scan();
    git(&w.repo, &["switch", "-q", "-c", "work"]);
    commit(&w.repo, "On the branch");
    w.scan();
    git(&w.repo, &["switch", "-q", "main"]);
    commit(&w.repo, "On main");
    w.scan();
    git(&w.repo, &["switch", "-q", "work"]);
    git(&w.repo, &["rebase", "-q", "--keep-empty", "main"]);
    let new = git(&w.repo, &["rev-parse", "HEAD"]);
    w.scan();
    let all = w.all();
    let of_branch: Vec<_> = all.iter().filter(|e| e.text == "On the branch").collect();
    assert_eq!(of_branch.len(), 1, "{all:?}");
    assert_eq!(
        of_branch[0].open,
        ActivityRef::Commit {
            repo: w.repo.display().to_string(),
            sha: new
        }
    );
    assert_eq!(all.iter().filter(|e| e.text == "On main").count(), 1);
}

#[test]
fn a_fetch_records_new_work_once_and_a_push_is_told_apart() {
    let w = world();
    let origin = w.root.join("origin.git");
    git(
        &w.root,
        &["init", "-q", "--bare", "-b", "main", "origin.git"],
    );
    git(
        &w.repo,
        &["remote", "add", "origin", origin.to_str().unwrap()],
    );
    git(&w.repo, &["push", "-q", "origin", "main"]);
    w.scan();

    commit(&w.repo, "Mine");
    w.scan();
    git(&w.repo, &["push", "-q", "origin", "main"]);
    let (texts, pushed) = w.scan_repo(&w.repo);
    assert!(pushed && texts.is_empty(), "{texts:?}");

    let other = w.root.join("other");
    git(&w.root, &["clone", "-q", origin.to_str().unwrap(), "other"]);
    commit(&other, "Theirs");
    git(&other, &["push", "-q", "origin", "main"]);
    git(&w.repo, &["fetch", "-q", "origin"]);
    let (texts, pushed) = w.scan_repo(&w.repo);
    assert_eq!(texts, ["Theirs"]);
    assert!(!pushed, "a fetch is no push");
    git(&w.repo, &["merge", "-q", "--ff-only", "origin/main"]);
    assert!(w.scan().is_empty(), "the pull brings no commit again");

    // Another remote with a history of its own adds none of it.
    let far = w.root.join("far");
    std::fs::create_dir_all(&far).unwrap();
    git(&far, &["init", "-q", "-b", "main"]);
    old_commit(&far, "far history");
    git(&w.repo, &["remote", "add", "far", far.to_str().unwrap()]);
    git(&w.repo, &["fetch", "-q", "far"]);
    assert!(w.scan().is_empty());
}

#[test]
fn a_branch_that_comes_goes_or_is_switched_to_is_recorded_once() {
    let w = world();
    w.scan();
    git(&w.repo, &["switch", "-q", "-c", "work"]);
    assert_eq!(w.scan(), ["Created branch work"]);
    git(&w.repo, &["switch", "-q", "main"]);
    assert_eq!(w.scan(), ["Switched to branch main"]);
    // A detached head, as during a rebase, is no switch.
    git(&w.repo, &["switch", "-q", "--detach", "HEAD~1"]);
    assert!(w.scan().is_empty());
    git(&w.repo, &["switch", "-q", "main"]);
    assert!(w.scan().is_empty());
    git(&w.repo, &["branch", "-q", "-D", "work"]);
    assert_eq!(w.scan(), ["Deleted branch work"]);
}

#[test]
fn a_commit_that_names_an_agent_counts_for_it() {
    let w = world();
    w.scan();
    commit(
        &w.repo,
        "Add a test\n\nCo-Authored-By: Claude <noreply@anthropic.com>",
    );
    w.scan();
    let actor = w.all()[0].actor.clone().unwrap();
    assert_eq!(
        (actor.kind, actor.name.as_str()),
        (ActorKind::Agent, "Claude")
    );
    let claude =
        w.db.read(|c| store::page(c, "p", &[], Some("Claude"), None, 10))
            .unwrap();
    assert_eq!(claude.len(), 1);
    assert_eq!(w.db.read(|c| store::agents(c, "p")).unwrap(), ["Claude"]);
}

#[test]
fn the_record_keeps_the_newest_entries_and_a_dropped_one_stays_away() {
    let w = world();
    w.scan();
    let sha = commit(&w.repo, "First");
    w.scan();
    let later = clock::now_ms() + 3_600_000;
    let items: Vec<Item> = (0..store::KEEP)
        .map(|n| Item {
            kind: ActivityType::Agent,
            key: format!("k{n}"),
            at_ms: later + i64::from(n),
            actor: None,
            text: "x".into(),
            state: None,
            open: ActivityRef::Chat { thread: None },
        })
        .collect();
    w.db.write(move |tx| add(tx, "p", &items)).unwrap();
    assert_eq!(w.all().len(), store::KEEP as usize);
    assert!(w.all().iter().all(|e| e.text == "x"));
    // The rewritten commit would be new to the table. The floor keeps it out.
    let later_commit = [("GIT_COMMITTER_DATE", "2027-01-01T00:00:00Z")];
    let amend = ["commit", "-q", "--amend", "--allow-empty", "--no-edit"];
    run(&w.repo, &amend, &later_commit);
    assert_ne!(git(&w.repo, &["rev-parse", "HEAD"]), sha);
    assert!(w.scan().is_empty());
}

#[test]
fn tickets_stories_and_meetings_are_recorded_once_for_each_change() {
    let w = world();
    let started = clock::parse_iso_ms("2026-10-01T00:00:00.000Z").unwrap();
    w.sql(
        r#"insert into tickets (product, id, kind, state, title, author, updated_by, created_at, updated_at)
           values ('p', 'C001', 'todo', 'open', 'Old and open', '{"by":"owner"}', '{"by":"owner"}',
                   '2026-09-01T00:00:00.000Z', '2026-09-01T00:00:00.000Z');"#,
    );
    assert!(
        w.sync(started).is_empty(),
        "what was there before is history"
    );
    w.sql(
        r#"insert into tickets (product, id, kind, state, title, author, updated_by, created_at, updated_at)
           values ('p', 'C002', 'todo', 'open', 'Fix it', '{"by":"agent","id":"dev"}',
                   '{"by":"agent","id":"dev"}', '2026-10-02T00:00:00.000Z', '2026-10-02T00:00:00.000Z');
           insert into stories (product, id, data) values ('p', 'S001',
             '{"id":"S001","title":"Retry","status":"not_implemented","approval":"pending",
               "proposed_by":"pm","owner_role":"dev","updated_at":"2026-10-02T00:00:00.000Z"}');
           insert into minutes (id, product, question, status, created_at)
             values ('m1', 'p', 'What next?', 'valid', '2026-10-02T00:00:00.000Z');"#,
    );
    let mut first = w.sync(started);
    first.sort();
    assert_eq!(
        first,
        [
            "C002 added: Fix it",
            "Meeting: What next?",
            "S001 proposed: Retry"
        ]
    );
    assert!(w.sync(started).is_empty());
    // An edit of what was there at the first read says nothing.
    w.sql("update tickets set title = 'Older', updated_at = '2026-10-02T00:00:00.000Z' where id = 'C001';");
    assert!(w.sync(started).is_empty());
    // An edit says nothing, and a move and a session do.
    w.sql(
        r#"update tickets set title = 'Fix it now', updated_at = '2026-10-03T00:00:00.000Z' where id = 'C002';
           update tickets set state = 'done', updated_by = '{"by":"owner"}',
             updated_at = '2026-10-03T00:00:00.000Z' where id = 'C001';
           update stories set data = json_set(data, '$.session', json('{"state":"tests"}'),
             '$.updated_at', '2026-10-03T00:00:00.000Z');"#,
    );
    let mut second = w.sync(started);
    second.sort();
    assert_eq!(second, ["C001 done: Older", "S001 running: Retry"]);
    let by = |id: &str| {
        w.all()
            .into_iter()
            .find(|e| e.text.starts_with(id))
            .and_then(|e| e.actor)
            .map(|a| (a.kind, a.name))
    };
    assert_eq!(by("C001"), Some((ActorKind::Person, "Grace".into())));
    assert_eq!(by("C002"), Some((ActorKind::Agent, "dev".into())));
    assert_eq!(by("S001 running"), Some((ActorKind::Agent, "dev".into())));
    assert_eq!(w.texts().len(), 5);
}

fn report(state: &str, conclusion: &str, pr_state: &str) -> github::Report {
    let runs = serde_json::json!([
        {"headSha": "abc", "headBranch": "main", "status": state, "conclusion": conclusion,
         "displayTitle": "Retry", "url": "https://github.com/o/r/actions/runs/1",
         "updatedAt": "2026-10-02T00:00:00Z"},
        {"headSha": "old", "headBranch": "main", "status": "completed", "conclusion": "success",
         "displayTitle": "Before", "url": "https://github.com/o/r/actions/runs/0",
         "updatedAt": "2025-01-01T00:00:00Z"},
    ]);
    let pulls = serde_json::json!([
        {"number": 7, "title": "Retry", "state": pr_state, "isDraft": false,
         "url": "https://github.com/o/r/pull/7", "headRefOid": "abc", "headRefName": "work",
         "author": {"login": "ada", "is_bot": false}, "updatedAt": "2026-10-02T00:00:00Z",
         "statusCheckRollup": [{"state": "SUCCESS"}]},
        {"number": 1, "title": "Long ago", "state": "MERGED", "url": "https://github.com/o/r/pull/1",
         "headRefOid": "x", "headRefName": "x", "author": {"login": "ada"},
         "updatedAt": "2025-01-01T00:00:00Z", "statusCheckRollup": []},
    ]);
    github::parse(&runs, &pulls)
}

#[test]
fn a_check_and_a_pull_request_keep_one_entry_that_follows_their_state() {
    let w = world();
    let now = clock::parse_iso_ms("2026-10-03T00:00:00.000Z").unwrap();
    let record = |report: github::Report| {
        let repo = w.repo.clone();
        w.db.write(move |tx| github::record(tx, "p", &repo, &report, Some("abc"), now))
            .unwrap()
    };
    let running = report("in_progress", "", "OPEN");
    assert!(running.checks.iter().any(|c| c.sha == "abc" && c.running));
    let first = record(running);
    let texts: Vec<&str> = first.iter().map(|e| e.text.as_str()).collect();
    assert_eq!(texts, ["CI runs on main: Retry", "PR #7 open: Retry"]);
    assert!(record(report("in_progress", "", "OPEN")).is_empty());

    let failed = record(report("completed", "failure", "MERGED"));
    assert_eq!(failed.len(), 2, "{failed:?}");
    assert_eq!(failed[0].id, first[0].id);
    assert_eq!(failed[0].state.as_deref(), Some("failed"));
    assert_eq!(failed[1].state.as_deref(), Some("merged"));
    assert_eq!(
        w.all().len(),
        2,
        "history of before the first read stays out"
    );
}

#[test]
fn a_text_is_one_short_line() {
    assert_eq!(short("\n  one \ntwo"), "one");
    assert_eq!(short(&"é".repeat(300)).chars().count(), 201);
}

#[test]
fn a_canceled_or_waiting_check_is_not_passed_and_not_followed() {
    let of = |runs: serde_json::Value| {
        let report = github::parse(&runs, &serde_json::json!([]));
        (report.checks[0].state.as_str(), report.checks[0].running)
    };
    let run = |status: &str, conclusion: &str| serde_json::json!({"headSha": "a", "status": status, "conclusion": conclusion});
    let one = |r| serde_json::json!([r]);
    assert_eq!(of(one(run("completed", "cancelled"))), ("failed", false));
    let both = serde_json::json!([run("completed", "cancelled"), run("completed", "success")]);
    assert_eq!(of(both), ("passed", false));
    assert_eq!(of(one(run("waiting", ""))), ("pending", false));
    assert_eq!(of(one(run("queued", ""))), ("pending", true));
}
