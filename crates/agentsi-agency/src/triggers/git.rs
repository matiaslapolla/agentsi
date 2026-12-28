//! The commits that are new on a watched branch, since the heads that the last look kept. It
//! runs when the git watcher reads a repo, so it polls nothing.

use super::{Happened, Watched, offer, own_stories};
use crate::story::git::{git_limited, main_branch, records};
use crate::worktrees::AGENT_TRAILER;
use agentsi_proto::agents_api::Trigger;
use agentsi_proto::triggers_api::Reason;
use agentsi_store::{Result, triggers as store};
use rusqlite::Connection;
use serde_json::json;
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

const LIMIT: Duration = Duration::from_secs(20);
/// The most commits of one look.
const COMMITS: usize = 20;
/// The most commits whose changes a run gets.
const SHOWN: usize = 5;
/// The most characters of the changes of one commit.
const SHOW_MAX: usize = 8_000;

/// The config of a repo must not make these reads start a program: a partial clone fetches a
/// missing file through the ssh command of the repo, and a signed commit is checked with its
/// gpg program.
fn run(repo: &Path, args: &[&str]) -> Option<String> {
    let env = [
        ("GIT_OPTIONAL_LOCKS", "0"),
        ("GIT_NO_LAZY_FETCH", "1"),
        // No transport at all, for a git that does not know the variable above.
        ("GIT_ALLOW_PROTOCOL", ""),
    ]
    .map(|(k, v)| (k.to_string(), v.to_string()));
    let mut all = vec!["-c", "log.showSignature=false"];
    all.extend_from_slice(args);
    let out = git_limited(repo, &all, &env, LIMIT);
    out.ok.then_some(out.stdout)
}

/// The commits that the local branch and the one of `origin` point at.
fn heads(repo: &Path, branch: &str) -> Vec<String> {
    let mut heads: Vec<String> = [
        format!("refs/heads/{branch}"),
        format!("refs/remotes/origin/{branch}"),
    ]
    .iter()
    .filter_map(|name| run(repo, &["rev-parse", "-q", "--verify", name]))
    .map(|sha| sha.trim().to_string())
    .collect();
    heads.sort();
    heads.dedup();
    heads
}

#[derive(Debug, Clone)]
pub struct Commit {
    pub sha: String,
    pub email: String,
    pub authored: i64,
    pub committed_ms: i64,
    pub author: String,
    pub subject: String,
    pub merge: bool,
    /// The agent whose work an apply brought with this commit. Empty for any other commit.
    pub agent: String,
    /// The stat and the diff, cut at a limit.
    pub changes: String,
}

/// What a look at one branch of one repo found.
#[derive(Debug, Clone)]
pub struct Look {
    /// The trigger value: `None` for the main branch.
    pub branch: Option<String>,
    key: String,
    pub(super) heads: Vec<String>,
    pub(super) commits: Vec<Commit>,
}

fn changes(repo: &Path, sha: &str) -> String {
    // A diff program or a text converter of the repo config would run on the machine.
    let out = run(
        repo,
        &[
            "show",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--no-show-signature",
            "--stat",
            "--patch",
            "--format=",
            "--end-of-options",
            sha,
            "--",
        ],
    )
    .unwrap_or_default();
    out.chars().take(SHOW_MAX).collect()
}

fn new_commits(repo: &Path, heads: &[String], known: &[String]) -> Option<Vec<Commit>> {
    let count = format!("--max-count={COMMITS}");
    let format = format!(
        "--format=%H%x00%ae%x00%at%x00%ct%x00%an%x00%P%x00%s%x00\
         %(trailers:key={AGENT_TRAILER},valueonly)%x00"
    );
    let mut args = vec![
        "log",
        &count,
        "--ignore-missing",
        "--no-show-signature",
        &format,
    ];
    args.extend(heads.iter().map(String::as_str));
    args.push("--not");
    args.extend(known.iter().map(String::as_str));
    args.push("--");
    let commits = records(&run(repo, &args)?)
        .into_iter()
        .filter_map(|[sha, email, at, ct, author, parents, subject, agent]| {
            Some(Commit {
                sha: sha.to_string(),
                email: email.to_string(),
                authored: at.parse().ok()?,
                committed_ms: ct.parse::<i64>().ok()?.saturating_mul(1000),
                author: author.to_string(),
                merge: parents.contains(' '),
                subject: subject.to_string(),
                agent: agent.trim().to_string(),
                changes: String::new(),
            })
        })
        .collect();
    Some(commits)
}

fn head_key(repo: &Path, branch: &Option<String>) -> String {
    format!(
        "head:{}:{}",
        repo.display(),
        branch.as_deref().unwrap_or("")
    )
}

/// The branches that the watched agents of a project wait for.
pub fn branches(watched: &[Watched], product: &str) -> Vec<Option<String>> {
    let mut found: Vec<Option<String>> = watched
        .iter()
        .filter(|w| w.product == product)
        .flat_map(|w| &w.on)
        .filter_map(|(t, _)| match t {
            Trigger::Commit { branch } => Some(branch.clone()),
            _ => None,
        })
        .collect();
    found.sort();
    found.dedup();
    found
}

/// Drops the kept heads of each branch that no trigger of its project waits for, so a trigger
/// that is turned on again starts from the present heads.
pub fn forget_unwatched(c: &Connection, watched: &[Watched]) -> Result<()> {
    for (product, key) in store::keys(c, "head:")? {
        // A branch name has no `:`.
        let branch = key.rsplit_once(':').map(|(_, b)| b).unwrap_or_default();
        let branch = Some(branch.to_string()).filter(|b| !b.is_empty());
        if !branches(watched, &product).contains(&branch) {
            store::set_state(c, &product, &key, None)?;
        }
    }
    Ok(())
}

/// Reads one branch. `known` gives the heads that the last look kept. The first look keeps
/// them and finds no commit. `None`: the repo has no such branch, or git failed, so the kept
/// heads stay for the next look.
pub fn look(
    repo: &Path,
    branch: Option<String>,
    known: &dyn Fn(&str) -> Option<Vec<String>>,
) -> Option<Look> {
    let name = match &branch {
        Some(b) => b.clone(),
        None => main_branch(repo).ok()?,
    };
    let heads = heads(repo, &name);
    if heads.is_empty() {
        return None;
    }
    let key = head_key(repo, &branch);
    let mut commits = match known(&key) {
        Some(known) if known != heads => new_commits(repo, &heads, &known)?,
        _ => Vec::new(),
    };
    for commit in commits.iter_mut().take(SHOWN) {
        commit.changes = changes(repo, &commit.sha);
    }
    Some(Look {
        branch,
        key,
        heads,
        commits,
    })
}

/// The heads that a look kept.
pub fn known(c: &Connection, product: &str, key: &str) -> Option<Vec<String>> {
    let kept = store::state(c, product, key).ok()??;
    serde_json::from_str(&kept).ok()
}

/// Keeps the heads of a look, so that only what comes after counts. A branch that has kept
/// heads keeps them.
pub fn record_baseline(c: &Connection, product: &str, look: &Look) -> Result<()> {
    if known(c, product, &look.key).is_some() {
        return Ok(());
    }
    let kept = serde_json::to_string(&look.heads).unwrap_or_default();
    store::set_state(c, product, &look.key, Some(&kept))
}

/// Gives the new commits of a look to the agents that wait for its branch, and keeps its
/// heads, in the transaction of the caller. `live`: the core saw the branch move now. Else
/// the age of a commit is the age of the event.
pub fn record(
    c: &Connection,
    product: &str,
    watched: &[Watched],
    look: &Look,
    live: bool,
    now_ms: i64,
) -> Result<()> {
    let by_agent: BTreeMap<&str, Vec<String>> = watched
        .iter()
        .filter(|w| w.product == product)
        .map(|w| Ok((w.agent.id.as_str(), own_stories(c, product, &w.agent.id)?)))
        .collect::<Result<_>>()?;
    for w in watched.iter().filter(|w| w.product == product) {
        let since = w.on.iter().find_map(|(t, since)| match t {
            Trigger::Commit { branch } if *branch == look.branch => Some(*since),
            _ => None,
        });
        let Some(since) = since else {
            continue;
        };
        let stories = &by_agent[w.agent.id.as_str()];
        let mine = |commit: &Commit| {
            commit.agent == w.agent.id
                || stories.iter().any(|id| {
                    ["feat", "test"]
                        .iter()
                        .any(|kind| commit.subject.starts_with(&format!("{kind}({id}):")))
                })
        };
        // The merge of its own story brings nothing but itself and its own commits.
        let own = look.commits.iter().any(mine);
        for commit in look.commits.iter().rev() {
            if mine(commit) || (own && commit.merge) {
                continue;
            }
            // A commit that is older than the trigger, on a branch that moved now, is news.
            let at_ms = if live {
                now_ms
            } else {
                commit.committed_ms.min(now_ms)
            };
            let happened = Happened {
                key: format!(
                    "commit:{}:{}:{}",
                    commit.email, commit.authored, commit.subject
                ),
                at_ms,
                reason: Reason::Commit {
                    text: commit.subject.clone(),
                },
                detail: json!({
                    "commit": commit.sha,
                    "author": commit.author,
                    "subject": commit.subject,
                    "changes": commit.changes,
                }),
            };
            offer(c, w, since, &happened, now_ms)?;
        }
    }
    let kept = serde_json::to_string(&look.heads).unwrap_or_default();
    store::set_state(c, product, &look.key, Some(&kept))
}
