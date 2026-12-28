//! The checks and the pull requests of one repo, through the `gh` program of the owner. Only
//! [`read`] reaches the network.

use super::{Item, floor, since};
use crate::clock;
use crate::knowledge::exec;
use agentsi_proto::activity_api::{
    ActivityEntry, ActivityRef, ActivityType, Actor, ActorKind, CiState, GithubState,
};
use agentsi_store::Result;
use agentsi_store::activity as store;
use rusqlite::Connection;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

/// The time that one `gh` call gets.
pub const LIMIT: Duration = Duration::from_secs(30);
const RUNS: [&str; 6] = [
    "run",
    "list",
    "--limit",
    "20",
    "--json",
    "headSha,headBranch,status,conclusion,displayTitle,url,updatedAt",
];
const PULLS: [&str; 8] = [
    "pr",
    "list",
    "--state",
    "all",
    "--limit",
    "20",
    "--json",
    "number,title,state,isDraft,url,headRefOid,headRefName,author,updatedAt,statusCheckRollup",
];

/// The checks of one commit, from each workflow and each status of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    pub sha: String,
    pub branch: String,
    /// Failed when one check failed, else pending while one has no result.
    pub state: CiState,
    /// A check runs or waits in the queue, so its result comes by itself.
    pub running: bool,
    pub title: String,
    pub url: String,
    pub updated_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pull {
    pub number: i64,
    pub title: String,
    /// `open`, `draft`, `merged` or `closed`.
    pub state: &'static str,
    pub url: String,
    pub author: Option<Actor>,
    pub updated_ms: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    pub checks: Vec<Check>,
    pub pulls: Vec<Pull>,
}

/// True when the repo has a remote at all. It reads the config only.
pub fn has_remote(repo: &Path) -> bool {
    let out = exec::git(repo, &["remote"]);
    out.ok && !out.stdout.trim().is_empty()
}

/// The state that the text of a failed `gh` call means.
fn failure(stderr: &str) -> GithubState {
    let text = stderr.to_ascii_lowercase();
    let has = |needles: &[&str]| needles.iter().any(|n| text.contains(n));
    // The text of a program that could not start.
    if has(&["no such file or directory (os error 2)"]) {
        GithubState::NoGh
    } else if has(&["gh auth login", "http 401", "authentication"]) {
        GithubState::NoLogin
    } else if has(&[
        "no git remotes found",
        "known github host",
        "no github remotes",
    ]) {
        GithubState::NoRemote
    } else if has(&[
        "error connecting to",
        "dial tcp",
        "could not resolve host",
        "network is unreachable",
        "timed out",
        "timeout",
    ]) {
        GithubState::Offline
    } else {
        GithubState::Failed
    }
}

fn gh(repo: &Path, args: &[&str], limit: Duration) -> std::result::Result<Value, GithubState> {
    let env = [
        ("GH_PROMPT_DISABLED", "1"),
        ("GH_NO_UPDATE_NOTIFIER", "1"),
        ("NO_COLOR", "1"),
    ]
    .map(|(k, v)| (k.to_string(), v.to_string()));
    let out = exec::run_env("gh", args, repo, limit, &env);
    if !out.ok {
        return Err(failure(&out.stderr));
    }
    serde_json::from_str(&out.stdout).map_err(|_| GithubState::Failed)
}

/// Asks GitHub for the last runs and pull requests of the repo. It blocks for as long as two
/// `gh` calls take. `on` is asked before each call: `None` when it says no.
pub fn read(
    repo: &Path,
    limit: Duration,
    on: &dyn Fn() -> bool,
) -> std::result::Result<Option<Report>, GithubState> {
    if !has_remote(repo) {
        return Err(GithubState::NoRemote);
    }
    if !on() {
        return Ok(None);
    }
    let runs = gh(repo, &RUNS, limit)?;
    if !on() {
        return Ok(None);
    }
    let pulls = gh(repo, &PULLS, limit)?;
    Ok(Some(parse(&runs, &pulls)))
}

fn str_of<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_default()
}

fn time(v: &Value) -> i64 {
    clock::parse_iso_ms(str_of(v, "updatedAt")).unwrap_or(0)
}

/// What one run or status says.
#[derive(Clone, Copy, PartialEq)]
enum Verdict {
    /// It runs or waits in the queue.
    Running,
    /// It waits for a person or for a report that may never come.
    Waiting,
    Passed,
    Failed,
    /// Canceled, or replaced by another run.
    Stopped,
}

fn verdict(v: &Value) -> Verdict {
    // A check run has `status` and `conclusion`, a commit status has `state`.
    let word = |key: &str| str_of(v, key).to_ascii_lowercase();
    let (status, state) = (word("status"), word("state"));
    if matches!(status.as_str(), "waiting") || state == "expected" {
        Verdict::Waiting
    } else if (!status.is_empty() && status != "completed") || state == "pending" {
        Verdict::Running
    } else if matches!(
        word("conclusion").as_str(),
        "failure" | "timed_out" | "startup_failure" | "action_required"
    ) || matches!(state.as_str(), "failure" | "error")
    {
        Verdict::Failed
    } else if matches!(word("conclusion").as_str(), "cancelled" | "stale") {
        Verdict::Stopped
    } else {
        Verdict::Passed
    }
}

struct Sum {
    check: Check,
    seen: Vec<Verdict>,
}

impl Sum {
    fn state(&self) -> CiState {
        let has = |v| self.seen.contains(&v);
        if has(Verdict::Failed) {
            CiState::Failed
        } else if has(Verdict::Running) || has(Verdict::Waiting) {
            CiState::Pending
        } else if has(Verdict::Passed) {
            CiState::Passed
        } else {
            // Each one was canceled: nothing passed.
            CiState::Failed
        }
    }
}

/// `follow` is false for a closed pull request: nothing waits for its checks.
fn take(sums: &mut BTreeMap<String, Sum>, v: &Value, of: &Check, follow: bool) {
    let verdict = verdict(v);
    let sum = sums.entry(of.sha.clone()).or_insert_with(|| Sum {
        check: of.clone(),
        seen: Vec::new(),
    });
    sum.seen.push(verdict);
    sum.check.running |= follow && verdict == Verdict::Running;
    sum.check.updated_ms = sum.check.updated_ms.max(of.updated_ms);
    // The entry opens the check that failed, when one did.
    if verdict == Verdict::Failed {
        sum.check.title.clone_from(&of.title);
        sum.check.url.clone_from(&of.url);
    }
}

fn list(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

/// The answers of `gh run list` and `gh pr list`.
pub fn parse(runs: &Value, pulls: &Value) -> Report {
    let empty = |sha: &str, branch: &str, title: &str, url: &str, updated_ms| Check {
        sha: sha.into(),
        branch: branch.into(),
        state: CiState::Passed,
        running: false,
        title: title.into(),
        url: url.into(),
        updated_ms,
    };
    let mut sums = BTreeMap::new();
    for run in list(runs) {
        let of = empty(
            str_of(run, "headSha"),
            str_of(run, "headBranch"),
            str_of(run, "displayTitle"),
            str_of(run, "url"),
            time(run),
        );
        take(&mut sums, run, &of, true);
    }
    let mut report = Report::default();
    for pr in list(pulls) {
        // The checks of other services show only on the pull request.
        let of = empty(
            str_of(pr, "headRefOid"),
            str_of(pr, "headRefName"),
            str_of(pr, "title"),
            str_of(pr, "url"),
            time(pr),
        );
        let follow = str_of(pr, "state") == "OPEN";
        for check in list(&pr["statusCheckRollup"]) {
            take(&mut sums, check, &of, follow);
        }
        let state = match str_of(pr, "state") {
            "MERGED" => "merged",
            "CLOSED" => "closed",
            _ if pr["isDraft"].as_bool() == Some(true) => "draft",
            _ => "open",
        };
        let login = str_of(&pr["author"], "login");
        report.pulls.push(Pull {
            number: pr["number"].as_i64().unwrap_or(0),
            title: str_of(pr, "title").into(),
            state,
            url: str_of(pr, "url").into(),
            author: (!login.is_empty()).then(|| Actor {
                kind: if pr["author"]["is_bot"].as_bool() == Some(true) {
                    ActorKind::Agent
                } else {
                    ActorKind::Person
                },
                name: login.into(),
            }),
            updated_ms: time(pr),
        });
    }
    report.checks = sums
        .into_values()
        .map(|s| Check {
            state: s.state(),
            ..s.check
        })
        .filter(|c| !c.sha.is_empty())
        .collect();
    report
}

/// The key of the entry of the checks of a commit.
pub fn check_key(sha: &str) -> String {
    format!("ci:{sha}")
}

/// Records a report: new entries, and the entries whose state changed. A first read of a repo
/// keeps only what is current: the open pull requests, the checks that run and the checks of
/// `head`.
pub fn record(
    c: &Connection,
    product: &str,
    repo: &Path,
    report: &Report,
    head: Option<&str>,
    now_ms: i64,
) -> Result<Vec<ActivityEntry>> {
    let first = since(c, product, &format!("gh:{}", repo.display()), now_ms)?;
    let dropped = floor(c, product)?;
    let mut items = Vec::new();
    for check in &report.checks {
        let key = check_key(&check.sha);
        let current = check.running || head == Some(check.sha.as_str());
        let news = check.updated_ms >= first || current;
        if store::by_key(c, product, &key)?.is_none() && (!news || check.updated_ms <= dropped) {
            continue;
        }
        let branch = &check.branch;
        let word = match check.state {
            CiState::Pending => "runs",
            CiState::Passed => "passed",
            CiState::Failed => "failed",
        };
        items.push(Item {
            kind: ActivityType::Ci,
            key,
            at_ms: check.updated_ms.min(now_ms),
            actor: None,
            text: format!("CI {word} on {branch}: {}", check.title),
            state: Some(check.state.as_str().into()),
            open: ActivityRef::Url {
                url: check.url.clone(),
            },
        });
    }
    for pull in &report.pulls {
        // The address names the repo, so two repos of a project do not share a number.
        let key = format!("pr:{}", pull.url);
        let news = pull.updated_ms >= first || matches!(pull.state, "open" | "draft");
        if store::by_key(c, product, &key)?.is_none() && (!news || pull.updated_ms <= dropped) {
            continue;
        }
        items.push(Item {
            kind: ActivityType::Pr,
            key,
            at_ms: pull.updated_ms.min(now_ms),
            actor: pull.author.clone(),
            text: format!("PR #{} {}: {}", pull.number, pull.state, pull.title),
            state: Some(pull.state.into()),
            open: ActivityRef::Url {
                url: pull.url.clone(),
            },
        });
    }
    let mut out = Vec::new();
    for item in &items {
        let row = item.row();
        // A new title alone is no news: only the state moves an entry.
        if let Some(old) = store::by_key(c, product, &row.key)?
            && old.state == row.state
        {
            continue;
        }
        out.extend(store::put(c, product, &row)?.and_then(super::entry));
    }
    if !out.is_empty() {
        store::prune(c, product, store::KEEP)?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_of_a_failed_call_names_the_state() {
        use GithubState::*;
        for (text, state) in [
            ("No such file or directory (os error 2)", NoGh),
            (
                "To get started with GitHub CLI, please run:  gh auth login",
                NoLogin,
            ),
            ("HTTP 401: Bad credentials", NoLogin),
            ("no git remotes found", NoRemote),
            (
                "none of the git remotes configured for this repository point to a known GitHub host.",
                NoRemote,
            ),
            ("error connecting to api.github.com", Offline),
            ("gh timed out", Offline),
            ("HTTP 500", Failed),
        ] {
            assert_eq!(failure(text), state, "{text}");
        }
    }
}
