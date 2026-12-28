//! The conversations of the core. Each one has its own slot: its state, its process and its
//! limits, so a failure of one never touches another. Spec:
//! `docs/specs/redesign-c1-threads.md`.
//!
//! One lock covers the slots and what a client sees of them: an item or a state is stored and
//! published under it, so the events of a conversation come in the order of its rows. No slow
//! work runs under the lock: a login check and the start of a program come before or after it.

mod actor;
mod ask;
pub mod auth;
pub mod compose;
mod items;
mod manage;
mod meeting;
mod run;
mod work;

pub use ask::{allowed, answer, disallow, end_lost, list as permissions};
pub use items::{Names, entry_of, note, note_here, show, store_checked};
pub use manage::{
    configure, create, delete, end_product, get, item, list, refresh, rename, rest, restore,
    search, set_draft, view_of,
};
pub use meeting::{answer_brief, card_changed, close_open};
pub use run::{Source, clear_queue, edit_queue, order_queue, queue_run, remove_queued, send, stop};

pub use work::{apply, archive, changes, discard, set_mode};

use crate::activity::Msg;
use crate::state::{Core, lock};
use actor::Commands;
use agentsi_agency::agents::{self, Agent};
use agentsi_agency::desk::auth::Auth;
use agentsi_agency::permit;
use agentsi_agency::registry::Registry;
use agentsi_proto::agents_api::{Access, AgentContent, ProviderId};
use agentsi_proto::desk_session_api::{DeskState, DeskStateEvent, DeskStateParams};
use agentsi_proto::permission_api::Mode;
use agentsi_proto::rpc::{ErrorKind, RpcError};
use agentsi_proto::threads_api::{
    LiveText, ThreadAgent, ThreadResult, ThreadState, ThreadView, ThreadsChanged,
};
use agentsi_store::Store;
use agentsi_store::permissions as asks;
use agentsi_store::threads::{self as rows, Thread};
use rusqlite::Connection;
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// The most processes at the same time. Each one is a whole agent program.
const PLACES: usize = 6;

/// `AGENTSI_THREADS_MAX` changes the number of processes for a test.
fn places() -> usize {
    std::env::var("AGENTSI_THREADS_MAX")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(PLACES)
}

/// The time limits of a process.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// After this time with no message, the conversation gives its process back.
    pub idle: Duration,
    /// An answer that runs this long stops the process, with an `error` item.
    pub reply: Duration,
}

impl Limits {
    /// 10 min each. `AGENTSI_DESK_IDLE_SECS` and `AGENTSI_DESK_REPLY_SECS` change them for a
    /// test.
    fn from_env() -> Limits {
        let secs = |name: &str| {
            std::env::var(name)
                .ok()
                .and_then(|v| v.parse::<u64>().ok())
                .map_or(Duration::from_secs(10 * 60), Duration::from_secs)
        };
        Limits {
            idle: secs("AGENTSI_DESK_IDLE_SECS"),
            reply: secs("AGENTSI_DESK_REPLY_SECS"),
        }
    }
}

/// What makes a process stale when it changes: the next message then starts another one.
#[derive(Debug, Clone, PartialEq)]
struct Launched {
    /// The place of the agent and its version: the prompt and the provider.
    agent: (String, u32),
    model: Option<String>,
    effort: Option<String>,
    /// The mode and the folder.
    place: (Mode, PathBuf),
    /// The whole prompt: the brief and the roster are in it.
    system: String,
}

struct Slot {
    product: String,
    agent: String,
    provider: ProviderId,
    state: ThreadState,
    message: Option<String>,
    /// The process that the slot holds now. An actor with another number is stale.
    generation: u64,
    commands: Option<Commands>,
    /// The actors that live, with the one that ends. The next process waits for it, so two
    /// processes never have one conversation.
    actors: usize,
    /// Someone prepares a message: from the check of the slot to the delivery.
    sending: bool,
    /// The owner stopped before the message that is prepared reached the agent.
    stop_asked: bool,
    /// The queue goes on after the run that the owner stopped.
    go_on: bool,
    launched: Option<Launched>,
    /// The `seq` of the owner message of the last run.
    turn: Option<i64>,
    /// The run that just ended answered. The activity record says so one time.
    answered: bool,
    live: Option<LiveText>,
    /// The run is a meeting, which the activity record has as such.
    meeting: bool,
    /// The requests of the process that wait for the owner.
    asks: ask::Asks,
    /// When the process ended its last run.
    rested: Instant,
    deleted: bool,
    /// What the clients know.
    shown: (ThreadState, Option<String>),
    shown_desk: (DeskState, Option<String>),
}

impl Slot {
    fn new(row: &Thread) -> Slot {
        Slot {
            product: row.product.clone(),
            agent: row.agent.clone(),
            provider: ProviderId::Claude,
            state: ThreadState::Idle,
            message: None,
            generation: 0,
            commands: None,
            actors: 0,
            sending: false,
            stop_asked: false,
            go_on: false,
            launched: None,
            turn: None,
            answered: false,
            live: None,
            meeting: false,
            asks: HashMap::new(),
            rested: Instant::now(),
            deleted: false,
            shown: (ThreadState::Idle, None),
            shown_desk: (DeskState::Stopped, None),
        }
    }

    fn is_busy(&self) -> bool {
        self.sending || self.state.is_busy()
    }

    fn set(&mut self, state: ThreadState, message: Option<String>) {
        self.state = state;
        self.message = message;
    }

    /// The state for the present front desk, which also says if a process waits.
    fn desk(&self) -> (DeskState, Option<String>) {
        let state = match self.state {
            ThreadState::Idle if self.commands.is_some() => DeskState::Idle,
            ThreadState::Idle => DeskState::Stopped,
            ThreadState::Waiting | ThreadState::Starting => DeskState::Starting,
            ThreadState::Working | ThreadState::Stopping => DeskState::Working,
            ThreadState::Auth => DeskState::Auth,
            ThreadState::Failed => DeskState::Failed,
        };
        (state, self.message.clone())
    }
}

#[derive(Default)]
struct Inner {
    slots: HashMap<String, Slot>,
    /// The conversations that wait for a place, the first one first.
    waiting: VecDeque<String>,
    generations: u64,
    /// The core stops, so nothing starts any more.
    stopping: bool,
}

impl Inner {
    fn slot(&mut self, row: &Thread) -> &mut Slot {
        self.slots
            .entry(row.id.clone())
            .or_insert_with(|| Slot::new(row))
    }

    /// Takes the process from a slot. Its thread stores what it has and ends.
    fn end(&mut self, id: &str) {
        if let Some(commands) = self.slots.get_mut(id).and_then(|s| s.commands.take()) {
            commands.end();
        }
    }
}

#[derive(Default)]
pub struct Threads {
    inner: Mutex<Inner>,
    /// An actor ended.
    freed: Condvar,
    auth: Mutex<Option<Auth>>,
    /// The conversation of the front desk of each project, so a delta reads no row.
    newest: Mutex<HashMap<String, Option<String>>>,
    lists: compose::Lists,
}

/// The threads of the conversations that run.
static RUNNING: AtomicUsize = AtomicUsize::new(0);

struct Running;

impl Running {
    fn new() -> Running {
        RUNNING.fetch_add(1, Ordering::SeqCst);
        Running
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        RUNNING.fetch_sub(1, Ordering::SeqCst);
    }
}

/// True when no conversation runs.
pub fn idle() -> bool {
    RUNNING.load(Ordering::SeqCst) == 0
}

impl Threads {
    /// Ends each process and starts none any more. The core calls it when it stops.
    pub fn stop_all(&self) {
        let mut inner = lock(&self.inner);
        inner.stopping = true;
        inner.waiting.clear();
        let ids: Vec<String> = inner.slots.keys().cloned().collect();
        for id in ids {
            inner.end(&id);
        }
        self.freed.notify_all();
    }

    fn state(&self, id: &str) -> (ThreadState, Option<String>) {
        lock(&self.inner)
            .slots
            .get(id)
            .map_or((ThreadState::Idle, None), |s| (s.state, s.message.clone()))
    }

    /// The state for the present front desk.
    pub fn desk_state(&self, id: &str) -> (DeskState, Option<String>) {
        lock(&self.inner)
            .slots
            .get(id)
            .map_or((DeskState::Stopped, None), Slot::desk)
    }

    /// A conversation came, went or moved to the archive.
    fn forget_newest(&self, product: &str) {
        lock(&self.newest).remove(product);
    }

    /// The data of a project was deleted, or of all with `None`. Its processes ended before.
    pub fn forget(&self, product: Option<&str>) {
        lock(&self.newest).retain(|p, _| product.is_some_and(|gone| gone != p));
        let mut inner = lock(&self.inner);
        let gone: Vec<String> = inner
            .slots
            .iter()
            .filter(|(_, s)| product.is_none_or(|p| s.product == p))
            .map(|(id, _)| id.clone())
            .collect();
        for id in gone {
            inner.end(&id);
            match inner.slots.get_mut(&id) {
                // A message that came between the end and the delete finds this.
                Some(slot) if slot.actors > 0 || slot.sending => slot.deleted = true,
                _ => drop(inner.slots.remove(&id)),
            }
        }
    }
}

/// The conversation that the present front desk shows: the newest one of the project.
pub fn newest(core: &Core, product: &str) -> Option<String> {
    let store = core.store().ok().flatten()?;
    // The lock covers the read, so a value from before a new conversation never stays.
    let mut known = lock(&core.threads.newest);
    if let Some(known) = known.get(product) {
        return known.clone();
    }
    let found = store.read(|c| rows::newest(c, product)).ok()?;
    known.insert(product.to_string(), found.clone());
    found
}

fn is_newest(core: &Core, product: &str, id: &str) -> bool {
    newest(core, product).is_some_and(|n| n == id)
}

/// Sends the state of a conversation to the clients and to the activity record, when it
/// changed. Call it before the lock goes.
fn sync(core: &Core, inner: &mut Inner, id: &str) {
    let Some(slot) = inner.slots.get_mut(id).filter(|s| !s.deleted) else {
        return;
    };
    let (now, desk) = ((slot.state, slot.message.clone()), slot.desk());
    let product = slot.product.clone();
    let changed = slot.shown != now;
    let desk_changed = slot.shown_desk != desk;
    slot.shown.clone_from(&now);
    slot.shown_desk.clone_from(&desk);
    if changed {
        core.activity.send(Msg::Chat {
            product: product.clone(),
            thread: id.to_string(),
            who: slot.provider.label(),
            // The end of a meeting is no answer in the chat: the record has the meeting.
            answered: std::mem::take(&mut slot.answered) && !slot.meeting,
            state: now.0,
            message: now.1.clone(),
        });
        changed_with(core, id, now);
    }
    if desk_changed && is_newest(core, &product, id) {
        core.publish::<DeskStateEvent>(&DeskStateParams {
            product,
            state: desk.0,
            message: desk.1,
        });
    }
}

/// Publishes the row of a conversation in a state that the caller read under the lock.
fn changed_with(core: &Core, id: &str, state: (ThreadState, Option<String>)) {
    let view = core.store().ok().flatten().and_then(|store| {
        store
            .read(|c| {
                rows::get(c, id)?
                    .map(|row| view(c, &row, state))
                    .transpose()
            })
            .ok()
            .flatten()
    });
    if let Some(thread) = view {
        core.publish::<ThreadsChanged>(&ThreadResult { thread });
    }
}

/// Publishes the row of a conversation.
fn changed(core: &Core, inner: &Inner, id: &str) {
    let state = inner
        .slots
        .get(id)
        .map_or((ThreadState::Idle, None), |s| s.shown.clone());
    changed_with(core, id, state);
}

/// The agent of a conversation as it is now, and what it runs with.
fn agent_now(c: &Connection, row: &Thread) -> agentsi_store::Result<(ThreadAgent, Access)> {
    let found = match agents::resolve(c, &row.product, &row.agent) {
        Ok(agent) => Some(agent.content),
        // An archived agent still has its name.
        Err(_) => [row.product.as_str(), agents::ALL]
            .iter()
            .find_map(|p| agents::find(c, p, &row.agent).ok().flatten())
            .map(|a| a.content),
    };
    let content = match found {
        Some(content) => content,
        None => AgentContent {
            name: row.agent.clone(),
            provider: rows::member_of(c, &row.id, &row.agent)?
                .and_then(|m| ProviderId::parse(&m.provider))
                .unwrap_or_default(),
            ..AgentContent::default()
        },
    };
    let (model, effort) = chosen(row, &content);
    let agent = ThreadAgent {
        id: row.agent.clone(),
        name: content.name,
        provider: content.provider.into(),
        model,
        effort,
    };
    Ok((agent, content.access))
}

/// The model and the effort of the next message: what the owner chose for the conversation,
/// else what the agent has. A choice for another provider does not count.
fn chosen(row: &Thread, content: &AgentContent) -> (Option<String>, Option<String>) {
    let (model, effort) = own_choice(row, content.provider);
    (
        model.or_else(|| content.model.clone()),
        effort.or_else(|| content.effort.clone()),
    )
}

/// What the owner chose for the conversation, when its agent runs on `provider`.
pub fn own_choice(row: &Thread, provider: ProviderId) -> (Option<String>, Option<String>) {
    if row.model_for.as_deref() == Some(provider.key()) {
        (row.model.clone(), row.effort.clone())
    } else {
        (None, None)
    }
}

/// The row of a conversation for a client.
fn view(
    c: &Connection,
    row: &Thread,
    (state, message): (ThreadState, Option<String>),
) -> agentsi_store::Result<ThreadView> {
    let (agent, access) = agent_now(c, row)?;
    let (model, effort) = own_choice(row, agent.provider.id);
    let agent_name = agent.name.clone();
    Ok(ThreadView {
        id: row.id.clone(),
        product: row.product.clone(),
        agent,
        title: row.title.clone(),
        state,
        message,
        created_at: row.created_at.clone(),
        updated_at: row.updated_at.clone(),
        archived_at: row.archived_at.clone(),
        parent: row.parent.clone(),
        queued: row.queued,
        model,
        effort,
        mode: permit::mode_view(Mode::parse(&row.mode), access, &agent_name),
        permissions: asks::count_waiting(c, &row.id)?,
        work: asks::work(c, &row.id)?.as_ref().map(work::shown),
    })
}

// ---- What each part needs -------------------------------------------------------------------

pub(crate) fn rpc_store(e: agentsi_store::Error) -> RpcError {
    RpcError::internal(e.to_string())
}

pub(crate) fn open_store(core: &Core) -> Result<Arc<Store>, RpcError> {
    core.store_or_create().map_err(rpc_store)
}

pub(crate) fn registry(core: &Core) -> Result<Registry, RpcError> {
    core.registry()
        .map_err(|e| RpcError::new(ErrorKind::Unavailable, e.to_string(), ""))
}

pub(crate) fn unknown_product(id: &str) -> RpcError {
    RpcError::new(
        ErrorKind::NotFound,
        format!("Unknown product \"{id}\"."),
        "Use product.list for the products.",
    )
}

pub(crate) fn known_product(core: &Core, id: &str) -> Result<(), RpcError> {
    registry(core)?
        .product(id)
        .map(drop)
        .map_err(|_| unknown_product(id))
}

fn gone(id: &str) -> RpcError {
    RpcError::new(
        ErrorKind::NotFound,
        format!("There is no conversation \"{id}\"."),
        "Use threads.list for the conversations.",
    )
}

/// The row of a conversation, or `not_found`.
pub fn row(store: &Store, id: &str) -> Result<Thread, RpcError> {
    store
        .read(|c| rows::get(c, id))
        .map_err(rpc_store)?
        .ok_or_else(|| gone(id))
}

/// The agent that answers to `id` in a project. The error is for the owner.
pub(crate) fn resolve(store: &Store, product: &str, id: &str) -> Result<Agent, RpcError> {
    store
        .read(|c| Ok(agents::resolve(c, product, id)))
        .map_err(rpc_store)?
        .map_err(|e| match e {
            agents::Error::Invalid(m) | agents::Error::NotFound(m) => RpcError::new(
                ErrorKind::Unavailable,
                m,
                "Restore the agent, or choose another one.",
            ),
            other => RpcError::internal(other.to_string()),
        })
}

fn new_id() -> Result<String, RpcError> {
    agentsi_agency::desk::new_session_id().map_err(|e| RpcError::internal(e.to_string()))
}
