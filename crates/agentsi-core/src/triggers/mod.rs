//! The triggers in the core: it takes what the activity record and the git watcher see, keeps
//! the time of the schedules, and starts the runs within their limits. Nothing here polls: the
//! thread waits for a message, a change of the time zone, or the one time of the next start.
//! Spec: `docs/specs/redesign-t1-triggers.md`.

mod wait;

use crate::state::{Core, lock};
use agentsi_agency::activity::{self as record, Item};
use agentsi_agency::agents::Agent;
use agentsi_agency::clock;
use agentsi_agency::meeting::{Cancel, product_cwd};
use agentsi_agency::prompt_inputs::memory_for_prompt;
use agentsi_agency::provider::{CODEX_TURN_TOKENS, ProviderId, Providers};
use agentsi_agency::registry::Registry;
use agentsi_agency::triggers::clock::{System, Zone, latest_slot, midnight, next_slot};
use agentsi_agency::triggers::{self as rules, Happened, Watched};
use agentsi_proto::Event;
use agentsi_proto::activity_api::{ActivityEntry, ActivityRef, ActivityType, Actor, ActorKind};
use agentsi_proto::agents_api::{ProviderStateKind, Trigger};
use agentsi_proto::events::DataChanged;
use agentsi_proto::triggers_api::{
    Mark, RUN_MINUTES, RUN_USD, Reason, RunState, STARTS_A_DAY, TriggerLimits, TriggerRun,
    TriggersRunEvent, TriggersRunParams,
};
use agentsi_store::Store;
use agentsi_store::triggers as store;
use rusqlite::Connection;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock, Weak};

/// The time after the first event of an agent in which more events join its run.
const QUIET_MS: i64 = 60_000;

enum Msg {
    /// New entries of the activity record.
    Entries(String, Vec<ActivityEntry>),
    /// The git watcher read the refs of a repo.
    Scan(String, PathBuf),
    /// Something that says what is watched changed, or a run ended.
    Reload,
    Stop,
}

struct Active {
    id: i64,
    cancel: Cancel,
    /// The owner started it.
    tried: bool,
}

#[derive(Default)]
pub struct Triggers {
    tx: OnceLock<(Sender<Msg>, UnixStream)>,
    /// The runs that run, by project and agent.
    active: Mutex<HashMap<(String, String), Active>>,
    /// A commit trigger is on, so the git watcher reads also with no client.
    commits: AtomicBool,
    /// The projects with a check trigger that is on: GitHub is asked also with no client.
    checks: Mutex<HashSet<String>>,
}

impl Triggers {
    fn send(&self, msg: Msg) {
        if let Some((tx, waker)) = self.tx.get()
            && tx.send(msg).is_ok()
        {
            // A full socket has a wake in it already.
            let _ = (&*waker).write(&[1]);
        }
    }

    pub(crate) fn reload(&self) {
        self.send(Msg::Reload);
    }

    /// Takes what the triggers need from an event that the core sends. It never blocks.
    pub(crate) fn observe(&self, name: &str) {
        if name == DataChanged::NAME {
            self.reload();
        }
    }

    pub(crate) fn entries(&self, product: &str, entries: &[ActivityEntry]) {
        let wanted = |e: &ActivityEntry| matches!(e.kind, ActivityType::Ci | ActivityType::Ticket);
        if entries.iter().any(wanted) {
            self.send(Msg::Entries(product.to_string(), entries.to_vec()));
        }
    }

    pub(crate) fn scanned(&self, product: &str, repo: &Path) {
        if self.wants_commits() {
            self.send(Msg::Scan(product.to_string(), repo.to_path_buf()));
        }
    }

    pub(crate) fn wants_commits(&self) -> bool {
        self.commits.load(Ordering::Relaxed)
    }

    pub(crate) fn wants_checks(&self, product: &str) -> bool {
        lock(&self.checks).contains(product)
    }

    /// Stops a run. False when it does not run.
    pub(crate) fn stop(&self, id: i64) -> bool {
        lock(&self.active)
            .values()
            .find(|a| a.id == id)
            .inspect(|a| a.cancel.cancel())
            .is_some()
    }

    /// Stops the runs of a project whose rows a delete removes. `None`: of all projects.
    pub(crate) fn end_product(&self, product: Option<&str>) {
        lock(&self.active)
            .iter()
            .filter(|((p, _), _)| product.is_none_or(|wanted| wanted == p))
            .for_each(|(_, run)| run.cancel.cancel());
    }

    /// Ends the runs that a trigger started. A try is a press of the owner, and goes on.
    pub(crate) fn end_started(&self) {
        lock(&self.active)
            .values()
            .filter(|run| !run.tried)
            .for_each(|run| run.cancel.cancel());
    }

    pub(crate) fn running(&self, product: &str, agent: &str) -> bool {
        lock(&self.active).contains_key(&(product.to_string(), agent.to_string()))
    }
}

impl Drop for Triggers {
    fn drop(&mut self) {
        self.send(Msg::Stop);
    }
}

/// Starts the thread, which first ends the runs that a stopped core left. It ends with the
/// core.
pub fn start(core: &Arc<Core>) {
    let (wait, waker) = match wait::Wait::new() {
        Ok(w) => w,
        Err(e) => {
            eprintln!("core: no triggers: {e}");
            return;
        }
    };
    let (tx, rx) = mpsc::channel();
    if core.triggers.tx.set((tx, waker)).is_err() {
        return;
    }
    // Nothing here reads the database: the socket is not watched yet.
    let started = clock::now_ms();
    let weak = Arc::downgrade(core);
    let spawned = std::thread::Builder::new()
        .name("triggers".into())
        .spawn(move || run(weak, rx, wait, started));
    if let Err(e) = spawned {
        eprintln!("core: no triggers: {e}");
    }
}

/// The store, and only when a database exists: the triggers never make one.
fn db(core: &Core) -> Option<Arc<Store>> {
    core.store().ok().flatten()
}

/// What is watched now. Nothing while the switch for all triggers is off.
fn watched(c: &Connection) -> agentsi_store::Result<Vec<Watched>> {
    if !rules::enabled(c)? {
        return Ok(Vec::new());
    }
    rules::watched(c)
}

fn watched_now(core: &Core) -> Vec<Watched> {
    db(core)
        .and_then(|db| db.read(watched).ok())
        .unwrap_or_default()
}

/// Tells the git watcher and the GitHub reads what the triggers wait for.
pub(crate) fn refresh(core: &Core) {
    if let Some(db) = db(core)
        && let Err(e) = db.write(|tx| rules::prune(tx))
    {
        eprintln!("core: the triggers were not tidied: {e}");
    }
    let watched = watched_now(core);
    let has = |w: &Watched, f: fn(&Trigger) -> bool| w.on.iter().any(|(t, _)| f(t));
    let commits = watched
        .iter()
        .any(|w| has(w, |t| matches!(t, Trigger::Commit { .. })));
    *lock(&core.triggers.checks) = watched
        .iter()
        .filter(|w| has(w, |t| matches!(t, Trigger::Ci { .. })))
        .map(|w| w.product.clone())
        .collect();
    if core.triggers.commits.swap(commits, Ordering::Relaxed) != commits {
        core.git_watch.reload();
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Look {
    /// Keeps the heads of a branch that has none yet.
    Baseline,
    /// What moved while the core did not look.
    CatchUp,
    /// What the git watcher saw move now.
    Live,
}

/// Reads the watched branches of one repo.
fn look(db: &Store, watched: &[Watched], product: &str, repo: &Path, how: Look) {
    for branch in rules::git::branches(watched, product) {
        let known = |key: &str| {
            db.read(|c| Ok(rules::git::known(c, product, key)))
                .ok()
                .flatten()
        };
        // A baseline reads no commit, so it takes the heads as unknown.
        let none = |_: &str| None;
        let found = match how {
            Look::Baseline => rules::git::look(repo, branch, &none),
            _ => rules::git::look(repo, branch, &known),
        };
        let Some(found) = found else {
            continue;
        };
        let (p, watched, now) = (product.to_string(), watched.to_vec(), clock::now_ms());
        let written = db.write(move |tx| match how {
            Look::Baseline => rules::git::record_baseline(tx, &p, &found),
            _ => rules::git::record(tx, &p, &watched, &found, how == Look::Live, now),
        });
        if let Err(e) = written {
            eprintln!("core: the triggers of {product} missed a commit: {e}");
        }
    }
}

/// Reads the watched branches of every repo.
fn look_all(core: &Core, how: Look) {
    let Some(db) = db(core) else {
        return;
    };
    let watched = watched_now(core);
    let products: HashSet<&str> = watched.iter().map(|w| w.product.as_str()).collect();
    for product in products {
        for repo in crate::activity::github::repos(core, product) {
            look(&db, &watched, product, &repo, how);
        }
    }
}

/// Keeps the heads of the branches that a trigger watches from now on.
pub(crate) fn baseline(core: &Core) {
    look_all(core, Look::Baseline);
}

fn quiet_ms() -> i64 {
    std::env::var("AGENTSI_TRIGGERS_QUIET_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(QUIET_MS)
}

fn run(core: Weak<Core>, inbox: Receiver<Msg>, mut wait: wait::Wait, started: i64) {
    let quiet = quiet_ms();
    // When the thread saw each event that waits.
    let mut seen: HashMap<i64, i64> = HashMap::new();
    if let Some(core) = core.upgrade() {
        if let Some(db) = db(&core)
            && let Err(e) = db.write(move |tx| store::fail_left_running(tx, started))
        {
            eprintln!("core: the runs of before were not ended: {e}");
        }
        refresh(&core);
        look_all(&core, Look::CatchUp);
    }
    loop {
        let Some(strong) = core.upgrade() else {
            return;
        };
        let due = tick(&strong, &mut seen, quiet);
        wait.watch_zone(due.schedules);
        // The thread does not keep the core while it waits.
        drop(strong);
        wait.until(due.next_ms);
        let Some(core) = core.upgrade() else {
            return;
        };
        for msg in inbox.try_iter() {
            match msg {
                Msg::Stop => return,
                Msg::Reload => refresh(&core),
                Msg::Scan(product, repo) => {
                    if let Some(db) = db(&core) {
                        let watched = watched_now(&core);
                        look(&db, &watched, &product, &repo, Look::Live);
                    }
                }
                Msg::Entries(product, entries) => {
                    let Some(db) = db(&core) else {
                        continue;
                    };
                    let written = db.write(move |tx| {
                        let watched = watched(tx)?;
                        rules::from_entries(tx, &product, &watched, &entries, clock::now_ms())
                    });
                    if let Err(e) = written {
                        eprintln!("core: the triggers missed an event: {e}");
                    }
                }
            }
        }
    }
}

struct Due {
    next_ms: Option<i64>,
    schedules: bool,
}

/// Keeps the schedules that are due, as events.
fn schedules(c: &Connection, watched: &[Watched], now: i64) -> agentsi_store::Result<()> {
    for w in watched {
        for (trigger, since) in &w.on {
            let Trigger::Schedule { days, at } = trigger else {
                continue;
            };
            let Some(slot) = latest_slot(&System, days, at, now) else {
                continue;
            };
            let key_of = |date: &str| format!("schedule:{}:{date}", rules::text_of(trigger));
            let key = key_of(&slot.date);
            if slot.ms < *since || store::has_event(c, &w.product, &w.agent.id, &key)? {
                continue;
            }
            let words = rules::words(trigger);
            // The one before this one did not run either: the computer was off for longer.
            if let Some(before) = latest_slot(&System, days, at, slot.ms - 1)
                && before.ms >= *since
                && !store::has_event(c, &w.product, &w.agent.id, &key_of(&before.date))?
            {
                let text = format!(
                    "Starts of \"{words}\" up to {} were missed, for example while the computer \
                     was off. Only the newest one can run.",
                    before.date
                );
                rules::note(c, &w.product, &w.agent.id, Some(&text))?;
            }
            let happened = Happened {
                key,
                at_ms: slot.ms,
                reason: Reason::Schedule {
                    text: words.clone(),
                },
                detail: Value::Null,
            };
            if !rules::offer(c, w, *since, &happened, now)? && now - slot.ms >= rules::STALE_MS {
                let text = format!(
                    "\"{words}\" of {} was missed by more than 12 hours, for example while the \
                     computer was off, so it did not run.",
                    slot.date
                );
                rules::note(c, &w.product, &w.agent.id, Some(&text))?;
            }
        }
    }
    Ok(())
}

/// Starts what is due, and gives the time of the next thing that is not.
fn tick(core: &Arc<Core>, seen: &mut HashMap<i64, i64>, quiet: i64) -> Due {
    let idle = Due {
        next_ms: None,
        schedules: false,
    };
    let Some(db) = db(core) else {
        return idle;
    };
    let now = clock::now_ms();
    let watched = watched_now(core);
    let scheduled: Vec<(&[agentsi_proto::agents_api::Weekday], &str)> = watched
        .iter()
        .flat_map(|w| &w.on)
        .filter_map(|(t, _)| match t {
            Trigger::Schedule { days, at } => Some((days.as_slice(), at.as_str())),
            _ => None,
        })
        .collect();
    if !scheduled.is_empty() {
        let list = watched.clone();
        if let Err(e) = db.write(move |tx| schedules(tx, &list, now)) {
            eprintln!("core: the schedules were not read: {e}");
        }
    }
    let mut groups: BTreeMap<(String, String), Vec<store::Pending>> = BTreeMap::new();
    for event in db.read(store::pending).unwrap_or_default() {
        groups
            .entry((event.product.clone(), event.agent.clone()))
            .or_default()
            .push(event);
    }
    seen.retain(|id, _| groups.values().flatten().any(|e| e.id == *id));
    let mut next = scheduled
        .iter()
        .filter_map(|(days, at)| next_slot(&System, days, at, now))
        .map(|s| s.ms)
        .min();
    for ((product, agent), events) in groups {
        let found = watched
            .iter()
            .find(|w| w.product == product && w.agent.id == agent);
        // Turned off or archived since the event, or the event waited too long.
        let (stale, events): (Vec<_>, Vec<_>) = events
            .into_iter()
            .partition(|e| found.is_none() || now - e.at_ms >= rules::STALE_MS);
        close(&db, &stale, false);
        if found.is_some() && !stale.is_empty() {
            keep_note(
                &db,
                &product,
                &agent,
                "Something waited for more than 12 hours, so it started no run.",
            );
        }
        let Some(found) = found.filter(|_| !events.is_empty()) else {
            continue;
        };
        // A run that runs ends with a reload, and these events make the next one.
        if core.triggers.running(&product, &agent) {
            continue;
        }
        let reasons: Vec<(Reason, Value)> = events
            .iter()
            .filter_map(|e| {
                let reason = serde_json::from_str(&e.reason).ok()?;
                Some((
                    reason,
                    serde_json::from_str(&e.detail).unwrap_or(Value::Null),
                ))
            })
            .collect();
        let first = events
            .iter()
            .map(|e| *seen.entry(e.id).or_insert(now))
            .min()
            .unwrap_or(now);
        let on_time = reasons
            .iter()
            .any(|(r, _)| matches!(r, Reason::Schedule { .. }));
        let at = if on_time { now } else { first + quiet };
        if at > now {
            next = Some(next.map_or(at, |n| n.min(at)));
            continue;
        }
        match begin(core, &db, &product, &found.agent, reasons, false) {
            Ok(job) => {
                close(&db, &events, true);
                spawn(core, job);
            }
            Err(Refusal::Busy) => {}
            Err(refusal) => {
                close(&db, &events, false);
                keep_note(&db, &product, &agent, &refusal.to_string());
            }
        }
    }
    Due {
        next_ms: next,
        schedules: !scheduled.is_empty(),
    }
}

fn keep_note(db: &Store, product: &str, agent: &str, text: &str) {
    let (p, a, text) = (product.to_string(), agent.to_string(), text.to_string());
    if let Err(e) = db.write(move |tx| rules::note(tx, &p, &a, Some(&text))) {
        eprintln!("core: the triggers kept no note: {e}");
    }
}

fn close(db: &Store, events: &[store::Pending], used: bool) {
    if events.is_empty() {
        return;
    }
    let ids: Vec<i64> = events.iter().map(|e| e.id).collect();
    let written = db.write(move |tx| {
        ids.iter()
            .try_for_each(|id| store::close_event(tx, *id, used))
    });
    if let Err(e) = written {
        eprintln!("core: an event of a trigger stays: {e}");
    }
}

/// Why a run does not start.
#[derive(Debug)]
pub(crate) enum Refusal {
    Busy,
    Limit(String),
    Unavailable(String),
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::Busy => f.write_str("A run of this agent runs already."),
            Refusal::Limit(m) | Refusal::Unavailable(m) => f.write_str(m),
        }
    }
}

/// The limits of an agent, with the defaults for what the owner did not set.
pub(crate) fn limits_of(c: &Connection, agent: &Agent) -> agentsi_store::Result<TriggerLimits> {
    let set = store::limits(c, &agent.product, &agent.id)?;
    Ok(TriggerLimits {
        starts_a_day: set.starts.unwrap_or(STARTS_A_DAY),
        usd: set.usd.unwrap_or(RUN_USD),
        tokens: set
            .tokens
            .or(agent.content.turn_tokens)
            .unwrap_or(CODEX_TURN_TOKENS),
        minutes: set.minutes.unwrap_or(RUN_MINUTES),
    })
}

pub(crate) fn starts_today(c: &Connection, agent: &Agent) -> agentsi_store::Result<u32> {
    let since = midnight(&System as &dyn Zone, clock::now_ms());
    store::starts_since(c, &agent.product, &agent.id, since)
}

pub(crate) fn daily_limit_message(starts: u32) -> String {
    format!("The limit of {starts} starts a day is used up. It starts again tomorrow.")
}

/// Why the provider of an agent takes no run now.
pub(crate) fn usage_limit(core: &Core, provider: ProviderId) -> Option<String> {
    let state = core.providers.state(provider);
    let over = state
        .resets_at
        .is_some_and(|at| at * 1000 <= clock::now_ms());
    // A limit with no end said would hold the triggers for ever.
    (state.kind == ProviderStateKind::UsageLimit && state.resets_at.is_some() && !over)
        .then(|| state.message.unwrap_or_default())
}

/// A run that has its row and its place, and did not ask the provider yet.
pub(crate) struct Job {
    id: i64,
    product: String,
    agent: Agent,
    limits: TriggerLimits,
    reasons: Vec<(Reason, Value)>,
    cancel: Cancel,
    tried: bool,
}

pub(crate) fn view(run: store::Run) -> TriggerRun {
    TriggerRun {
        id: run.id,
        product: run.product,
        agent: run.agent,
        name: run.name,
        provider: ProviderId::parse(&run.provider).unwrap_or_default().into(),
        reasons: serde_json::from_str(&run.reasons).unwrap_or_default(),
        started_at: agentsi_agency::clock::iso(run.started_ms),
        ended_at: run.ended_ms.map(agentsi_agency::clock::iso),
        state: serde_json::from_value(Value::String(run.state)).unwrap_or(RunState::Failed),
        answer: run.answer,
        message: run.message,
        cost_usd: run.cost_usd,
        tokens: run.tokens,
        duration_ms: run.duration_ms,
        mark: run
            .mark
            .and_then(|m| serde_json::from_value::<Mark>(Value::String(m)).ok()),
    }
}

pub(crate) fn publish_run(core: &Core, db: &Store, id: i64) -> Option<TriggerRun> {
    let run = view(db.read(|c| store::run(c, id)).ok().flatten()?);
    core.publish::<TriggersRunEvent>(&TriggersRunParams { run: run.clone() });
    Some(run)
}

/// Takes a start of the agent: one run at a time in a project, and the limit of the day.
pub(crate) fn begin(
    core: &Core,
    db: &Store,
    product: &str,
    agent: &Agent,
    reasons: Vec<(Reason, Value)>,
    tried: bool,
) -> Result<Job, Refusal> {
    if !tried && let Some(why) = usage_limit(core, agent.content.provider) {
        return Err(Refusal::Limit(why));
    }
    let mut active = lock(&core.triggers.active);
    let key = (product.to_string(), agent.id.clone());
    if active.contains_key(&key) {
        return Err(Refusal::Busy);
    }
    let (p, a) = (product.to_string(), agent.clone());
    let listed: Vec<&Reason> = reasons.iter().map(|(r, _)| r).collect();
    let listed = serde_json::to_string(&listed).unwrap_or_default();
    let started = db
        .write(move |tx| {
            // A delete can have taken the project since the caller looked.
            let known = "select exists(select 1 from products where id = ?1)";
            if !tx.query_row(known, [&p], |r| r.get::<_, bool>(0))? {
                return Ok(Err(Refusal::Unavailable(format!("{p} was deleted."))));
            }
            // The owner can have stopped all triggers since the caller looked.
            if !tried && !rules::enabled(tx)? {
                return Ok(Err(Refusal::Unavailable("All triggers are off.".into())));
            }
            let limits = limits_of(tx, &a)?;
            if starts_today(tx, &a)? >= limits.starts_a_day {
                let message = daily_limit_message(limits.starts_a_day);
                return Ok(Err(Refusal::Limit(message)));
            }
            let id = store::start_run(
                tx,
                &store::NewRun {
                    product: &p,
                    agent_product: &a.product,
                    agent: &a.id,
                    name: &a.content.name,
                    provider: a.content.provider.key(),
                    reasons: &listed,
                    started_ms: clock::now_ms(),
                },
            )?;
            Ok(Ok((id, limits)))
        })
        .map_err(|e| Refusal::Unavailable(e.to_string()))?;
    let (id, limits) = started?;
    let cancel = Cancel::default();
    active.insert(
        key,
        Active {
            id,
            cancel: cancel.clone(),
            tried,
        },
    );
    drop(active);
    publish_run(core, db, id);
    Ok(Job {
        id,
        product: product.to_string(),
        agent: agent.clone(),
        limits,
        reasons,
        cancel,
        tried,
    })
}

/// Runs a job on a thread of its own, which must live as long as the program that it starts.
fn spawn(core: &Arc<Core>, job: Job) {
    let core = core.clone();
    let (id, key) = (job.id, (job.product.clone(), job.agent.id.clone()));
    let kept = core.clone();
    let spawned = std::thread::Builder::new()
        .name("trigger-run".into())
        .spawn(move || {
            execute(&core, job);
        });
    if let Err(e) = spawned {
        let end = failed(format!("The run did not start: {e}"));
        if let Some(db) = db(&kept) {
            let _ = db.write(move |tx| store::end_run(tx, id, clock::now_ms(), &end, None));
            publish_run(&kept, &db, id);
        }
        lock(&kept.triggers.active).remove(&key);
    }
}

fn failed(message: String) -> store::End {
    store::End {
        state: "failed",
        message: Some(message),
        ..store::End::default()
    }
}

/// Asks the provider. The error is why it could not be asked.
fn ask(core: &Core, db: &Store, job: &Job) -> Result<store::End, String> {
    let providers = Providers::default();
    let provider = job.agent.content.provider;
    providers
        .get(provider)
        .installed()
        .map_err(|f| f.message.clone())?;
    let registry = db.read(Registry::load).map_err(|e| e.to_string())?;
    let product = registry.product(&job.product).map_err(|e| e.to_string())?;
    let cwd = product_cwd(product, None).map_err(|e| e.to_string())?;
    let memory = db
        .read(|c| memory_for_prompt(c, &product.id, &job.agent.id))
        .map_err(|e| e.to_string())?;
    let mut events = job.reasons.clone();
    if job.tried {
        events = vec![(
            Reason::Try {
                text: "The owner started this run by hand, to try you.".into(),
            },
            Value::Null,
        )];
    }
    let call = rules::run::call(
        &job.agent,
        &job.limits,
        &rules::run::About {
            project: &product.name,
            language: &registry.owner.language,
            cwd: &cwd,
            memory: &memory,
            events: &events,
        },
    );
    let (end, fault) = rules::run::execute(&providers, &call, &job.cancel);
    match fault {
        Some(fault) => crate::providers::failed(core, provider, &fault),
        None => crate::providers::worked(core, provider),
    }
    Ok(end)
}

/// The entry of a result. `NOTHING` and a stopped run make none.
fn entry(job: &Job, end: &store::End) -> Option<Item> {
    let name = &job.agent.content.name;
    let (state, text) = match end.state {
        "done" => (
            "done",
            format!(
                "{name}: {}",
                record::short(end.answer.as_deref().unwrap_or_default())
            ),
        ),
        "failed" | "cost_limit" | "time_limit" => (
            "error",
            format!("{name}: {}", end.message.as_deref().unwrap_or_default()),
        ),
        _ => return None,
    };
    Some(Item {
        kind: ActivityType::Agent,
        key: format!("run:{}", job.id),
        at_ms: clock::now_ms(),
        actor: Some(Actor {
            kind: ActorKind::Agent,
            name: job.agent.id.clone(),
        }),
        text,
        state: Some(state.into()),
        open: ActivityRef::Run { id: job.id },
    })
}

/// Runs a job to its end, keeps the result and tells the clients.
pub(crate) fn execute(core: &Core, job: Job) -> Option<TriggerRun> {
    let db = db(core)?;
    let end = ask(core, &db, &job).unwrap_or_else(failed);
    let item = entry(&job, &end);
    let (id, product, tried) = (job.id, job.product.clone(), job.tried);
    let written = db.write(move |tx| {
        // The owner sees the answer of a try at once.
        let kept = store::end_run(tx, id, clock::now_ms(), &end, tried.then_some("seen"))?;
        // A run whose project was deleted leaves nothing in the record.
        match item.filter(|_| kept) {
            Some(item) => record::add(tx, &product, &[item]),
            None => Ok(Vec::new()),
        }
    });
    match written {
        Ok(entries) => crate::activity::published(core, &job.product, entries),
        Err(e) => eprintln!("core: the result of a run was not kept: {e}"),
    }
    let run = publish_run(core, &db, job.id);
    lock(&core.triggers.active).remove(&(job.product, job.agent.id));
    core.triggers.reload();
    run
}
