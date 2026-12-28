//! One click decides, with a delay and Undo (info-3): a verdict waits [`DELAY`] before it goes to
//! the core, and Undo takes it back. The screens show it with [`block`] or with the state that
//! [`Delayed::decision`] gives. The chat uses the same part.
//!
//! The waiting verdicts are here, not in the views, so a view that closes in the delay loses
//! nothing. When the app quits in the delay, each waiting verdict goes to the core at once.

use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use agentsi_ui::kit::{Decision, DecisionBlock, Verdict};
use gpui_kit::*;

/// How long Undo is possible.
pub const DELAY: Duration = Duration::from_secs(5);

/// Sends one verdict to the core. The request must leave when this is called, not when the task
/// runs: at quit, nothing runs the task.
pub type Dispatch = Rc<dyn Fn(Verdict, &mut App) -> Task<Result<(), String>>>;

enum Phase {
    /// Undo is possible. Dropping the timer stops it.
    Waiting(
        Dispatch,
        #[expect(dead_code, reason = "held to keep the timer")] Task<()>,
    ),
    Applying,
    Applied,
    Failed(SharedString),
}

struct Entry {
    verdict: Verdict,
    phase: Phase,
}

/// A verdict reached the core, or it did not. A screen reads its data again on it.
pub struct Settled {
    pub key: String,
}

/// The verdicts that the owner gave in this run and that no screen has read back yet.
#[derive(Default)]
pub struct Delayed {
    entries: HashMap<String, Entry>,
}

impl EventEmitter<Settled> for Delayed {}

impl Delayed {
    /// Where the verdict of `key` is, for a [`DecisionBlock`]. `None` when the owner gave none:
    /// the data of the screen says where the decision is.
    pub fn decision(&self, key: &str) -> Option<Decision> {
        self.entries.get(key).map(|e| match &e.phase {
            Phase::Waiting(..) | Phase::Applying => Decision::Saving(e.verdict),
            Phase::Applied => match e.verdict {
                Verdict::Approve => Decision::Approved,
                Verdict::Reject => Decision::Rejected,
            },
            Phase::Failed(why) => Decision::Failed(e.verdict, why.clone()),
        })
    }

    /// Whether Undo still works.
    pub fn can_undo(&self, key: &str) -> bool {
        matches!(
            self.entries.get(key),
            Some(Entry {
                phase: Phase::Waiting(..),
                ..
            })
        )
    }
}

struct Shared(Entity<Delayed>);

impl Global for Shared {}

/// The one record of the app. The first call makes it.
pub fn shared(cx: &mut App) -> Entity<Delayed> {
    if let Some(shared) = cx.try_global::<Shared>() {
        return shared.0.clone();
    }
    let record = cx.new(|_| Delayed::default());
    cx.set_global(Shared(record.clone()));
    cx.on_app_quit(|cx| {
        flush(cx);
        async {}
    })
    .detach();
    record
}

/// The owner decided. A second verdict of a key that waits, runs or applied does nothing.
pub fn decide(key: impl Into<String>, verdict: Verdict, send: Dispatch, cx: &mut App) {
    let key = key.into();
    let record = shared(cx);
    let free = matches!(
        record.read(cx).entries.get(&key),
        None | Some(Entry {
            phase: Phase::Failed(_),
            ..
        })
    );
    if !free {
        return;
    }
    let timer = {
        let key = key.clone();
        cx.spawn(async move |cx| {
            cx.background_executor().timer(DELAY).await;
            cx.update(|cx| apply(&key, cx));
        })
    };
    record.update(cx, |r, cx| {
        let phase = Phase::Waiting(send, timer);
        r.entries.insert(key, Entry { verdict, phase });
        cx.notify();
    });
}

/// Takes back the verdict of `key`, while it waits.
pub fn undo(key: &str, cx: &mut App) {
    shared(cx).update(cx, |r, cx| {
        if r.can_undo(key) {
            r.entries.remove(key);
            cx.notify();
        }
    });
}

/// The data of a screen shows that the decision of `key` is closed, so the record can go. It
/// stays while it waits or runs.
pub fn forget(key: &str, cx: &mut App) {
    shared(cx).update(cx, |r, _| {
        if matches!(
            r.entries.get(key),
            Some(Entry {
                phase: Phase::Applied | Phase::Failed(_),
                ..
            })
        ) {
            r.entries.remove(key);
        }
    });
}

/// Sends each waiting verdict now: the app closes.
pub fn flush(cx: &mut App) {
    let record = shared(cx);
    let waiting: Vec<String> = record
        .read(cx)
        .entries
        .keys()
        .filter(|k| record.read(cx).can_undo(k))
        .cloned()
        .collect();
    for key in waiting {
        apply(&key, cx);
    }
}

fn apply(key: &str, cx: &mut App) {
    let record = shared(cx);
    let taken = record.update(cx, |r, cx| {
        let entry = r.entries.get_mut(key)?;
        if !matches!(entry.phase, Phase::Waiting(..)) {
            return None;
        }
        let Phase::Waiting(send, timer) = std::mem::replace(&mut entry.phase, Phase::Applying)
        else {
            return None;
        };
        cx.notify();
        Some((entry.verdict, send, timer))
    });
    let Some((verdict, send, timer)) = taken else {
        return;
    };
    let done = send(verdict, cx);
    // The timer can be the task that runs this: it is dropped after the call.
    drop(timer);
    let key = key.to_string();
    cx.spawn(async move |cx| {
        let result = done.await;
        record.update(cx, |r, cx| {
            if let Some(entry) = r.entries.get_mut(&key) {
                entry.phase = match result {
                    Ok(()) => Phase::Applied,
                    Err(e) => Phase::Failed(e.into()),
                };
            }
            cx.emit(Settled { key });
            cx.notify();
        });
    })
    .detach();
}

/// The block of one decision. `now` is what the data says, and it counts when the owner gave no
/// verdict in this run. A view that uses it observes [`shared`], so it draws again.
pub fn block(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    key: String,
    now: Decision,
    send: Dispatch,
    cx: &mut App,
) -> DecisionBlock {
    let record = shared(cx);
    let record = record.read(cx);
    let undo_key = key.clone();
    let can_undo = record.can_undo(&key);
    let now = record.decision(&key).unwrap_or(now);
    let block = DecisionBlock::new(id, text, now, move |verdict, _, cx| {
        decide(key.clone(), verdict, send.clone(), cx)
    });
    if can_undo {
        block.on_undo(move |_, cx| undo(&undo_key, cx))
    } else {
        block
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::{DELAY, Dispatch, decide, flush, shared, undo};
    use agentsi_ui::kit::{Decision, Verdict};
    use gpui::{Task, TestAppContext};
    use std::rc::Rc;

    fn recorder() -> (Dispatch, Rc<RefCell<Vec<Verdict>>>) {
        let sent = Rc::new(RefCell::new(Vec::new()));
        let log = sent.clone();
        let send: Dispatch = Rc::new(move |v, _| {
            log.borrow_mut().push(v);
            Task::ready(Ok(()))
        });
        (send, sent)
    }

    #[gpui::test]
    fn a_verdict_goes_after_the_delay_and_undo_takes_it_back(cx: &mut TestAppContext) {
        let (send, sent) = recorder();
        cx.update(|cx| decide("a", Verdict::Approve, send.clone(), cx));
        cx.executor().advance_clock(DELAY / 2);
        cx.run_until_parked();
        assert!(sent.borrow().is_empty());
        cx.update(|cx| undo("a", cx));
        cx.executor().advance_clock(DELAY);
        cx.run_until_parked();
        assert!(sent.borrow().is_empty());
        cx.update(|cx| assert_eq!(shared(cx).read(cx).decision("a"), None));

        cx.update(|cx| decide("a", Verdict::Reject, send.clone(), cx));
        // A second press while it waits changes nothing.
        cx.update(|cx| decide("a", Verdict::Approve, send.clone(), cx));
        cx.executor().advance_clock(DELAY);
        cx.run_until_parked();
        assert_eq!(*sent.borrow(), [Verdict::Reject]);
        cx.update(|cx| {
            assert_eq!(shared(cx).read(cx).decision("a"), Some(Decision::Rejected));
        });
    }

    #[gpui::test]
    fn a_quit_in_the_delay_sends_the_verdict_at_once_and_only_once(cx: &mut TestAppContext) {
        let (send, sent) = recorder();
        cx.update(|cx| decide("a", Verdict::Approve, send.clone(), cx));
        cx.update(flush);
        assert_eq!(*sent.borrow(), [Verdict::Approve]);
        cx.executor().advance_clock(DELAY);
        cx.run_until_parked();
        assert_eq!(sent.borrow().len(), 1);
    }

    #[gpui::test]
    fn a_verdict_that_the_core_refuses_can_be_given_again(cx: &mut TestAppContext) {
        let refuse: Dispatch = Rc::new(|_, _| Task::ready(Err("no".into())));
        cx.update(|cx| decide("a", Verdict::Approve, refuse, cx));
        cx.executor().advance_clock(DELAY);
        cx.run_until_parked();
        cx.update(|cx| {
            assert_eq!(
                shared(cx).read(cx).decision("a"),
                Some(Decision::Failed(Verdict::Approve, "no".into()))
            );
        });
        let (send, sent) = recorder();
        cx.update(|cx| decide("a", Verdict::Approve, send, cx));
        cx.executor().advance_clock(DELAY);
        cx.run_until_parked();
        assert_eq!(sent.borrow().len(), 1);
    }
}
