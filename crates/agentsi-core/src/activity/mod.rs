//! The activity record in the core: it records what the terminals, the chat and the writes of
//! product data do, and gives each project its one line. The git watcher records commits and
//! branches ([`scan`]), and [`github`] records checks and pull requests.
//! Spec: `docs/specs/redesign-l1-activity.md`.
//!
//! Its thread waits for a message. A line that changed inside the gap is the only thing that
//! gives it a deadline, so a core at rest does not wake it.

pub mod github;

use crate::state::{Core, lock};
use agentsi_agency::activity::{self, Item, git};
use agentsi_agency::clock;
use agentsi_agency::registry::Registry;
use agentsi_proto::Event;
use agentsi_proto::activity_api::{
    ActivityEntry, ActivityEntryEvent, ActivityEntryParams, ActivityFact, ActivityLine,
    ActivityLineEvent, ActivityRef, ActivityType, Actor, ActorKind, CiState, GithubState,
};
use agentsi_proto::core_api::Topic;
use agentsi_proto::events::{DataChanged, ProgramState};
use agentsi_proto::threads_api::ThreadState;
use agentsi_store::Store;
use agentsi_store::activity as store;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

/// The shortest time between two `activity.line` events of one project.
pub const LINE_GAP: Duration = Duration::from_secs(15);

pub enum Msg {
    /// The core wrote data of a product.
    Sync(String),
    /// The program of a terminal reports a state.
    Agent(AgentReport),
    /// A terminal left, or its program stopped.
    Gone(String),
    /// A conversation changed its state.
    Chat {
        product: String,
        thread: String,
        /// The name of the provider of its agent.
        who: &'static str,
        state: ThreadState,
        /// A run ended with an answer. A stop and a time limit are no answer.
        answered: bool,
        message: Option<String>,
    },
    /// The permission requests of a conversation changed. `waits`: one waits for the owner.
    Asks {
        product: String,
        thread: String,
        waits: bool,
    },
    /// Something that the line of a project shows changed.
    Line(String),
    Stop,
}

pub struct AgentReport {
    pub terminal: String,
    pub product: Option<String>,
    pub cwd: String,
    pub name: String,
    pub state: ProgramState,
    pub message: Option<String>,
}

/// What runs now. It is not stored.
#[derive(Default)]
struct Live {
    /// The product and the state of each terminal that reported one.
    terminals: BTreeMap<String, (String, ProgramState)>,
    /// The product of each conversation that works.
    threads: BTreeMap<String, String>,
    /// The product of each conversation that waits for the owner.
    asks: BTreeMap<String, String>,
}

/// The line that the clients have, and when it was sent. A line with nothing to say starts no
/// gap.
struct Shown {
    line: ActivityLine,
    at: Option<Instant>,
}

pub struct Activity {
    tx: OnceLock<Sender<Msg>>,
    pub(crate) github: github::Handle,
    live: Mutex<Live>,
    shown: Mutex<HashMap<String, Shown>>,
    gap: Duration,
}

/// A time in milliseconds from the environment. Tests make the waits short with it.
fn wait_from_env(name: &str, default: Duration) -> Duration {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .map_or(default, Duration::from_millis)
}

impl Default for Activity {
    fn default() -> Activity {
        Activity {
            tx: OnceLock::new(),
            github: github::Handle::default(),
            live: Mutex::default(),
            shown: Mutex::default(),
            gap: wait_from_env("AGENTSI_ACTIVITY_LINE_MS", LINE_GAP),
        }
    }
}

impl Activity {
    /// Takes what the record needs from an event that the core sends.
    pub(crate) fn observe(&self, name: &str, params: &impl serde::Serialize) {
        if name != DataChanged::NAME {
            return;
        }
        if let Ok(params) = serde_json::to_value(params)
            && let Some(product) = params["product"].as_str()
        {
            self.send(Msg::Sync(product.to_string()));
        }
    }

    /// Gives the thread a message. Without a thread, as in a core that only serves a test,
    /// it goes nowhere. It never blocks.
    pub fn send(&self, msg: Msg) {
        if let Some(tx) = self.tx.get() {
            let _ = tx.send(msg);
        }
    }
}

impl Drop for Activity {
    fn drop(&mut self) {
        self.send(Msg::Stop);
    }
}

/// Starts the threads of the record. They end with the core.
pub fn start(core: &Arc<Core>) {
    let (tx, rx) = mpsc::channel();
    if core.activity.tx.set(tx).is_err() {
        return;
    }
    // The first read of a project that has none yet: what changed after this moment is news.
    let started = clock::now_ms();
    let weak = Arc::downgrade(core);
    let spawned = std::thread::Builder::new()
        .name("activity".into())
        .spawn(move || run(weak, rx, started));
    if let Err(e) = spawned {
        eprintln!("core: no activity record: {e}");
    }
    github::start(core);
}

fn run(core: Weak<Core>, inbox: Receiver<Msg>, started: i64) {
    // The projects whose line waits for the end of the gap.
    let mut pending: HashMap<String, Instant> = HashMap::new();
    if let Some(core) = core.upgrade() {
        for product in products(&core) {
            sync(&core, &product, started);
        }
    }
    loop {
        let msg = match pending.values().min() {
            None => match inbox.recv() {
                Ok(msg) => Some(msg),
                Err(_) => return,
            },
            Some(due) => match inbox.recv_timeout(due.saturating_duration_since(Instant::now())) {
                Ok(msg) => Some(msg),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            },
        };
        let Some(core) = core.upgrade() else {
            return;
        };
        let mut lines: HashSet<String> = HashSet::new();
        match msg {
            Some(Msg::Stop) => return,
            Some(Msg::Sync(product)) => sync(&core, &product, started),
            Some(Msg::Agent(report)) => lines.extend(agent(&core, report)),
            Some(Msg::Gone(terminal)) => {
                let gone = lock(&core.activity.live).terminals.remove(&terminal);
                lines.extend(gone.map(|(product, _)| product));
            }
            Some(Msg::Chat {
                product,
                thread,
                who,
                state,
                answered,
                message,
            }) => {
                chat(&core, &product, thread, who, (state, answered), message);
                lines.insert(product);
            }
            Some(Msg::Asks {
                product,
                thread,
                waits,
            }) => {
                asks(&core, &product, thread, waits);
                lines.insert(product);
            }
            Some(Msg::Line(product)) => {
                lines.insert(product);
            }
            None => {}
        }
        let now = Instant::now();
        lines.extend(
            pending
                .iter()
                .filter(|(_, due)| **due <= now)
                .map(|(p, _)| p.clone()),
        );
        for product in lines {
            match publish_line(&core, &product) {
                Some(due) => pending.insert(product, due),
                None => pending.remove(&product),
            };
        }
    }
}

fn products(core: &Core) -> Vec<String> {
    core.registry().map_or_else(
        |_| Vec::new(),
        |r| r.products.into_iter().map(|p| p.id).collect(),
    )
}

/// Publishes new or changed entries of a project, and lets its line follow.
pub(crate) fn published(core: &Core, product: &str, entries: Vec<ActivityEntry>) {
    if entries.is_empty() {
        return;
    }
    core.triggers.entries(product, &entries);
    for entry in entries {
        core.publish::<ActivityEntryEvent>(&ActivityEntryParams { entry });
    }
    core.activity.send(Msg::Line(product.to_string()));
}

/// Records the tickets, stories and meetings of a product that changed.
fn sync(core: &Core, product: &str, started: i64) {
    let (Ok(Some(db)), Some(registry)) = (core.store(), core.registry().ok()) else {
        return;
    };
    let owner = registry.owner.name.clone();
    if registry.product(product).is_err() {
        return;
    }
    let p = product.to_string();
    match db.write(move |tx| activity::sync(tx, &p, &owner, started)) {
        Ok(entries) => published(core, product, entries),
        Err(e) => eprintln!("core: the activity of {product} was not recorded: {e}"),
    }
}

/// Records one item of a product.
fn record(core: &Core, db: &Store, product: &str, item: Item) {
    let p = product.to_string();
    match db.write(move |tx| activity::add(tx, &p, &[item])) {
        Ok(entries) => published(core, product, entries),
        Err(e) => eprintln!("core: the activity of {product} was not recorded: {e}"),
    }
}

/// Keeps the state of a terminal, and records a change to a state that says something: it
/// waits for the owner, it finished or it failed. Gives the product.
fn agent(core: &Core, report: AgentReport) -> Option<String> {
    let product = match report.product {
        Some(product) => product,
        None => core
            .registry()
            .ok()?
            .detect(Path::new(&report.cwd))?
            .id
            .clone(),
    };
    let before = lock(&core.activity.live)
        .terminals
        .insert(report.terminal.clone(), (product.clone(), report.state));
    if before.is_some_and(|(_, state)| state == report.state) {
        return Some(product);
    }
    let name = report.name;
    let message = report.message.map(|m| format!(": {m}")).unwrap_or_default();
    let (state, text) = match report.state {
        ProgramState::Blocked => ("blocked", format!("{name} needs you{message}")),
        ProgramState::Done => ("done", format!("{name} finished{message}")),
        ProgramState::Error => ("error", format!("{name} failed{message}")),
        ProgramState::Working | ProgramState::Idle => return Some(product),
    };
    if let Ok(Some(db)) = core.store() {
        let now = clock::now_ms();
        let item = Item {
            kind: ActivityType::Agent,
            key: format!("agent:{}:{state}:{now}", report.terminal),
            at_ms: now,
            actor: Some(Actor {
                kind: ActorKind::Agent,
                name,
            }),
            text,
            state: Some(state.into()),
            open: ActivityRef::Terminal {
                id: report.terminal,
            },
        };
        record(core, &db, &product, item);
    }
    Some(product)
}

/// Records that a conversation waits for the owner, one time for all its requests.
fn asks(core: &Core, product: &str, thread: String, waits: bool) {
    {
        let mut live = lock(&core.activity.live);
        if !waits {
            live.asks.remove(&thread);
            return;
        }
        if live.asks.insert(thread.clone(), product.into()).is_some() {
            return;
        }
    }
    if let Ok(Some(db)) = core.store() {
        let now = clock::now_ms();
        let item = Item {
            kind: ActivityType::Agent,
            key: format!("chat:{thread}:blocked:{now}"),
            at_ms: now,
            actor: None,
            text: "An agent asks for a permission in the chat".into(),
            state: Some("blocked".into()),
            open: ActivityRef::Chat {
                thread: Some(thread),
            },
        };
        record(core, &db, product, item);
    }
}

/// Records the end of an answer in a conversation, or its failure.
fn chat(
    core: &Core,
    product: &str,
    thread: String,
    who: &str,
    (state, answered): (ThreadState, bool),
    message: Option<String>,
) {
    {
        let mut live = lock(&core.activity.live);
        if state == ThreadState::Working {
            live.threads.insert(thread, product.to_string());
            return;
        }
        live.threads.remove(&thread);
    }
    let (word, text) = match state {
        ThreadState::Idle if answered => ("done", format!("{who} answered in the chat")),
        ThreadState::Failed => (
            "error",
            format!("The chat failed: {}", message.unwrap_or_default()),
        ),
        _ => return,
    };
    if let Ok(Some(db)) = core.store() {
        let now = clock::now_ms();
        let item = Item {
            kind: ActivityType::Agent,
            key: format!("chat:{thread}:{word}:{now}"),
            at_ms: now,
            actor: Some(Actor {
                kind: ActorKind::Agent,
                name: who.into(),
            }),
            text,
            state: Some(word.into()),
            open: ActivityRef::Chat {
                thread: Some(thread),
            },
        };
        record(core, &db, product, item);
    }
}

/// The head commit of the first repo of a project, from the last read of the git watcher.
fn head(db: &Store, product: &str) -> Option<String> {
    let registry = db.read(Registry::load).ok()?;
    let first = PathBuf::from(registry.product(product).ok()?.paths.first()?);
    let repo = first.canonicalize().unwrap_or(first);
    db.read(|c| git::last(c, product, &repo))
        .ok()
        .flatten()?
        .head
}

/// The line of a project now: one fact, by rank. It needs the owner, it failed, an agent
/// works, or the last commit.
fn line(core: &Core, product: &str) -> ActivityLine {
    let db = core.store().ok().flatten();
    let ci = db.as_ref().and_then(|db| {
        let key = activity::github::check_key(&head(db, product)?);
        db.read(|c| store::by_key(c, product, &key))
            .ok()
            .flatten()
            .and_then(activity::entry)
    });
    let ci_state = ci
        .as_ref()
        .and_then(|e| CiState::parse(e.state.as_deref()?));
    let say = |fact, text: String, open| ActivityLine {
        product: product.to_string(),
        fact,
        text,
        open,
        ci: ci_state,
    };
    let terminal = |id: &String| Some(ActivityRef::Terminal { id: id.clone() });
    {
        let live = lock(&core.activity.live);
        let in_state = |state: ProgramState| -> Vec<&String> {
            live.terminals
                .iter()
                .filter(|(_, (p, s))| p == product && *s == state)
                .map(|(id, _)| id)
                .collect()
        };
        let blocked = in_state(ProgramState::Blocked);
        let mut chats = live.asks.iter().filter(|(_, p)| *p == product);
        let chat = chats.next().map(|(id, _)| ActivityRef::Chat {
            thread: Some(id.clone()),
        });
        let count = blocked.len() + usize::from(chat.is_some()) + chats.count();
        if count > 0 {
            let text = match count {
                1 => "1 agent needs you".to_string(),
                n => format!("{n} agents need you"),
            };
            let open = blocked.first().and_then(|id| terminal(id)).or(chat);
            return say(ActivityFact::NeedsYou, text, open);
        }
        if ci_state == Some(CiState::Failed) {
            let open = ci.as_ref().map(|e| e.open.clone());
            return say(ActivityFact::Failed, "CI failed".into(), open);
        }
        if let Some(first) = in_state(ProgramState::Error).first() {
            return say(
                ActivityFact::Failed,
                "An agent failed".into(),
                terminal(first),
            );
        }
        let working = in_state(ProgramState::Working);
        let mut chats = live.threads.iter().filter(|(_, p)| *p == product);
        let chat = chats.next().map(|(id, _)| id.clone());
        let count = working.len() + usize::from(chat.is_some()) + chats.count();
        if count > 0 {
            let text = match count {
                1 => "1 agent works".to_string(),
                n => format!("{n} agents work"),
            };
            let open = working
                .first()
                .and_then(|id| terminal(id))
                .or(Some(ActivityRef::Chat { thread: chat }));
            return say(ActivityFact::Working, text, open);
        }
    }
    let commit = db
        .and_then(|db| {
            db.read(|c| store::latest(c, product, "commit"))
                .ok()
                .flatten()
        })
        .and_then(activity::entry);
    match commit {
        Some(commit) => say(ActivityFact::Commit, commit.text, Some(commit.open)),
        None => say(ActivityFact::None, String::new(), None),
    }
}

/// Sends the line of a project when it changed, at most once in the gap. Gives the time of
/// the next try when the change has to wait.
fn publish_line(core: &Core, product: &str) -> Option<Instant> {
    let now_line = line(core, product);
    let mut shown = lock(&core.activity.shown);
    let before = shown.get(product);
    let unchanged = match before {
        Some(s) => s.line == now_line,
        None => now_line.fact == ActivityFact::None && now_line.ci.is_none(),
    };
    if unchanged {
        return None;
    }
    if let Some(at) = before.and_then(|s| s.at) {
        let due = at + core.activity.gap;
        if Instant::now() < due {
            return Some(due);
        }
    }
    core.publish::<ActivityLineEvent>(&now_line);
    shown.insert(
        product.to_string(),
        Shown {
            line: now_line,
            at: Some(Instant::now()),
        },
    );
    None
}

/// The line that the clients have, so a read never changes it more often than the events do.
pub(crate) fn shown_line(core: &Core, product: &str) -> ActivityLine {
    if let Some(s) = lock(&core.activity.shown).get(product) {
        return s.line.clone();
    }
    let now_line = line(core, product);
    let mut shown = lock(&core.activity.shown);
    let kept = shown.entry(product.to_string()).or_insert_with(|| Shown {
        at: (now_line.fact != ActivityFact::None).then(Instant::now),
        line: now_line,
    });
    kept.line.clone()
}

/// Reads the refs of one repo of a product and records its new commits and branch changes.
/// The git watcher calls it, on its thread.
pub(crate) fn scan(core: &Core, product: &str, repo: &Path) {
    let Ok(Some(db)) = core.store() else {
        return;
    };
    let Ok(last) = db.read(|c| git::last(c, product, repo)) else {
        return;
    };
    let now = clock::now_ms();
    let Some(found) = git::read(repo, last.as_ref(), now) else {
        return;
    };
    if last.as_ref() == Some(&found.seen) {
        return;
    }
    let pushed = found.pushed.clone();
    let (p, r) = (product.to_string(), repo.to_path_buf());
    match db.write(move |tx| git::record(tx, &p, &r, &found, now)) {
        Ok(entries) => published(core, product, entries),
        Err(e) => eprintln!("core: the commits of {product} were not recorded: {e}"),
    }
    // The head may be another one, and the line shows its checks.
    core.activity.send(Msg::Line(product.to_string()));
    core.triggers.scanned(product, repo);
    if !pushed.is_empty()
        && (core.has_subscriber(Topic::Activity) || core.triggers.wants_checks(product))
    {
        core.activity.github.pushed(product, repo, pushed);
    }
}

/// Whether the stored switch lets the core ask GitHub. It is on until the owner turns it off.
pub(crate) fn github_on(db: &Store) -> agentsi_store::Result<bool> {
    Ok(db.read(|c| store::state(c, "", "github"))?.as_deref() != Some("off"))
}

/// The GitHub state of a product, from the last answer.
pub(crate) fn github_state(core: &Core, product: &str) -> GithubState {
    core.activity.github.state(product)
}
