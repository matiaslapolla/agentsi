//! The desk sessions of the core: at most one provider process for each product, its state,
//! the login check and the desk notes. Spec: `docs/specs/agentsi-desktop-conversation.md`.
//!
//! The core never restarts a process by itself. A crash, a hang or a lost session gives a
//! state with a message, and only the next owner message starts a new process.

mod actor;

use crate::providers;
use crate::state::{Core, lock};
use agentsi_agency::agents::{self, Agent, LEAD};
use agentsi_agency::desk::args::{DeskContext, mcp_server, owner_text, system_prompt};
use agentsi_agency::desk::auth::{self, AUTH_TIMEOUT, Auth};
use agentsi_agency::desk::process::Waker;
use agentsi_agency::prompt_inputs::brief_xml;
use agentsi_agency::provider::{Access, CODEX_TURN_TOKENS, Limit, Spec};
use agentsi_agency::registry::Registry;
use agentsi_proto::agents_api::{ProviderId, ProviderState, ProviderStateKind};
use agentsi_proto::desk_session_api::{
    AuthState, DESK_EFFORTS, DESK_MODELS, DeskChoice, DeskItem, DeskItemEvent, DeskItemParams,
    DeskState, DeskStateEvent, DeskStateParams, View,
};
use agentsi_proto::path;
use agentsi_proto::rpc::{ErrorKind, RpcError};
use agentsi_store::{Store, desk};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::Duration;

/// The program of the desk session, or the auth state that names the missing program.
pub(crate) fn claude() -> Result<String, Auth> {
    match path::claude() {
        Ok(program) => Ok(program.to_string_lossy().into_owned()),
        Err(message) => Err(Auth {
            state: AuthState::Missing,
            message: Some(message),
        }),
    }
}

/// What the actor of a process gets.
pub(crate) enum Cmd {
    Send(Delivery),
    Stop,
}

/// The way to the actor of a process: the command, then a wake of its wait, so the actor
/// needs no poll.
pub(crate) struct Commands {
    tx: mpsc::Sender<Cmd>,
    /// Set by the actor once its process runs. Before that, the actor reads the inbox anyway.
    waker: Arc<OnceLock<Waker>>,
}

impl Commands {
    fn send(&self, cmd: Cmd) -> Result<(), mpsc::SendError<Cmd>> {
        self.tx.send(cmd)?;
        if let Some(waker) = self.waker.get() {
            waker.wake();
        }
        Ok(())
    }
}

/// One owner message, with its desk notes, and the seqs of those notes. The actor marks the
/// notes sent only after the line reached the process.
#[derive(Clone)]
pub(crate) struct Delivery {
    pub text: String,
    pub notes: Vec<i64>,
}

/// Marks the notes of a delivery sent.
pub(crate) fn mark_sent(core: &Core, product: &str, notes: &[i64]) {
    if notes.is_empty() {
        return;
    }
    let (p, seqs) = (product.to_string(), notes.to_vec());
    let marked = open_store(core).and_then(|store| {
        store
            .write(move |tx| desk::mark_sent(tx, &p, &seqs))
            .map_err(rpc_store)
    });
    if let Err(e) = marked {
        eprintln!("core: desk notes of {product} stay unsent: {}", e.message);
    }
}

/// The time limits of a desk process.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// With no owner message for this long, the core stops the process.
    pub idle: Duration,
    /// A reply that runs this long stops the process, with an `error` item.
    pub reply: Duration,
}

impl Limits {
    /// 30 min and 10 min. `AGENTSI_DESK_IDLE_SECS` and `AGENTSI_DESK_REPLY_SECS` change them
    /// for a test.
    pub fn from_env() -> Limits {
        let secs = |name: &str, default: u64| {
            std::env::var(name)
                .ok()
                .and_then(|v| v.parse::<u64>().ok())
                .map_or(Duration::from_secs(default), Duration::from_secs)
        };
        Limits {
            idle: secs("AGENTSI_DESK_IDLE_SECS", 30 * 60),
            reply: secs("AGENTSI_DESK_REPLY_SECS", 10 * 60),
        }
    }
}

struct Slot {
    state: DeskState,
    message: Option<String>,
    /// The process that the slot holds now. An actor with another number is stale.
    generation: u64,
    commands: Option<Commands>,
    /// A `desk.send` holds the slot, between its check and its delivery.
    sending: bool,
    /// What the process of the slot runs with.
    launched: Option<Launched>,
}

/// What makes a process stale when it changes: the next owner message then starts another one.
#[derive(Debug, Clone, PartialEq)]
struct Launched {
    /// The place of the agent and its version: the prompt and the provider.
    agent: (String, u32),
    model: Option<String>,
    effort: Option<String>,
}

impl Default for Slot {
    fn default() -> Slot {
        Slot {
            state: DeskState::Stopped,
            message: None,
            generation: 0,
            commands: None,
            sending: false,
            launched: None,
        }
    }
}

#[derive(Default)]
pub struct Desks {
    slots: Mutex<HashMap<String, Slot>>,
    auth: Mutex<Option<Auth>>,
    generations: AtomicU64,
}

/// The actor threads that run.
static RUNNING: AtomicUsize = AtomicUsize::new(0);

/// True when no desk process runs.
pub fn idle() -> bool {
    RUNNING.load(Ordering::SeqCst) == 0
}

impl Desks {
    /// The state of the desk session of a product, and its message.
    pub fn status(&self, product: &str) -> (DeskState, Option<String>) {
        lock(&self.slots)
            .get(product)
            .map_or((DeskState::Stopped, None), |s| (s.state, s.message.clone()))
    }

    /// The last result of the login check, if any ran.
    pub fn auth(&self) -> Option<Auth> {
        lock(&self.auth).clone()
    }

    fn next_generation(&self) -> u64 {
        self.generations.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// True while `generation` is the process of the product.
    fn current(&self, product: &str, generation: u64) -> bool {
        lock(&self.slots)
            .get(product)
            .is_some_and(|s| s.generation == generation)
    }

    /// The products that have a desk process.
    pub fn running(&self) -> Vec<String> {
        lock(&self.slots)
            .iter()
            .filter(|(_, s)| s.commands.is_some())
            .map(|(p, _)| p.clone())
            .collect()
    }

    /// Sends Stop to each process. The core calls it when it stops.
    pub fn stop_all(&self) {
        for slot in lock(&self.slots).values_mut() {
            if let Some(c) = slot.commands.take() {
                let _ = c.send(Cmd::Stop);
            }
        }
    }
}

/// Sets the state of a product and sends `desk.state` when it changed. With `generation`,
/// a stale actor changes nothing.
fn set_state(
    core: &Core,
    product: &str,
    generation: Option<u64>,
    state: DeskState,
    message: Option<String>,
) {
    let mut slots = lock(&core.desks.slots);
    let slot = slots.entry(product.to_string()).or_default();
    if generation.is_some_and(|g| g != slot.generation) {
        return;
    }
    if slot.state == state && slot.message == message {
        return;
    }
    slot.state = state;
    slot.message.clone_from(&message);
    drop(slots);
    core.publish::<DeskStateEvent>(&DeskStateParams {
        product: product.to_string(),
        state,
        message,
    });
}

/// Runs `claude auth status --json`, keeps the result and gives it.
pub fn check_auth(core: &Core) -> Auth {
    let result = match claude() {
        Ok(program) => auth::check(&program, AUTH_TIMEOUT),
        Err(missing) => missing,
    };
    set_auth(core, result.clone());
    result
}

fn set_auth(core: &Core, result: Auth) {
    providers::claude_auth(core, &result);
    *lock(&core.desks.auth) = Some(result);
}

fn rpc_store(e: agentsi_store::Error) -> RpcError {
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

/// The item as `desk.item` and `desk.history` give it: a page has its length in place of its
/// HTML, so a large page never rides on each event and each history read.
pub(crate) fn outbound(item: DeskItem) -> DeskItem {
    match item {
        DeskItem::View {
            view: View::Page { title, html },
            checked,
            ..
        } => DeskItem::View {
            view: View::Page {
                title,
                html: String::new(),
            },
            checked,
            html_len: Some(html.chars().count() as u64),
        },
        other => other,
    }
}

/// Stores an item of a product and sends `desk.item`. Gives its `seq`.
pub(crate) fn store_item(core: &Core, product: &str, item: DeskItem) -> Result<i64, RpcError> {
    let store = open_store(core)?;
    let body = serde_json::to_string(&item).map_err(|e| RpcError::internal(e.to_string()))?;
    let at = crate::clock::iso_now();
    let (p, kind, stamp) = (product.to_string(), item.kind(), at.clone());
    let seq = store
        .write(move |tx| desk::add_item(tx, &p, kind, &body, &stamp))
        .map_err(rpc_store)?;
    core.publish::<DeskItemEvent>(&DeskItemParams {
        product: product.to_string(),
        seq,
        at,
        item: outbound(item),
    });
    Ok(seq)
}

/// Stores a desk note when the product has a desk conversation: one line about a write of
/// product data. The next owner message carries it. A failure is only logged, so a note
/// never fails the write of the owner.
pub fn note(core: &Core, product: &str, text: &str) {
    let Ok(Some(store)) = core.store() else {
        return;
    };
    let item = DeskItem::Note {
        text: text.to_string(),
    };
    let body = serde_json::to_string(&item).unwrap_or_default();
    let at = crate::clock::iso_now();
    let (p, stamp) = (product.to_string(), at.clone());
    let stored = store.write(move |tx| {
        // A desk model alone makes the session row, and starts no backlog of notes.
        if desk::session(tx, &p)?.is_none() || !desk::has_kind(tx, &p, "owner")? {
            return Ok(None);
        }
        desk::add_item(tx, &p, "note", &body, &stamp).map(Some)
    });
    match stored {
        Ok(Some(seq)) => core.publish::<DeskItemEvent>(&DeskItemParams {
            product: product.to_string(),
            seq,
            at,
            item,
        }),
        Ok(None) => {}
        Err(e) => eprintln!("core: desk note of {product} failed: {e}"),
    }
}

/// `AGENTSI_CLI_BIN`, else `agentsi` next to this program, else `agentsi` on the PATH.
fn agentsi_program() -> String {
    if let Some(bin) = std::env::var_os("AGENTSI_CLI_BIN").filter(|v| !v.is_empty()) {
        return bin.to_string_lossy().into_owned();
    }
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|d| d.join("agentsi")))
        .filter(|p| p.is_file())
        .map_or_else(|| "agentsi".into(), |p| p.to_string_lossy().into_owned())
}

fn socket(core: &Core) -> String {
    core.terminals
        .socket()
        .or_else(|| agentsi_proto::socket::socket_path().ok().map(|s| s.path))
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// What a start of the process needs, apart from the session, the desk model and the desk
/// effort.
struct Plan {
    agent: Agent,
    system: String,
    cwd: PathBuf,
    store: Arc<Store>,
}

/// The agent of the front desk of a product.
fn lead(store: &Store, product: &str) -> Result<Agent, RpcError> {
    store
        .read(|c| Ok(agents::resolve(c, product, LEAD)))
        .map_err(rpc_store)?
        .map_err(|e| RpcError::internal(e.to_string()))
}

/// The agent of the front desk with its whole prompt, and the folder.
fn plan(core: &Core, product: &str) -> Result<Plan, RpcError> {
    let registry = registry(core)?;
    let p = registry
        .product(product)
        .map_err(|_| unknown_product(product))?
        .clone();
    let cwd = p.paths.first().map(PathBuf::from).ok_or_else(|| {
        RpcError::new(
            ErrorKind::Unavailable,
            format!("The product \"{product}\" has no folder."),
            "Add a path to the product in the registry.",
        )
    })?;
    let store = open_store(core)?;
    let id = p.id.clone();
    let brief = store
        .read(move |c| agentsi_store::read::brief(c, &id))
        .map_err(rpc_store)?;
    let agent = lead(&store, product)?;
    let cwd_text = cwd.to_string_lossy().into_owned();
    let system = system_prompt(
        &agent.content.prompt,
        &DeskContext {
            product: &p.name,
            owner: &registry.owner.name,
            language: &registry.owner.language,
            cwd: &cwd_text,
            brief: &brief.as_ref().map(brief_xml).unwrap_or_default(),
        },
    );
    Ok(Plan {
        agent,
        system,
        cwd,
        store,
    })
}

fn busy() -> RpcError {
    RpcError::new(
        ErrorKind::Busy,
        "A reply of the desk session runs.",
        "Wait for its end, or call desk.stop.",
    )
}

/// The state of a provider, with the words of the desk.
fn auth_of(state: &ProviderState) -> Auth {
    let auth = match state.kind {
        ProviderStateKind::Ready => AuthState::Ready,
        ProviderStateKind::Missing => AuthState::Missing,
        ProviderStateKind::SignedOut => AuthState::SignedOut,
        _ => AuthState::Unknown,
    };
    Auth {
        state: auth,
        message: state.message.clone(),
    }
}

/// The login of the provider that the front desk of `product` uses. `recheck` asks the program
/// again. No answer of one provider ever stands for the other one.
pub fn auth(core: &Core, product: Option<&str>, recheck: bool) -> Result<Auth, RpcError> {
    let provider = match product {
        Some(p) => {
            let store = open_store(core)?;
            lead(&store, p)?.content.provider
        }
        None => ProviderId::Claude,
    };
    Ok(match provider {
        ProviderId::Claude => match core.desks.auth() {
            Some(a) if !recheck => a,
            _ => check_auth(core),
        },
        other => {
            let known = core.providers.state(other);
            auth_of(&if known.kind == ProviderStateKind::Unknown || recheck {
                providers::check(core, other, true)
            } else {
                known
            })
        }
    })
}

/// The login must be `ready`. A state that is not `ready` is checked again first.
fn require_auth(core: &Core, product: &str, provider: ProviderId) -> Result<(), RpcError> {
    if !provider.is_claude() {
        let state = providers::check(core, provider, false);
        if state.kind == ProviderStateKind::Ready {
            return Ok(());
        }
        let message = state
            .message
            .unwrap_or_else(|| format!("{} cannot run now.", provider.label()));
        set_state(core, product, None, DeskState::Auth, Some(message.clone()));
        return Err(RpcError::new(
            ErrorKind::Unavailable,
            message,
            "Fix it, then call desk.auth with recheck and the product.",
        ));
    }
    let known = core.desks.auth();
    let result = match known {
        Some(a) if a.state == AuthState::Ready => a,
        _ => check_auth(core),
    };
    if result.state == AuthState::Ready {
        return Ok(());
    }
    let message = result
        .message
        .unwrap_or_else(|| "The login of Claude Code is not usable.".into());
    set_state(core, product, None, DeskState::Auth, Some(message.clone()));
    Err(RpcError::new(
        ErrorKind::Unavailable,
        message,
        "Fix the login of Claude Code, then call desk.auth with recheck.",
    ))
}

/// `desk.send`: stores the owner message and gives it to the process of the product. It
/// starts the process when none runs. It blocks: call it off the event loop.
pub fn send(core: &Arc<Core>, product: &str, text: &str) -> Result<i64, RpcError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(RpcError::invalid_params("The message is empty."));
    }
    let plan = plan(core, product)?;
    let provider = plan.agent.content.provider;
    require_auth(core, product, provider)?;
    {
        let mut slots = lock(&core.desks.slots);
        let slot = slots.entry(product.to_string()).or_default();
        if slot.sending || matches!(slot.state, DeskState::Starting | DeskState::Working) {
            return Err(busy());
        }
        slot.sending = true;
    }
    let stored = record_owner(core, product, text, provider);
    let mut slots = lock(&core.desks.slots);
    let slot = slots.entry(product.to_string()).or_default();
    slot.sending = false;
    let Recorded {
        seq,
        session,
        thread,
        new_id,
        notes,
    } = stored?;
    let (seqs, texts): (Vec<i64>, Vec<String>) = notes.into_iter().unzip();
    let message = Delivery {
        text: owner_text(&texts, text),
        notes: seqs,
    };
    // The desk model and the desk effort are read under the slot lock that decides the launch,
    // so a `desk.configure` that stored them before is always seen, and one that stores them
    // after finds the process of this message.
    let id = product.to_string();
    let (model, effort) = plan
        .store
        .read(move |c| desk::desk_model_effort(c, &id))
        .map_err(rpc_store)?;
    // The stored choices are models of Claude.
    let (model, effort) = if provider.is_claude() {
        (model, effort)
    } else {
        (None, None)
    };
    let agent = plan.agent;
    let wanted = Launched {
        agent: (agent.product.clone(), agent.version),
        model: model.or_else(|| agent.content.model.clone()),
        effort: effort.or_else(|| agent.content.effort.clone()),
    };
    // A process that runs another model, effort or version of the agent ends, so the message
    // starts one with the new values. The session resumes, so the conversation stays whole.
    if slot.launched.as_ref().is_some_and(|l| *l != wanted)
        && let Some(old) = slot.commands.take()
    {
        let _ = old.send(Cmd::Stop);
    }
    let previous = slot.state;
    if let Some(c) = &slot.commands
        && c.send(Cmd::Send(message.clone())).is_ok()
    {
        // The state changes under the lock, so a `desk.configure` never sees `Idle` after
        // the message reached the process.
        slot.state = DeskState::Working;
        let changed = slot.message.take().is_some() || previous != DeskState::Working;
        drop(slots);
        if changed {
            core.publish::<DeskStateEvent>(&DeskStateParams {
                product: product.to_string(),
                state: DeskState::Working,
                message: None,
            });
        }
        return Ok(seq);
    }
    let generation = core.desks.next_generation();
    let (commands, inbox) = mpsc::channel();
    slot.generation = generation;
    let waker = Arc::new(OnceLock::new());
    slot.commands = Some(Commands {
        tx: commands,
        waker: waker.clone(),
    });
    slot.launched = Some(wanted.clone());
    drop(slots);
    set_state(core, product, None, DeskState::Starting, None);
    let spec = Spec {
        cwd: plan.cwd,
        model: wanted.model,
        effort: wanted.effort,
        instructions: plan.system,
        resume: thread,
        new_id: Some(new_id),
        keep: true,
        access: Access::Read,
        protected: Vec::new(),
        mcp: Some(mcp_server(&agentsi_program(), &socket(core), &session)),
        schema: None,
        // Claude has no limit for a conversation, as before. Codex has one for each reply.
        limit: (!provider.is_claude())
            .then(|| Limit::TurnTokens(agent.content.turn_tokens.unwrap_or(CODEX_TURN_TOKENS))),
    };
    actor::spawn(
        core.clone(),
        actor::Start {
            product: product.to_string(),
            generation,
            provider,
            session,
            spec,
            first: message,
            inbox,
            waker,
            limits: Limits::from_env(),
        },
    );
    Ok(seq)
}

/// An owner item that the store holds.
struct Recorded {
    seq: i64,
    session: String,
    /// The conversation of the provider that the process resumes.
    thread: Option<String>,
    /// The id of a new conversation, for a provider that takes one.
    new_id: String,
    /// The seqs and texts of the unsent notes.
    notes: Vec<(i64, String)>,
}

/// Stores the owner item and reads the unsent notes, in one transaction. Makes the session
/// when the product has none.
fn record_owner(
    core: &Core,
    product: &str,
    text: &str,
    provider: ProviderId,
) -> Result<Recorded, RpcError> {
    let store = open_store(core)?;
    let fresh =
        agentsi_agency::desk::new_session_id().map_err(|e| RpcError::internal(e.to_string()))?;
    let item = DeskItem::Owner {
        text: text.to_string(),
    };
    let body = serde_json::to_string(&item).map_err(|e| RpcError::internal(e.to_string()))?;
    let at = crate::clock::iso_now();
    let (p, stamp) = (product.to_string(), at.clone());
    let (moved, seq, session, thread, new_id, notes) = store
        .write(move |tx| {
            let session = match desk::session(tx, &p)? {
                Some(s) => s,
                None => {
                    desk::set_session(tx, &p, &fresh, &stamp)?;
                    fresh.clone()
                }
            };
            // Only the provider that has the conversation can continue it.
            let (last, thread) = desk::thread(tx, &p)?.unwrap_or_default();
            let mut moved = None;
            let thread = if last == provider.key() {
                thread
            } else {
                desk::set_thread(tx, &p, &session, provider.key(), None)?;
                if thread.is_some() {
                    let item = DeskItem::Note {
                        text: format!(
                            "This agent runs on {} now. It does not know the messages before this one.",
                            provider.label()
                        ),
                    };
                    let body = serde_json::to_string(&item).unwrap_or_default();
                    moved = Some((desk::add_item(tx, &p, "note", &body, &stamp)?, item));
                }
                None
            };
            // Claude refuses an id that it had before, and it had this one if the desk was on
            // Claude, then on another provider.
            let new_id = if desk::answered(tx, &p)? {
                fresh
            } else {
                session.clone()
            };
            let notes = desk::unsent_notes(tx, &p)?;
            let seq = desk::add_item(tx, &p, "owner", &body, &stamp)?;
            Ok((moved, seq, session, thread, new_id, notes))
        })
        .map_err(rpc_store)?;
    if let Some((seq, item)) = moved {
        core.publish::<DeskItemEvent>(&DeskItemParams {
            product: product.to_string(),
            seq,
            at: at.clone(),
            item,
        });
    }
    core.publish::<DeskItemEvent>(&DeskItemParams {
        product: product.to_string(),
        seq,
        at,
        item,
    });
    let notes = notes
        .into_iter()
        .filter_map(|(seq, body)| match serde_json::from_str(&body) {
            Ok(DeskItem::Note { text }) => Some((seq, text)),
            _ => None,
        })
        .collect();
    Ok(Recorded {
        seq,
        session,
        thread,
        new_id,
        notes,
    })
}

fn choice(model: Option<String>, effort: Option<String>, agent: &Agent) -> DeskChoice {
    let own = agent.content.model.clone();
    DeskChoice {
        model,
        effort,
        role_model: own.unwrap_or_else(|| agent.content.provider.label().into()),
        role_effort: agent.content.effort.clone(),
    }
}

/// The stored desk model and desk effort of a product, with its role default.
pub fn settings(core: &Core, product: &str) -> Result<DeskChoice, RpcError> {
    registry(core)?
        .product(product)
        .map_err(|_| unknown_product(product))?;
    let store = open_store(core)?;
    let id = product.to_string();
    let (model, effort) = store
        .read(move |c| desk::desk_model_effort(c, &id))
        .map_err(rpc_store)?;
    let agent = lead(&store, product)?;
    let (model, effort) = if agent.content.provider.is_claude() {
        (model, effort)
    } else {
        (None, None)
    };
    Ok(choice(model, effort, &agent))
}

fn check_value(what: &str, value: Option<&str>, allowed: &[&str]) -> Result<(), RpcError> {
    match value {
        Some(v) if !allowed.contains(&v) => Err(RpcError::invalid_params(format!(
            "Unknown {what} \"{v}\". Use one of: {}.",
            allowed.join(", ")
        ))),
        _ => Ok(()),
    }
}

/// Ends the process of a slot and sets `Stopped`, in the critical section of the caller, so a
/// `desk.send` that comes after it starts a new process and its state is never overwritten.
/// Gives the commands to stop and whether the state changed.
fn end_slot(core: &Core, slot: &mut Slot) -> Option<(Commands, bool)> {
    let commands = slot.commands.take()?;
    slot.generation = core.desks.next_generation();
    let changed = slot.state != DeskState::Stopped || slot.message.is_some();
    slot.state = DeskState::Stopped;
    slot.message = None;
    Some((commands, changed))
}

/// Sends Stop to an ended process, after the slot lock, and publishes `Stopped`.
fn finish_end(core: &Core, product: &str, (commands, changed): (Commands, bool)) {
    let _ = commands.send(Cmd::Stop);
    if changed {
        core.publish::<DeskStateEvent>(&DeskStateParams {
            product: product.to_string(),
            state: DeskState::Stopped,
            message: None,
        });
    }
}

/// `desk.configure`: stores the desk model and the desk effort of a product. A reply that runs
/// keeps its process. An idle process ends, so the next message starts one with the new values.
pub fn configure(
    core: &Core,
    product: &str,
    model: Option<String>,
    effort: Option<String>,
) -> Result<DeskChoice, RpcError> {
    registry(core)?
        .product(product)
        .map_err(|_| unknown_product(product))?;
    let models: Vec<&str> = DESK_MODELS.iter().map(|(id, _)| *id).collect();
    check_value("model", model.as_deref(), &models)?;
    check_value("effort", effort.as_deref(), &DESK_EFFORTS)?;
    let store = open_store(core)?;
    let agent = lead(&store, product)?;
    let provider = agent.content.provider;
    if !provider.is_claude() && (model.is_some() || effort.is_some()) {
        return Err(RpcError::invalid_params(format!(
            "The front desk of {product} runs on {}. Choose its model in the agent {}.",
            provider.label(),
            agent.content.name
        )));
    }
    let fresh =
        agentsi_agency::desk::new_session_id().map_err(|e| RpcError::internal(e.to_string()))?;
    let (p, at) = (product.to_string(), crate::clock::iso_now());
    let (m, e) = (model.clone(), effort.clone());
    let changed = store
        .write(move |tx| {
            let same = desk::desk_model_effort(tx, &p)? == (m.clone(), e.clone());
            desk::set_desk_model_effort(tx, &p, m.as_deref(), e.as_deref(), &fresh, &at)?;
            Ok(!same)
        })
        .map_err(rpc_store)?;
    if changed {
        refresh(core, product);
    }
    Ok(choice(model, effort, &agent))
}

/// Ends an idle process, because its agent changed. A reply that runs keeps its process, and
/// the next owner message starts one with the new values.
pub fn refresh(core: &Core, product: &str) {
    // An idle process ends in the same critical section that checks it, so a `desk.send`
    // never finds it half ended and a reply that runs never ends.
    let ended = lock(&core.desks.slots)
        .get_mut(product)
        .filter(|s| s.state == DeskState::Idle && !s.sending)
        .and_then(|s| end_slot(core, s));
    if let Some(ended) = ended {
        finish_end(core, product, ended);
    }
}

/// `desk.stop`: stops the process of a product. False when none ran.
pub fn stop(core: &Core, product: &str) -> bool {
    let ended = lock(&core.desks.slots)
        .get_mut(product)
        .and_then(|s| end_slot(core, s));
    let Some(ended) = ended else {
        return false;
    };
    finish_end(core, product, ended);
    true
}

/// `desk.reset`: stops the process, deletes the items and gives the product a new session.
pub fn reset(core: &Core, product: &str) -> Result<String, RpcError> {
    registry(core)?
        .product(product)
        .map_err(|_| unknown_product(product))?;
    stop(core, product);
    let store = open_store(core)?;
    let session =
        agentsi_agency::desk::new_session_id().map_err(|e| RpcError::internal(e.to_string()))?;
    let (p, s, at) = (
        product.to_string(),
        session.clone(),
        crate::clock::iso_now(),
    );
    store
        .write(move |tx| desk::reset(tx, &p, &s, &at))
        .map_err(rpc_store)?;
    set_state(core, product, None, DeskState::Stopped, None);
    Ok(session)
}
