//! The activity record of a project: what happened, newest first, with a filter by type and by
//! agent, and the checks and pull requests of GitHub (`activity/github.rs`). Each entry opens
//! what it names. A new entry comes in above, and what the owner reads stays where it is.
//!
//! The texts come from commits, tickets and GitHub. They are only shown.

mod github;
mod run;

use agentsi_proto::activity_api::{
    ActivityEntry, ActivityList, ActivityListParams, ActivityListResult, ActivityRef, ActivityType,
    ActorKind, PAGE, PAGE_MAX,
};
use agentsi_ui::kit::{Button, Choice, Gap, Header, Icon, Row, Select, Text, Work, layout};
use gpui_kit::*;

use super::detail::{self, Fetch};
use super::git::{GitAt, press};
use super::minutes::cursor_after;
use super::parts::first_screen_ready;
use crate::format;
use crate::model::{ActivityNotice, CoreState};
use crate::nav::{Nav, ScreenRequest, Terminals};
use crate::shell::PaneRef;

/// The rows after the last one in view that start the read of the next page.
const AHEAD: usize = 15;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Record,
    GitHub,
}

pub struct ActivityScreen {
    product: String,
    core: Entity<CoreState>,
    view: View,
    kind: Option<ActivityType>,
    agent: Option<String>,
    /// The agents of the record, for the filter.
    agents: Vec<String>,
    /// Newest first.
    data: Fetch<Vec<ActivityEntry>>,
    next: Option<String>,
    more: bool,
    /// Why the next page did not come.
    more_failed: Option<String>,
    /// Counts the filters. An answer for an earlier one is dropped.
    asked: u64,
    list: ListState,
    /// The entry of the keyboard.
    cursor: Option<i64>,
    /// The new entries above what the owner reads.
    above: usize,
    /// The first entry was in view at the last draw.
    at_top: bool,
    note: Option<String>,
    /// The result of a trigger that the owner opened, in place of the list.
    run: Option<run::Opened>,
    github: github::GitHub,
    focus: FocusHandle,
    _events: Subscription,
}

fn word(kind: ActivityType) -> &'static str {
    match kind {
        ActivityType::Commit => "Commit",
        ActivityType::Branch => "Branch",
        ActivityType::Agent => "Agent",
        ActivityType::Ticket => "Ticket",
        ActivityType::Story => "Story",
        ActivityType::Meeting => "Meeting",
        ActivityType::Decision => "Decision",
        ActivityType::Ci => "Checks",
        ActivityType::Pr => "Pull request",
    }
}

fn filter_word(kind: ActivityType) -> &'static str {
    match kind {
        ActivityType::Commit => "Commits",
        ActivityType::Branch => "Branches",
        ActivityType::Agent => "Agents",
        ActivityType::Ticket => "Tickets",
        ActivityType::Story => "Stories",
        ActivityType::Meeting => "Meetings",
        ActivityType::Decision => "Decisions",
        ActivityType::Ci => "Checks",
        ActivityType::Pr => "Pull requests",
    }
}

/// The mark of a state that has one, else the icon of the type.
fn mark(e: &ActivityEntry) -> Result<Work, Icon> {
    Err(match (e.kind, e.state.as_deref()) {
        (ActivityType::Agent, Some("blocked")) | (ActivityType::Decision, Some("pending")) => {
            return Ok(Work::NeedsYou);
        }
        (ActivityType::Agent | ActivityType::Story, Some("error" | "failed")) => {
            return Ok(Work::Failed);
        }
        (ActivityType::Agent, Some("done")) => return Ok(Work::Done),
        (ActivityType::Ci, Some("pending")) => return Ok(Work::Running),
        (ActivityType::Ci, Some("passed")) => return Ok(Work::Done),
        (ActivityType::Ci, Some("failed")) => return Ok(Work::Failed),
        (ActivityType::Commit, _) => Icon::Check,
        (ActivityType::Branch, _) => Icon::Branch,
        (ActivityType::Agent, _) => Icon::Agent,
        (ActivityType::Ticket, _) => Icon::Ticket,
        (ActivityType::Story, _) => Icon::Book,
        (ActivityType::Meeting, _) => Icon::Message,
        (ActivityType::Decision, _) => Icon::Check,
        (ActivityType::Ci, _) => Icon::Info,
        (ActivityType::Pr, _) => Icon::Merge,
    })
}

/// A state of the core in the words of the screen.
fn state_word(kind: ActivityType, state: &str) -> String {
    match state {
        "blocked" => "needs you".into(),
        "pending" if kind == ActivityType::Decision => "needs you".into(),
        "error" => "failed".into(),
        "pending" => "running".into(),
        "valid" => "sources checked".into(),
        "invalid" => "sources not right".into(),
        other => other.replace('_', " "),
    }
}

/// The second line of an entry: its type, its state and who did it.
fn about(e: &ActivityEntry) -> String {
    let mut parts = vec![word(e.kind).to_string()];
    parts.extend(e.state.as_deref().map(|s| state_word(e.kind, s)));
    parts.extend(e.actor.as_ref().map(|a| a.name.clone()));
    parts.join(" · ")
}

/// Where an entry is in the record.
fn place(e: &ActivityEntry) -> (&str, i64) {
    (&e.at, e.id)
}

/// `new` is the newest page and `more` says that older ones exist. The entries of `old` that are
/// older than the page stay, when nothing is missing between the two. True: `old` stays.
fn joined(
    new: Vec<ActivityEntry>,
    old: &[ActivityEntry],
    more: bool,
) -> (Vec<ActivityEntry>, bool) {
    let Some(last) = new.last().filter(|_| more) else {
        return (new, false);
    };
    let meets = old.first().is_some_and(|first| place(first) >= place(last));
    if !meets {
        return (new, false);
    }
    let older: Vec<_> = old
        .iter()
        .filter(|e| place(e) < place(last) && new.iter().all(|n| n.id != e.id))
        .cloned()
        .collect();
    (new.into_iter().chain(older).collect(), true)
}

/// The page of a web address that is safe to open: one of GitHub or another site over TLS.
fn web(url: &str) -> Option<&str> {
    (url.starts_with("https://") && !url.chars().any(|c| c.is_whitespace() || c.is_control()))
        .then_some(url)
}

impl ActivityScreen {
    pub fn new(product: String, core: Entity<CoreState>, cx: &mut Context<Self>) -> Self {
        let events = cx.subscribe(&core, |this, _, n: &ActivityNotice, cx| {
            this.heard(n.0.clone(), cx)
        });
        let list = ListState::new(0, ListAlignment::Top, Default::default());
        let me = cx.weak_entity();
        list.set_scroll_handler(move |e, _, cx| {
            let end = e.visible_range.end;
            let _ = me.update(cx, |this, cx| this.scrolled(end, cx));
        });
        let mut screen = ActivityScreen {
            product,
            core,
            view: View::Record,
            kind: None,
            agent: None,
            agents: Vec::new(),
            data: Fetch::default(),
            next: None,
            more: false,
            more_failed: None,
            asked: 0,
            list,
            cursor: None,
            above: 0,
            at_top: true,
            note: None,
            run: None,
            github: github::GitHub::default(),
            focus: cx.focus_handle().tab_stop(true),
            _events: events,
        };
        screen.reload(cx);
        screen
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    fn entries(&self) -> &[ActivityEntry] {
        self.data.value().map_or(&[], Vec::as_slice)
    }

    fn params(&self, before: Option<String>) -> ActivityListParams {
        ActivityListParams {
            product: self.product.clone(),
            types: self.kind.into_iter().collect(),
            agent: self.agent.clone(),
            before,
            limit: Some(PAGE),
        }
    }

    /// Reads the newest page again. What the list has more stays, and so does its place.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let asked = self.asked;
        let call = self
            .core
            .read(cx)
            .link
            .call::<ActivityList>(&self.params(None));
        cx.spawn(async move |this, cx| {
            let result = call.await.map_err(|e| e.said());
            let _ = this.update(cx, |this, cx| {
                if this.asked == asked {
                    this.loaded(result, cx);
                }
            });
        })
        .detach();
        if self.view == View::GitHub {
            self.read_github(cx);
        }
    }

    pub fn loaded(&mut self, result: Result<ActivityListResult, String>, cx: &mut Context<Self>) {
        match result {
            Ok(page) => {
                self.agents = page.agents;
                let (all, kept) = joined(page.entries, self.entries(), page.next.is_some());
                if !kept {
                    self.next = page.next;
                    // A page that loads now belongs to the list of before.
                    self.asked += 1;
                    self.more = false;
                }
                self.set_entries(all);
            }
            Err(e) => self.data.settle(Err(e)),
        }
        first_screen_ready();
        cx.notify();
    }

    /// Puts `all` in the list. The entry at the top of the view stays at its place.
    fn set_entries(&mut self, all: Vec<ActivityEntry>) {
        let top = self.list.logical_scroll_top();
        let first = self.entries().get(top.item_ix).map(|e| e.id);
        let newest = self.entries().first().map(|e| e.id);
        let new = newest
            .and_then(|id| all.iter().position(|e| e.id == id))
            .unwrap_or(0);
        // The ring stays on the entry where it is, also when the owner did not move it yet.
        self.cursor = self.cursor.or(newest);
        let at = first.and_then(|id| all.iter().position(|e| e.id == id));
        self.list
            .reset(all.len() + usize::from(self.next.is_some()));
        if let Some(at) = at.filter(|at| *at > 0) {
            self.list.scroll_to(ListOffset {
                item_ix: at,
                offset_in_item: top.offset_in_item,
            });
            self.above += new;
            self.at_top = false;
        }
        self.data.settle(Ok(all));
    }

    fn fits(&self, e: &ActivityEntry) -> bool {
        let by = |name: &String| {
            let agent = e.actor.as_ref().filter(|a| a.kind == ActorKind::Agent);
            agent.is_some_and(|a| a.name == *name)
        };
        self.kind.is_none_or(|k| k == e.kind) && self.agent.as_ref().is_none_or(by)
    }

    /// A new entry, or a change of one.
    pub fn heard(&mut self, e: ActivityEntry, cx: &mut Context<Self>) {
        if e.product != self.product {
            return;
        }
        self.github.heard(&e);
        if let Some(a) = e.actor.as_ref().filter(|a| a.kind == ActorKind::Agent)
            && !self.agents.contains(&a.name)
        {
            self.agents.push(a.name.clone());
            self.agents.sort();
        }
        if self.data.value().is_some() && self.fits(&e) {
            let mut all = self.entries().to_vec();
            match all.iter().position(|x| x.id == e.id) {
                // It keeps its place until the next read, so nothing moves under the eye.
                Some(at) => {
                    all[at] = e;
                    self.list.remeasure_items(at..at + 1);
                    self.data.settle(Ok(all));
                }
                None => {
                    let at = all.iter().position(|x| place(x) < place(&e));
                    let old = at.is_none() && self.next.is_some();
                    if !old {
                        all.insert(at.unwrap_or(all.len()), e);
                        self.set_entries(all);
                    }
                }
            }
        }
        cx.notify();
    }

    fn filter(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Self)) {
        change(self);
        self.asked += 1;
        self.data = Fetch::default();
        self.next = None;
        self.more = false;
        self.more_failed = None;
        self.cursor = None;
        self.above = 0;
        self.at_top = true;
        self.list.reset(0);
        self.reload(cx);
        cx.notify();
    }

    fn scrolled(&mut self, end: usize, cx: &mut Context<Self>) {
        if end + AHEAD >= self.entries().len() && self.more_failed.is_none() {
            self.read_more(cx);
        }
    }

    fn read_more(&mut self, cx: &mut Context<Self>) {
        let Some(next) = self.next.clone().filter(|_| !self.more) else {
            return;
        };
        self.more = true;
        self.more_failed = None;
        let asked = self.asked;
        let call = self
            .core
            .read(cx)
            .link
            .call::<ActivityList>(&self.params(Some(next)));
        cx.spawn(async move |this, cx| {
            let result = call.await.map_err(|e| e.said());
            let _ = this.update(cx, |this, cx| {
                if this.asked == asked {
                    this.added(result, cx);
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn added(&mut self, result: Result<ActivityListResult, String>, cx: &mut Context<Self>) {
        self.more = false;
        match result {
            Ok(page) => {
                let mut all = self.entries().to_vec();
                let before = all.len();
                for e in page.entries {
                    if all.iter().all(|x| x.id != e.id) {
                        all.push(e);
                    }
                }
                let had = usize::from(self.next.is_some());
                self.next = page.next;
                let count = all.len() - before + usize::from(self.next.is_some());
                self.list.splice(before..before + had, count);
                self.data.settle(Ok(all));
            }
            Err(e) => self.more_failed = Some(e),
        }
        cx.notify();
    }

    fn show_newest(&mut self, cx: &mut Context<Self>) {
        self.list.scroll_to(ListOffset::default());
        self.above = 0;
        self.at_top = true;
        self.cursor = self.entries().first().map(|e| e.id);
        cx.notify();
    }

    /// Opens what the entry names.
    fn open(&mut self, e: &ActivityEntry, cx: &mut Context<Self>) {
        self.note = None;
        self.cursor = Some(e.id);
        let p = &self.product;
        match &e.open {
            ActivityRef::Commit { repo, sha } => Nav::open(
                cx,
                ScreenRequest::git_at(
                    p,
                    &GitAt::Commit {
                        repo: repo.clone(),
                        sha: sha.clone(),
                    },
                ),
            ),
            ActivityRef::Branch { repo, name } => {
                let folders = self.core.read(cx).folders.get(p);
                let other = folders.is_some_and(|f| f.len() > 1 && f[0].path != *repo);
                if other {
                    let repo = format::short_home(repo);
                    self.note = Some(format!(
                        "The branch {name} is in {repo}. Git shows the first folder of the project."
                    ));
                } else {
                    Nav::open(cx, ScreenRequest::git_at(p, &GitAt::Branch(name.clone())))
                }
            }
            ActivityRef::Terminal { id } => {
                if self.core.read(cx).terminals.contains_key(id) {
                    Terminals::focus(cx, PaneRef { id: id.clone() });
                } else {
                    self.note = Some("This terminal is closed.".into());
                }
            }
            ActivityRef::Chat { thread: Some(id) } => {
                if self.core.read(cx).chats.get(id).is_some() {
                    Nav::open(cx, ScreenRequest::chat(p, id));
                } else {
                    self.note = Some("This chat was deleted.".into());
                }
            }
            ActivityRef::Chat { thread: None } => Nav::open(cx, ScreenRequest::desk(p)),
            ActivityRef::Ticket { id } => Nav::open(cx, ScreenRequest::ticket(p, id)),
            ActivityRef::Story { id } => Nav::open(cx, ScreenRequest::story(p, id)),
            ActivityRef::Meeting { minutes, .. } => {
                Nav::open(cx, ScreenRequest::minute(p, minutes))
            }
            // The minutes show the decision with its reason and its sources.
            ActivityRef::Decision {
                minutes: Some(minutes),
                ..
            } => Nav::open(cx, ScreenRequest::minute(p, minutes)),
            // The desk shows the decisions of no meeting.
            ActivityRef::Decision { minutes: None, .. } => Nav::open(cx, ScreenRequest::desk(p)),
            ActivityRef::Run { id } => {
                self.open_run(*id, cx);
                return;
            }
            ActivityRef::Url { url } => match web(url) {
                Some(url) => cx.open_url(url),
                None => self.note = Some("The address of this entry is not a web page.".into()),
            },
        }
        cx.notify();
    }

    /// The place of the cursor in the list. The row "Show more" is the last one.
    fn cursor_at(&self) -> usize {
        let at = |id| self.entries().iter().position(|e| e.id == id);
        self.cursor.and_then(at).unwrap_or(0)
    }

    fn key_down(&mut self, e: &KeyDownEvent, window: &Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        // A button in the list has its own keys.
        if k.modifiers.modified() || !self.focus.is_focused(window) {
            return;
        }
        let at = self.cursor_at();
        if k.key == "enter" || k.key == "space" {
            if let Some(e) = self.entries().get(at).cloned() {
                self.open(&e, cx);
            }
        } else if let Some(to) = cursor_after(&k.key, at, self.entries().len()) {
            self.cursor = self.entries().get(to).map(|e| e.id);
            self.list.scroll_to_reveal_item(to);
            if to == 0 {
                self.above = 0;
            }
            self.scrolled(to, cx);
            cx.notify();
        } else {
            return;
        }
        cx.stop_propagation();
    }

    fn item(&self, i: usize, shows: bool, cx: &mut Context<Self>) -> AnyElement {
        let Some(e) = self.entries().get(i) else {
            return self.more_item(cx);
        };
        let row = Row::new(("activity", e.id as u64), e.text.clone())
            .detail(about(e))
            .note(format::when(&e.at))
            .cursor(shows && self.cursor_at() == i);
        let row = match mark(e) {
            Ok(work) => row.status(work),
            Err(icon) => row.icon(icon),
        };
        let entry = e.clone();
        let row = row.on_open(press(cx, move |this: &mut Self, window, cx| {
            window.focus(&this.focus, cx);
            this.open(&entry, cx)
        }));
        layout::edge()
            .debug_selector(move || format!("activity-{i}"))
            .child(row)
            .into_any_element()
    }

    fn more_item(&self, cx: &mut Context<Self>) -> AnyElement {
        let again = press(cx, |this: &mut Self, _, cx| this.read_more(cx));
        match &self.more_failed {
            Some(why) => layout::inset()
                .child(
                    agentsi_ui::kit::Notice::error(
                        "activity-more",
                        "The older entries did not load",
                        why.clone(),
                        again,
                    )
                    .inline(),
                )
                .into_any_element(),
            None => layout::edge()
                .child(
                    Row::new("activity-more", "Older entries")
                        .icon(Icon::More)
                        .loading(self.more)
                        .cursor(false)
                        .on_open(again),
                )
                .into_any_element(),
        }
    }

    fn filters(&self, cx: &mut Context<Self>) -> Div {
        let types = std::iter::once("All types").chain(ActivityType::ALL.map(filter_word));
        let chosen = self
            .kind
            .and_then(|k| ActivityType::ALL.iter().position(|t| *t == k));
        let me = cx.weak_entity();
        let by_type = Select::new(
            "activity-type",
            "Type",
            types,
            Some(chosen.map_or(0, |i| i + 1)),
        )
        .on_choose(move |i, _, cx| {
            let _ = me.update(cx, |this, cx| {
                let kind = i.checked_sub(1).map(|i| ActivityType::ALL[i]);
                this.filter(cx, |this| this.kind = kind)
            });
        });
        let mut names = self.agents.clone();
        if let Some(a) = self.agent.clone().filter(|a| !names.contains(a)) {
            names.push(a);
        }
        let chosen = self
            .agent
            .as_ref()
            .and_then(|a| names.iter().position(|n| n == a));
        let options: Vec<String> = std::iter::once("All agents".to_string())
            .chain(names.iter().cloned())
            .collect();
        let me = cx.weak_entity();
        let many = options.len() > 10;
        let by_agent = Select::new(
            "activity-agent",
            "Agent",
            options,
            Some(chosen.map_or(0, |i| i + 1)),
        )
        .on_choose(move |i, _, cx| {
            let agent = i.checked_sub(1).and_then(|i| names.get(i).cloned());
            let _ = me.update(cx, |this, cx| this.filter(cx, |this| this.agent = agent));
        });
        layout::line(Gap::Small).child(by_type).child(if many {
            by_agent.searchable()
        } else {
            by_agent
        })
    }

    /// Tells the screen when the newest entry comes into view or leaves it.
    fn watch_top(&self, view: Entity<Self>) -> impl IntoElement {
        let list = self.list.clone();
        canvas(
            |_, _, _| {},
            move |_, _, window, cx| {
                let top = list.logical_scroll_top();
                let at_top = top.item_ix == 0;
                if view.read(cx).at_top != at_top {
                    window.defer(cx, move |_, cx| {
                        view.update(cx, |this, cx| {
                            this.at_top = at_top;
                            if at_top {
                                this.above = 0;
                            }
                            cx.notify();
                        })
                    });
                }
            },
        )
        .absolute()
        .size_full()
    }

    fn record(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let filters = self.filters(cx);
        let again = || press(cx, |this: &mut Self, _, cx| this.reload(cx));
        let part = layout::rest().child(layout::panel(Gap::Small).flex_none().child(filters));
        let Some(entries) = self.data.value() else {
            let notice = detail::not_loaded(&self.data, "the activity", again());
            return part.child(layout::rest().track_focus(&self.focus).child(notice));
        };
        let stale = detail::stale(&self.data, &self.core, cx, again());
        let part = part.children(stale.map(|s| layout::panel(Gap::Small).flex_none().child(s)));
        if entries.is_empty() {
            let empty = if self.kind.is_some() || self.agent.is_some() {
                let all = press(cx, |this: &mut Self, _, cx| {
                    this.filter(cx, |this| (this.kind, this.agent) = (None, None))
                });
                detail::empty(
                    "Nothing in the record fits.",
                    Button::secondary("activity-all", "Show all").on_press(all),
                )
            } else {
                let product = self.product.clone();
                detail::empty(
                    "Commits, tickets, meetings and the work of the agents show here.",
                    Button::secondary("activity-chat", "Open the chat")
                        .on_press(move |_, cx| Nav::open(cx, ScreenRequest::desk(&product))),
                )
            };
            return part.child(layout::rest().track_focus(&self.focus).child(empty));
        }
        let shows = self.focus.is_focused(window) && window.last_input_was_keyboard();
        let new = (self.above > 0 && !self.at_top).then(|| {
            let s = if self.above == 1 { "entry" } else { "entries" };
            layout::panel(Gap::Small)
                .flex_none()
                .debug_selector(|| "activity-new".into())
                .child(
                    layout::line(Gap::Small).child(
                        Button::secondary("activity-new", format!("{} new {s}", self.above))
                            .small()
                            .on_press(press(cx, |this: &mut Self, _, cx| this.show_newest(cx))),
                    ),
                )
        });
        let list = list(
            self.list.clone(),
            cx.processor(move |this, i: usize, _, cx| this.item(i, shows, cx)),
        )
        .size_full();
        part.children(new).child(
            layout::fill()
                .id("activity-list")
                .role(Role::ListBox)
                .aria_label("Activity")
                .track_focus(&self.focus)
                .on_key_down(
                    cx.listener(|this, e: &KeyDownEvent, window, cx| this.key_down(e, window, cx)),
                )
                .child(list)
                .child(self.watch_top(cx.entity())),
        )
    }
}

impl Render for ActivityScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let me = cx.weak_entity();
        let views = Choice::one_of(
            "activity-view",
            "Show",
            ["Record", "GitHub"],
            usize::from(self.view == View::GitHub),
            move |i, _, cx| {
                let _ = me.update(cx, |this, cx| {
                    this.set_view(if i == 0 { View::Record } else { View::GitHub }, cx)
                });
            },
        );
        let body = match self.view {
            View::Record if self.run.is_some() => self.run_view(cx),
            View::Record => self.record(window, cx),
            View::GitHub => self.github_view(cx),
        };
        detail::frame()
            .child(Header::new("Activity"))
            .child(layout::panel(Gap::Small).flex_none().child(views))
            .children(self.note.clone().map(|n| {
                layout::panel(Gap::Small)
                    .flex_none()
                    .child(Text::ui(n).quiet())
            }))
            .child(body)
    }
}

/// The most entries of one read, for the pull requests.
const ALL: u32 = PAGE_MAX;

#[cfg(test)]
mod tests;
