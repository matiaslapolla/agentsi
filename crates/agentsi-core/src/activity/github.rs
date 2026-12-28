//! The thread that asks GitHub through `gh`: when a project opens, after a push, and each
//! 60 s only while a check runs. Requests never wait for it. The stored switch is read before
//! each call, and off means that no program runs.

use crate::state::{Core, lock};
use agentsi_agency::activity::{git, github};
use agentsi_agency::clock;
use agentsi_agency::registry::Registry;
use agentsi_proto::activity_api::{ActivityGithubEvent, ActivityGithubParams, GithubState};
use agentsi_proto::core_api::Topic;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

/// The time between two reads of a repo while a check of it runs.
const EVERY: Duration = Duration::from_secs(60);
/// An open of a project that was read this short ago asks nothing.
const FRESH: Duration = Duration::from_secs(10);
/// A check with no news for this long is not one that runs: GitHub cancels a queued job after
/// a day.
const STUCK_MS: i64 = 24 * 60 * 60 * 1000;
/// The reads of a running check that may fail to reach GitHub before the core stops asking.
const OFFLINE_TRIES: u32 = 3;

pub enum Msg {
    /// A project opened.
    Open(String),
    /// A push moved remote branches of a repo to these commits.
    Push(String, PathBuf, Vec<String>),
    /// The owner set the switch.
    Switch(bool),
    Stop,
}

#[derive(Default)]
pub struct Handle {
    tx: OnceLock<Sender<Msg>>,
    /// The state of each repo of each product that was asked.
    states: Mutex<HashMap<String, BTreeMap<PathBuf, GithubState>>>,
}

/// One state for a project with several repos: one that answers wins, then one that failed,
/// and a repo with no GitHub remote says the least.
fn of_repos(repos: &BTreeMap<PathBuf, GithubState>) -> GithubState {
    let states = repos.values().copied();
    states
        .clone()
        .find(|s| *s == GithubState::Ok)
        .or_else(|| states.clone().find(|s| *s != GithubState::NoRemote))
        .or_else(|| states.clone().next())
        .unwrap_or(GithubState::Unchecked)
}

impl Handle {
    pub(crate) fn send(&self, msg: Msg) {
        if let Some(tx) = self.tx.get() {
            let _ = tx.send(msg);
        }
    }

    pub(crate) fn pushed(&self, product: &str, repo: &Path, heads: Vec<String>) {
        self.send(Msg::Push(product.to_string(), repo.to_path_buf(), heads));
    }

    pub(crate) fn state(&self, product: &str) -> GithubState {
        lock(&self.states)
            .get(product)
            .map_or(GithubState::Unchecked, of_repos)
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.send(Msg::Stop);
    }
}

pub(super) fn start(core: &Arc<Core>) {
    let (tx, rx) = mpsc::channel();
    if core.activity.github.tx.set(tx).is_err() {
        return;
    }
    let every = super::wait_from_env("AGENTSI_GH_EVERY_MS", EVERY);
    let weak = Arc::downgrade(core);
    let spawned = std::thread::Builder::new()
        .name("activity-github".into())
        .spawn(move || {
            Worker {
                core: weak,
                every,
                polls: HashMap::new(),
                read: HashMap::new(),
            }
            .run(rx)
        });
    if let Err(e) = spawned {
        eprintln!("core: no GitHub checks: {e}");
    }
}

/// A repo that the worker reads again.
struct Poll {
    due: Instant,
    /// The reads in a row that did not reach GitHub.
    failed: u32,
}

#[derive(Clone, Copy, PartialEq)]
enum Why<'a> {
    Open,
    /// The pushed commits.
    Push(&'a [String]),
    Poll,
}

struct Worker {
    core: Weak<Core>,
    every: Duration,
    polls: HashMap<(String, PathBuf), Poll>,
    /// When each repo gave its last answer.
    read: HashMap<(String, PathBuf), Instant>,
}

/// The repos of a product, as the git watcher names them.
fn repos(product: &str) -> Vec<PathBuf> {
    let Some(registry) = agentsi_store::paths::data_root(None)
        .ok()
        .and_then(|root| Registry::load(&root).ok())
    else {
        return Vec::new();
    };
    let Ok(product) = registry.product(product) else {
        return Vec::new();
    };
    product
        .paths
        .iter()
        .map(PathBuf::from)
        .map(|p| p.canonicalize().unwrap_or(p))
        .filter(|p| p.is_dir())
        .collect()
}

impl Worker {
    fn run(mut self, inbox: Receiver<Msg>) {
        loop {
            let msg = match self.polls.values().map(|p| p.due).min() {
                None => match inbox.recv() {
                    Ok(msg) => Some(msg),
                    Err(_) => return,
                },
                Some(due) => {
                    match inbox.recv_timeout(due.saturating_duration_since(Instant::now())) {
                        Ok(msg) => Some(msg),
                        Err(RecvTimeoutError::Timeout) => None,
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
            };
            let Some(core) = self.core.upgrade() else {
                return;
            };
            match msg {
                Some(Msg::Stop) => return,
                Some(Msg::Open(product)) => {
                    for repo in repos(&product) {
                        let fresh = self
                            .read
                            .get(&(product.clone(), repo.clone()))
                            .is_some_and(|at| at.elapsed() < FRESH);
                        if !fresh {
                            self.fetch(&core, &product, &repo, Why::Open);
                        }
                    }
                }
                Some(Msg::Push(product, repo, heads)) => {
                    self.fetch(&core, &product, &repo, Why::Push(&heads))
                }
                Some(Msg::Switch(on)) => self.switch(&core, on),
                None => {}
            }
            let now = Instant::now();
            let due: Vec<(String, PathBuf)> = self
                .polls
                .iter()
                .filter(|(_, p)| p.due <= now)
                .map(|(key, _)| key.clone())
                .collect();
            for key in due {
                // With no client, no one waits for the check. The next open reads it.
                if core.has_subscriber(Topic::Activity) {
                    self.fetch(&core, &key.0, &key.1, Why::Poll);
                } else {
                    self.polls.remove(&key);
                }
            }
        }
    }

    fn switch(&mut self, core: &Core, on: bool) {
        self.polls.clear();
        self.read.clear();
        let asked: Vec<(String, PathBuf)> = lock(&core.activity.github.states)
            .iter()
            .flat_map(|(p, repos)| repos.keys().map(|r| (p.clone(), r.clone())))
            .collect();
        let state = if on {
            GithubState::Unchecked
        } else {
            GithubState::Off
        };
        for (product, repo) in asked {
            set_state(core, &product, &repo, state);
        }
    }

    fn fetch(&mut self, core: &Core, product: &str, repo: &Path, why: Why) {
        let key = (product.to_string(), repo.to_path_buf());
        let before = self.polls.remove(&key);
        let Ok(Some(db)) = core.store() else {
            return;
        };
        let on = || super::github_on(&db).unwrap_or(false);
        if !on() {
            set_state(core, product, repo, GithubState::Off);
            return;
        }
        // The owner can turn the switch off while `gh` runs.
        let answer = github::read(repo, github::LIMIT, &on);
        if !on() {
            return;
        }
        let report = match answer {
            Ok(Some(report)) => report,
            Ok(None) => return,
            Err(state) => {
                set_state(core, product, repo, state);
                let failed = before.map_or(0, |p| p.failed) + 1;
                if why == Why::Poll && state == GithubState::Offline && failed < OFFLINE_TRIES {
                    let due = Instant::now() + self.every;
                    self.polls.insert(key, Poll { due, failed });
                }
                return;
            }
        };
        self.read.insert(key.clone(), Instant::now());
        let head = db
            .read(|c| git::last(c, product, repo))
            .ok()
            .flatten()
            .and_then(|seen| seen.head);
        let now = clock::now_ms();
        let pending = report
            .checks
            .iter()
            .any(|c| c.running && now - c.updated_ms < STUCK_MS);
        // GitHub can take a moment to start the checks of a push: ask one time more.
        let not_yet = matches!(why, Why::Push(heads)
            if heads.iter().any(|h| report.checks.iter().all(|c| c.sha != *h)));
        let (p, r) = (product.to_string(), repo.to_path_buf());
        let written = db
            .write(move |tx| github::record(tx, &p, &r, &report, head.as_deref(), clock::now_ms()));
        match written {
            Ok(entries) => super::published(core, product, entries),
            Err(e) => eprintln!("core: the checks of {product} were not recorded: {e}"),
        }
        set_state(core, product, repo, GithubState::Ok);
        if pending || not_yet {
            let due = Instant::now() + self.every;
            self.polls.insert(key, Poll { due, failed: 0 });
        }
    }
}

/// Keeps the state of a repo, and sends `activity.github` when the state of its project
/// changed. So a failure says so once.
fn set_state(core: &Core, product: &str, repo: &Path, state: GithubState) {
    let changed = {
        let mut states = lock(&core.activity.github.states);
        let repos = states.entry(product.to_string()).or_default();
        let before = of_repos(repos);
        repos.insert(repo.to_path_buf(), state);
        let after = of_repos(repos);
        (before != after).then_some(after)
    };
    if let Some(state) = changed {
        core.publish::<ActivityGithubEvent>(&ActivityGithubParams {
            product: product.to_string(),
            state,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_repo_that_answers_speaks_for_its_project() {
        let of = |states: &[GithubState]| {
            of_repos(
                &states
                    .iter()
                    .enumerate()
                    .map(|(i, s)| (PathBuf::from(format!("/{i}")), *s))
                    .collect(),
            )
        };
        use GithubState::*;
        assert_eq!(of(&[]), Unchecked);
        assert_eq!(of(&[NoRemote, Ok]), Ok);
        assert_eq!(of(&[NoRemote, Offline]), Offline);
        assert_eq!(of(&[NoRemote]), NoRemote);
    }
}
