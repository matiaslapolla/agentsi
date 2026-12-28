//! What the conversation shows for its items: which steps fold into one block, and which rows
//! change when an item comes.

use std::collections::{BTreeSet, HashSet};
use std::ops::Range;

use agentsi_proto::permission_api::PermissionState;
use agentsi_proto::threads_api::{StepKind, StepStatus, ThreadEntry, ThreadItem};

use crate::format;

/// The steps of a block that show while the agent works.
pub const LIVE_STEPS: usize = 3;
/// The failed steps that a closed block names. The others are behind it.
pub const FAILED_SHOWN: usize = 5;

/// The items of a conversation, in order, with how often each one changed.
#[derive(Default)]
pub struct Items(Vec<(ThreadEntry, u64)>, u64);

impl Items {
    pub fn get(&self, seq: i64) -> Option<&ThreadEntry> {
        let at = self.at(seq).ok()?;
        self.0.get(at).map(|(e, _)| e)
    }

    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &ThreadEntry> {
        self.0.iter().map(|(e, _)| e)
    }

    /// Grows when an item comes or changes.
    pub fn version(&self) -> u64 {
        self.1
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn first(&self) -> Option<i64> {
        self.0.first().map(|(e, _)| e.seq)
    }

    pub fn last(&self) -> Option<i64> {
        self.0.last().map(|(e, _)| e.seq)
    }

    fn at(&self, seq: i64) -> Result<usize, usize> {
        self.0.binary_search_by_key(&seq, |(e, _)| e.seq)
    }

    /// The items from `first` to `last`.
    pub fn between(&self, first: i64, last: i64) -> impl DoubleEndedIterator<Item = &ThreadEntry> {
        let from = self.at(first).unwrap_or_else(|i| i);
        let to = self.at(last).map_or_else(|i| i, |i| i + 1).max(from);
        self.0[from..to].iter().map(|(e, _)| e)
    }

    /// Takes an item that is new or that changed.
    pub fn put(&mut self, entry: ThreadEntry) {
        self.1 += 1;
        match self.at(entry.seq) {
            Ok(i) if self.0[i].0 == entry => {}
            Ok(i) => self.0[i] = (entry, self.0[i].1 + 1),
            Err(i) => self.0.insert(i, (entry, 0)),
        }
    }
}

/// What a row is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// One item, by its `seq`.
    Item,
    /// The line of a block of steps.
    Work { live: bool, open: bool },
    /// One step of an open block.
    Step,
    /// The message that streams.
    Live,
}

/// One row of the conversation. Two equal rows look the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    pub kind: Kind,
    /// The first and the last item of the row.
    pub first: i64,
    pub last: i64,
    /// Grows when an item of the row changes.
    changes: u64,
}

/// An item that is a part of the work: it folds. A question that waits stays in view.
fn is_work(item: &ThreadItem) -> bool {
    match item {
        ThreadItem::Step { .. } | ThreadItem::Tool { .. } => true,
        ThreadItem::Permission { permission } => matches!(
            permission.state,
            PermissionState::Allowed | PermissionState::AllowedInChat
        ),
        _ => false,
    }
}

/// The rows of `items`. `open` has the first item of each open block, `busy` says that the agent
/// works, and `live` that a message streams.
pub fn rows(items: &Items, open: &HashSet<i64>, busy: bool, live: bool) -> Vec<Row> {
    let mut out: Vec<Row> = Vec::with_capacity(items.len());
    let mut i = 0;
    let all = &items.0;
    while i < all.len() {
        let (entry, changes) = &all[i];
        if !is_work(&entry.item) {
            out.push(Row {
                kind: Kind::Item,
                first: entry.seq,
                last: entry.seq,
                changes: *changes,
            });
            i += 1;
            continue;
        }
        let mut end = i;
        while end + 1 < all.len() && is_work(&all[end + 1].0.item) {
            end += 1;
        }
        let is_open = open.contains(&entry.seq);
        out.push(Row {
            kind: Kind::Work {
                live: busy && !live && end + 1 == all.len(),
                open: is_open,
            },
            first: entry.seq,
            last: all[end].0.seq,
            changes: all[i..=end].iter().map(|(_, n)| n).sum(),
        });
        if is_open {
            out.extend(all[i..=end].iter().map(|(e, n)| Row {
                kind: Kind::Step,
                first: e.seq,
                last: e.seq,
                changes: *n,
            }));
        }
        i = end + 1;
    }
    if live {
        out.push(Row {
            kind: Kind::Live,
            first: i64::MAX,
            last: i64::MAX,
            changes: 0,
        });
    }
    out
}

/// The part of the rows that is different: the old rows that go, and the number of the new ones.
pub fn change(old: &[Row], new: &[Row]) -> Option<(Range<usize>, usize)> {
    let start = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let same_end = old[start..]
        .iter()
        .rev()
        .zip(new[start..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let gone = start..old.len() - same_end;
    let come = new.len() - same_end - start;
    (!gone.is_empty() || come > 0).then_some((gone, come))
}

/// What a block of steps did.
#[derive(Debug, Default, PartialEq)]
pub struct Sum {
    pub steps: usize,
    pub failed: Vec<i64>,
    files: BTreeSet<String>,
    ms: u64,
}

/// Counts the steps of `entries`, the items of one block.
pub fn sum<'a>(entries: impl Iterator<Item = &'a ThreadEntry>) -> Sum {
    let mut s = Sum::default();
    let (mut start, mut end) = (None, 0);
    for e in entries {
        let at = format::unix_secs(&e.at).unwrap_or_default().max(0) as u64 * 1000;
        start.get_or_insert(at);
        end = end.max(at);
        match &e.item {
            ThreadItem::Step {
                step,
                status,
                files,
                ms,
                ..
            } => {
                s.steps += 1;
                end = end.max(at + ms.unwrap_or(0));
                if *step == StepKind::Edit && *status == StepStatus::Done {
                    s.files.extend(files.iter().cloned());
                }
                if matches!(status, StepStatus::Failed | StepStatus::Denied) {
                    s.failed.push(e.seq);
                }
            }
            ThreadItem::Tool { .. } => s.steps += 1,
            _ => {}
        }
    }
    s.ms = end.saturating_sub(start.unwrap_or(end));
    s
}

impl Sum {
    /// "40 steps, 3 min, 2 files". While the agent works, it has no time: a clock would draw the
    /// window each second.
    pub fn line(&self, live: bool) -> String {
        let mut parts = vec![count(self.steps, "step")];
        if !live && self.ms >= 1000 {
            parts.push(time(self.ms));
        }
        if !self.files.is_empty() {
            parts.push(count(self.files.len(), "file"));
        }
        if !self.failed.is_empty() {
            parts.push(format!("{} failed", self.failed.len()));
        }
        parts.join(", ")
    }
}

pub fn count(n: usize, what: &str) -> String {
    match n {
        1 => format!("1 {what}"),
        n => format!("{n} {what}s"),
    }
}

/// `14 s`, `3 min`, `2 h 5 min`.
pub fn time(ms: u64) -> String {
    match ms / 1000 {
        0 => format!("{ms} ms"),
        s @ 1..=59 => format!("{s} s"),
        s @ 60..=3599 => format!("{} min", (s + 30) / 60),
        s => format!("{} h {} min", s / 3600, s % 3600 / 60),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn entry(seq: i64, item: Value) -> ThreadEntry {
        serde_json::from_value(json!({"seq": seq, "turn": 1, "by": null,
            "at": format!("2026-12-28T10:00:{:02}Z", seq % 60), "item": item}))
        .unwrap()
    }

    fn step(seq: i64, status: &str) -> ThreadEntry {
        entry(
            seq,
            json!({"kind": "step", "step": "edit", "title": "Edit: a.rs", "status": status,
                "ms": 2000, "files": [format!("f{}", seq % 2)]}),
        )
    }

    fn said(seq: i64) -> ThreadEntry {
        entry(seq, json!({"kind": "reply", "text": "Hi"}))
    }

    fn items(all: impl IntoIterator<Item = ThreadEntry>) -> Items {
        let mut i = Items::default();
        all.into_iter().for_each(|e| i.put(e));
        i
    }

    fn kinds(rows: &[Row]) -> Vec<(Kind, i64, i64)> {
        rows.iter().map(|r| (r.kind, r.first, r.last)).collect()
    }

    const CLOSED: Kind = Kind::Work {
        live: false,
        open: false,
    };

    #[test]
    fn steps_in_a_row_fold_and_an_open_block_has_a_row_for_each() {
        let i = items([
            said(1),
            step(2, "done"),
            step(3, "failed"),
            said(4),
            step(5, "running"),
        ]);
        let live = Kind::Work {
            live: true,
            open: false,
        };
        assert_eq!(
            kinds(&rows(&i, &HashSet::new(), true, false)),
            [
                (Kind::Item, 1, 1),
                (CLOSED, 2, 3),
                (Kind::Item, 4, 4),
                (live, 5, 5)
            ]
        );
        let open = kinds(&rows(&i, &HashSet::from([2]), false, true));
        assert_eq!(open[2..4], [(Kind::Step, 2, 2), (Kind::Step, 3, 3)]);
        assert_eq!(open.last().unwrap().0, Kind::Live);
    }

    #[test]
    fn a_question_that_waits_stays_out_of_the_block_and_folds_after_a_yes() {
        let ask = |state: &str| {
            entry(
                3,
                json!({"kind": "permission", "permission": {"id": "p", "product": "a",
                    "thread": "t", "agent": "pm", "agent_name": "PM", "at": "", "kind": "command",
                    "title": "Run a command", "detail": "ls", "state": state}}),
            )
        };
        let mut i = items([step(2, "done"), ask("waiting")]);
        let none = HashSet::new();
        assert_eq!(rows(&i, &none, true, false).len(), 2);
        i.put(ask("denied"));
        assert_eq!(rows(&i, &none, true, false).len(), 2, "a no stays in view");
        i.put(ask("allowed"));
        assert_eq!(kinds(&rows(&i, &none, false, false)), [(CLOSED, 2, 3)]);
    }

    #[test]
    fn only_the_rows_that_changed_are_drawn_again() {
        let none = HashSet::new();
        let mut i = items([said(1), step(2, "running"), said(3)]);
        let a = rows(&i, &none, false, false);
        assert_eq!(change(&a, &a), None);
        i.put(step(2, "running"));
        assert_eq!(change(&a, &rows(&i, &none, false, false)), None);
        i.put(step(2, "done"));
        let b = rows(&i, &none, false, false);
        assert_eq!(change(&a, &b), Some((1..2, 1)));
        i.put(said(4));
        let c = rows(&i, &none, false, false);
        assert_eq!(change(&b, &c), Some((3..3, 1)));
        // Older items come before the first one.
        i.put(said(-1));
        i.put(said(0));
        assert_eq!(
            change(&c, &rows(&i, &none, false, false)),
            Some((0..0, 2)),
            "the rows in view stay"
        );
    }

    #[test]
    fn a_block_says_its_steps_its_time_and_its_files() {
        let i = items((1..=40).map(|n| step(n, if n == 7 { "failed" } else { "done" })));
        let s = sum(i.iter());
        assert_eq!(s.line(false), "40 steps, 41 s, 2 files, 1 failed");
        assert_eq!(s.line(true), "40 steps, 2 files, 1 failed");
        assert_eq!(s.failed, [7]);
        let one = items([entry(1, json!({"kind": "tool", "line": "Read: a.md"}))]);
        assert_eq!(sum(one.iter()).line(false), "1 step");
        assert_eq!(time(180_000), "3 min");
        assert_eq!(time(7_500_000), "2 h 5 min");
    }
}
