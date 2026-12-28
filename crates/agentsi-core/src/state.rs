//! The state of one core process, and the event queue of each subscriber.

use crate::methods::models::Models;
use crate::methods::{Router, router};
use crate::terminal::Terminals;
use agentsi_agency::registry::Registry;
use agentsi_proto::Event;
use agentsi_proto::core_api::Topic;
use agentsi_proto::events::{DictationTarget, DictationTargetParams, Lagged, LaggedParams};
use agentsi_proto::rpc::Notification;
use agentsi_store::Store;
use std::collections::{BTreeSet, VecDeque};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use tokio::sync::Notify;

/// The hint of an error of the data folder. The message has the reason and the next step.
pub const NO_DATA_HINT: &str = "The message says what to do.";

/// The events that wait for one connection. Past this number, the core
/// drops the events of that connection and sends `core.lagged`.
pub const EVENT_QUEUE: usize = 1024;

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

fn line<E: Event>(params: &E::Params) -> Arc<str> {
    serde_json::to_string(&Notification::of::<E>(params))
        .unwrap_or_default()
        .into()
}

#[derive(Default)]
struct Queue {
    messages: VecDeque<Arc<str>>,
    /// The events that the core dropped since the last message in the queue.
    missed: u64,
}

/// The topics and the event queue of one connection.
#[derive(Default)]
pub struct Subscriber {
    topics: Mutex<BTreeSet<Topic>>,
    queue: Mutex<Queue>,
    ready: Notify,
}

impl Subscriber {
    /// Adds topics and gives all the topics of the subscriber.
    pub fn add_topics(&self, topics: &[Topic]) -> Vec<Topic> {
        let mut all = lock(&self.topics);
        all.extend(topics.iter().copied());
        all.iter().copied().collect()
    }

    /// Ends the events: its connection is gone.
    pub fn clear_topics(&self) {
        lock(&self.topics).clear();
    }

    pub fn wants(&self, topic: Option<Topic>) -> bool {
        topic.is_none_or(|t| lock(&self.topics).contains(&t))
    }

    fn push(&self, message: &Arc<str>) {
        let mut q = lock(&self.queue);
        if q.messages.len() >= EVENT_QUEUE {
            q.missed += 1;
            return;
        }
        // The notice goes where the events are missing: after the old
        // events and before the new one.
        if q.missed > 0 {
            let missed = std::mem::take(&mut q.missed);
            q.messages
                .push_back(line::<Lagged>(&LaggedParams { missed }));
        }
        q.messages.push_back(message.clone());
        drop(q);
        self.ready.notify_one();
    }

    /// The next notification. It waits until one comes.
    pub async fn next(&self) -> Arc<str> {
        loop {
            {
                let mut q = lock(&self.queue);
                if let Some(m) = q.messages.pop_front() {
                    return m;
                }
                if q.missed > 0 {
                    let missed = std::mem::take(&mut q.missed);
                    return line::<Lagged>(&LaggedParams { missed });
                }
            }
            self.ready.notified().await;
        }
    }
}

pub struct Core {
    pub router: Router,
    pub terminals: Terminals,
    /// The voice models and their downloads.
    pub models: Models,
    /// The database of the data root, opened at its first use.
    store: Mutex<Option<Arc<Store>>>,
    /// Why the database cannot open until the owner acts, and what to do. A new try at each
    /// request would copy the whole database each time, so only a restart of the core tries again.
    blocked: Mutex<Option<(String, String)>>,
    /// What the import of the old files left out at this start.
    notes: Mutex<Vec<String>>,
    /// The terminal of the focused pane of the app, from `focus.report`.
    focus: Mutex<Option<String>>,
    /// A dictation runs: the last `voice.dictate` start has no stop yet. `toggle` reads it.
    dictating: AtomicBool,
    /// The activity record: what runs now, the lines and the GitHub checks.
    pub activity: crate::activity::Activity,
    /// The triggers of the agents and their runs.
    pub triggers: crate::triggers::Triggers,
    /// The git watcher, for a registry or a database that changed.
    pub git_watch: crate::methods::git_watch::Handle,
    /// The conversations that run.
    pub threads: crate::threads::Threads,
    /// The last state of the programs that run agents.
    pub providers: crate::providers::Known,
    /// The folders of the file trees that the clients read.
    pub files: crate::methods::files_watch::FileWatch,
    /// The terminal that Talk is on, if any.
    pub(crate) converse: Mutex<Option<String>>,
    /// What plays now.
    pub speech: crate::speech::Speech,
    pub elevenlabs: crate::elevenlabs::ElevenLabs,
    subscribers: Mutex<Vec<Weak<Subscriber>>>,
    stop: Notify,
    closing: AtomicBool,
    closed: Notify,
    links: AtomicUsize,
}

impl Core {
    pub fn new() -> Arc<Core> {
        Core::with_models(Models::standard())
    }

    /// A core with its own catalog, models folder and download server. Tests use it.
    pub fn with_models(models: Models) -> Arc<Core> {
        Arc::new(Core {
            router: router(),
            terminals: Terminals::default(),
            models,
            store: Mutex::default(),
            blocked: Mutex::default(),
            notes: Mutex::default(),
            focus: Mutex::default(),
            dictating: AtomicBool::new(false),
            activity: Default::default(),
            triggers: Default::default(),
            git_watch: Default::default(),
            threads: Default::default(),
            providers: Default::default(),
            files: Default::default(),
            converse: Mutex::default(),
            speech: Default::default(),
            elevenlabs: crate::elevenlabs::ElevenLabs::standard(),
            subscribers: Mutex::default(),
            stop: Notify::new(),
            closing: AtomicBool::new(false),
            closed: Notify::new(),
            links: AtomicUsize::new(0),
        })
    }

    /// A new subscriber with no topics. It gets events while the caller keeps it.
    pub fn subscriber(&self) -> Arc<Subscriber> {
        let s = Arc::new(Subscriber::default());
        lock(&self.subscribers).push(Arc::downgrade(&s));
        s
    }

    /// Sends an event to each subscriber of its topic. A `core` event goes
    /// to each subscriber.
    pub fn publish<E: Event>(&self, params: &E::Params) {
        // Each write of product data and each state of a chat passes here, so the record
        // sees each one.
        self.activity.observe(E::NAME, params);
        self.triggers.observe(E::NAME);
        let topic = Topic::of_event(E::NAME);
        let message = line::<E>(params);
        let mut subscribers = lock(&self.subscribers);
        subscribers.retain(|weak| match weak.upgrade() {
            Some(s) => {
                if s.wants(topic) {
                    s.push(&message);
                }
                true
            }
            None => false,
        });
    }

    /// `framed`, and the namespace of each method.
    pub fn features(&self) -> Vec<String> {
        let mut features: Vec<String> = self
            .router
            .names()
            .filter_map(|n| n.split('.').next())
            .map(String::from)
            .collect();
        features.push("framed".into());
        features.sort();
        features.dedup();
        features
    }

    /// The store of the data root. The first call moves the data of an older version to its
    /// place, updates it and reads the old files, so it can take long.
    /// It blocks: call it off the event loop.
    pub fn store_or_create(&self) -> agentsi_store::Result<Arc<Store>> {
        let opened = self.open_store(true)?;
        Ok(opened.expect("a store that may be made is always open"))
    }

    /// The store of the data root. `Ok(None)` for an `AGENTSI_HOME` that does not exist: a
    /// reader shows no rows then, and a write fails.
    /// It blocks: call it off the event loop.
    pub fn store(&self) -> agentsi_store::Result<Option<Arc<Store>>> {
        self.open_store(false)
    }

    fn open_store(&self, make: bool) -> agentsi_store::Result<Option<Arc<Store>>> {
        let mut store = lock(&self.store);
        if let Some(s) = &*store {
            return Ok(Some(s.clone()));
        }
        if let Some((why, next)) = self.blocked() {
            return Err(agentsi_store::Error::Blocked { why, next });
        }
        let chosen = agentsi_store::paths::chosen_root();
        if !make && chosen.as_ref().is_some_and(|root| !root.is_dir()) {
            return Ok(None);
        }
        let (opened, notes) =
            open_data(chosen.as_deref()).inspect_err(|e| *lock(&self.blocked) = e.blocked())?;
        if let Err(e) = crate::threads::end_lost(&opened) {
            eprintln!("core: the old permission requests were not ended: {e}");
        }
        for note in &notes {
            eprintln!("core: {note}");
        }
        *lock(&self.notes) = notes;
        if let Err(e) = opened.write(|tx| {
            agentsi_store::threads::close_steps(tx)?;
            crate::threads::close_open(tx)
        }) {
            eprintln!("core: the steps of the last run were not closed: {e}");
        }
        let opened = Arc::new(opened);
        // The git watcher makes its first read of each repo now.
        self.git_watch.reload();
        *store = Some(opened.clone());
        Ok(Some(opened))
    }

    /// The registry of the data root.
    /// It blocks: call it off the event loop.
    pub fn registry(&self) -> Result<Registry, agentsi_agency::Error> {
        let Some(store) = self.store()? else {
            let root = agentsi_store::paths::data_root(None)?;
            return Err(agentsi_agency::Error::Unavailable(format!(
                "{} holds no AgentSI data: there is no such folder.",
                root.display()
            )));
        };
        Ok(store.read(Registry::load)?)
    }

    /// True when the old file of `source` could not be read, and the next start tries again.
    pub fn import_failed(&self, source: &str) -> bool {
        self.store().ok().flatten().is_some_and(|store| {
            store
                .read(|c| agentsi_agency::import::failed(c, source))
                .unwrap_or(false)
        })
    }

    /// The lines for the owner about the old data folder and the old files. It blocks.
    pub fn data_notices(&self) -> Vec<String> {
        let mut notices = Vec::new();
        if let Ok(root) = agentsi_store::paths::data_root(None) {
            notices.extend(agentsi_store::relocate::old_folder(&root).notice);
        }
        if let Ok(Some(store)) = self.store() {
            notices.extend(
                store
                    .read(agentsi_agency::import::problems)
                    .unwrap_or_default(),
            );
        }
        for note in lock(&self.notes).iter() {
            if !notices.contains(note) {
                notices.push(note.clone());
            }
        }
        notices
    }

    /// Reads the git fingerprints of the product folders on a thread of its own.
    pub fn read_fingerprints(self: &Arc<Self>) {
        let core = self.clone();
        drop(crate::blocking::spawn(move || {
            if let Ok(Some(store)) = core.store()
                && let Err(e) = agentsi_agency::relink::refresh(&store)
            {
                eprintln!("core: the git fingerprints were not read: {e}");
            }
        }));
    }

    /// Why the database cannot open until the owner acts, and what the owner does next.
    pub fn blocked(&self) -> Option<(String, String)> {
        lock(&self.blocked).clone()
    }

    /// The terminal of the focused pane, from the last `focus.report`.
    pub fn focus(&self) -> Option<String> {
        lock(&self.focus).clone()
    }

    /// Whether a dictation runs, as far as the core sent `dictation.start` and `dictation.stop`.
    pub fn dictating(&self) -> bool {
        self.dictating.load(Ordering::SeqCst)
    }

    /// Records a dictation start or stop, and gives the state before.
    pub fn set_dictating(&self, on: bool) -> bool {
        self.dictating.swap(on, Ordering::SeqCst)
    }

    /// True while a connection is subscribed to `topic`.
    pub fn has_subscriber(&self, topic: Topic) -> bool {
        lock(&self.subscribers)
            .iter()
            .filter_map(Weak::upgrade)
            .any(|s| s.wants(Some(topic)))
    }

    /// Moves the dictation target to `terminal`, and sends `dictation.target` on a change.
    pub fn set_focus(&self, terminal: Option<String>) {
        let mut focus = lock(&self.focus);
        if *focus == terminal {
            return;
        }
        focus.clone_from(&terminal);
        drop(focus);
        self.publish::<DictationTarget>(&DictationTargetParams { terminal });
    }

    /// Clears the dictation target when it is `terminal`.
    pub fn forget_focus(&self, terminal: &str) {
        let is_target = lock(&self.focus).as_deref() == Some(terminal);
        if is_target {
            self.set_focus(None);
        }
    }

    pub fn ask_stop(&self) {
        self.stop.notify_one();
    }

    pub async fn stopped(&self) {
        self.stop.notified().await;
    }

    /// Closes each client link. A core that stops calls it first, so a client learns at once
    /// and does not wait for the work that still ends.
    pub fn close_links(&self) {
        self.closing.store(true, Ordering::SeqCst);
        self.closed.notify_waiters();
    }

    pub async fn links_closing(&self) {
        loop {
            let notified = self.closed.notified();
            if self.closing.load(Ordering::SeqCst) {
                return;
            }
            notified.await;
        }
    }

    /// Counts one client link while the guard lives.
    pub fn open_link(self: &Arc<Self>) -> LinkGuard {
        self.links.fetch_add(1, Ordering::SeqCst);
        LinkGuard(self.clone())
    }

    /// Waits until each client link has ended, or until `limit` is over. A core that stops
    /// calls it, so the replies of the requests in flight reach their clients before it exits.
    pub async fn links_ended(&self, limit: std::time::Duration) {
        let deadline = tokio::time::Instant::now() + limit;
        while self.links.load(Ordering::SeqCst) > 0 && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    }
}

/// Opens the database of `chosen`, or of the one place of the data. The lock of the folder
/// covers the move, the update and the import, so a second process finds all of it done.
fn open_data(chosen: Option<&Path>) -> agentsi_store::Result<(Store, Vec<String>)> {
    use agentsi_agency::import::{self, Sources};
    use agentsi_store::{Error, paths, relocate};
    let root = paths::data_root(None)?;
    if chosen.is_some() && !root.is_dir() {
        return Err(Error::Other(format!(
            "AGENTSI_HOME names {}, and there is no such folder.",
            root.display()
        )));
    }
    let config = paths::config_dir();
    // Only the one place takes the data of an older version. A test chooses its folder.
    let home_file = config
        .as_ref()
        .filter(|_| chosen.is_none())
        .map(|c| c.join("home"));
    let used_file = paths::state_dir()
        .filter(|_| chosen.is_none())
        .map(|s| s.join("data-folder"));
    let _guard = relocate::lock(&root, chosen.is_none())?;
    let place = relocate::settle(
        &root,
        home_file.as_deref(),
        used_file.as_deref(),
        std::time::SystemTime::now(),
        &mut |_| {},
    )?;
    let store = Store::open(&paths::db_path(&root))?;
    let from = Sources {
        config,
        data: place.old.unwrap_or(root),
    };
    let mut notes = import::run(&store, &from).map_err(|e| match e {
        e @ Error::Blocked { .. } => e,
        // Another program holds the database now: the next request tries again.
        Error::Sqlite(e) if e.sqlite_error_code() == Some(rusqlite::ErrorCode::DatabaseBusy) => {
            Error::Sqlite(e)
        }
        e => Error::Blocked {
            why: format!("AgentSI could not read your old settings and products into its database: {e}. The old files did not change."),
            next: "Make sure that the disk has free space, then restart the core. It goes on where it stopped.".into(),
        },
    })?;
    notes.extend(place.notice);
    Ok((store, notes))
}

pub struct LinkGuard(Arc<Core>);

impl Drop for LinkGuard {
    fn drop(&mut self) {
        self.0.links.fetch_sub(1, Ordering::SeqCst);
    }
}
