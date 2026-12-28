//! The thread of one process. It owns the process, gives it the messages, stores what it writes
//! and applies the time limits. The process gets SIGKILL when this thread ends.
//!
//! It waits with a deadline and not with a tick: a command and a line of the process end the
//! wait.

use super::items::{self, Put};
use super::run::{EARLIER, claim_queue, go, next_waiting, turn_over};
use super::{Limits, Running, ask, auth, compose, open_store, rpc_store, sync};
use crate::providers;
use crate::state::{Core, lock};
use agentsi_agency::desk::auth::Auth;
use agentsi_agency::desk::process::Waker;
use agentsi_agency::provider::{
    self, Event, Fault, FaultKind, Image, Outcome, ProviderId, Providers, Session, Spec, Step,
    TurnEnd,
};
use agentsi_proto::desk_session_api::{AuthState, DeskDelta, DeskDeltaParams};
use agentsi_proto::permission_api::Mode;
use agentsi_proto::threads_api::{
    LiveText, StepKind, StepStatus, ThreadItem, ThreadState, ThreadsDelta, ThreadsDeltaParams,
};
use agentsi_store::threads::{self as rows, By};
use std::collections::{HashMap, VecDeque};
use std::panic::AssertUnwindSafe;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub(super) enum Cmd {
    Send(Delivery),
    /// Stops the turn and keeps the session.
    Interrupt,
    /// The answer of the owner to the permission request `id`.
    Answer {
        id: String,
        allow: bool,
    },
    /// Ends the process.
    End,
}

/// One message as the agent gets it, and the notes in it. The actor marks the notes sent only
/// after the message reached the process.
#[derive(Clone)]
pub(super) struct Delivery {
    pub text: String,
    pub images: Vec<Image>,
    pub notes: Vec<i64>,
    /// The `seq` of the owner message.
    pub turn: i64,
}

/// The way to the actor of a process: the command, then a wake of its wait, so the actor
/// needs no poll.
pub(super) struct Commands {
    tx: mpsc::Sender<Cmd>,
    waker: Wake,
}

/// The way to end the wait of the process. The actor sets it before it reads the inbox, so a
/// command before that is not missed.
type Wake = Arc<Mutex<Option<Waker>>>;

impl Commands {
    pub fn new() -> (Commands, Receiver<Cmd>) {
        let (tx, inbox) = mpsc::channel();
        let waker = Arc::default();
        (Commands { tx, waker }, inbox)
    }

    pub fn waker(&self) -> Wake {
        self.waker.clone()
    }

    pub fn send(&self, cmd: Cmd) -> Result<(), mpsc::SendError<Cmd>> {
        self.tx.send(cmd)?;
        if let Some(waker) = &*lock(&self.waker) {
            waker.wake();
        }
        Ok(())
    }

    pub fn end(self) {
        let _ = self.send(Cmd::End);
    }
}

pub(super) struct Start {
    pub thread: String,
    pub agent: String,
    pub generation: u64,
    pub provider: ProviderId,
    pub spec: Spec,
    /// The mode at the start, and the work copy of a mode that works.
    pub mode: Mode,
    pub copy: Option<PathBuf>,
    pub first: Delivery,
    pub inbox: Receiver<Cmd>,
    pub waker: Wake,
    pub limits: Limits,
}

pub(super) fn spawn(core: Arc<Core>, start: Start) -> std::io::Result<()> {
    let running = Running::new();
    let (thread, generation) = (start.thread.clone(), start.generation);
    std::thread::Builder::new()
        .name("agentsi-thread".into())
        .spawn(move || {
            let _running = running;
            let model = start.spec.model.clone();
            let turn = start.first.turn;
            let mut actor = Actor {
                core,
                s: start,
                model,
                turn,
                steps: HashMap::new(),
                asks: Vec::new(),
                waits_since: None,
                waited: Duration::ZERO,
            };
            // A panic here is an error of AgentSI. It must end this conversation only.
            let end =
                std::panic::catch_unwind(AssertUnwindSafe(|| actor.run())).unwrap_or_else(|_| {
                    End::Failed("AgentSI had an error in this conversation. Send again.".into())
                });
            let (core, inbox) = (actor.core, actor.s.inbox);
            ended(&core, &thread, generation, end, &inbox);
        })
        .map(drop)
}

/// How the process ended.
enum End {
    /// Nothing is wrong: no message came for long, another conversation needs the place, or the
    /// core ends the process.
    Rest,
    Failed(String),
    /// The provider did not take the login.
    Auth(Option<String>),
}

/// Frees the slot, after the process is gone.
fn ended(core: &Arc<Core>, id: &str, generation: u64, end: End, inbox: &Receiver<Cmd>) {
    let goes_on = {
        let mut inner = lock(&core.threads.inner);
        let mut wants = false;
        if let Some(slot) = inner.slots.get_mut(id) {
            slot.actors -= 1;
            if slot.generation == generation {
                ask::program_gone(core, &mut inner, id);
            }
        }
        if let Some(slot) = inner.slots.get_mut(id) {
            if slot.generation == generation {
                slot.commands = None;
                slot.live = None;
                wants = std::mem::take(&mut slot.go_on);
                match end {
                    End::Rest if items::runs(slot.state) => slot.set(ThreadState::Idle, None),
                    End::Rest => {}
                    End::Failed(message) => slot.set(ThreadState::Failed, Some(message)),
                    End::Auth(message) => slot.set(ThreadState::Auth, message),
                }
                let lost = std::iter::from_fn(|| inbox.try_recv().ok())
                    .any(|cmd| matches!(cmd, Cmd::Send(_)));
                if lost && !slot.deleted {
                    let item = ThreadItem::Error {
                        message: "The agent stopped before it read your message. Send it again."
                            .into(),
                    };
                    let _ = items::add(core, &mut inner, id, &item, Put::default());
                }
            }
        }
        // The owner stopped the run for a message of the queue, and the program ended with it.
        let goes_on = wants && claim_queue(core, &mut inner, id);
        sync(core, &mut inner, id);
        core.threads.freed.notify_all();
        goes_on
    };
    if goes_on {
        go(core, id);
    }
    next_waiting(core);
}

pub(super) struct Actor {
    pub(super) core: Arc<Core>,
    pub(super) s: Start,
    /// The model that answers. The program says the exact one.
    model: Option<String>,
    /// The `seq` of the owner message of the run.
    pub(super) turn: i64,
    /// The steps that run: the id of the provider, the `seq` and the item.
    steps: HashMap<String, (i64, ThreadItem)>,
    /// The requests that wait for the owner, since when, and how long others waited before.
    pub(super) asks: Vec<ask::Open>,
    pub(super) waits_since: Option<Instant>,
    pub(super) waited: Duration,
}

/// What a process did with its first message.
enum Served {
    End(End),
    /// The provider does not have the conversation any more. Nothing was answered.
    Lost,
}

impl Actor {
    pub(super) fn by(&self) -> By {
        By {
            agent: self.s.agent.clone(),
            provider: Some(self.s.provider.key().into()),
            model: self.model.clone(),
        }
    }

    /// Stores an item of this process. A stale process and a deleted conversation store
    /// nothing.
    fn item(&self, item: &ThreadItem, output: Option<String>) -> Option<i64> {
        let mut inner = lock(&self.core.threads.inner);
        inner
            .slots
            .get(&self.s.thread)
            .filter(|s| s.generation == self.s.generation && !s.deleted)?;
        let put = Put {
            turn: Some(self.turn),
            by: Some(self.by()),
            output,
        };
        match items::add(&self.core, &mut inner, &self.s.thread, item, put) {
            Ok(seq) => Some(seq),
            Err(e) => {
                eprintln!(
                    "core: an item of the conversation {} was not stored: {}",
                    self.s.thread, e.message
                );
                None
            }
        }
    }

    fn error(&self, message: &str) {
        self.item(
            &ThreadItem::Error {
                message: message.to_string(),
            },
            None,
        );
    }

    fn working(&self) {
        let mut inner = lock(&self.core.threads.inner);
        if let Some(slot) = inner.slots.get_mut(&self.s.thread)
            && slot.generation == self.s.generation
            && slot.state == ThreadState::Starting
        {
            slot.set(ThreadState::Working, None);
        }
        sync(&self.core, &mut inner, &self.s.thread);
    }

    /// Runs the process to its end. A conversation that the provider lost starts again one
    /// time, with a copy of the last messages.
    fn run(&mut self) -> End {
        let mut first = self.s.first.clone();
        loop {
            let opened = Providers::default().get(self.s.provider).open(&self.s.spec);
            let served = match opened {
                Ok(session) => self.serve(session, &first),
                Err(fault) if fault.kind == FaultKind::SessionLost => Served::Lost,
                Err(fault) => return self.not_opened(fault),
            };
            match served {
                Served::End(end) => return end,
                Served::Lost
                    if self.core.threads.state(&self.s.thread).0 == ThreadState::Stopping =>
                {
                    // The owner stopped the message that a new session would get.
                    self.item(
                        &ThreadItem::End {
                            cost_usd: 0.0,
                            tokens: None,
                            duration_ms: 0,
                            stopped: true,
                            error: None,
                        },
                        None,
                    );
                    return End::Rest;
                }
                Served::Lost => {
                    let Some(text) = self.start_over() else {
                        let text = format!(
                            "{} lost this conversation. Start a new one.",
                            self.s.provider.label()
                        );
                        self.error(&text);
                        return End::Failed(text);
                    };
                    first.text = text;
                }
            }
        }
    }

    /// Prepares a new conversation of the provider, and gives the message with the copy.
    /// `None` when this process was one already.
    fn start_over(&mut self) -> Option<String> {
        self.s.spec.resume.take()?;
        self.s.spec.new_id = Some(super::new_id().ok()?);
        let (thread, turn) = (self.s.thread.clone(), self.turn);
        let recap = open_store(&self.core)
            .ok()?
            .read(|c| compose::recap(c, &thread, turn, EARLIER))
            .ok()?;
        self.item(
            &ThreadItem::Info {
                text: format!(
                    "{} does not have the earlier messages any more. It gets a copy of the last \
                     ones.",
                    self.s.provider.label()
                ),
            },
            None,
        );
        Some(format!("{recap}{}", self.s.first.text))
    }

    fn not_opened(&self, fault: Fault) -> End {
        providers::failed(&self.core, self.s.provider, &fault);
        let message = match (self.s.provider, fault.kind) {
            (ProviderId::Claude, FaultKind::Missing) => {
                let missing = Auth::of(AuthState::Missing);
                let message = missing.message.clone().unwrap_or_default();
                auth::keep(&self.core, missing);
                message
            }
            _ => fault.message,
        };
        self.error(&message);
        End::Failed(message)
    }

    /// Gives one message to the process, then marks its notes sent.
    fn deliver(&mut self, p: &mut dyn Session, d: &Delivery) -> Result<(), End> {
        self.turn = d.turn;
        self.waited = Duration::ZERO;
        if let Err(fault) = p.send_with(&d.text, &d.images) {
            let message = format!("The message did not arrive. {fault}");
            self.error(&message);
            return Err(End::Failed(message));
        }
        if !d.notes.is_empty() {
            let (thread, seqs) = (self.s.thread.clone(), d.notes.clone());
            let marked = open_store(&self.core).and_then(|store| {
                store
                    .write(move |tx| rows::mark_sent(tx, &thread, &seqs))
                    .map_err(rpc_store)
            });
            if let Err(e) = marked {
                eprintln!("core: the notes of a message stay unsent: {}", e.message);
            }
        }
        Ok(())
    }

    /// Keeps the id with which the provider continues this conversation later. Claude takes the
    /// id that AgentSI chose, so an empty one means that. Codex gives its own.
    fn keep_session(&self, session: &str) {
        let spec = &self.s.spec;
        let session = match (session, spec.resume.as_ref().or(spec.new_id.as_ref())) {
            ("", Some(own)) => own,
            ("", None) => return,
            (given, _) => given,
        };
        let (thread, agent) = (self.s.thread.clone(), self.s.agent.clone());
        let (provider, session) = (self.s.provider.key(), session.to_string());
        let kept = open_store(&self.core).and_then(|store| {
            store
                .write(move |tx| {
                    rows::set_provider_session(tx, &thread, &agent, provider, Some(&session))
                })
                .map_err(rpc_store)
        });
        if let Err(e) = kept {
            eprintln!(
                "core: the conversation {} cannot resume later: {}",
                self.s.thread, e.message
            );
        }
    }

    fn serve(&mut self, mut session: Box<dyn Session>, first: &Delivery) -> Served {
        let p = session.as_mut();
        *lock(&self.s.waker) = Some(p.waker());
        if let Err(end) = self.deliver(p, first) {
            return Served::End(end);
        }
        let mut run_since = Some(Instant::now());
        let mut rest_since = Instant::now();
        let mut answered = false;
        let mut lost = false;
        let mut kept = false;
        let mut ahead = VecDeque::new();
        loop {
            // The place of a rest ends under the lock, so no message gets lost.
            // The clock of a run stands still while it waits for the owner.
            let due = match run_since {
                Some(t) => match self.waited() {
                    Some(waited) => t + self.s.limits.reply + waited,
                    None => Instant::now() + self.s.limits.reply,
                },
                None => rest_since + self.s.limits.idle,
            };
            let late = Instant::now() >= due;
            match self.command(late && run_since.is_none()) {
                Some(Cmd::Send(delivery)) => {
                    if let Err(end) = self.deliver(p, &delivery) {
                        return Served::End(end);
                    }
                    run_since = Some(Instant::now());
                    continue;
                }
                Some(Cmd::Interrupt) => {
                    // A failed write means that the process stopped. `next` reports it.
                    let _ = p.interrupt();
                    continue;
                }
                Some(Cmd::Answer { id, allow }) => {
                    self.answered(p, &id, allow);
                    continue;
                }
                Some(Cmd::End) => {
                    self.close_turn();
                    return Served::End(End::Rest);
                }
                None => {}
            }
            if late {
                self.close_turn();
                self.error(&format!(
                    "The answer ran for more than {} min, so AgentSI stopped it.",
                    self.s.limits.reply.as_secs().div_ceil(60)
                ));
                return Served::End(End::Rest);
            }
            let wait = due.saturating_duration_since(Instant::now());
            let Some(event) = ahead.pop_front().or_else(|| p.next(wait)) else {
                continue;
            };
            match event {
                Event::Started { session, model } => {
                    if !model.is_empty() {
                        self.model = Some(model);
                    }
                    self.keep_session(&session);
                    kept = true;
                    self.working();
                }
                Event::Delta(text) => {
                    answered = true;
                    self.working();
                    self.delta(text);
                }
                Event::Text(text) => {
                    answered = true;
                    self.working();
                    // After a stop, Claude still sends the message up to there as a whole one.
                    let partial =
                        self.core.threads.state(&self.s.thread).0 == ThreadState::Stopping;
                    self.item(&ThreadItem::Reply { text, partial }, None);
                }
                Event::Step(step) => {
                    answered = true;
                    self.working();
                    self.step(step);
                }
                Event::TurnEnd(end) => {
                    self.close_turn();
                    if let Outcome::Failed(f) = &end.outcome
                        && matches!(f.kind, FaultKind::Crashed | FaultKind::SessionLost)
                    {
                        // The process is gone, and `Closed` says why.
                        lost |= f.kind == FaultKind::SessionLost;
                        continue;
                    }
                    // A program that never said which session it has.
                    if !std::mem::replace(&mut kept, true) {
                        self.keep_session("");
                    }
                    run_since = None;
                    rest_since = Instant::now();
                    let done = end.outcome == Outcome::Done;
                    let failed = self.ended(end);
                    if let Some(fault) = &failed
                        && fault.kind == FaultKind::SignedOut
                    {
                        return Served::End(self.auth_failed());
                    }
                    // A program that did not stop in time is gone now. The next message starts
                    // another one, which resumes the session.
                    let killed = match p.next(Duration::ZERO) {
                        Some(Event::Closed(_)) => true,
                        other => {
                            ahead.extend(other);
                            false
                        }
                    };
                    if killed {
                        self.detach();
                    }
                    let message = failed.map(|f| f.message);
                    if turn_over(&self.core, &self.s.thread, done, message) || killed {
                        return Served::End(End::Rest);
                    }
                }
                Event::Closed(fault) => {
                    self.close_turn();
                    if !answered && (lost || fault.kind == FaultKind::SessionLost) {
                        return Served::Lost;
                    }
                    self.detach();
                    let message = format!("The conversation stopped: {}", fault.message);
                    self.error(&message);
                    return Served::End(End::Failed(message));
                }
                Event::Approval(approval) => {
                    answered = true;
                    self.working();
                    self.asked(p, approval);
                }
                Event::ApprovalGone { id } => self.not_needed(&id),
                Event::Notice(_) => {}
            }
        }
    }

    /// The next command. `rest`: no message came for long, so with an empty inbox the process
    /// leaves its slot. It is one step with the look into the inbox, so a message that comes
    /// now goes to this process or starts another one, and never gets lost.
    fn command(&self, rest: bool) -> Option<Cmd> {
        let mut inner = lock(&self.core.threads.inner);
        match self.s.inbox.try_recv() {
            Ok(cmd) => Some(cmd),
            Err(TryRecvError::Disconnected) => Some(Cmd::End),
            Err(TryRecvError::Empty) if rest => {
                self.leave(&mut inner);
                Some(Cmd::End)
            }
            Err(TryRecvError::Empty) => None,
        }
    }

    fn leave(&self, inner: &mut super::Inner) {
        if let Some(slot) = inner.slots.get_mut(&self.s.thread)
            && slot.generation == self.s.generation
        {
            slot.commands = None;
        }
    }

    fn detach(&self) {
        self.leave(&mut lock(&self.core.threads.inner));
    }

    /// The next part of a message.
    fn delta(&self, text: String) {
        let mut inner = lock(&self.core.threads.inner);
        let Some(slot) = inner
            .slots
            .get_mut(&self.s.thread)
            .filter(|s| s.generation == self.s.generation && !s.deleted)
        else {
            return;
        };
        let product = slot.product.clone();
        if slot.live.is_none() {
            let by = self.core.store().ok().flatten().and_then(|store| {
                store
                    .read(|c| Ok(items::Names::new(c, &product).written_by(&self.by())))
                    .ok()
            });
            let Some(by) = by else {
                return;
            };
            slot.live = Some(LiveText {
                by,
                text: String::new(),
            });
        }
        let Some(live) = &mut slot.live else {
            return;
        };
        let offset = live.text.len() as u64;
        live.text.push_str(&text);
        self.core.publish::<ThreadsDelta>(&ThreadsDeltaParams {
            product: product.clone(),
            thread: self.s.thread.clone(),
            agent: self.s.agent.clone(),
            offset,
            text: text.clone(),
        });
        if super::is_newest(&self.core, &product, &self.s.thread) {
            self.core
                .publish::<DeskDelta>(&DeskDeltaParams { product, text });
        }
    }

    /// Stores a step, or its new state in the same item.
    fn step(&mut self, step: Step) {
        let running = step.status == provider::StepStatus::Running;
        let item = ThreadItem::Step {
            step: kind(step.kind),
            title: step.title,
            status: status(step.status),
            ms: step.ms,
            files: step.files,
            has_output: step.output.is_some(),
        };
        match self.steps.get(&step.id).map(|(seq, _)| *seq) {
            Some(seq) => {
                self.change_step(seq, &item, step.output);
                if running {
                    self.steps.insert(step.id, (seq, item));
                } else {
                    self.steps.remove(&step.id);
                }
            }
            None => {
                if let Some(seq) = self.item(&item, step.output)
                    && running
                {
                    self.steps.insert(step.id, (seq, item));
                }
            }
        }
    }

    fn change_step(&self, seq: i64, item: &ThreadItem, output: Option<String>) {
        let _inner = lock(&self.core.threads.inner);
        if let Err(e) = items::replace(&self.core, &self.s.thread, seq, item, output) {
            eprintln!("core: a step was not stored: {}", e.message);
        }
    }

    /// Keeps what the run wrote up to now: the message that streams, and the steps that did not
    /// end.
    fn close_turn(&mut self) {
        self.end_asks();
        let text = lock(&self.core.threads.inner)
            .slots
            .get_mut(&self.s.thread)
            .filter(|s| s.generation == self.s.generation)
            .and_then(|s| s.live.take())
            .map(|l| l.text)
            .filter(|t| !t.trim().is_empty());
        if let Some(text) = text {
            self.item(
                &ThreadItem::Reply {
                    text,
                    partial: true,
                },
                None,
            );
        }
        for (seq, mut item) in std::mem::take(&mut self.steps).into_values() {
            if let ThreadItem::Step { status, .. } = &mut item {
                *status = StepStatus::Stopped;
            }
            self.change_step(seq, &item, None);
        }
    }

    /// Stores the end of a run. Gives its fault.
    fn ended(&self, end: TurnEnd) -> Option<Fault> {
        let stopped = end.outcome == Outcome::Interrupted;
        let fault = match end.outcome {
            Outcome::Failed(fault) => Some(fault),
            Outcome::Done | Outcome::Interrupted => None,
        };
        match &fault {
            Some(fault) => providers::failed(&self.core, self.s.provider, fault),
            None => providers::worked(&self.core, self.s.provider),
        }
        let u = end.usage;
        self.item(
            &ThreadItem::End {
                cost_usd: u.cost_usd.unwrap_or(0.0),
                tokens: (!self.s.provider.is_claude())
                    .then_some(u.input + u.cache_read + u.cache_write + u.output),
                duration_ms: u.ms,
                stopped,
                error: fault.as_ref().map(|f| f.message.clone()),
            },
            None,
        );
        fault
    }

    /// An answer failed with a login error. A login that still reads as `ready` is one that
    /// `claude -p` did not use.
    fn auth_failed(&self) -> End {
        if !self.s.provider.is_claude() {
            return End::Auth(self.core.providers.state(self.s.provider).message);
        }
        let mut result = auth::check(&self.core);
        if result.state == AuthState::Ready {
            result = Auth::of(AuthState::NotRead);
            auth::keep(&self.core, result.clone());
        }
        End::Auth(result.message)
    }
}

fn kind(k: provider::StepKind) -> StepKind {
    match k {
        provider::StepKind::Command => StepKind::Command,
        provider::StepKind::Read => StepKind::Read,
        provider::StepKind::Search => StepKind::Search,
        provider::StepKind::Edit => StepKind::Edit,
        provider::StepKind::Web => StepKind::Web,
        provider::StepKind::Tool => StepKind::Tool,
    }
}

fn status(s: provider::StepStatus) -> StepStatus {
    match s {
        provider::StepStatus::Running => StepStatus::Running,
        provider::StepStatus::Done => StepStatus::Done,
        provider::StepStatus::Failed => StepStatus::Failed,
        provider::StepStatus::Denied => StepStatus::Denied,
        provider::StepStatus::Stopped => StepStatus::Stopped,
    }
}
