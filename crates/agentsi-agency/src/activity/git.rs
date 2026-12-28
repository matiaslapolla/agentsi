//! The commits and the branches of one repo, from a diff of its refs with the refs of the
//! last read. A read costs a few local `git` calls and no network.

use super::{Item, add, floor, person};
use crate::story::git::git_limited;
use agentsi_proto::activity_api::{ActivityEntry, ActivityRef, ActivityType, Actor, ActorKind};
use agentsi_store::Result;
use agentsi_store::activity as store;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Duration;

const LIMIT: Duration = Duration::from_secs(20);
/// The most commits of one read. More new commits than this at once: the newest ones.
pub const COMMITS: usize = 200;
/// Git writes this in the log of a remote-tracking ref after a push.
const PUSHED: &str = "update by push";

/// The refs of a repo at one read, kept until the next one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seen {
    /// The time of the first read, in milliseconds. A commit from before it is history.
    pub since_ms: i64,
    /// The commits that the branches, the remote branches and `HEAD` point at.
    pub tips: BTreeSet<String>,
    pub branches: BTreeSet<String>,
    /// The branch of `HEAD`. A detached head keeps the last one.
    pub current: Option<String>,
    pub head: Option<String>,
    pub remotes: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    pub sha: String,
    pub author: String,
    pub email: String,
    /// Seconds. A rebase keeps it.
    pub authored: i64,
    pub committed: i64,
    pub subject: String,
    pub trailers: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Branch {
    Created(String),
    Deleted(String),
    Switched(String),
}

/// What one read found.
#[derive(Debug, Clone, Default)]
pub struct Found {
    pub seen: Seen,
    pub commits: Vec<Commit>,
    pub branches: Vec<Branch>,
    /// The new commits of the remote branches that a push of this repo moved.
    pub pushed: Vec<String>,
}

fn run(repo: &Path, args: &[&str]) -> Option<String> {
    let env = [("GIT_OPTIONAL_LOCKS".to_string(), "0".to_string())];
    let out = git_limited(repo, args, &env, LIMIT);
    out.ok.then_some(out.stdout)
}

fn line(repo: &Path, args: &[&str]) -> Option<String> {
    run(repo, args)
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
}

/// The refs of the repo now. `None` when git cannot read it: the record then stays as it is.
fn refs(repo: &Path) -> Option<Seen> {
    let listed = run(
        repo,
        &[
            "for-each-ref",
            "--format=%(objectname) %(refname) %(symref)",
            "refs/heads",
            "refs/remotes",
        ],
    )?;
    let mut seen = Seen::default();
    for entry in listed.lines() {
        let mut words = entry.split_whitespace();
        let (Some(sha), Some(name), symref) = (words.next(), words.next(), words.next()) else {
            continue;
        };
        // `refs/remotes/origin/HEAD` points at another ref of the list.
        if symref.is_some() {
            continue;
        }
        seen.tips.insert(sha.to_string());
        if let Some(branch) = name.strip_prefix("refs/heads/") {
            seen.branches.insert(branch.to_string());
        } else {
            seen.remotes.insert(name.to_string(), sha.to_string());
        }
    }
    seen.head = line(repo, &["rev-parse", "-q", "--verify", "HEAD"]);
    seen.tips.extend(seen.head.clone());
    seen.current = line(repo, &["symbolic-ref", "-q", "--short", "HEAD"]);
    // A commit on a detached head of a linked worktree has no branch.
    let worktrees = run(repo, &["worktree", "list", "--porcelain"]).unwrap_or_default();
    for head in worktrees.lines().filter_map(|l| l.strip_prefix("HEAD ")) {
        if head.bytes().any(|b| b != b'0') {
            seen.tips.insert(head.to_string());
        }
    }
    Some(seen)
}

fn parse_log(out: &str) -> Vec<Commit> {
    out.split('\x1e')
        .filter_map(|record| {
            let mut f = record.trim_start_matches('\n').split('\x1f');
            Some(Commit {
                sha: f.next()?.to_string(),
                author: f.next()?.to_string(),
                email: f.next()?.to_string(),
                authored: f.next()?.parse().ok()?,
                committed: f.next()?.parse().ok()?,
                subject: f.next()?.to_string(),
                trailers: f.next()?.to_string(),
            })
        })
        .collect()
}

/// The commits that `tips` reach and `known` does not, newest first.
fn log(repo: &Path, tips: &[&str], known: &BTreeSet<String>) -> Option<Vec<Commit>> {
    if tips.is_empty() {
        return Some(Vec::new());
    }
    let count = format!("--max-count={COMMITS}");
    let mut args = vec![
        "log",
        &count,
        "--ignore-missing",
        "--format=%H%x1f%an%x1f%ae%x1f%at%x1f%ct%x1f%s%x1f\
         %(trailers:key=Co-authored-by,valueonly,separator=%x2C)%x1e",
    ];
    args.extend_from_slice(tips);
    args.push("--not");
    args.extend(known.iter().map(String::as_str));
    args.push("--");
    run(repo, &args).map(|out| parse_log(&out))
}

/// True when the last change of the remote-tracking ref was a push.
fn was_push(repo: &Path, name: &str) -> bool {
    line(repo, &["log", "-g", "-n", "1", "--format=%gs", name, "--"]).as_deref() == Some(PUSHED)
}

/// Reads the repo and compares it with the last read. A first read records nothing.
pub fn read(repo: &Path, last: Option<&Seen>, now_ms: i64) -> Option<Found> {
    let mut seen = refs(repo)?;
    let Some(last) = last else {
        seen.since_ms = now_ms;
        return Some(Found {
            seen,
            ..Found::default()
        });
    };
    seen.since_ms = last.since_ms;
    let new: Vec<&str> = seen
        .tips
        .difference(&last.tips)
        .map(String::as_str)
        .collect();
    let commits = log(repo, &new, &last.tips)?;
    let mut branches: Vec<Branch> = seen
        .branches
        .difference(&last.branches)
        .map(|b| Branch::Created(b.clone()))
        .collect();
    branches.extend(
        last.branches
            .difference(&seen.branches)
            .map(|b| Branch::Deleted(b.clone())),
    );
    match &seen.current {
        None => seen.current.clone_from(&last.current),
        // A new branch says so already.
        Some(now) if last.current.as_ref() != Some(now) && last.branches.contains(now) => {
            branches.push(Branch::Switched(now.clone()));
        }
        Some(_) => {}
    }
    let pushed = seen
        .remotes
        .iter()
        .filter(|(name, sha)| last.remotes.get(*name) != Some(sha) && was_push(repo, name))
        .map(|(_, sha)| sha.clone())
        .collect();
    Some(Found {
        seen,
        commits,
        branches,
        pushed,
    })
}

fn seen_key(repo: &Path) -> String {
    format!("git:{}", repo.display())
}

/// The refs of the last read of a repo of a project.
pub fn last(c: &Connection, product: &str, repo: &Path) -> Result<Option<Seen>> {
    Ok(store::state(c, product, &seen_key(repo))?.and_then(|v| serde_json::from_str(&v).ok()))
}

/// The agent that a commit names in a `Co-Authored-By` trailer.
fn co_agent(trailers: &str) -> Option<&'static str> {
    let text = trailers.to_ascii_lowercase();
    if text.contains("noreply@anthropic.com") {
        Some("Claude")
    } else if text.contains("noreply@openai.com") {
        Some("Codex")
    } else {
        None
    }
}

/// The key of a commit: what a rebase, a cherry-pick and a fetch of the same work keep.
fn commit_key(commit: &Commit) -> String {
    format!(
        "commit:{}:{}:{}",
        commit.email, commit.authored, commit.subject
    )
}

/// Records what a read found, and keeps its refs, in the transaction of the caller. So a
/// commit or a branch change is recorded once, also when the core stops in the middle.
pub fn record(
    c: &Connection,
    product: &str,
    repo: &Path,
    found: &Found,
    now_ms: i64,
) -> Result<Vec<ActivityEntry>> {
    let repo_text = repo.to_string_lossy().into_owned();
    let dropped = floor(c, product)?;
    // Git gives whole seconds.
    let first = found.seen.since_ms - found.seen.since_ms.rem_euclid(1000);
    let mut items = Vec::new();
    let mut rewritten = Vec::new();
    for commit in found.commits.iter().rev() {
        let authored = commit.authored.saturating_mul(1000);
        if authored < first || authored <= dropped {
            continue;
        }
        let open = ActivityRef::Commit {
            repo: repo_text.clone(),
            sha: commit.sha.clone(),
        };
        let key = commit_key(commit);
        rewritten.push((key.clone(), super::reference(&open)));
        let actor = match co_agent(&commit.trailers) {
            Some(name) => Actor {
                kind: ActorKind::Agent,
                name: name.into(),
            },
            None => person(&commit.author),
        };
        items.push(Item {
            kind: ActivityType::Commit,
            key,
            at_ms: commit.committed.saturating_mul(1000).min(now_ms),
            actor: Some(actor),
            text: commit.subject.clone(),
            state: None,
            open,
        });
    }
    for change in &found.branches {
        let (word, verb, name) = match change {
            Branch::Created(name) => ("created", "Created", name),
            Branch::Deleted(name) => ("deleted", "Deleted", name),
            Branch::Switched(name) => ("switched", "Switched to", name),
        };
        items.push(Item {
            kind: ActivityType::Branch,
            // The kept refs make a change happen once, so the time makes the key.
            key: format!("branch:{repo_text}:{word}:{name}:{now_ms}"),
            at_ms: now_ms,
            actor: None,
            text: format!("{verb} branch {name}"),
            state: Some(word.into()),
            open: ActivityRef::Branch {
                repo: repo_text.clone(),
                name: name.clone(),
            },
        });
    }
    let mut entries = add(c, product, &items)?;
    // A commit that was rewritten keeps its entry, which now opens the new commit.
    for (key, reference) in rewritten {
        entries.extend(store::set_ref(c, product, &key, &reference)?.and_then(super::entry));
    }
    let seen = serde_json::to_string(&found.seen).unwrap_or_default();
    store::set_state(c, product, &seen_key(repo), &seen)?;
    Ok(entries)
}
