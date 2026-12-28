//! Approve and Reject of a decision (info-3). One press decides, and the core holds the verdict
//! for 5 s, so it also applies when the app closes. Undo takes it back.
//!
//! This module has the present state of each decision that a view shows, so a card, the minutes
//! and the list of decisions always say the same. A story proposal and a plan are no decisions of
//! the core: `crate::delayed` holds their verdict.

use std::collections::{HashMap, HashSet};

use agentsi_proto::Event as _;
use agentsi_proto::events::{DataChanged, Lagged};
use agentsi_proto::marks_api::{
    DecideParams, DecisionDecide, DecisionGet, DecisionGetParams, DecisionInfo, DecisionUndo,
    DecisionUndoParams, Verdict as Said,
};
use agentsi_proto::rpc::Notification;
use agentsi_ui::kit::{Decision, DecisionBlock, Verdict};
use gpui_kit::*;

use crate::delayed::DELAY;
use crate::model::{ChatNotice, CoreState};

/// What this app asked the core about a decision and what the core did not store.
enum Step {
    Sending(Verdict),
    Failed(Verdict, SharedString),
}

pub struct Verdicts {
    core: Entity<CoreState>,
    known: HashMap<i64, (String, DecisionInfo)>,
    /// The decisions that a read asked for, so one draw does not ask again.
    asked: HashSet<i64>,
    /// Why a decision did not come.
    missing: HashMap<i64, SharedString>,
    steps: HashMap<i64, Step>,
    _notices: Subscription,
}

struct Shared(Entity<Verdicts>);

impl Global for Shared {}

/// The verdicts of the app. The first call makes them, for the core of that call.
pub fn shared(core: &Entity<CoreState>, cx: &mut App) -> Entity<Verdicts> {
    if let Some(shared) = cx.try_global::<Shared>()
        && shared.0.read(cx).core == *core
    {
        return shared.0.clone();
    }
    let core = core.clone();
    let made = cx.new(|cx| Verdicts {
        _notices: cx.subscribe(&core, |this: &mut Verdicts, _, n: &ChatNotice, cx| {
            this.take(&n.0, cx)
        }),
        core,
        known: HashMap::new(),
        asked: HashSet::new(),
        missing: HashMap::new(),
        steps: HashMap::new(),
    });
    cx.set_global(Shared(made.clone()));
    made
}

fn said(v: Verdict) -> Said {
    match v {
        Verdict::Approve => Said::Approved,
        Verdict::Reject => Said::Rejected,
    }
}

impl Verdicts {
    fn take(&mut self, n: &Notification, cx: &mut Context<Self>) {
        let all = n.method == Lagged::NAME;
        let kind = n.params.get("kind").and_then(|k| k.as_str());
        if !all && !(n.method == DataChanged::NAME && matches!(kind, Some("decision" | "minutes")))
        {
            return;
        }
        self.reread(n.params.get("product").and_then(|p| p.as_str()), cx);
    }

    /// Reads the decisions of `product` again, or all of them: after a change, or after a new
    /// connection.
    pub fn reread(&mut self, product: Option<&str>, cx: &mut Context<Self>) {
        // The views ask for these at their next draw.
        for id in std::mem::take(&mut self.missing).into_keys() {
            self.asked.remove(&id);
        }
        cx.notify();
        let mut ids: HashMap<String, Vec<i64>> = HashMap::new();
        for (id, (of, _)) in &self.known {
            if product.is_none_or(|p| p == of) {
                ids.entry(of.clone()).or_default().push(*id);
            }
        }
        for (product, ids) in ids {
            self.read(product, ids, cx);
        }
    }

    /// The decision `id` as the core has it. The first call asks for it.
    pub fn get(&mut self, product: &str, id: i64, cx: &mut Context<Self>) -> Option<&DecisionInfo> {
        if !self.known.contains_key(&id) && self.asked.insert(id) {
            self.read(product.to_string(), vec![id], cx);
        }
        self.known.get(&id).map(|(_, d)| d)
    }

    /// Why the decision `id` did not come.
    pub fn missing(&self, id: i64) -> Option<&SharedString> {
        self.missing.get(&id)
    }

    /// Asks for the decision `id` again, after a failure.
    pub fn retry(&mut self, id: i64, cx: &mut Context<Self>) {
        self.missing.remove(&id);
        self.asked.remove(&id);
        cx.notify();
    }

    fn read(&mut self, product: String, ids: Vec<i64>, cx: &mut Context<Self>) {
        let call = self
            .core
            .read(cx)
            .link
            .call::<DecisionGet>(&DecisionGetParams {
                product: product.clone(),
                ids: ids.clone(),
            });
        cx.spawn(async move |this, cx| {
            let result = call.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(r) => {
                        for id in &ids {
                            if !r.decisions.iter().any(|d| d.id == *id) {
                                this.known.remove(id);
                                let why = "It is not in the project any more.";
                                this.missing.insert(*id, why.into());
                            }
                        }
                        for d in r.decisions {
                            // The core has the verdict now, so the data says where it is.
                            if d.waiting.is_some() || d.status.as_deref() != Some("pending") {
                                this.steps.remove(&d.id);
                            }
                            this.known.insert(d.id, (product.clone(), d));
                        }
                    }
                    // A draw must not ask again by itself: with no core it would never end.
                    Err(e) => {
                        for id in ids.iter().filter(|id| !this.known.contains_key(id)) {
                            this.missing.insert(*id, e.to_string().into());
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn decide(&mut self, product: &str, id: i64, verdict: Verdict, cx: &mut Context<Self>) {
        if matches!(self.steps.get(&id), Some(Step::Sending(_))) {
            return;
        }
        self.steps.insert(id, Step::Sending(verdict));
        let call = self
            .core
            .read(cx)
            .link
            .call::<DecisionDecide>(&DecideParams {
                decision: id,
                status: said(verdict),
                reason: None,
                delay_ms: Some(DELAY.as_millis() as u32),
            });
        let product = product.to_string();
        cx.spawn(async move |this, cx| {
            let result = call.await;
            let _ = this.update(cx, |this, cx| {
                let failed = match result {
                    Ok(r) => r.refused,
                    Err(e) => Some(e.to_string()),
                };
                if let Some(why) = failed {
                    this.steps.insert(id, Step::Failed(verdict, why.into()));
                }
                this.read(product, vec![id], cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn undo(&mut self, product: &str, id: i64, cx: &mut Context<Self>) {
        let call = self
            .core
            .read(cx)
            .link
            .call::<DecisionUndo>(&DecisionUndoParams { decision: id });
        let product = product.to_string();
        cx.spawn(async move |this, cx| {
            let result = call.await;
            let _ = this.update(cx, |this, cx| {
                if let Ok(r) = result {
                    this.known.insert(id, (product.clone(), r.decision));
                    cx.notify();
                }
                this.read(product, vec![id], cx);
            });
        })
        .detach();
    }

    /// Where the decision is. `status` is what the data of the view says, until the core answers.
    pub(crate) fn now(&self, id: i64, status: &str) -> Decision {
        match self.steps.get(&id) {
            Some(Step::Sending(v)) => return Decision::Saving(*v),
            Some(Step::Failed(v, why)) => return Decision::Failed(*v, why.clone()),
            None => {}
        }
        let known = self.known.get(&id).map(|(_, d)| d);
        if let Some(w) = known.and_then(|d| d.waiting.as_ref()) {
            return Decision::Saving(match w.status {
                Said::Approved => Verdict::Approve,
                Said::Rejected => Verdict::Reject,
            });
        }
        match known.and_then(|d| d.status.as_deref()).unwrap_or(status) {
            "approved" => Decision::Approved,
            "rejected" => Decision::Rejected,
            "stale" => Decision::Stale,
            _ => Decision::Pending,
        }
    }
}

/// The block of the decision `id`. `status` is what the data of the view says. A view that uses
/// it observes [`shared`], so it draws again.
pub fn block(
    core: &Entity<CoreState>,
    product: &str,
    id: i64,
    text: impl Into<SharedString>,
    status: &str,
    cx: &mut App,
) -> (DecisionBlock, bool) {
    let verdicts = shared(core, cx);
    let (now, waits) = verdicts.update(cx, |v, cx| {
        let waits = v.get(product, id, cx).is_some_and(|d| d.waiting.is_some());
        (v.now(id, status), waits)
    });
    let approved = now == Decision::Approved;
    let (press, of) = (verdicts.clone(), product.to_string());
    let block = DecisionBlock::new(
        ("decision", id as usize),
        text,
        now,
        move |verdict, _, cx| press.update(cx, |v, cx| v.decide(&of, id, verdict, cx)),
    );
    let of = product.to_string();
    let block = if waits {
        block.on_undo(move |_, cx| verdicts.update(cx, |v, cx| v.undo(&of, id, cx)))
    } else {
        block
    };
    (block, approved)
}
