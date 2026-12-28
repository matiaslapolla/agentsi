//! The permission requests of the agents. A request is a row and an item of its conversation,
//! so it survives the window. Only a program that waits can use an answer, so a request ends
//! with its program, and an end is never a yes. Spec: `docs/specs/redesign-c2-permissions.md`.

use super::actor::{Actor, Cmd};
use super::items::{self, Names, Put, new_item};
use super::{Inner, changed, new_id, open_store, rpc_store, work};
use crate::activity::Msg;
use crate::state::{Core, lock};
use agentsi_agency::permit::{self, Card, Verdict};
use agentsi_agency::provider::{Approval, Decision, Session};
use agentsi_proto::core_api::Empty;
use agentsi_proto::permission_api::{
    Allowed, Permission, PermissionAnswer, PermissionResult, PermissionState, ThreadsPermission,
    ThreadsPermissionsParams,
};
use agentsi_proto::rpc::{ErrorKind, RpcError};
use agentsi_proto::threads_api::ThreadItem;
use agentsi_store::Store;
use agentsi_store::permissions::{self as asks, Request};
use agentsi_store::threads as rows;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// The most characters of a diff in a request. The files of the work copy have all of it.
const DETAIL_MAX: usize = 200_000;

/// What the agent hears after a no.
const NO: &str = "The owner said no. Do not try the same thing in another way. Go on without it, or ask the owner what to do.";

/// The requests of a slot that wait: the id, and what "Allow in this chat" would keep.
pub(super) type Asks = HashMap<String, Vec<String>>;

/// A request of the program that waits for an answer.
pub(super) struct Open {
    id: String,
    /// The id of the provider.
    asked: String,
}

fn read(request: &Request) -> Option<Permission> {
    serde_json::from_str(&request.body).ok()
}

/// The requests that wait, in one project or in all.
pub fn list(core: &Core, p: &ThreadsPermissionsParams) -> Result<Vec<Permission>, RpcError> {
    let Some(store) = core.store().map_err(rpc_store)? else {
        return Ok(Vec::new());
    };
    let found = store
        .read(|c| asks::waiting(c, p.product.as_deref(), p.thread.as_deref()))
        .map_err(rpc_store)?;
    Ok(found.iter().filter_map(read).collect())
}

pub fn allowed(core: &Core, thread: &str) -> Result<Vec<Allowed>, RpcError> {
    let store = open_store(core)?;
    super::row(&store, thread)?;
    let found = store
        .read(|c| asks::allowed(c, thread))
        .map_err(rpc_store)?;
    Ok(found
        .into_iter()
        .map(|a| Allowed {
            id: a.id,
            text: a.text,
            at: a.at,
        })
        .collect())
}

pub fn disallow(core: &Core, thread: &str, id: i64) -> Result<Empty, RpcError> {
    let store = open_store(core)?;
    super::row(&store, thread)?;
    let thread = thread.to_string();
    let gone = store
        .write(move |tx| asks::disallow(tx, &thread, id))
        .map_err(rpc_store)?;
    if gone {
        Ok(Empty {})
    } else {
        Err(RpcError::new(
            ErrorKind::NotFound,
            "The agent does not have this permission any more.",
            "Read threads.allowed again.",
        ))
    }
}

/// Gives a request its end, in its row and in its item. False when it had one already.
fn settle(
    core: &Core,
    mut p: Permission,
    seq: i64,
    state: PermissionState,
    ended: Option<&str>,
    keep: Option<(String, String)>,
) -> Result<Option<Permission>, RpcError> {
    p.state = state;
    p.ended = ended.map(String::from);
    let body = serde_json::to_string(&p).map_err(|e| RpcError::internal(e.to_string()))?;
    let (id, thread, at) = (p.id.clone(), p.thread.clone(), crate::clock::iso_now());
    let settled = open_store(core)?
        .write(move |tx| {
            let settled = asks::settle(tx, &id, state.key(), &body)?;
            if let (true, Some((keys, text))) = (settled, keep) {
                asks::allow(tx, &thread, &keys, &text, &at)?;
            }
            Ok(settled)
        })
        .map_err(rpc_store)?;
    if !settled {
        return Ok(None);
    }
    let item = ThreadItem::Permission {
        permission: p.clone(),
    };
    // The row counts. The program must hear the answer also when its item was not stored.
    if let Err(e) = items::replace(core, &p.thread, seq, &item, None) {
        eprintln!("core: the item of a request was not stored: {}", e.message);
    }
    core.publish::<ThreadsPermission>(&PermissionResult {
        permission: p.clone(),
    });
    Ok(Some(p))
}

/// After a change of the requests of a conversation.
fn told(core: &Core, inner: &Inner, thread: &str) {
    changed(core, inner, thread);
    if let Some(slot) = inner.slots.get(thread) {
        core.activity.send(Msg::Asks {
            product: slot.product.clone(),
            thread: thread.to_string(),
            waits: !slot.asks.is_empty(),
        });
    }
}

fn conflict(text: &str) -> RpcError {
    RpcError::new(ErrorKind::Conflict, text, "Read threads.permissions again.")
}

/// The answer of the owner.
pub fn answer(core: &Core, id: &str, answer: PermissionAnswer) -> Result<Permission, RpcError> {
    let request = open_store(core)?
        .read(|c| asks::get(c, id))
        .map_err(rpc_store)?;
    let found = request.as_ref().and_then(|r| Some((r.seq, read(r)?)));
    let Some((seq, p)) = found else {
        return Err(RpcError::new(
            ErrorKind::NotFound,
            "There is no such request.",
            "Read threads.permissions again.",
        ));
    };
    if request.is_some_and(|r| r.state != PermissionState::Waiting.key()) {
        return Err(conflict(match p.state {
            PermissionState::Ended => "This request ended, and nothing was done.",
            _ => "This request has an answer already.",
        }));
    }
    let thread = p.thread.clone();
    if answer != PermissionAnswer::Deny && !work::mode_now(core, &thread).works() {
        return Err(conflict("This conversation only reads now."));
    }
    let mut inner = lock(&core.threads.inner);
    let slot = inner.slots.get_mut(&thread);
    let keys = slot
        .filter(|s| s.commands.is_some())
        .and_then(|s| s.asks.remove(id));
    let Some(keys) = keys else {
        settle(
            core,
            p,
            seq,
            PermissionState::Ended,
            Some(PROGRAM_GONE),
            None,
        )?;
        told(core, &inner, &thread);
        return Err(conflict(PROGRAM_GONE));
    };
    let (state, keep) = match (answer, &p.in_chat) {
        (PermissionAnswer::Allow, _) => (PermissionState::Allowed, None),
        (PermissionAnswer::Deny, _) => (PermissionState::Denied, None),
        (PermissionAnswer::AllowInChat, Some(text)) if !keys.is_empty() => {
            let keys =
                serde_json::to_string(&keys).map_err(|e| RpcError::internal(e.to_string()))?;
            (PermissionState::AllowedInChat, Some((keys, text.clone())))
        }
        (PermissionAnswer::AllowInChat, _) => {
            if let Some(slot) = inner.slots.get_mut(&thread) {
                slot.asks.insert(id.to_string(), keys);
            }
            return Err(conflict("You can allow this only one time."));
        }
    };
    let settled = match settle(core, p, seq, state, None, keep) {
        Ok(Some(p)) => p,
        Ok(None) => return Err(conflict("This request has an answer already.")),
        Err(e) => {
            // Nothing was stored, so the owner can answer again.
            if let Some(slot) = inner.slots.get_mut(&thread) {
                slot.asks.insert(id.to_string(), keys);
            }
            return Err(e);
        }
    };
    send(&inner, &thread, id, state != PermissionState::Denied);
    told(core, &inner, &thread);
    Ok(settled)
}

fn send(inner: &Inner, thread: &str, id: &str, allow: bool) {
    let commands = inner.slots.get(thread).and_then(|s| s.commands.as_ref());
    if let Some(commands) = commands {
        // A program that stopped takes no answer, and then nothing is done.
        let _ = commands.send(Cmd::Answer {
            id: id.to_string(),
            allow,
        });
    }
}

const PROGRAM_GONE: &str =
    "The program of the agent stopped before your answer, so nothing was done.";
const TURN_OVER: &str = "The run ended before your answer, so nothing was done.";
const NOT_NEEDED: &str = "The agent does not wait for this any more, so nothing was done.";
const RESTARTED: &str = "AgentSI restarted before your answer, so nothing was done.";

/// Says no to each request of a conversation that waits.
pub(super) fn deny_all(core: &Core, inner: &mut Inner, thread: &str) {
    let ids: Vec<String> = match inner.slots.get_mut(thread) {
        Some(slot) => slot.asks.drain().map(|(id, _)| id).collect(),
        None => return,
    };
    for id in &ids {
        end(
            core,
            id,
            PermissionState::Denied,
            "You chose the mode Read.",
        );
        send(inner, thread, id, false);
    }
    if !ids.is_empty() {
        told(core, inner, thread);
    }
}

fn end(core: &Core, id: &str, state: PermissionState, why: &str) {
    let found = open_store(core).and_then(|s| s.read(|c| asks::get(c, id)).map_err(rpc_store));
    let settled = found.and_then(|r| match r.and_then(|r| Some((r.seq, read(&r)?))) {
        Some((seq, p)) => settle(core, p, seq, state, Some(why), None).map(drop),
        None => Ok(()),
    });
    if let Err(e) = settled {
        eprintln!(
            "core: the end of the request {id} was not stored: {}",
            e.message
        );
    }
}

/// Ends the requests of a program that is gone.
pub(super) fn program_gone(core: &Core, inner: &mut Inner, thread: &str) {
    let ids: Vec<String> = match inner.slots.get_mut(thread) {
        Some(slot) => slot.asks.drain().map(|(id, _)| id).collect(),
        None => return,
    };
    for id in &ids {
        end(core, id, PermissionState::Ended, PROGRAM_GONE);
    }
    if !ids.is_empty() {
        told(core, inner, thread);
    }
}

/// Ends the requests that waited when the core stopped. The core calls it once, when it opens
/// the database: no program of an earlier core can take an answer.
pub fn end_lost(store: &Store) -> agentsi_store::Result<()> {
    store.write(|tx| {
        for r in asks::waiting(tx, None, None)? {
            let Some(mut p) = read(&r) else {
                asks::settle(tx, &r.id, PermissionState::Ended.key(), &r.body)?;
                continue;
            };
            p.state = PermissionState::Ended;
            p.ended = Some(RESTARTED.into());
            let text = |v: &serde_json::Result<String>| match v {
                Ok(text) => Ok(text.clone()),
                Err(e) => Err(agentsi_store::Error::Other(e.to_string())),
            };
            asks::settle(
                tx,
                &r.id,
                PermissionState::Ended.key(),
                &text(&serde_json::to_string(&p))?,
            )?;
            let item = ThreadItem::Permission { permission: p };
            rows::set_item(
                tx,
                &r.thread,
                r.seq,
                &text(&serde_json::to_string(&item))?,
                None,
            )?;
        }
        Ok(())
    })
}

impl Actor {
    /// Judges an action of the agent: an answer at once, or a request to the owner.
    pub(super) fn asked(&mut self, p: &mut dyn Session, a: Approval) {
        let decision = match self.judge(&a) {
            Verdict::Allow => Decision::Allow,
            Verdict::Deny(why) => Decision::Deny(why),
            Verdict::Ask(card) => match self.request(card, a.reason) {
                Ok(id) => {
                    self.asks.push(Open { id, asked: a.id });
                    self.pause();
                    return;
                }
                Err(why) => {
                    eprintln!("core: a request was not stored: {why}");
                    Decision::Deny("AgentSI cannot ask the owner now.".into())
                }
            },
        };
        // A failed write means that the program stopped. `next` reports it.
        let _ = p.answer(&a.id, decision);
    }

    fn judge(&self, a: &Approval) -> Verdict {
        let Some(copy) = &self.s.copy else {
            return Verdict::Deny("This conversation only reads.".into());
        };
        // The owner can choose a stricter mode during a run, and the agent can lose its
        // permission to work.
        let mode = self.s.mode.min(work::mode_now(&self.core, &self.s.thread));
        let allowed: Vec<String> = open_store(&self.core)
            .and_then(|s| {
                s.read(|c| asks::allowed(c, &self.s.thread))
                    .map_err(rpc_store)
            })
            .unwrap_or_default()
            .iter()
            .filter_map(|a| serde_json::from_str::<Vec<String>>(&a.keys).ok())
            .flatten()
            .collect();
        permit::judge(mode, copy, &a.action, &allowed)
    }

    /// Stores a request with its item, and gives its id.
    fn request(&self, card: Card, reason: Option<String>) -> Result<String, String> {
        let core = &self.core;
        let mut inner = lock(&core.threads.inner);
        let slot = inner
            .slots
            .get_mut(&self.s.thread)
            .filter(|s| s.generation == self.s.generation && !s.deleted)
            .ok_or("the conversation is gone")?;
        let id = new_id().map_err(|e| e.message)?;
        let at = crate::clock::iso_now();
        let mut warnings = card.warnings;
        let mut detail = card.detail;
        if detail.len() > DETAIL_MAX {
            let end = detail.floor_char_boundary(DETAIL_MAX);
            detail.truncate(end);
            warnings.push("The diff is longer than what you see here.".into());
        }
        let (keys, in_chat) = card
            .grant
            .map_or((Vec::new(), None), |g| (g.keys, Some(g.text)));
        let mut permission = Permission {
            id: id.clone(),
            product: slot.product.clone(),
            thread: self.s.thread.clone(),
            agent: self.s.agent.clone(),
            agent_name: String::new(),
            at: at.clone(),
            kind: card.kind,
            title: card.title,
            detail,
            reason: reason.map(|r| permit::visible(&r)),
            warnings,
            in_chat,
            not_in_copy: 0,
            state: PermissionState::Waiting,
            ended: None,
        };
        let put = Put {
            turn: Some(self.turn),
            by: Some(self.by()),
            output: None,
        };
        let row = new_item(
            &ThreadItem::Text {
                text: String::new(),
            },
            put,
        )
        .map_err(|e| e.message)?;
        let stored = open_store(core)
            .map_err(|e| e.message)?
            .write(move |tx| {
                let p = &mut permission;
                p.agent_name = Names::new(tx, &p.product).of(&p.agent);
                p.not_in_copy = asks::work(tx, &p.thread)?.map_or(0, |w| w.not_in_copy);
                let text = |v: serde_json::Result<String>| {
                    v.map_err(|e| agentsi_store::Error::Other(e.to_string()))
                };
                let item = ThreadItem::Permission {
                    permission: p.clone(),
                };
                let row = rows::NewItem {
                    kind: item.kind().into(),
                    body: text(serde_json::to_string(&item))?,
                    ..row
                };
                let Some(seq) = rows::add_item(tx, &p.thread, &row)? else {
                    return Ok(None);
                };
                asks::add(
                    tx,
                    &p.id,
                    &p.thread,
                    seq,
                    &text(serde_json::to_string(p))?,
                    &at,
                )?;
                Ok(Some((seq, permission)))
            })
            .map_err(|e| e.to_string())?;
        let (seq, permission) = stored.ok_or("the conversation is gone")?;
        slot.asks.insert(id.clone(), keys);
        items::publish(core, &self.s.thread, &[seq], true);
        core.publish::<ThreadsPermission>(&PermissionResult { permission });
        told(core, &inner, &self.s.thread);
        Ok(id)
    }

    /// Gives the answer of the owner to the program.
    pub(super) fn answered(&mut self, p: &mut dyn Session, id: &str, allow: bool) {
        let Some(at) = self.asks.iter().position(|a| a.id == id) else {
            return;
        };
        let open = self.asks.remove(at);
        let decision = if allow {
            Decision::Allow
        } else {
            Decision::Deny(NO.into())
        };
        let _ = p.answer(&open.asked, decision);
        self.pause();
    }

    /// The program does not wait for a request any more.
    pub(super) fn not_needed(&mut self, asked: &str) {
        if let Some(at) = self.asks.iter().position(|a| a.asked == asked) {
            let open = self.asks.remove(at);
            self.end_requests(vec![open], NOT_NEEDED);
        }
    }

    /// The run ended with requests that wait.
    pub(super) fn end_asks(&mut self) {
        let open = std::mem::take(&mut self.asks);
        self.end_requests(open, TURN_OVER);
    }

    fn end_requests(&mut self, open: Vec<Open>, why: &str) {
        self.pause();
        let mut inner = lock(&self.core.threads.inner);
        let Some(slot) = inner
            .slots
            .get_mut(&self.s.thread)
            .filter(|s| s.generation == self.s.generation)
        else {
            return;
        };
        let open: Vec<Open> = open
            .into_iter()
            // One with an answer is not here any more.
            .filter(|o| slot.asks.remove(&o.id).is_some())
            .collect();
        for o in &open {
            end(&self.core, &o.id, PermissionState::Ended, why);
        }
        if !open.is_empty() {
            told(&self.core, &inner, &self.s.thread);
        }
    }

    /// The time of an answer stands still while the owner has a question.
    fn pause(&mut self) {
        match (self.asks.is_empty(), self.waits_since) {
            (false, None) => self.waits_since = Some(Instant::now()),
            (true, Some(since)) => {
                self.waited += since.elapsed();
                self.waits_since = None;
            }
            _ => {}
        }
    }

    /// How long the owner had a question in this run. `None`: there is one now.
    pub(super) fn waited(&self) -> Option<Duration> {
        self.waits_since.is_none().then_some(self.waited)
    }
}
