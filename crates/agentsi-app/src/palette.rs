//! Search: one field that finds the projects, the chats, the terminals, the meetings, the stories,
//! the tickets, the files of the active project and the commands, with no prefix. Spec:
//! `docs/specs/redesign-u3-project.md`.
//!
//! The app knows the projects, the titles of the chats, the terminals and the commands, so those
//! show with each key. The core looks for the rest after a pause in the typing: one call for each
//! group (`palette/remote.rs`), so a slow one holds up no other. The groups keep their order.
//!
//! An entry that asks a question opens a [`PaletteStep`]: the question of `Shell::ask`. Escape in
//! the question opens the search again at that query.

mod recent;
mod remote;
mod sources;
#[cfg(test)]
pub(crate) mod tests;

pub use recent::{Closed, ClosedTerminal, Opened, Recent};
pub use sources::items;

use std::collections::BTreeSet;

use agentsi_ui::kit::{self, Line};
use agentsi_ui::tokens::{control, space, surface};
use gpui_kit::component::IconName;
use gpui_kit::component::input::InputEvent;
use gpui_kit::*;

use crate::model::ProductRef;
use crate::needs::Go;
use crate::shell::Shell;

/// The results of a group before "Show all".
const SHOWN: usize = 5;

/// A group of results, in the order of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// What the owner opened last, with no query.
    Recent,
    Projects,
    Chats,
    Terminals,
    Meetings,
    Stories,
    Tickets,
    Files,
    Commands,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Recent => "Recent",
            Kind::Projects => "Projects",
            Kind::Chats => "Chats",
            Kind::Terminals => "Terminals",
            Kind::Meetings => "Meetings",
            Kind::Stories => "Stories",
            Kind::Tickets => "Tickets",
            Kind::Files => "Files",
            Kind::Commands => "Commands",
        }
    }
}

/// The words of a query, in lowercase.
fn words(query: &str) -> Vec<String> {
    query
        .to_lowercase()
        .split_whitespace()
        .map(String::from)
        .collect()
}

/// True when each word of `query` is in the label or in a keyword, with no regard to case. An
/// empty query matches each item.
pub fn matches<S: AsRef<str>>(label: &str, keywords: &[S], query: &str) -> bool {
    let label = label.to_lowercase();
    words(query).iter().all(|w| {
        label.contains(w.as_str())
            || keywords
                .iter()
                .any(|k| k.as_ref().to_lowercase().contains(w.as_str()))
    })
}

/// What an item does.
#[derive(Debug)]
pub enum Run {
    Action(Box<dyn Action>),
    Product(ProductRef),
    /// An archived product.
    Restore(ProductRef),
    Go(Go),
    File(ProductRef, String),
    Recent(Opened),
}

impl Clone for Run {
    fn clone(&self) -> Run {
        match self {
            Run::Action(a) => Run::Action(a.boxed_clone()),
            Run::Product(p) => Run::Product(p.clone()),
            Run::Restore(p) => Run::Restore(p.clone()),
            Run::Go(go) => Run::Go(go.clone()),
            Run::File(p, path) => Run::File(p.clone(), path.clone()),
            Run::Recent(t) => Run::Recent(t.clone()),
        }
    }
}

/// The icon of a thing, or the one that a command names.
#[derive(Clone)]
pub enum Mark {
    Kit(kit::Icon),
    Command(IconName),
}

pub struct PaletteItem {
    /// It names the thing between two searches.
    pub id: SharedString,
    pub kind: Kind,
    pub label: SharedString,
    /// The words around what was found.
    pub detail: Option<SharedString>,
    /// Its project, or its state.
    pub note: SharedString,
    pub keys: Option<SharedString>,
    pub icon: Mark,
    pub run: Run,
}

/// The open search.
pub struct Palette {
    line: Line,
    query: String,
    remote: remote::Remote,
    /// The groups that show all their results.
    pub(crate) whole: BTreeSet<Kind>,
    _typed: Subscription,
}

impl Palette {
    fn new(query: &str, window: &mut Window, cx: &mut Context<Shell>) -> Palette {
        let line = kit::line(
            "Search chats, meetings, tickets, files and commands",
            window,
            cx,
        );
        line.update(cx, |l, cx| l.set_value(query.to_string(), window, cx));
        let focus = line.focus_handle(cx);
        window.focus(&focus, cx);
        let typed = cx.subscribe(&line, |this, line, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change) {
                let query = line.read(cx).value().to_string();
                this.palette_query(&query, cx);
            }
        });
        Palette {
            line,
            query: query.to_string(),
            remote: remote::Remote::default(),
            whole: BTreeSet::new(),
            _typed: typed,
        }
    }

    pub fn query(&self) -> &str {
        &self.query
    }
}

/// The second step of the search: an entry asked a question. Escape in the question opens the
/// search again at `query`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaletteStep {
    pub query: String,
}

impl Shell {
    /// Opens the search at `query`, in place of an open one.
    pub(crate) fn open_palette(
        &mut self,
        query: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.palette = Some(Palette::new(query, window, cx));
        self.search_core(cx);
        cx.notify();
    }

    /// The owner typed.
    fn palette_query(&mut self, query: &str, cx: &mut Context<Self>) {
        let Some(p) = self.palette.as_mut().filter(|p| p.query != query) else {
            return;
        };
        p.query = query.to_string();
        p.whole.clear();
        self.search_core(cx);
        cx.notify();
    }

    /// Runs what the owner chose. The search is closed, and the focus is in the centre.
    fn palette_run(
        &mut self,
        run: Run,
        query: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match run {
            Run::Action(a) => window.dispatch_action(a, cx),
            Run::Product(p) => self.select_product(&p, window, cx),
            Run::Restore(p) => self.restore_product(p, cx),
            Run::Go(go) => self.go(go, window, cx),
            Run::File(p, path) => self.open_file(p, path, window, cx),
            Run::Recent(t) => self.open_recent(t, window, cx),
        }
        // The action runs after this, and it can ask a question.
        let me = cx.weak_entity();
        window.defer(cx, move |_, cx| {
            let _ = me.update(cx, |this, _| {
                if let Some(asking) = this.asking.as_mut() {
                    asking.step.get_or_insert(PaletteStep { query });
                }
            });
        });
    }

    /// Puts `target` first in the recent targets, and saves the layout.
    pub(crate) fn opened(&mut self, target: Opened, cx: &mut Context<Self>) {
        if self.recent.push(target) {
            self.schedule_save(cx);
        }
    }

    /// Opens a recent target again.
    fn open_recent(&mut self, target: Opened, window: &mut Window, cx: &mut Context<Self>) {
        match target {
            Opened::File(product, path) => self.open_file(product, path, window, cx),
            Opened::Screen(spec) => self.show_screen(spec, window, cx),
        }
    }

    pub(crate) fn palette_view(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let palette = self.palette.as_ref()?;
        let mut found: Vec<kit::Found> = Vec::new();
        let items = items(&palette.query, self, cx);
        let typed = !palette.query.trim().is_empty();
        for group in items.chunk_by(|a, b| a.kind == b.kind) {
            let kind = group[0].kind;
            let whole = !typed || palette.whole.contains(&kind) || group.len() <= SHOWN;
            let shown = if whole { group.len() } else { SHOWN };
            for item in &group[..shown] {
                let (me, run) = (cx.weak_entity(), item.run.clone());
                let query = palette.query.clone();
                let mut row =
                    kit::Found::new(item.label.clone(), item.note.clone(), move |window, cx| {
                        let (run, query) = (run.clone(), query.clone());
                        let _ = me.update(cx, |this, cx| this.palette_run(run, query, window, cx));
                    })
                    .id(item.id.clone())
                    .group(kind.name());
                row = match item.icon.clone() {
                    Mark::Kit(icon) => row.icon(icon),
                    Mark::Command(icon) => row.icon_name(icon),
                };
                if let Some(detail) = item.detail.clone() {
                    row = row.detail(detail);
                }
                if let Some(keys) = item.keys.clone() {
                    row = row.keys(keys);
                }
                found.push(row);
            }
            if !whole {
                let me = cx.weak_entity();
                let text = format!("Show {} more", group.len() - SHOWN);
                found.push(
                    kit::Found::new(text, "", move |_, cx| {
                        let _ = me.update(cx, |this, cx| {
                            if let Some(p) = &mut this.palette {
                                p.whole.insert(kind);
                                cx.notify();
                            }
                        });
                    })
                    .id(format!("more:{}", kind.name()))
                    .group(kind.name())
                    .icon(kit::Icon::More)
                    .stays(),
                );
            }
        }
        let me = cx.weak_entity();
        let mut view = kit::Palette::new("search", &palette.line, found, move |window, cx| {
            let _ = me.update(cx, |this, cx| this.close_palette(window, cx));
        })
        .loading(palette.remote.waits());
        for note in palette.remote.notes() {
            view = view.note(note);
        }
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .flex()
                .justify_center()
                .items_start()
                .pt(space(16))
                .px(space(4))
                .bg(surface::base().alpha(control::SCRIM_ALPHA))
                .occlude()
                .child(view)
                .into_any_element(),
        )
    }
}
