//! From a message to an answer: the queue, the places for the processes, and the start of a
//! process.
//!
//! A message claims its slot, prepares what the agent gets with no lock, and is stored and
//! handed over under the lock. A message that finds its slot claimed goes to the queue. When a
//! run ends well, the queue goes on by itself.

use super::actor::{self, Cmd, Commands, Delivery};
use super::items::{self, Put, new_item};
use super::{
    Inner, Launched, Limits, Running, auth, changed, chosen, compose, gone, meeting, new_id,
    open_store, places, registry, resolve, row, rpc_store, sync, unknown_product, work,
};
use crate::state::{Core, lock};
use agentsi_agency::agents::{Agent, LEAD};
use agentsi_agency::compose::mention::Mention;
use agentsi_agency::desk::args::{DeskContext, mcp_server, owner_text, system_prompt};
use agentsi_agency::prompt_inputs::brief_xml;
use agentsi_agency::provider::{CODEX_TURN_TOKENS, Limit, Spec};
use agentsi_proto::agents_api::ProviderId;
use agentsi_proto::rpc::{ErrorKind, RpcError};
use agentsi_proto::threads_api::{
    Attachment, LinkWay, Message, OpenedThread, QueuedMessage, ThreadItem, ThreadState,
    ThreadsQueue, ThreadsQueueParams, ThreadsSendResult,
};
use agentsi_store::Store;
use agentsi_store::threads::{self as rows, NewItem, Thread};
use rusqlite::Connection;
use std::path::PathBuf;
use std::sync::{Arc, MutexGuard};
use std::time::{Duration, Instant};

/// How long a message waits for the process that ends to make its place.
const END_WAIT: Duration = Duration::from_secs(10);

/// Where a message comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// The composer of a conversation: it knows the queue, and `@name` opens conversations.
    Composer,
    /// The present front desk screen, which knows neither. During a run it gets `busy`.
    Desk,
}

fn busy(text: &str, hint: &str) -> RpcError {
    RpcError::new(ErrorKind::Busy, text, hint)
}

pub(super) fn stops() -> RpcError {
    RpcError::new(
        ErrorKind::Unavailable,
        "The core stops.",
        "Send the message again when the core runs.",
    )
}

/// The conversation, which must not be in the archive.
pub(super) fn live_row(store: &Store, id: &str) -> Result<Thread, RpcError> {
    let row = row(store, id)?;
    if row.archived_at.is_some() {
        return Err(RpcError::new(
            ErrorKind::Conflict,
            "This conversation is in the archive.",
            "Restore it first.",
        ));
    }
    Ok(row)
}

fn json(message: &Message) -> Result<String, RpcError> {
    serde_json::to_string(message).map_err(|e| RpcError::internal(e.to_string()))
}

// ---- The queue ------------------------------------------------------------------------------

/// The queue of a conversation for a client.
pub(super) fn queue_of(c: &Connection, id: &str) -> agentsi_store::Result<Vec<QueuedMessage>> {
    Ok(rows::queue(c, id)?
        .into_iter()
        .map(|q| QueuedMessage {
            id: q.id,
            message: serde_json::from_str(&q.body).unwrap_or(Message {
                text: q.body,
                attachments: Vec::new(),
            }),
            at: q.at,
        })
        .collect())
}

/// Sends the queue to the clients, and gives it.
pub(super) fn publish_queue(
    core: &Core,
    inner: &Inner,
    row: &Thread,
) -> Result<Vec<QueuedMessage>, RpcError> {
    let queue = open_store(core)?
        .read(|c| queue_of(c, &row.id))
        .map_err(rpc_store)?;
    core.publish::<ThreadsQueue>(&ThreadsQueueParams {
        product: row.product.clone(),
        thread: row.id.clone(),
        queue: queue.clone(),
    });
    changed(core, inner, &row.id);
    Ok(queue)
}

/// Puts a message into the queue: at its end, or at its start for one that found no place.
pub(super) fn enqueue(
    core: &Core,
    inner: &Inner,
    row: &Thread,
    message: &Message,
    first: bool,
) -> Result<i64, RpcError> {
    let (id, body, at) = (row.id.clone(), json(message)?, crate::clock::iso_now());
    let queued = open_store(core)?
        .write(move |tx| {
            if rows::get(tx, &id)?.is_none() {
                return Ok(None);
            }
            let queued = rows::enqueue(tx, &id, &body, &at)?;
            if first {
                rows::order_queue(tx, &id, &[queued])?;
            }
            rows::set_draft(tx, &id, "{}")?;
            Ok(Some(queued))
        })
        .map_err(rpc_store)?
        .ok_or_else(|| gone(&row.id))?;
    publish_queue(core, inner, row)?;
    Ok(queued)
}

/// Changes the queue in one transaction. `false` of `f`: the message does not wait any more.
fn change_queue(
    core: &Core,
    id: &str,
    f: impl FnOnce(&Connection, &str) -> agentsi_store::Result<bool> + Send + 'static,
) -> Result<Vec<QueuedMessage>, RpcError> {
    let store = open_store(core)?;
    let row = row(&store, id)?;
    let inner = lock(&core.threads.inner);
    let thread = id.to_string();
    if !store.write(move |tx| f(tx, &thread)).map_err(rpc_store)? {
        return Err(RpcError::new(
            ErrorKind::NotFound,
            "This message does not wait any more.",
            "It was sent or removed. Read the conversation again.",
        ));
    }
    publish_queue(core, &inner, &row)
}

pub fn edit_queue(
    core: &Core,
    id: &str,
    queued: i64,
    message: Message,
) -> Result<Vec<QueuedMessage>, RpcError> {
    let store = open_store(core)?;
    let row = row(&store, id)?;
    let message = compose::checked(core, &store, &row, message)?;
    if !named(&store, &row, &message)?.is_empty() {
        return Err(RpcError::invalid_params(
            "A message in the queue goes to the agent of this conversation. Send the one with @ as a new message.",
        ));
    }
    let body = json(&message)?;
    change_queue(core, id, move |c, id| {
        rows::edit_queued(c, id, queued, &body)
    })
}

pub fn order_queue(core: &Core, id: &str, ids: Vec<i64>) -> Result<Vec<QueuedMessage>, RpcError> {
    change_queue(core, id, move |c, id| {
        let known: Vec<i64> = rows::queue(c, id)?.into_iter().map(|q| q.id).collect();
        // One that left the queue in the meantime changes nothing for the others.
        let ids: Vec<i64> = ids.into_iter().filter(|i| known.contains(i)).collect();
        rows::order_queue(c, id, &ids)?;
        Ok(true)
    })
}

pub fn remove_queued(core: &Core, id: &str, queued: i64) -> Result<Vec<QueuedMessage>, RpcError> {
    change_queue(core, id, move |c, id| rows::dequeue(c, id, queued, None))
}

pub fn clear_queue(core: &Core, id: &str) -> Result<Vec<QueuedMessage>, RpcError> {
    change_queue(core, id, |c, id| rows::clear_queue(c, id).map(|_| true))
}

// ---- Send -----------------------------------------------------------------------------------

/// Sends a message, or puts it into the queue during a run. It blocks: call it off the event
/// loop.
pub fn send(
    core: &Arc<Core>,
    id: &str,
    message: Message,
    source: Source,
) -> Result<ThreadsSendResult, RpcError> {
    let store = open_store(core)?;
    let row = live_row(&store, id)?;
    let message = compose::checked(core, &store, &row, message)?;
    if source == Source::Composer {
        let agents = named(&store, &row, &message)?;
        if !agents.is_empty() {
            return hand_over(core, &store, &row, &message, &agents);
        }
    }
    match claim(core, &row, Some((&message, source)))? {
        Claim::Queued(queued) => Ok(sent(None, Some(queued))),
        Claim::Mine => match run(core, id, Next::New(message, source))? {
            Ran::Sent(seq) => Ok(sent(Some(seq), None)),
            Ran::Parked(queued) => Ok(sent(None, Some(queued))),
            Ran::Nothing => Err(RpcError::internal("The message was not sent.")),
        },
    }
}

fn sent(seq: Option<i64>, queued: Option<i64>) -> ThreadsSendResult {
    ThreadsSendResult {
        seq,
        queued,
        opened: Vec::new(),
    }
}

enum Claim {
    /// The caller prepares the message, and calls [`run`].
    Mine,
    Queued(i64),
}

fn claim(
    core: &Core,
    row: &Thread,
    message: Option<(&Message, Source)>,
) -> Result<Claim, RpcError> {
    let mut inner = lock(&core.threads.inner);
    if inner.stopping {
        return Err(stops());
    }
    let slot = inner.slot(row);
    if slot.deleted {
        return Err(gone(&row.id));
    }
    if !slot.is_busy() {
        slot.sending = true;
        slot.stop_asked = false;
        slot.go_on = false;
        return Ok(Claim::Mine);
    }
    match message {
        Some((message, Source::Composer)) => {
            enqueue(core, &inner, row, message, false).map(Claim::Queued)
        }
        _ => Err(busy(
            "An answer of this conversation runs.",
            "Wait for its end, or stop it.",
        )),
    }
}

/// Claims a conversation at rest for a caller that has no message. `busy` during a run.
pub(super) fn claim_free(core: &Core, row: &Thread) -> Result<(), RpcError> {
    claim(core, row, None).map(drop)
}

/// Gives a claim back that led to nothing.
pub(super) fn release(core: &Arc<Core>, mut inner: MutexGuard<Inner>, id: &str) {
    if let Some(slot) = inner.slots.get_mut(id) {
        slot.sending = false;
        if slot.state == ThreadState::Waiting {
            slot.set(ThreadState::Idle, None);
        }
        if slot.deleted && slot.actors == 0 {
            inner.slots.remove(id);
        }
    }
    sync(core, &mut inner, id);
    drop(inner);
    // This one took a turn and no place, so the next one that waits can have it.
    next_waiting(core);
}

/// What a claimed slot sends.
pub(super) enum Next {
    New(Message, Source),
    /// The first message of the queue.
    Queue,
}

pub(super) enum Ran {
    Sent(i64),
    /// There was no place, or the owner stopped it. The message is in the queue.
    Parked(i64),
    /// The queue is empty.
    Nothing,
}

/// Sends from a claimed slot. A message that was handed over or parked has released the claim
/// under its lock already, and the slot can have another one by now.
fn run(core: &Arc<Core>, id: &str, next: Next) -> Result<Ran, RpcError> {
    let mut next = next;
    loop {
        let result = try_run(core, id, next);
        if matches!(result, Ok(Ran::Sent(_) | Ran::Parked(_))) {
            return result;
        }
        let mut inner = lock(&core.threads.inner);
        let has_more = matches!(result, Ok(Ran::Nothing)) && has_queue(core, id);
        if let Some(slot) = inner.slots.get_mut(id)
            && has_more
            && !slot.stop_asked
            && !slot.deleted
        {
            // A message came after the look into the empty queue.
            next = Next::Queue;
            continue;
        }
        release(core, inner, id);
        return result;
    }
}

fn has_queue(core: &Core, id: &str) -> bool {
    core.store()
        .ok()
        .flatten()
        .and_then(|s| s.read(|c| rows::queue(c, id)).ok())
        .is_some_and(|q| !q.is_empty())
}

fn try_run(core: &Arc<Core>, id: &str, next: Next) -> Result<Ran, RpcError> {
    let store = open_store(core)?;
    loop {
        let row = live_row(&store, id)?;
        if let Some(ran) = meeting::first(core, &store, &row, &next)? {
            return Ok(ran);
        }
        // The first message gives the title, and the branch of a work copy has it.
        let titled = Thread {
            title: row.title.clone().or_else(|| match &next {
                Next::New(message, _) => compose::title(message),
                Next::Queue => None,
            }),
            ..row.clone()
        };
        let plan = plan(core, &store, &titled)?;
        let provider = plan.agent.content.provider;
        if let Err(message) = auth::require(core, provider) {
            let mut inner = lock(&core.threads.inner);
            let slot = inner.slot(&row);
            slot.provider = provider;
            slot.set(ThreadState::Auth, Some(message.clone()));
            return Err(RpcError::new(
                ErrorKind::Unavailable,
                message,
                "Fix it, then send the message again.",
            ));
        }
        let (message, queued) = match &next {
            Next::New(message, _) => (message.clone(), None),
            Next::Queue => {
                let first = store
                    .read(|c| Ok(rows::queue(c, id)?.into_iter().next()))
                    .map_err(rpc_store)?;
                let Some(first) = first else {
                    return Ok(Ran::Nothing);
                };
                let message = serde_json::from_str(&first.body)
                    .map_err(|e| RpcError::internal(e.to_string()))?;
                if meeting::is_for_all(&store, &row, &message)? {
                    // The owner changed the queue since the look for a meeting.
                    continue;
                }
                (message, Some(first))
            }
        };
        let ready = compose::ready(core, &store, &row, &message)?;
        let work = Work {
            core,
            store: &store,
            row: &row,
            plan: &plan,
            message: &message,
            queued: queued.as_ref(),
            source: match &next {
                Next::New(_, source) => *source,
                Next::Queue => Source::Composer,
            },
        };
        if let Some(ran) = work.deliver(ready)? {
            return Ok(ran);
        }
        // The owner changed the first message of the queue in the meantime.
    }
}

/// The agent with its whole prompt, and the folder.
struct Plan {
    agent: Agent,
    place: work::Place,
    wanted: Launched,
}

fn plan(core: &Core, store: &Store, row: &Thread) -> Result<Plan, RpcError> {
    let registry = registry(core)?;
    let product = registry
        .product(&row.product)
        .map_err(|_| unknown_product(&row.product))?;
    let cwd = product.paths.first().map(PathBuf::from).ok_or_else(|| {
        RpcError::new(
            ErrorKind::Unavailable,
            format!("The product \"{}\" has no folder.", product.id),
            "Add a folder to the product.",
        )
    })?;
    let brief = store
        .read(|c| agentsi_store::read::brief(c, &row.product))
        .map_err(rpc_store)?;
    let agent = resolve(store, &row.product, &row.agent)?;
    let place = work::place(core, row, &agent, &cwd, &socket(core))?;
    let system = system_prompt(
        &agent.content.prompt,
        &DeskContext {
            lead: row.agent == LEAD,
            product: &product.name,
            owner: &registry.owner.name,
            language: &registry.owner.language,
            cwd: &place.cwd.to_string_lossy(),
            works: place.mode.works(),
            brief: &brief.as_ref().map(brief_xml).unwrap_or_default(),
        },
    );
    let (model, effort) = chosen(row, &agent.content);
    let wanted = Launched {
        agent: (agent.product.clone(), agent.version),
        model,
        effort,
        place: (place.mode, place.cwd.clone()),
        system,
    };
    Ok(Plan {
        agent,
        place,
        wanted,
    })
}

/// One prepared message on its way to the agent.
struct Work<'a> {
    core: &'a Arc<Core>,
    store: &'a Arc<Store>,
    row: &'a Thread,
    plan: &'a Plan,
    message: &'a Message,
    queued: Option<&'a rows::Queued>,
    source: Source,
}

enum Place {
    /// The process of the conversation waits for a message.
    Process,
    /// A new process can start.
    Free,
    /// All the places work.
    None,
}

impl Work<'_> {
    /// Stores the message and hands it to the process, or starts one. `None`: the message in
    /// the queue is another one now.
    fn deliver(&self, ready: compose::Ready) -> Result<Option<Ran>, RpcError> {
        let (core, id) = (self.core, &self.row.id);
        let inner = lock(&core.threads.inner);
        let (mut inner, place) = self.place(inner);
        if inner.stopping {
            return Err(stops());
        }
        let slot = inner.slot(self.row);
        if slot.deleted {
            return Err(gone(id));
        }
        slot.provider = self.plan.agent.content.provider;
        if slot.stop_asked || matches!(place, Place::None) {
            let stopped = slot.stop_asked;
            let parked = self.park(&mut inner)?;
            drop(inner);
            if stopped {
                next_waiting(core);
            }
            return Ok(Some(parked));
        }
        let alive = matches!(place, Place::Process);
        let Some(recorded) = self.record(alive)? else {
            return Ok(None);
        };
        items::publish(core, id, &recorded.new_items, true);
        if self.queued.is_some() {
            publish_queue(core, &inner, self.row)?;
        } else {
            changed(core, &inner, id);
        }
        let delivery = Delivery {
            text: format!(
                "{}{}",
                recorded.recap,
                owner_text(&recorded.notes, &ready.text)
            ),
            images: ready.images,
            notes: recorded.note_seqs.clone(),
            turn: recorded.seq,
        };
        let slot = inner.slot(self.row);
        slot.turn = Some(recorded.seq);
        let handed = alive
            && slot
                .commands
                .as_ref()
                .is_some_and(|c| c.send(Cmd::Send(delivery.clone())).is_ok());
        if handed {
            slot.set(ThreadState::Working, None);
        } else {
            self.start(&mut inner, &recorded, delivery);
        }
        inner.slot(self.row).sending = false;
        sync(core, &mut inner, id);
        Ok(Some(Ran::Sent(recorded.seq)))
    }

    /// Finds a place for the message. It gives the place of a conversation at rest to this one,
    /// and it waits for a process that ends.
    fn place<'g>(&self, mut inner: MutexGuard<'g, Inner>) -> (MutexGuard<'g, Inner>, Place) {
        let threads = &self.core.threads;
        let deadline = Instant::now() + END_WAIT;
        loop {
            let slot = inner.slot(self.row);
            if slot.deleted || slot.stop_asked {
                return (inner, Place::None);
            }
            let fits = slot.launched.as_ref() == Some(&self.plan.wanted);
            if slot.commands.is_some() && fits {
                return (inner, Place::Process);
            }
            let alone = slot.actors == 0;
            // A process with an older prompt, model or effort ends. The session goes on in the
            // next one.
            inner.end(&self.row.id);
            let alive: usize = inner.slots.values().map(|s| s.actors).sum();
            if inner.stopping || (alone && alive < places()) {
                return (inner, Place::Free);
            }
            let held = inner
                .slots
                .values()
                .filter(|s| s.commands.is_some())
                .count();
            if alive == held {
                let rests = inner
                    .slots
                    .iter()
                    .filter(|(_, s)| s.commands.is_some() && !s.is_busy())
                    .min_by_key(|(_, s)| s.rested)
                    .map(|(id, _)| id.clone());
                let Some(rests) = rests else {
                    return (inner, Place::None);
                };
                inner.end(&rests);
                sync(self.core, &mut inner, &rests);
            }
            let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                return (inner, Place::None);
            };
            inner = threads
                .freed
                .wait_timeout(inner, left)
                .unwrap_or_else(|p| p.into_inner())
                .0;
        }
    }

    /// Leaves the message in the queue: the owner stopped it, or all the places work. In the
    /// second case the conversation waits for its turn.
    fn park(&self, inner: &mut Inner) -> Result<Ran, RpcError> {
        let (core, id) = (self.core, &self.row.id);
        if self.source == Source::Desk && inner.slot(self.row).stop_asked {
            return Err(busy("You stopped this message.", "Send it again."));
        }
        if self.source == Source::Desk {
            return Err(busy(
                "Too many conversations run at the same time.",
                "Wait for the end of one, or stop one.",
            ));
        }
        let queued = match self.queued {
            Some(q) => q.id,
            None => enqueue(core, inner, self.row, self.message, true)?,
        };
        let slot = inner.slot(self.row);
        slot.sending = false;
        if slot.stop_asked {
            slot.set(ThreadState::Idle, None);
        } else {
            slot.set(ThreadState::Waiting, None);
            inner.waiting.push_back(id.clone());
        }
        sync(core, inner, id);
        Ok(Ran::Parked(queued))
    }

    /// Stores the message and what goes before it, in one transaction.
    fn record(&self, alive: bool) -> Result<Option<Recorded>, RpcError> {
        let fresh = new_id()?;
        let owner = new_item(
            &ThreadItem::Owner {
                text: self.message.text.clone(),
                attachments: self.message.attachments.clone(),
            },
            Put::default(),
        )?;
        let provider = self.plan.agent.content.provider;
        let moved = new_item(
            &ThreadItem::Info {
                text: format!(
                    "This agent runs on {} now. It gets a copy of the last messages.",
                    provider.label()
                ),
            },
            Put::default(),
        )?;
        let title = compose::title(self.message);
        let new = Record {
            id: self.row.id.clone(),
            provider,
            fresh,
            owner,
            moved,
            title,
            queued: self.queued.map(|q| (q.id, q.body.clone())),
            clear_draft: self.queued.is_none(),
            alive,
        };
        let id = self.row.id.clone();
        match self
            .store
            .write(move |tx| new.write(tx))
            .map_err(rpc_store)?
        {
            Wrote::Recorded(r) => Ok(Some(*r)),
            Wrote::Changed => Ok(None),
            Wrote::Gone => Err(gone(&id)),
        }
    }

    fn start(&self, inner: &mut Inner, recorded: &Recorded, first: Delivery) {
        let content = &self.plan.agent.content;
        inner.generations += 1;
        let generation = inner.generations;
        let (commands, inbox) = Commands::new();
        let waker = commands.waker();
        let slot = inner.slot(self.row);
        slot.generation = generation;
        slot.commands = Some(commands);
        slot.launched = Some(self.plan.wanted.clone());
        slot.live = None;
        slot.meeting = false;
        slot.actors += 1;
        slot.set(ThreadState::Starting, None);
        let spec = Spec {
            cwd: self.plan.place.cwd.clone(),
            model: self.plan.wanted.model.clone(),
            effort: self.plan.wanted.effort.clone(),
            instructions: self.plan.wanted.system.clone(),
            resume: recorded.resume.clone(),
            new_id: Some(recorded.new_id.clone()),
            keep: true,
            access: self.plan.place.access(),
            protected: self.plan.place.protected.clone(),
            hidden: self.plan.place.hidden.clone(),
            mcp: Some(mcp_server(
                &agentsi_program(),
                &socket(self.core),
                &recorded.session,
            )),
            schema: None,
            // Claude has no limit for a conversation. Codex has one for each answer.
            limit: (!content.provider.is_claude())
                .then(|| Limit::TurnTokens(content.turn_tokens.unwrap_or(CODEX_TURN_TOKENS))),
        };
        let spawned = actor::spawn(
            self.core.clone(),
            actor::Start {
                thread: self.row.id.clone(),
                agent: self.row.agent.clone(),
                generation,
                provider: content.provider,
                spec,
                mode: self.plan.place.mode,
                copy: self.plan.place.copy.clone(),
                first,
                inbox,
                waker,
                limits: Limits::from_env(),
            },
        );
        if let Err(e) = spawned {
            let slot = inner.slot(self.row);
            slot.actors -= 1;
            slot.commands = None;
            let text = format!("The agent did not start: {e}");
            slot.set(ThreadState::Failed, Some(text));
        }
    }
}

/// What one message writes.
struct Record {
    id: String,
    provider: ProviderId,
    /// A new id for a provider that lets the caller choose it.
    fresh: String,
    owner: NewItem,
    /// The line for an agent that moved to another provider.
    moved: NewItem,
    title: Option<String>,
    queued: Option<(i64, String)>,
    clear_draft: bool,
    /// The process has the conversation, so it needs no copy.
    alive: bool,
}

struct Recorded {
    seq: i64,
    /// The id for `agentsi mcp`.
    session: String,
    /// The conversation of the provider that the process resumes.
    resume: Option<String>,
    /// The id of a new conversation of the provider.
    new_id: String,
    /// The earlier messages, when the provider does not have them.
    recap: String,
    notes: Vec<String>,
    note_seqs: Vec<i64>,
    /// The seqs of the items that this message stored, in order.
    new_items: Vec<i64>,
}

enum Wrote {
    Recorded(Box<Recorded>),
    /// The message of the queue is another one now.
    Changed,
    Gone,
}

impl Record {
    fn write(self, tx: &Connection) -> agentsi_store::Result<Wrote> {
        let id = self.id.as_str();
        let Some(row) = rows::get(tx, id)?.filter(|r| r.archived_at.is_none()) else {
            return Ok(Wrote::Gone);
        };
        let Some(member) = rows::member_of(tx, id, &row.agent)? else {
            return Ok(Wrote::Gone);
        };
        if let Some((queued, body)) = &self.queued
            && !rows::dequeue(tx, id, *queued, Some(body))?
        {
            return Ok(Wrote::Changed);
        }
        let had_owner = rows::has_owner(tx, id)?;
        let mut new_items = Vec::new();
        // Only the provider that has the conversation can continue it.
        let mut resume = member.provider_session;
        if member.provider != self.provider.key() {
            resume = None;
            rows::set_provider_session(tx, id, &row.agent, self.provider.key(), None)?;
            if had_owner {
                new_items.extend(rows::add_item(tx, id, &self.moved)?);
            }
        }
        new_items.extend(rows::gather_notes(tx, id)?);
        let (mut notes, mut note_seqs) = (Vec::new(), Vec::new());
        for (seq, body) in rows::unsent(tx, id)? {
            note_seqs.push(seq);
            notes.extend(said(ThreadItem::read(&body)));
        }
        if row.title.is_none()
            && let Some(title) = &self.title
        {
            rows::set_title(tx, id, title)?;
        }
        if self.clear_draft {
            rows::set_draft(tx, id, "{}")?;
        }
        let Some(seq) = rows::add_item(tx, id, &self.owner)? else {
            return Ok(Wrote::Gone);
        };
        new_items.push(seq);
        let recap = if self.alive || resume.is_some() {
            String::new()
        } else if had_owner {
            compose::recap(tx, id, seq, EARLIER)?
        } else if let (Some(parent), Some(at)) = (&row.parent, row.parent_seq) {
            compose::recap(tx, parent, at, FROM_ANOTHER)?
        } else {
            String::new()
        };
        Ok(Wrote::Recorded(Box::new(Recorded {
            seq,
            // The first conversation of the provider has the id of `agentsi mcp`. A later one
            // needs another, because Claude Code takes each id once.
            new_id: if had_owner {
                self.fresh
            } else {
                member.session.clone()
            },
            session: member.session,
            resume,
            recap,
            notes,
            note_seqs,
            new_items,
        })))
    }
}

pub(super) const EARLIER: &str =
    "These are the last messages of this conversation. You do not have them any more.";
const FROM_ANOTHER: &str = "The owner comes from a conversation with another agent. These are its last messages, for context.";

/// The words of a note or a link for the agent.
fn said(item: ThreadItem) -> Option<String> {
    match item {
        ThreadItem::Note { text, .. } => Some(text),
        ThreadItem::Link {
            way: LinkWay::Opened,
            name,
            title,
            ..
        } => Some(format!(
            "The owner asked {name} in another conversation: \"{title}\"."
        )),
        _ => None,
    }
}

// ---- Stop, and the turn of the next one -----------------------------------------------------

/// Stops the run of a conversation and keeps its session. False when nothing ran.
pub fn stop(core: &Core, id: &str) -> bool {
    let mut inner = lock(&core.threads.inner);
    interrupt(core, &mut inner, id)
}

fn interrupt(core: &Core, inner: &mut Inner, id: &str) -> bool {
    inner.waiting.retain(|w| w != id);
    let Some(slot) = inner.slots.get_mut(id) else {
        return false;
    };
    let was_busy = slot.is_busy();
    slot.stop_asked = slot.sending;
    match slot.state {
        ThreadState::Waiting => slot.set(ThreadState::Idle, None),
        ThreadState::Starting | ThreadState::Working => {
            slot.set(ThreadState::Stopping, None);
            if let Some(commands) = &slot.commands {
                let _ = commands.send(Cmd::Interrupt);
            }
        }
        _ => {}
    }
    sync(core, inner, id);
    core.threads.freed.notify_all();
    was_busy
}

/// Sends the queue now, with the message `queued` first. A run stops for it.
pub fn queue_run(core: &Arc<Core>, id: &str, queued: Option<i64>) -> Result<(), RpcError> {
    let store = open_store(core)?;
    let row = live_row(&store, id)?;
    match queued {
        Some(queued) => {
            change_queue(core, id, move |c, id| {
                if !rows::queue(c, id)?.iter().any(|q| q.id == queued) {
                    return Ok(false);
                }
                rows::order_queue(c, id, &[queued])?;
                Ok(true)
            })?;
        }
        None if row.queued == 0 => return Ok(()),
        None => {}
    }
    {
        let mut inner = lock(&core.threads.inner);
        let slot = inner.slot(&row);
        if slot.is_busy() {
            // A message that is prepared or that waits is at the start of the queue already.
            if items::runs(slot.state) {
                slot.go_on = true;
                if slot.state != ThreadState::Stopping {
                    interrupt(core, &mut inner, id);
                }
            }
            return Ok(());
        }
    }
    match claim(core, &row, None) {
        // Another message came first. The queue follows it.
        Err(e) if e.kind() == ErrorKind::Busy => Ok(()),
        Err(e) => Err(e),
        Ok(_) => run(core, id, Next::Queue).map(drop),
    }
}

/// Sends the first message of the queue from a claimed slot, on a thread of its own. An error
/// has nobody to go to, so the conversation shows it.
pub(super) fn go(core: &Arc<Core>, id: &str) {
    let running = Running::new();
    let (shared, thread) = (core.clone(), id.to_string());
    let spawned = std::thread::Builder::new()
        .name("agentsi-queue".into())
        .spawn(move || {
            let _running = running;
            if let Err(e) = run(&shared, &thread, Next::Queue) {
                let mut inner = lock(&shared.threads.inner);
                if let Some(slot) = inner.slots.get_mut(&thread)
                    && !slot.is_busy()
                    && slot.state != ThreadState::Auth
                {
                    slot.set(ThreadState::Failed, Some(e.message));
                }
                sync(&shared, &mut inner, &thread);
            }
        });
    if let Err(e) = spawned {
        eprintln!("core: the queue of the conversation {id} does not go on: {e}");
        if let Some(slot) = lock(&core.threads.inner).slots.get_mut(id) {
            slot.sending = false;
        }
    }
}

/// A run ended. `well`: the queue goes on. `failed`: what the owner sees. True: the process
/// gives its place to a conversation that waits.
pub(super) fn turn_over(core: &Arc<Core>, id: &str, well: bool, failed: Option<String>) -> bool {
    let mut inner = lock(&core.threads.inner);
    let Some(slot) = inner.slots.get_mut(id) else {
        return true;
    };
    let stopped = slot.state == ThreadState::Stopping;
    let go_on = std::mem::take(&mut slot.go_on) || (well && !stopped);
    slot.live = None;
    slot.answered = well && !stopped;
    slot.rested = Instant::now();
    match failed {
        Some(message) => slot.set(ThreadState::Failed, Some(message)),
        None => slot.set(ThreadState::Idle, None),
    }
    let more = go_on && claim_queue(core, &mut inner, id);
    let leave = !more && !inner.waiting.is_empty();
    if leave && let Some(slot) = inner.slots.get_mut(id) {
        // In the same step, so no message goes to a process that ends.
        slot.commands = None;
    }
    sync(core, &mut inner, id);
    drop(inner);
    if more {
        go(core, id);
    }
    leave
}

/// Claims a slot for the first message of its queue. False when nothing waits there. The caller
/// calls [`go`] with no lock.
pub(super) fn claim_queue(core: &Core, inner: &mut Inner, id: &str) -> bool {
    if inner.stopping || !has_queue(core, id) {
        return false;
    }
    let Some(slot) = inner
        .slots
        .get_mut(id)
        .filter(|s| !s.deleted && !s.is_busy())
    else {
        return false;
    };
    slot.sending = true;
    slot.stop_asked = false;
    true
}

/// A place is free: the first conversation that waits takes it.
pub(super) fn next_waiting(core: &Arc<Core>) {
    let id = {
        let mut inner = lock(&core.threads.inner);
        loop {
            let Some(id) = inner.waiting.pop_front() else {
                return;
            };
            if let Some(slot) = inner.slots.get_mut(&id)
                && slot.state == ThreadState::Waiting
                && !slot.sending
            {
                slot.sending = true;
                slot.stop_asked = false;
                break id;
            }
        }
    };
    go(core, &id);
}

// ---- `@name` --------------------------------------------------------------------------------

/// The other agents that a message names, with their names.
fn named(store: &Store, row: &Thread, message: &Message) -> Result<Vec<Agent>, RpcError> {
    let (agents, mentioned) = meeting::mentioned(store, row, message)?;
    // A meeting has each agent already, in this conversation.
    if mentioned.contains(&Mention::All) {
        // Before the queue, so no message there can stop it.
        meeting::question(message)?;
        return Ok(Vec::new());
    }
    let mut found = Vec::new();
    for who in mentioned {
        match who {
            Mention::Agent(id) if id != row.agent => {
                found.extend(agents.iter().find(|a| a.id == id).cloned());
            }
            // The agent in charge answers here.
            Mention::Agent(_) | Mention::All => {}
        }
    }
    Ok(found)
}

/// Opens a conversation with each named agent, with a link in both, and sends the message
/// there. This conversation keeps the message, and its agent hears of it at the next one.
fn hand_over(
    core: &Arc<Core>,
    store: &Arc<Store>,
    row: &Thread,
    message: &Message,
    agents: &[Agent],
) -> Result<ThreadsSendResult, RpcError> {
    let title = compose::title(message).unwrap_or_default();
    let mut children = Vec::new();
    for agent in agents {
        // Each conversation has its own images, so a delete of one takes none of another.
        let mut copied = Vec::new();
        let mut own = message.clone();
        for a in &mut own.attachments {
            if let Attachment::Image { id, .. } = a {
                let new = new_id()?;
                copied.push((std::mem::replace(id, new.clone()), new));
            }
        }
        children.push(Child {
            id: new_id()?,
            agent: agent.id.clone(),
            name: agent.content.name.clone(),
            provider: agent.content.provider,
            message: own,
            copied,
        });
    }
    let owner = new_item(
        &ThreadItem::Owner {
            text: message.text.clone(),
            attachments: message.attachments.clone(),
        },
        Put::default(),
    )?;
    let from = store
        .read(|c| super::agent_now(c, row))
        .map_err(rpc_store)?
        .0;
    let (parent, product, new) = (row.id.clone(), row.product.clone(), children.clone());
    let link_title = row.title.clone().unwrap_or_else(|| title.clone());
    let name = title.clone();
    let seq = {
        // Under the lock, so the items of a run come in the order of their rows.
        let inner = lock(&core.threads.inner);
        let (seq, seqs) = store
            .write(move |tx| {
                // Before the owner message: the next one looks only at what came after it.
                let notes = rows::gather_notes(tx, &parent)?;
                let Some(seq) = rows::add_item(tx, &parent, &owner)? else {
                    return Ok(None);
                };
                let mut seqs = notes;
                seqs.push(seq);
                if rows::get(tx, &parent)?.is_some_and(|r| r.title.is_none()) && !name.is_empty() {
                    rows::set_title(tx, &parent, &name)?;
                }
                rows::set_draft(tx, &parent, "{}")?;
                for child in &new {
                    let link = |way, thread: &str, agent: &str, name: &str, title: &str| {
                        new_item(
                            &ThreadItem::Link {
                                way,
                                thread: thread.into(),
                                agent: agent.into(),
                                name: name.into(),
                                title: title.into(),
                            },
                            Put {
                                turn: (way == LinkWay::Opened).then_some(seq),
                                ..Put::default()
                            },
                        )
                        .map_err(|e| agentsi_store::Error::Other(e.message))
                    };
                    rows::add(
                        tx,
                        &rows::New {
                            id: &child.id,
                            product: &product,
                            agent: &child.agent,
                            provider: child.provider.key(),
                            at: &owner.at,
                            parent: Some((&parent, seq)),
                        },
                    )?;
                    let opened =
                        link(LinkWay::Opened, &child.id, &child.agent, &child.name, &name)?;
                    seqs.extend(rows::add_item(tx, &parent, &opened)?);
                    let from = link(LinkWay::From, &parent, &from.id, &from.name, &link_title)?;
                    rows::add_item(tx, &child.id, &from)?;
                    for (old, new) in &child.copied {
                        if let Some(image) = rows::image(tx, &parent, old)? {
                            let image = rows::Image {
                                id: new.clone(),
                                ..image
                            };
                            rows::add_image(tx, &child.id, &image, &owner.at)?;
                        }
                    }
                }
                Ok(Some((seq, seqs)))
            })
            .map_err(rpc_store)?
            .ok_or_else(|| gone(&row.id))?;
        core.threads.forget_newest(&row.product);
        items::publish(core, &row.id, &seqs, true);
        changed(core, &inner, &row.id);
        for child in &children {
            changed(core, &inner, &child.id);
        }
        seq
    };
    let mut opened = Vec::new();
    for child in children {
        let error = first_message(core, store, &child).err().map(|e| e.message);
        let thread = super::view_of(core, &child.id)?;
        opened.push(OpenedThread { thread, error });
    }
    Ok(ThreadsSendResult {
        seq: Some(seq),
        queued: None,
        opened,
    })
}

#[derive(Clone)]
struct Child {
    id: String,
    agent: String,
    name: String,
    provider: ProviderId,
    message: Message,
    /// The images: the id in the parent, and the one here.
    copied: Vec<(String, String)>,
}

/// Sends the message of a conversation that `@name` opened. When the agent cannot run, the
/// message becomes the draft.
fn first_message(core: &Arc<Core>, store: &Store, child: &Child) -> Result<(), RpcError> {
    let row = row(store, &child.id)?;
    claim(core, &row, None)?;
    let sent = run(
        core,
        &child.id,
        Next::New(child.message.clone(), Source::Composer),
    );
    if sent.is_err() {
        let (id, draft) = (child.id.clone(), json(&child.message)?);
        store
            .write(move |tx| rows::set_draft(tx, &id, &draft))
            .map_err(rpc_store)?;
    }
    sent.map(drop)
}

// ---- The program for `agentsi mcp` ----------------------------------------------------------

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
