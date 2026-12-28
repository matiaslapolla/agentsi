//! The thread of one desk process. It owns the process, gives it the owner messages, stores
//! what it writes and applies the time limits. The process gets SIGKILL when this thread ends.

use super::{
    Cmd, Delivery, Limits, RUNNING, check_auth, mark_sent, set_auth, set_state, store_item,
};
use crate::providers;
use crate::state::{Core, lock};
use agentsi_agency::desk::auth::Auth;
use agentsi_agency::provider::{
    Event, Fault, FaultKind, Outcome, ProviderId, Providers, Session, Spec, StepStatus, TurnEnd,
    Waker,
};
use agentsi_proto::desk_session_api::{AuthState, DeskDelta, DeskDeltaParams, DeskItem, DeskState};
use agentsi_store::desk;
use std::collections::HashSet;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, OnceLock};
use std::time::Instant;

pub(crate) struct Start {
    pub product: String,
    pub generation: u64,
    pub provider: ProviderId,
    /// The desk session that the stored conversation of the provider belongs to.
    pub session: String,
    pub spec: Spec,
    /// The first owner message, with its desk notes.
    pub first: Delivery,
    pub inbox: Receiver<Cmd>,
    /// Gets the waker of the process, so a command ends a wait.
    pub waker: Arc<OnceLock<Waker>>,
    pub limits: Limits,
}

struct Running;

impl Drop for Running {
    fn drop(&mut self) {
        RUNNING.fetch_sub(1, Ordering::SeqCst);
    }
}

pub(crate) fn spawn(core: Arc<Core>, start: Start) {
    RUNNING.fetch_add(1, Ordering::SeqCst);
    let running = Running;
    let spawned = std::thread::Builder::new()
        .name("agentsi-desk".into())
        .spawn(move || {
            let _running = running;
            Actor { core, s: start }.run();
        });
    if let Err(e) = spawned {
        eprintln!("core: the desk thread did not start: {e}");
    }
}

struct Actor {
    core: Arc<Core>,
    s: Start,
}

/// How the process ended.
struct End {
    state: DeskState,
    message: Option<String>,
}

impl Actor {
    fn current(&self) -> bool {
        self.core.desks.current(&self.s.product, self.s.generation)
    }

    fn state(&self, state: DeskState, message: Option<String>) {
        set_state(
            &self.core,
            &self.s.product,
            Some(self.s.generation),
            state,
            message,
        );
    }

    /// Stores an item of this process. A stale process stores nothing.
    fn item(&self, item: DeskItem) {
        if !self.current() {
            return;
        }
        if let Err(e) = store_item(&self.core, &self.s.product, item) {
            eprintln!(
                "core: desk item of {} failed: {}",
                self.s.product, e.message
            );
        }
    }

    fn error(&self, message: &str) {
        self.item(DeskItem::Error {
            message: message.to_string(),
        });
    }

    fn run(self) {
        let opened = Providers::default().get(self.s.provider).open(&self.s.spec);
        let end = match opened {
            Ok(session) => self.serve(session),
            Err(fault) => self.not_opened(fault),
        };
        self.finish(end);
    }

    fn not_opened(&self, fault: Fault) -> End {
        providers::failed(&self.core, self.s.provider, &fault);
        if fault.kind == FaultKind::SessionLost {
            return self.closed(&fault);
        }
        let message = match (self.s.provider, fault.kind) {
            (ProviderId::Claude, FaultKind::Missing) => {
                let auth = Auth::of(AuthState::Missing);
                let message = auth.message.clone().unwrap_or_default();
                set_auth(&self.core, auth);
                message
            }
            _ => fault.message,
        };
        self.error(&message);
        End {
            state: DeskState::Failed,
            message: Some(message),
        }
    }

    /// Frees the slot, then reports an owner message that came too late for this process.
    fn finish(self, end: End) {
        let current = {
            let mut slots = lock(&self.core.desks.slots);
            match slots.get_mut(&self.s.product) {
                Some(slot) if slot.generation == self.s.generation => {
                    slot.commands = None;
                    true
                }
                _ => false,
            }
        };
        if current {
            while let Ok(cmd) = self.s.inbox.try_recv() {
                if matches!(cmd, Cmd::Send(_)) {
                    self.error(
                        "The desk session stopped before it read your message. Send it again.",
                    );
                }
            }
        }
        self.state(end.state, end.message);
    }

    /// Gives one owner message to the process, then marks its notes sent.
    fn deliver(&self, p: &mut dyn Session, d: &Delivery) -> Result<(), End> {
        if let Err(fault) = p.send(&d.text) {
            let message = format!("The message did not arrive. {fault}");
            self.error(&message);
            return Err(End {
                state: DeskState::Failed,
                message: Some(message),
            });
        }
        mark_sent(&self.core, &self.s.product, &d.notes);
        Ok(())
    }

    /// Keeps the id with which the provider continues this conversation later.
    fn keep_thread(&self, thread: &str) {
        if !self.current() {
            return;
        }
        let (product, session) = (self.s.product.clone(), self.s.session.clone());
        let (provider, thread) = (self.s.provider.key(), thread.to_string());
        let kept = super::open_store(&self.core).and_then(|store| {
            store
                .write(move |tx| desk::set_thread(tx, &product, &session, provider, Some(&thread)))
                .map_err(super::rpc_store)
        });
        if let Err(e) = kept {
            eprintln!(
                "core: the desk of {} cannot resume later: {}",
                self.s.product, e.message
            );
        }
    }

    fn serve(&self, mut session: Box<dyn Session>) -> End {
        let p = session.as_mut();
        if let Err(end) = self.deliver(p, &self.s.first) {
            return end;
        }
        let mut reply_started = Some(Instant::now());
        let mut last_owner = Instant::now();
        let mut started = false;
        // Claude takes the id that AgentSI chose. Codex gives its own.
        let mut thread = self.s.spec.resume.clone();
        let mut steps = HashSet::new();
        let _ = self.s.waker.set(p.waker());
        loop {
            match self.s.inbox.try_recv() {
                Ok(Cmd::Send(delivery)) => {
                    if let Err(end) = self.deliver(p, &delivery) {
                        return end;
                    }
                    reply_started = Some(Instant::now());
                    last_owner = Instant::now();
                    self.state(DeskState::Working, None);
                }
                Ok(Cmd::Stop) | Err(TryRecvError::Disconnected) => {
                    return End {
                        state: DeskState::Stopped,
                        message: None,
                    };
                }
                Err(TryRecvError::Empty) => {}
            }
            if reply_started.is_some_and(|t| t.elapsed() >= self.s.limits.reply) {
                self.error(&format!(
                    "The reply ran for more than {} min. The core stopped the desk session.",
                    self.s.limits.reply.as_secs().div_ceil(60)
                ));
                return End {
                    state: DeskState::Stopped,
                    message: None,
                };
            }
            if reply_started.is_none() && last_owner.elapsed() >= self.s.limits.idle {
                return End {
                    state: DeskState::Stopped,
                    message: None,
                };
            }
            // The next limit. A command and a line of the process end the wait.
            let due = match reply_started {
                Some(t) => t + self.s.limits.reply,
                None => last_owner + self.s.limits.idle,
            };
            let Some(event) = p.next(due.saturating_duration_since(Instant::now())) else {
                continue;
            };
            if !started && !matches!(event, Event::Closed(_)) {
                started = true;
                self.state(DeskState::Working, None);
            }
            match event {
                Event::Started { session, .. } => {
                    if !self.s.provider.is_claude() {
                        thread = Some(session);
                    }
                }
                Event::Delta(text) => {
                    if self.current() {
                        self.core.publish::<DeskDelta>(&DeskDeltaParams {
                            product: self.s.product.clone(),
                            text,
                        });
                    }
                }
                Event::Text(text) => self.item(DeskItem::Reply { text }),
                Event::Step(step) => {
                    // The same step comes again with each new state.
                    if step.status == StepStatus::Running && steps.insert(step.id) {
                        self.item(DeskItem::Tool { line: step.title });
                    }
                }
                Event::TurnEnd(end) => {
                    steps.clear();
                    // The process is gone, and `Closed` says why.
                    if let Outcome::Failed(f) = &end.outcome
                        && matches!(f.kind, FaultKind::Crashed | FaultKind::SessionLost)
                    {
                        continue;
                    }
                    let id = thread.get_or_insert_with(|| {
                        let chosen = self.s.spec.new_id.as_ref();
                        chosen.unwrap_or(&self.s.session).clone()
                    });
                    self.keep_thread(id);
                    reply_started = None;
                    if self.ended(end) {
                        return self.auth_failed();
                    }
                    self.state(DeskState::Idle, None);
                }
                Event::Closed(fault) => return self.closed(&fault),
                // The desk only reads, so nothing asks.
                Event::Approval(_) | Event::ApprovalGone { .. } | Event::Notice(_) => {}
            }
        }
    }

    /// Stores the end of a reply. True: the provider did not take the login.
    fn ended(&self, end: TurnEnd) -> bool {
        let fault = match end.outcome {
            Outcome::Failed(fault) => Some(fault),
            Outcome::Done | Outcome::Interrupted => None,
        };
        match &fault {
            Some(fault) => providers::failed(&self.core, self.s.provider, fault),
            None => providers::worked(&self.core, self.s.provider),
        }
        let u = end.usage;
        self.item(DeskItem::End {
            cost_usd: u.cost_usd.unwrap_or(0.0),
            tokens: (!self.s.provider.is_claude())
                .then_some(u.input + u.cache_read + u.cache_write + u.output),
            duration_ms: u.ms,
            error: fault.as_ref().map(|f| f.message.clone()),
        });
        fault.is_some_and(|f| f.kind == FaultKind::SignedOut)
    }

    /// A reply failed with an auth error. A login that still reads as `ready` is one that
    /// `claude -p` did not use.
    fn auth_failed(&self) -> End {
        let message = if self.s.provider.is_claude() {
            let mut result = check_auth(&self.core);
            if result.state == AuthState::Ready {
                result = Auth::of(AuthState::NotRead);
                set_auth(&self.core, result.clone());
            }
            result.message
        } else {
            self.core.providers.state(self.s.provider).message
        };
        End {
            state: DeskState::Auth,
            message,
        }
    }

    fn closed(&self, fault: &Fault) -> End {
        let message = if fault.kind == FaultKind::SessionLost {
            format!(
                "{} lost the stored desk session. Select New conversation to start a new one.",
                match self.s.provider {
                    ProviderId::Claude => "Claude Code",
                    other => other.label(),
                }
            )
        } else {
            format!("The desk session stopped: {}", fault.message)
        };
        self.error(&message);
        End {
            state: DeskState::Failed,
            message: Some(message),
        }
    }
}
