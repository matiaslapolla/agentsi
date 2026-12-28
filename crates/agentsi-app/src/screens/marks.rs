//! The marks of priorities, as they are before unit M1 removes them. M1 deletes this file and
//! its call sites. It uses the old components, so that nothing here changes its look.

use agentsi_proto::desk_api::{MarkCounts, MinutesDetail, PriorityInfo};
use agentsi_proto::marks_api::{Mark, MarkEntry, MarkSet, MarkSetParams};
use agentsi_ui::components::{Button, neutral_tag, status_tag};
use agentsi_ui::tokens::{Status, line, radius, space};
use gpui_kit::component::tag::Tag;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::minute::{MinuteScreen, Tab};
use super::minutes::cursor_after;
use super::parts::write_through;

/// The tag of the mark of a priority.
pub fn mark_tag(mark: Option<&str>) -> Tag {
    match mark {
        Some("accepted") => status_tag("accepted", Status::Ok),
        Some("changed") => status_tag("changed", Status::Info),
        Some("rejected") => status_tag("rejected", Status::Danger),
        Some(other) => neutral_tag(other.to_string()),
        None => neutral_tag("unmarked"),
    }
}

/// `3/5 marked`, or `None` for minutes with no priorities.
pub fn marked_count(m: &MarkCounts) -> Option<String> {
    let marked = m.accepted + m.changed + m.rejected;
    let total = marked + m.unmarked;
    (total > 0).then(|| format!("{marked}/{total} marked"))
}

/// The figure of the header of one minutes.
pub fn figure(m: &MinutesDetail) -> (&'static str, String) {
    let marked = m.priorities.iter().filter(|p| p.mark.is_some()).count();
    (
        "Priorities marked",
        format!("{marked}/{}", m.priorities.len()),
    )
}

/// The frame of one priority. The line at its side shows the cursor of the mark keys.
pub fn frame(selected: bool) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(space(2))
        .w_full()
        .min_w_0()
        .p(space(3))
        .rounded(radius::md())
        .border_l_2()
        .border_color(if selected {
            line::focus()
        } else {
            line::border()
        })
}

fn mark_of(text: &str) -> Option<Mark> {
    match text {
        "accepted" => Some(Mark::Accepted),
        "changed" => Some(Mark::Changed),
        "rejected" => Some(Mark::Rejected),
        _ => None,
    }
}

/// Accept, Change, Reject and New of one priority. A press moves the cursor to it.
pub fn buttons(
    p: &PriorityInfo,
    pos: usize,
    busy: bool,
    cx: &mut Context<MinuteScreen>,
) -> impl IntoElement + use<> {
    let (idx, is_new) = (p.idx, p.is_new);
    let marked = p.mark.as_deref().and_then(mark_of);
    // The current mark has the filled look. The others stay quiet.
    let button = |id: &'static str, label: &'static str, mark: Mark| {
        let b = Button::new((id, idx as usize))
            .small()
            .label(label)
            .disabled(busy);
        let b = if marked == Some(mark) {
            b.secondary()
        } else {
            b.ghost()
        };
        b.on_click(cx.listener(move |this, _, _, cx| {
            this.selected = pos;
            this.touch(cx);
            this.set_mark(idx, mark, is_new, cx);
        }))
    };
    let accept = button("priority-accept", "Accept", Mark::Accepted);
    let change = button("priority-change", "Change", Mark::Changed);
    let reject = button("priority-reject", "Reject", Mark::Rejected);
    let flag = Button::new(("priority-new", idx as usize))
        .small()
        .label("New")
        .disabled(busy || marked.is_none())
        .map(|b| if is_new { b.secondary() } else { b.ghost() })
        .on_click(cx.listener(move |this, _, _, cx| {
            this.selected = pos;
            this.touch(cx);
            if let Some(mark) = marked {
                this.set_mark(idx, mark, !is_new, cx);
            }
        }));
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(space(2))
        .child(accept)
        .child(change)
        .child(reject)
        .child(flag)
}

impl MinuteScreen {
    /// The priority under the cursor, when the Priorities tab is open.
    fn target(&mut self, cx: &mut Context<Self>) -> Option<PriorityInfo> {
        if self.tab != Tab::Priorities {
            self.fail("Open the Priorities tab to mark a priority.", cx);
            return None;
        }
        let found = self.detail().and_then(|m| m.priorities.get(self.selected));
        match found {
            Some(p) => Some(p.clone()),
            None => {
                self.fail("This minutes has no priority to mark.", cx);
                None
            }
        }
    }

    fn set_mark(&mut self, idx: u32, mark: Mark, is_new: bool, cx: &mut Context<Self>) {
        // The call sends its request when it is made, so the check comes before it.
        if self.busy {
            return;
        }
        let call = self.core.read(cx).link.call::<MarkSet>(&MarkSetParams {
            entries: vec![MarkEntry {
                minutes_id: self.id.clone(),
                idx,
                mark,
                is_new,
            }],
            // The owner may change a mark, as `agentsi mark <id> <idx> <mark>` does.
            unmarked_only: false,
        });
        let done = format!(
            "Priority {} marked {}{}.",
            idx + 1,
            mark.as_str(),
            if is_new { " (new)" } else { "" }
        );
        write_through(self, call, done, cx);
    }

    /// Marks the priority under the cursor. It keeps the "new" flag that the priority has.
    pub fn mark_selected(&mut self, mark: Mark, cx: &mut Context<Self>) {
        self.touch(cx);
        if let Some(p) = self.target(cx) {
            self.set_mark(p.idx, mark, p.is_new, cx);
        }
    }

    /// Flips the "new" flag of the priority under the cursor. The priority needs a mark.
    pub fn toggle_new_selected(&mut self, cx: &mut Context<Self>) {
        self.touch(cx);
        let Some(p) = self.target(cx) else { return };
        match p.mark.as_deref().and_then(mark_of) {
            Some(mark) => self.set_mark(p.idx, mark, !p.is_new, cx),
            None => self.fail("Mark the priority first. Then flag it as new.", cx),
        }
    }

    pub(super) fn mark_keys(&mut self, e: &KeyDownEvent, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        if k.modifiers.modified() || self.tab != Tab::Priorities {
            return;
        }
        let len = self.detail().map_or(0, |m| m.priorities.len());
        self.touch(cx);
        if let Some(to) = cursor_after(&k.key, self.selected, len) {
            self.selected = to;
        } else {
            match k.key.as_str() {
                "a" => self.mark_selected(Mark::Accepted, cx),
                "c" => self.mark_selected(Mark::Changed, cx),
                "r" => self.mark_selected(Mark::Rejected, cx),
                "n" => self.toggle_new_selected(cx),
                _ => return,
            }
        }
        cx.stop_propagation();
        cx.notify();
    }
}
