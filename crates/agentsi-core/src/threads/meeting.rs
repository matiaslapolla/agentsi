//! `@all` in a conversation: a meeting of the agents of the project. Spec:
//! `docs/specs/redesign-m1-meetings.md`.
//!
//! A meeting holds the slot of its conversation as an agent process does: it has commands, a
//! generation and a place among the actors. So a stop, a delete, the queue and the stop of the
//! core reach it with no code of their own. All of its end is one transaction, and a start of
//! the core closes a meeting that a crash left.

use super::actor::{Cmd, Commands};
use super::items::{self, Put, new_item};
use super::run::{Next, Ran, Source, enqueue, next_waiting, publish_queue, stops, turn_over};
use super::{Inner, Running, changed, compose, gone, open_store, registry, rpc_store, sync};
use crate::providers;
use crate::state::{Core, lock};
use agentsi_agency::agents::{self, Agent};
use agentsi_agency::compose::mention::{Mention, mentions, without_all};
use agentsi_agency::meeting::card::{self, Told};
use agentsi_agency::meeting::running::{Entry, Refused};
use agentsi_agency::meeting::{
    Answered, Env, InThread, MeetingOptions, MeetingOutcome, Sink, brief, run_meeting,
};
use agentsi_agency::registry::Product;
use agentsi_proto::events::{DataChanged, DataChangedParams, MeetingEvent, MeetingEventParams};
use agentsi_proto::meeting_api::{
    BriefAnswers, BriefState, CARD_DECISIONS, CardAgent, MeetingAnswer, MeetingMember,
    MeetingProgress, MeetingProgressParams, MeetingRun, MeetingState, MeetingUsage, MemberState,
};
use agentsi_proto::rpc::{ErrorKind, RpcError};
use agentsi_proto::threads_api::{Attachment, Message, ThreadItem, ThreadState};
use agentsi_store::threads::{self as rows, By, NewItem, Thread};
use agentsi_store::{Store, read};
use rusqlite::Connection;
use std::panic::AssertUnwindSafe;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// A line of an agent can hold a whole file. A longer line stays out of the events.
const MAX_EVENT_LINE: usize = 1 << 20;

// ---- What a message asks --------------------------------------------------------------------

/// The agents that can be named in a project, and who a message names.
pub(super) fn mentioned(
    store: &Store,
    row: &Thread,
    message: &Message,
) -> Result<(Vec<Agent>, Vec<Mention>), RpcError> {
    if !message.text.contains('@') {
        return Ok((Vec::new(), Vec::new()));
    }
    let agents = store
        .read(|c| Ok(compose::agents_of(c, &row.product)?))
        .map_err(rpc_store)?;
    let names: Vec<(String, String)> = agents
        .iter()
        .map(|a| (a.id.clone(), a.content.name.clone()))
        .collect();
    let attached: Vec<&str> = message
        .attachments
        .iter()
        .filter_map(|a| match a {
            Attachment::File { path } => Some(path.as_str()),
            Attachment::Ticket { id } => Some(id.as_str()),
            _ => None,
        })
        .collect();
    let found = mentions(&message.text, &names, &attached);
    Ok((agents, found))
}

/// True when a message asks for a meeting.
pub(super) fn is_for_all(store: &Store, row: &Thread, m: &Message) -> Result<bool, RpcError> {
    Ok(mentioned(store, row, m)?.1.contains(&Mention::All))
}

/// What the agents get.
#[derive(Clone)]
struct Asked {
    question: String,
    /// The text of the attachments.
    context: String,
}

/// The question of a message with `@all`. An error says why no meeting can have it.
pub(super) fn question(message: &Message) -> Result<String, RpcError> {
    let has_image = |a: &Attachment| matches!(a, Attachment::Image { .. });
    if message.attachments.iter().any(has_image) {
        return Err(RpcError::invalid_params(
            "A meeting does not take images. Take the image out, or ask one agent.",
        ));
    }
    let question = without_all(&message.text);
    if question.is_empty() {
        return Err(RpcError::invalid_params(
            "Write the question for the agents after @all.",
        ));
    }
    Ok(question)
}

fn asked(core: &Core, store: &Store, row: &Thread, message: &Message) -> Result<Asked, RpcError> {
    let question = question(message)?;
    let context = if message.attachments.is_empty() {
        String::new()
    } else {
        let only = Message {
            text: String::new(),
            attachments: message.attachments.clone(),
        };
        compose::ready(core, store, row, &only)?.text
    };
    Ok(Asked { question, context })
}

/// The core asks for the brief one time, before the first meeting of a project.
fn needs_brief(store: &Store, product: &str) -> Result<bool, RpcError> {
    store
        .read(|c| {
            Ok(read::brief(c, product)?.is_none()
                && read::minutes_list(c, product)?.is_empty()
                && !rows::has_kind(c, product, "brief")?)
        })
        .map_err(rpc_store)
}

// ---- The start ------------------------------------------------------------------------------

/// Where the owner message of a meeting comes from.
enum Origin {
    New(Message),
    /// The first message of the queue, with its row.
    Queue(Message, rows::Queued),
    /// A message that waits for the brief: the `seq` of the `brief` item, and the answers.
    Brief(i64, Option<BriefAnswers>),
}

/// Starts a meeting when the next message of a claimed slot asks for one. `None`: it does not.
pub(super) fn first(
    core: &Arc<Core>,
    store: &Arc<Store>,
    row: &Thread,
    next: &Next,
) -> Result<Option<Ran>, RpcError> {
    loop {
        let origin = match next {
            Next::New(_, Source::Desk) => return Ok(None),
            Next::New(message, _) => Origin::New(message.clone()),
            Next::Queue => {
                let first = store
                    .read(|c| Ok(rows::queue(c, &row.id)?.into_iter().next()))
                    .map_err(rpc_store)?;
                let Some(first) = first else {
                    return Ok(None);
                };
                let message = serde_json::from_str(&first.body)
                    .map_err(|e| RpcError::internal(e.to_string()))?;
                Origin::Queue(message, first)
            }
        };
        let (Origin::New(message) | Origin::Queue(message, _)) = &origin else {
            return Ok(None);
        };
        if !is_for_all(store, row, message)? {
            return Ok(None);
        }
        let asked = asked(core, store, row, message)?;
        // The owner can change the queue in the meantime. Then its first message is read again.
        if let Some(ran) = begin(core, store, row, origin, asked)? {
            return Ok(Some(ran));
        }
    }
}

/// `meeting.brief`: takes the words of the owner, or the skip, and starts the meeting that waits.
pub fn answer_brief(
    core: &Arc<Core>,
    id: &str,
    seq: i64,
    answers: Option<BriefAnswers>,
) -> Result<(), RpcError> {
    let store = open_store(core)?;
    let row = super::run::live_row(&store, id)?;
    let question = store
        .read(|c| {
            let Some((item, _)) = rows::item(c, id, seq)?.filter(|(i, _)| i.kind == "brief") else {
                return Ok(None);
            };
            let turn = item.turn.unwrap_or_default();
            Ok(rows::item(c, id, turn)?.map(|(i, _)| i.body))
        })
        .map_err(rpc_store)?;
    let Some(ThreadItem::Owner { text, attachments }) = question.map(|b| ThreadItem::read(&b))
    else {
        return Err(RpcError::new(
            ErrorKind::NotFound,
            "This question is not there any more.",
            "Ask the agents again with @all.",
        ));
    };
    let asked = asked(core, &store, &row, &Message { text, attachments })?;
    super::run::claim_free(core, &row)?;
    let done = begin(core, &store, &row, Origin::Brief(seq, answers), asked);
    if done.is_err() {
        super::run::release(core, lock(&core.threads.inner), id);
    }
    done.map(drop)
}

/// The agents that are on in the project, as the item of the meeting shows them.
fn members(c: &Connection, product: &Product) -> Vec<MeetingMember> {
    product
        .roles
        .iter()
        .map(|id| {
            let agent = agents::resolve(c, &product.id, id).ok();
            MeetingMember {
                agent: id.clone(),
                name: card::name_of(c, &product.id, id),
                provider: agent.as_ref().map(|a| a.content.provider.into()),
                model: agent.and_then(|a| a.content.model),
                state: MemberState::Working,
                answer: None,
                reason: None,
            }
        })
        .collect()
}

/// What the first transaction of a meeting did.
enum Wrote {
    Items {
        /// The `seq` of the owner message.
        turn: i64,
        /// The items that are new or changed.
        seqs: Vec<i64>,
        /// The item of the meeting. `None`: the core asks for the brief first.
        meeting: Option<(i64, MeetingRun)>,
    },
    /// The message of the queue is another one now.
    Changed,
}

/// Stores the message and the meeting, and starts it. `None`: the queue changed.
fn begin(
    core: &Arc<Core>,
    store: &Arc<Store>,
    row: &Thread,
    origin: Origin,
    asked: Asked,
) -> Result<Option<Ran>, RpcError> {
    let id = &row.id;
    let product = registry(core)?
        .product(&row.product)
        .map_err(|_| super::unknown_product(&row.product))?
        .clone();
    let ask_first = !matches!(origin, Origin::Brief(..)) && needs_brief(store, &row.product)?;
    let name = format!("thread-{id}-{}", agentsi_agency::clock::now_ms());
    let entry = Entry::for_product(name.clone(), &row.product).map_err(|r| match r {
        Refused::CoreStops => stops(),
        Refused::NameTaken => RpcError::internal("Two meetings have one name."),
    })?;

    let mut inner = lock(&core.threads.inner);
    if inner.stopping {
        return Err(stops());
    }
    let slot = inner.slot(row);
    if slot.deleted {
        return Err(gone(id));
    }
    if slot.stop_asked {
        let parked = park(core, &mut inner, row, &origin)?;
        drop(inner);
        // This one took a turn and no place, so the next one that waits can have it.
        next_waiting(core);
        return Ok(Some(parked));
    }
    let run = MeetingRun {
        meeting: name.clone(),
        question: asked.question.clone(),
        state: MeetingState::Answering,
        agents: Vec::new(),
        minutes: None,
        message: None,
    };
    let from_queue = matches!(origin, Origin::Queue(..));
    let is_brief = matches!(origin, Origin::Brief(..));
    let start = Start {
        id: id.clone(),
        product,
        origin,
        run,
        ask_first,
    };
    let wrote = store
        .try_write(move |tx| start.write(tx))
        .map_err(rpc_store)??;
    let Wrote::Items {
        turn,
        seqs,
        meeting,
    } = wrote
    else {
        return Ok(None);
    };
    items::publish(core, id, &seqs, !is_brief);
    if from_queue {
        publish_queue(core, &inner, row)?;
    } else {
        changed(core, &inner, id);
    }
    if is_brief {
        // The prompt of the conversations has the brief.
        core.publish::<DataChanged>(&DataChangedParams {
            product: row.product.clone(),
            kind: "roles".into(),
        });
    }
    let Some((seq, run)) = meeting else {
        // The core asked for the brief. The meeting starts with the answer, and what else is in
        // the queue comes after it.
        let slot = inner.slot(row);
        slot.sending = false;
        slot.set(ThreadState::Idle, None);
        sync(core, &mut inner, id);
        drop(inner);
        // This one took a turn and no place, so the next one that waits can have it.
        next_waiting(core);
        return Ok(Some(Ran::Sent(turn)));
    };

    // The process of the agent in charge does not know what the meeting says. The next message
    // starts another one with it.
    inner.end(id);
    inner.generations += 1;
    let generation = inner.generations;
    let (commands, inbox) = Commands::new();
    let slot = inner.slot(row);
    slot.generation = generation;
    slot.commands = Some(commands);
    slot.launched = None;
    slot.turn = Some(turn);
    slot.live = None;
    slot.actors += 1;
    slot.meeting = true;
    slot.sending = false;
    slot.set(ThreadState::Working, None);
    sync(core, &mut inner, id);
    drop(inner);

    let meeting = Meeting {
        core: core.clone(),
        at: At {
            product: row.product.clone(),
            thread: id.clone(),
            turn,
            seq,
        },
        generation,
        run: Mutex::new(run),
        spent: Mutex::default(),
        started: Instant::now(),
    };
    meeting.start(entry, inbox, asked);
    Ok(Some(Ran::Sent(turn)))
}

/// The owner stopped the message before the meeting began: it waits in the queue.
fn park(core: &Core, inner: &mut Inner, row: &Thread, origin: &Origin) -> Result<Ran, RpcError> {
    let queued = match origin {
        Origin::New(message) => enqueue(core, inner, row, message, true)?,
        Origin::Queue(_, queued) => queued.id,
        Origin::Brief(..) => {
            return Err(RpcError::new(
                ErrorKind::Conflict,
                "You stopped the meeting before it began.",
                "Answer again, or skip.",
            ));
        }
    };
    let slot = inner.slot(row);
    slot.sending = false;
    slot.set(ThreadState::Idle, None);
    sync(core, inner, &row.id);
    Ok(Ran::Parked(queued))
}

fn body(item: &ThreadItem) -> Result<String, RpcError> {
    serde_json::to_string(item).map_err(|e| RpcError::internal(e.to_string()))
}

/// The first transaction of a meeting. An error rolls all of it back.
struct Start {
    id: String,
    product: Product,
    origin: Origin,
    run: MeetingRun,
    ask_first: bool,
}

impl Start {
    fn write(mut self, tx: &rusqlite::Transaction) -> Result<Wrote, RpcError> {
        let id = self.id.as_str();
        let row = rows::get(tx, id)
            .map_err(rpc_store)?
            .filter(|r| r.archived_at.is_none())
            .ok_or_else(|| gone(id))?;
        let add = |item: &ThreadItem, turn: Option<i64>| -> Result<i64, RpcError> {
            let put = Put {
                turn,
                ..Put::default()
            };
            rows::add_item(tx, id, &new_item(item, put)?)
                .map_err(rpc_store)?
                .ok_or_else(|| gone(id))
        };
        let mut seqs = Vec::new();
        let is_brief = matches!(self.origin, Origin::Brief(..));
        if !is_brief {
            // Before the message, because a later look takes only the notes after it.
            seqs.extend(rows::gather_notes(tx, id).map_err(rpc_store)?);
        }
        let turn = match self.origin {
            Origin::Brief(seq, answers) => {
                seqs.push(seq);
                settle_brief(tx, id, seq, &self.product, answers.as_ref())?
            }
            Origin::New(message) => {
                rows::set_draft(tx, id, "{}").map_err(rpc_store)?;
                add(&owner(message), None)?
            }
            Origin::Queue(message, queued) => {
                if !rows::dequeue(tx, id, queued.id, Some(&queued.body)).map_err(rpc_store)? {
                    return Ok(Wrote::Changed);
                }
                add(&owner(message), None)?
            }
        };
        if !is_brief {
            seqs.push(turn);
            let title = compose::title(&Message {
                text: self.run.question.clone(),
                attachments: Vec::new(),
            });
            if let (None, Some(title)) = (&row.title, title) {
                rows::set_title(tx, id, &title).map_err(rpc_store)?;
            }
        }
        if self.ask_first {
            let ask = brief::ask();
            seqs.push(add(&ThreadItem::Brief { ask }, Some(turn))?);
            return Ok(Wrote::Items {
                turn,
                seqs,
                meeting: None,
            });
        }
        self.run.agents = members(tx, &self.product);
        let item = ThreadItem::Meeting {
            run: self.run.clone(),
        };
        let seq = add(&item, Some(turn))?;
        seqs.push(seq);
        Ok(Wrote::Items {
            turn,
            seqs,
            meeting: Some((seq, self.run)),
        })
    }
}

fn owner(message: Message) -> ThreadItem {
    ThreadItem::Owner {
        text: message.text,
        attachments: message.attachments,
    }
}

/// Closes the question for the brief, and stores the brief when the owner answered. Gives the
/// `seq` of the owner message.
fn settle_brief(
    tx: &Connection,
    id: &str,
    seq: i64,
    product: &Product,
    answers: Option<&BriefAnswers>,
) -> Result<i64, RpcError> {
    let missing = || {
        RpcError::new(
            ErrorKind::NotFound,
            "This question is not there any more.",
            "Ask the agents again with @all.",
        )
    };
    let (item, _) = rows::item(tx, id, seq)
        .map_err(rpc_store)?
        .ok_or_else(missing)?;
    let (ThreadItem::Brief { mut ask }, Some(turn)) = (ThreadItem::read(&item.body), item.turn)
    else {
        return Err(missing());
    };
    if ask.state != BriefState::Open {
        return Err(RpcError::new(
            ErrorKind::Conflict,
            "You answered this already.",
            "Ask the agents again with @all.",
        ));
    }
    ask.state = match answers {
        Some(answers) => {
            brief::store(tx, product, answers, agentsi_agency::clock::now_ms())
                .map_err(|e| RpcError::invalid_params(e.to_string()))?;
            BriefState::Answered
        }
        None => BriefState::Skipped,
    };
    let body = body(&ThreadItem::Brief { ask })?;
    rows::set_item(tx, id, seq, &body, None).map_err(rpc_store)?;
    Ok(turn)
}

// ---- The run --------------------------------------------------------------------------------

/// Where a meeting is.
#[derive(Clone)]
struct At {
    product: String,
    thread: String,
    /// The `seq` of the owner message, and of the item of the meeting.
    turn: i64,
    seq: i64,
}

/// What the runs of a meeting cost.
#[derive(Debug, Clone, Copy, Default)]
struct Spent {
    usd: f64,
    /// Of the providers that give no cost.
    tokens: Option<u64>,
}

impl Spent {
    fn add(&mut self, u: &MeetingUsage) {
        let (usd, tokens) = cost_of(u);
        self.usd += usd.unwrap_or(0.0);
        if let Some(tokens) = tokens {
            self.tokens = Some(self.tokens.unwrap_or(0) + tokens);
        }
    }
}

/// The cost of one run, or its tokens for a provider that gives no cost.
fn cost_of(u: &MeetingUsage) -> (Option<f64>, Option<u64>) {
    if u.provider.is_claude() {
        (Some(u.cost_usd), None)
    } else {
        let tokens = u.input_tokens + u.output_tokens + u.cache_read + u.cache_write;
        (None, Some(tokens))
    }
}

struct Meeting {
    core: Arc<Core>,
    at: At,
    generation: u64,
    /// The item of the meeting as it is stored.
    run: Mutex<MeetingRun>,
    spent: Mutex<Spent>,
    started: Instant,
}

/// How a meeting ended.
#[derive(Debug, Clone)]
struct End {
    state: MeetingState,
    /// Why there is no card.
    message: Option<String>,
    minutes: Option<String>,
}

impl Meeting {
    /// Runs the meeting on a thread of its own. Another one turns a stop into a cancel.
    fn start(self, entry: Entry, inbox: Receiver<Cmd>, asked: Asked) {
        let running = Running::new();
        let meeting = Arc::new(self);
        let cancel = entry.cancel.clone();
        let listens = std::thread::Builder::new()
            .name("agentsi-meeting-stop".into())
            .spawn(move || {
                // It ends when the slot lets the commands go.
                while let Ok(cmd) = inbox.recv() {
                    match cmd {
                        Cmd::Interrupt | Cmd::End => cancel.cancel(),
                        // The slot is busy, so a message goes to the queue.
                        Cmd::Send(_) => {}
                        // The agents of a meeting only read, so none of them asks.
                        Cmd::Answer { .. } => {}
                    }
                }
            });
        let shared = meeting.clone();
        let spawned = listens.and_then(|_| {
            std::thread::Builder::new()
                .name("agentsi-meeting".into())
                .spawn(move || {
                    let _running = running;
                    let run = AssertUnwindSafe(|| shared.run(&entry, asked));
                    let end = std::panic::catch_unwind(run).unwrap_or_else(|_| End {
                        state: MeetingState::Failed,
                        message: Some("AgentSI had an error in this meeting. Ask again.".into()),
                        minutes: None,
                    });
                    // The name is free before the clients see the end.
                    drop(entry);
                    shared.finish(end);
                })
        });
        if let Err(e) = spawned {
            meeting.finish(End {
                state: MeetingState::Failed,
                message: Some(format!("The meeting did not start: {e}")),
                minutes: None,
            });
        }
    }

    fn run(&self, entry: &Entry, asked: Asked) -> End {
        let failed = |message: String| End {
            state: MeetingState::Failed,
            message: Some(message),
            minutes: None,
        };
        let work = || -> Result<MeetingOutcome, String> {
            let root = agentsi_store::paths::data_root(None).map_err(|e| e.to_string())?;
            let registry = self.core.registry().map_err(|e| e.to_string())?;
            let store = open_store(&self.core).map_err(|e| e.message)?;
            let providers = providers::watched(&self.core);
            let env = Env {
                store: &store,
                root: &root,
                registry: &registry,
                sink: self,
                cancel: &entry.cancel,
                providers: &providers,
            };
            let options = MeetingOptions {
                meeting: entry.name.clone(),
                product: self.at.product.clone(),
                scope: None,
                question: asked.question,
                context: asked.context,
                roles: Vec::new(),
                frozen: None,
                thread: Some(InThread {
                    thread: self.at.thread.clone(),
                    turn: self.at.turn,
                }),
            };
            run_meeting(&env, &options).map_err(|e| e.to_string())
        };
        match work() {
            Ok(out) => {
                *lock(&self.spent) = out.usage.iter().fold(Spent::default(), |mut all, u| {
                    all.add(u);
                    all
                });
                let minutes = out.minutes["id"].as_str().map(String::from);
                match out.summary_error {
                    None => End {
                        state: MeetingState::Done,
                        message: None,
                        minutes,
                    },
                    Some(error) => End {
                        minutes,
                        ..failed(format!(
                            "The agents answered, but nobody wrote the card. {error}"
                        ))
                    },
                }
            }
            Err(_) if entry.cancel.is_set() => {
                if lock(&self.core.threads.inner).stopping {
                    End {
                        state: MeetingState::Interrupted,
                        message: Some(CORE_STOPPED.into()),
                        minutes: None,
                    }
                } else {
                    End {
                        state: MeetingState::Stopped,
                        message: None,
                        minutes: None,
                    }
                }
            }
            Err(message) => failed(message),
        }
    }

    /// True while the slot is of this meeting and the conversation is there.
    fn holds(&self, inner: &Inner) -> bool {
        inner
            .slots
            .get(&self.at.thread)
            .is_some_and(|s| s.generation == self.generation && !s.deleted)
    }

    /// Changes the item of the meeting, with new items in the same transaction, and publishes
    /// them.
    fn change(
        &self,
        new: Option<NewItem>,
        change: impl FnOnce(&mut MeetingRun, Option<i64>) + Send + 'static,
    ) {
        let inner = lock(&self.core.threads.inner);
        if !self.holds(&inner) {
            return;
        }
        let mut run = lock(&self.run).clone();
        let at = self.at.clone();
        let done = open_store(&self.core).and_then(|store| {
            store
                .try_write(move |tx| {
                    let added = match &new {
                        Some(item) => rows::add_item(tx, &at.thread, item).map_err(rpc_store)?,
                        None => None,
                    };
                    change(&mut run, added);
                    let body = body(&ThreadItem::Meeting { run: run.clone() })?;
                    rows::set_item(tx, &at.thread, at.seq, &body, None).map_err(rpc_store)?;
                    Ok::<_, RpcError>((run, added))
                })
                .map_err(rpc_store)?
        });
        match done {
            Ok((run, added)) => {
                *lock(&self.run) = run;
                if let Some(added) = added {
                    items::publish(&self.core, &self.at.thread, &[added], true);
                }
                items::publish(&self.core, &self.at.thread, &[self.at.seq], false);
            }
            Err(e) => eprintln!(
                "core: a meeting of the conversation {} was not stored: {}",
                self.at.thread, e.message
            ),
        }
    }

    /// Stores the end of the meeting and gives the slot back. Then the queue goes on.
    fn finish(&self, mut end: End) {
        let core = &self.core;
        let id = self.at.thread.as_str();
        {
            let mut inner = lock(&core.threads.inner);
            // Also during a delete: it waits for this end, and the store can still refuse it.
            let mine = |s: &super::Slot| s.generation == self.generation;
            if inner.slots.get(id).is_some_and(mine) {
                let (at, spent, ms) = (
                    self.at.clone(),
                    *lock(&self.spent),
                    self.started.elapsed().as_millis() as u64,
                );
                let close = |end: End| {
                    let at = at.clone();
                    open_store(core)?
                        .try_write(move |tx| close(tx, &at, end, spent, ms))
                        .map_err(rpc_store)?
                };
                let kept = close(end.clone()).or_else(|e| {
                    // Without its card, the meeting still ends.
                    end.state = MeetingState::Failed;
                    end.message = Some(format!("The card was not stored. {}", e.message));
                    close(end.clone())
                });
                match kept {
                    Ok(seqs) => {
                        items::publish(core, id, &seqs[..1], false);
                        items::publish(core, id, &seqs[1..], true);
                    }
                    Err(e) => {
                        eprintln!(
                            "core: the end of a meeting of the conversation {id} was not stored: {}",
                            e.message
                        );
                        end.state = MeetingState::Failed;
                        end.message = Some(e.message);
                    }
                }
            }
            if let Some(slot) = inner.slots.get_mut(id) {
                slot.actors -= 1;
                if slot.generation == self.generation {
                    slot.commands = None;
                }
            }
            core.threads.freed.notify_all();
        }
        if end.minutes.is_some() {
            for kind in ["minutes", "decision", "memory"] {
                core.publish::<DataChanged>(&DataChangedParams {
                    product: self.at.product.clone(),
                    kind: kind.into(),
                });
            }
        }
        let failed = match end.state {
            MeetingState::Failed => end.message,
            _ => None,
        };
        turn_over(core, id, end.state == MeetingState::Done, failed);
        if let Some(slot) = lock(&core.threads.inner).slots.get_mut(id)
            && slot.generation == self.generation
        {
            slot.meeting = false;
        }
        next_waiting(core);
    }
}

impl Sink for Meeting {
    fn progress(&self, event: MeetingProgressParams) {
        self.core.publish::<MeetingProgress>(&event);
        if event.stage == "synthesis" && event.phase == "start" && event.note.is_none() {
            self.change(None, |run, _| run.state = MeetingState::Summing);
        }
    }

    fn line(&self, role: &str, line: &str) {
        if line.len() <= MAX_EVENT_LINE {
            self.core.publish::<MeetingEvent>(&MeetingEventParams {
                meeting: lock(&self.run).meeting.clone(),
                role: role.into(),
                line: line.into(),
            });
        }
    }

    fn answered(&self, a: &Answered) {
        let agent = a.agent.to_string();
        let (new, reason) = match a.result {
            Ok((answer, usage)) => {
                lock(&self.spent).add(usage);
                (answer_item(self.at.turn, a.agent, answer, usage), None)
            }
            Err(fault) => (Ok(None), Some(fault.message.clone())),
        };
        let (new, reason, model) = match new {
            Ok(new) => {
                let model = new
                    .as_ref()
                    .and_then(|n: &NewItem| n.by.as_ref()?.model.clone());
                (new, reason, model)
            }
            Err(e) => (None, Some(e.message), None),
        };
        self.change(new, move |run, added| {
            let Some(member) = run.agents.iter_mut().find(|m| m.agent == agent) else {
                return;
            };
            member.answer = added;
            member.model = model.or(member.model.take());
            member.state = if reason.is_some() {
                MemberState::Failed
            } else {
                MemberState::Answered
            };
            member.reason = reason;
        });
    }
}

/// The item of one answer.
fn answer_item(
    turn: i64,
    agent: &str,
    answer: &serde_json::Value,
    usage: &MeetingUsage,
) -> Result<Option<NewItem>, RpcError> {
    let (cost_usd, tokens) = cost_of(usage);
    let concerns = answer["concerns"].as_array().into_iter().flatten();
    let item = ThreadItem::Answer {
        text: answer["answer"].as_str().unwrap_or_default().trim().into(),
        answer: MeetingAnswer {
            claims: card::claims(answer),
            concerns: concerns
                .filter_map(|c| c.as_str().map(String::from))
                .collect(),
            cost_usd,
            tokens,
            duration_ms: usage.duration_ms,
        },
    };
    let by = By {
        agent: agent.into(),
        provider: Some(usage.provider.key().into()),
        model: Some(usage.model.clone()).filter(|m| !m.is_empty()),
    };
    let put = Put {
        turn: Some(turn),
        by: Some(by),
        output: None,
    };
    new_item(&item, put).map(Some)
}

// ---- The end --------------------------------------------------------------------------------

const CORE_STOPPED: &str = "AgentSI stopped during this meeting. The answers that came are here. \
    Ask again with @all for a card.";

/// Ends the item of a meeting in one transaction: its state, the card, what the agent in charge
/// gets with the next message, and the end of the run. Gives the item of the meeting first, then
/// the new ones.
fn close(
    tx: &Connection,
    at: &At,
    end: End,
    spent: Spent,
    duration_ms: u64,
) -> Result<Vec<i64>, RpcError> {
    let missing = || gone(&at.thread);
    let (item, _) = rows::item(tx, &at.thread, at.seq)
        .map_err(rpc_store)?
        .ok_or_else(missing)?;
    let ThreadItem::Meeting { mut run } = ThreadItem::read(&item.body) else {
        return Err(missing());
    };
    let mut seqs = vec![at.seq];
    let mut add = |item: &ThreadItem| -> Result<(), RpcError> {
        let put = Put {
            turn: Some(at.turn),
            ..Put::default()
        };
        let new = new_item(item, put)?;
        seqs.push(
            rows::add_item(tx, &at.thread, &new)
                .map_err(rpc_store)?
                .ok_or_else(missing)?,
        );
        Ok(())
    };
    let whole = match (&end.minutes, end.state) {
        (Some(minutes), MeetingState::Done) => {
            card::card(tx, minutes, usize::MAX).map_err(rpc_store)?
        }
        _ => None,
    };
    if let Some(whole) = &whole {
        let mut card = whole.clone();
        card.decisions.truncate(CARD_DECISIONS);
        add(&ThreadItem::Card {
            text: card::spoken(&card),
            card,
        })?;
    }
    run.state = end.state;
    run.minutes = end.minutes;
    run.message.clone_from(&end.message);
    for member in &mut run.agents {
        if member.state == MemberState::Working {
            member.state = MemberState::Stopped;
        }
    }
    add(&ThreadItem::End {
        cost_usd: spent.usd,
        tokens: spent.tokens,
        duration_ms,
        stopped: end.state == MeetingState::Stopped,
        error: end.message.clone(),
    })?;

    let answers: Vec<_> = rows::items_of_turn(tx, &at.thread, at.turn, "answer")
        .map_err(rpc_store)?
        .into_iter()
        .filter_map(|row| match ThreadItem::read(&row.body) {
            ThreadItem::Answer { text, answer } => {
                let agent = row.by?.agent;
                let name = card::name_of(tx, &at.product, &agent);
                Some((
                    CardAgent { agent, name },
                    text,
                    answer.claims,
                    answer.concerns,
                ))
            }
            _ => None,
        })
        .collect();
    let told = card::told(&Told {
        question: &run.question,
        answers: &answers,
        card: whole.as_ref(),
        no_card: match (&whole, &end.message) {
            (Some(_), _) => None,
            (None, Some(message)) => Some(message),
            (None, None) => Some("The owner stopped it."),
        },
    });
    let body = body(&ThreadItem::Meeting { run })?;
    rows::set_item(tx, &at.thread, at.seq, &body, Some(&told)).map_err(rpc_store)?;
    Ok(seqs)
}

/// Closes the meetings that a crash of the core left, so none of them waits for ever. Call it
/// before anything runs.
pub fn close_open(tx: &Connection) -> agentsi_store::Result<()> {
    for (thread, seq) in rows::open_meetings(tx)? {
        let Some(row) = rows::get(tx, &thread)? else {
            continue;
        };
        let item = rows::item(tx, &thread, seq)?;
        let at = At {
            product: row.product,
            turn: item.and_then(|(i, _)| i.turn).unwrap_or_default(),
            thread,
            seq,
        };
        let stored = agentsi_store::meeting::of_turn(tx, &at.thread, at.turn)?;
        let done = if let Some((minutes, usd, tokens)) = stored {
            // The minutes were in the store already, with their decisions. Only the end is missing.
            let card = card::card(tx, &minutes, 0)?;
            let written = card.is_some_and(|c| !c.summary.is_empty());
            let end = End {
                state: if written {
                    MeetingState::Done
                } else {
                    MeetingState::Failed
                },
                message: (!written)
                    .then(|| "The agents answered, but nobody wrote the card.".to_string()),
                minutes: Some(minutes),
            };
            close(tx, &at, end, Spent { usd, tokens }, 0)
        } else {
            let end = End {
                state: MeetingState::Interrupted,
                message: Some(CORE_STOPPED.into()),
                minutes: None,
            };
            answered_cost(tx, &at).and_then(|spent| close(tx, &at, end, spent, 0))
        };
        done.map_err(|e| agentsi_store::Error::Other(e.message))?;
    }
    Ok(())
}

/// What the answers of a meeting cost, from their items.
fn answered_cost(c: &Connection, at: &At) -> Result<Spent, RpcError> {
    let mut spent = Spent::default();
    for row in rows::items_of_turn(c, &at.thread, at.turn, "answer").map_err(rpc_store)? {
        if let ThreadItem::Answer { answer, .. } = ThreadItem::read(&row.body) {
            spent.usd += answer.cost_usd.unwrap_or(0.0);
            if let Some(tokens) = answer.tokens {
                spent.tokens = Some(spent.tokens.unwrap_or(0) + tokens);
            }
        }
    }
    Ok(spent)
}

/// A decision of these minutes changed: the clients get the card again, with its status now.
pub fn card_changed(core: &Core, minutes: &str) {
    let found = core.store().ok().flatten().and_then(|store| {
        store
            .read(|c| {
                let Some((thread, turn)) = agentsi_store::meeting::thread_of(c, minutes)? else {
                    return Ok(None);
                };
                let cards = rows::items_of_turn(c, &thread, turn, "card")?;
                Ok(Some((
                    thread,
                    cards.iter().map(|i| i.seq).collect::<Vec<_>>(),
                )))
            })
            .ok()
            .flatten()
    });
    if let Some((thread, seqs)) = found {
        items::publish(core, &thread, &seqs, false);
    }
}
