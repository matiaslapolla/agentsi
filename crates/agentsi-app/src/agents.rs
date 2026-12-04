//! The agent trees in the app: the badge of a terminal in the terminal navigation, and the
//! Agents page with the trees of the terminals of one product.
//!
//! The core sends the whole tree of a terminal with `terminal.agents`, and `CoreState` keeps
//! it. This module only reads it.

use std::collections::BTreeSet;
use std::time::{Duration, UNIX_EPOCH};

use agentsi_proto::events::ProgramState;
use agentsi_proto::terminal_api::{AgentRecord, AgentTokens};
use agentsi_ui::components::StateMark;
use agentsi_ui::style::StyleExt as _;
use agentsi_ui::tokens::{
    WorkState, control, grid, line, radius, size, space, status, surface, text, weight,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::alerts_file::{format_time, local_minute};
use crate::format::compact;
use crate::look::LookGlobal;
use crate::model::{CoreState, Cores};
use crate::shell::PaneRef;

/// The deepest indent of a row. A deeper agent draws at this depth.
const MAX_DEPTH: usize = 6;

/// The work state of an agent record.
pub fn work_state(s: ProgramState) -> WorkState {
    match s {
        ProgramState::Blocked => WorkState::Blocked,
        ProgramState::Error => WorkState::Failed,
        ProgramState::Working => WorkState::Working,
        ProgramState::Done => WorkState::Done,
        ProgramState::Idle => WorkState::Off,
    }
}

/// The badge of a terminal with subagents: the count of the working ones, and the worst
/// state among all of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Badge {
    pub working: usize,
    pub state: WorkState,
}

/// The badge of a tree, or none for a tree with no record.
pub fn badge(agents: &[AgentRecord]) -> Option<Badge> {
    let state = agents.iter().map(|a| work_state(a.state)).min()?;
    let working = agents
        .iter()
        .filter(|a| a.state == ProgramState::Working)
        .count();
    Some(Badge { working, state })
}

/// The badge of terminal `id` of `core`, or none when it has no subagent.
pub fn badge_of(core: &CoreState, id: &str) -> Option<Badge> {
    badge(core.agents.get(id)?)
}

/// The pill of a badge: the count in the color of the state.
pub fn badge_mark(b: Badge, id: &str) -> AnyElement {
    let selector = format!("agent-badge:{id}:{}", b.state.word().to_lowercase());
    div()
        .debug_selector(move || selector)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .h(grid(4))
        .min_w(grid(4))
        .pad_x(grid(1))
        .rounded(radius::FULL)
        .bg(b.state.tint())
        .border_1()
        .border_color(b.state.color().alpha(status::BORDER_ALPHA))
        .text_size(size::xs())
        .font_weight(weight::MEDIUM)
        .text_color(b.state.color())
        .child(b.working.to_string())
        .into_any_element()
}

/// The records of a tree in the order of the pane, each with its depth: a record under its
/// parent, siblings in the order of the tree. A record whose parent is not in the tree sits
/// at the top.
pub fn ordered(agents: &[AgentRecord]) -> Vec<(usize, &AgentRecord)> {
    fn walk<'a>(
        at: &'a AgentRecord,
        depth: usize,
        agents: &'a [AgentRecord],
        out: &mut Vec<(usize, &'a AgentRecord)>,
    ) {
        out.push((depth, at));
        for child in agents.iter().filter(|c| c.parent == at.id) {
            walk(child, depth + 1, agents, out);
        }
    }
    let ids: BTreeSet<&str> = agents.iter().map(|a| a.id.as_str()).collect();
    let mut out = Vec::new();
    for top in agents.iter().filter(|a| !ids.contains(a.parent.as_str())) {
        walk(top, 0, agents, &mut out);
    }
    out
}

/// `45s`, `3m 12s`, `1h 5m`.
pub fn duration(ms: u64) -> String {
    let s = ms / 1000;
    match s {
        0..60 => format!("{s}s"),
        60..3600 => format!("{}m {}s", s / 60, s % 60),
        _ => format!("{}h {}m", s / 3600, s % 3600 / 60),
    }
}

/// The time of a record: its duration once it ended, else the minute of its start. A running
/// record shows no live duration, so a tree that does not change draws no frame.
fn time_of(a: &AgentRecord) -> String {
    match a.ended_ms {
        Some(end) => duration(end.saturating_sub(a.started_ms)),
        None => {
            let start = UNIX_EPOCH + Duration::from_millis(a.started_ms);
            format!("since {}", format_time(local_minute(start)))
        }
    }
}

/// `12.3k in · 1.2k out`. The input counts the cache reads and writes.
pub fn tokens(t: &AgentTokens) -> String {
    let input = t.input_tokens + t.cache_read + t.cache_write;
    format!(
        "{} in \u{b7} {} out",
        compact(input),
        compact(t.output_tokens)
    )
}

/// One terminal of the Agents page.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Tree {
    pane: PaneRef,
    title: String,
    rows: Vec<(usize, AgentRecord)>,
}

/// The trees of the terminals of `product` on `core` that have subagents, the focused
/// terminal first, then in the order of the terminal ids.
fn trees(core: &CoreState, product: &str, cx: &App) -> Vec<Tree> {
    let focused = core.focused.as_deref();
    let mut out: Vec<Tree> = core
        .agents
        .iter()
        .filter(|(id, _)| {
            core.terminals
                .get(*id)
                .is_some_and(|t| t.product.as_deref() == Some(product))
        })
        .map(|(id, agents)| Tree {
            pane: PaneRef {
                host: core.remote.clone(),
                id: id.clone(),
            },
            title: crate::pane::shown(core, id, cx).title,
            rows: ordered(agents)
                .into_iter()
                .map(|(depth, a)| (depth, a.clone()))
                .collect(),
        })
        .collect();
    out.sort_by_key(|t| Some(t.pane.id.as_str()) != focused);
    out
}

/// The trees of the active product, for the Agents pane.
fn active_trees(cores: &Cores, cx: &App) -> Vec<Tree> {
    let Some(active) = cores.local.read(cx).active.clone() else {
        return Vec::new();
    };
    let Some(core) = cores.of(active.host.as_deref()) else {
        return Vec::new();
    };
    trees(core.read(cx), &active.id, cx)
}

/// The owner clicked a row of the Agents pane: the shell focuses the terminal of the row.
pub struct FocusTerminal(pub PaneRef);

/// The Agents pane. It draws again only when the trees it shows change.
pub struct AgentsPane {
    cores: Cores,
    shown: Vec<Tree>,
    _observe: Vec<Subscription>,
}

impl EventEmitter<FocusTerminal> for AgentsPane {}

impl AgentsPane {
    pub fn new(cores: Cores, cx: &mut Context<Self>) -> Self {
        let mut observe: Vec<Subscription> = cores
            .all()
            .map(|c| cx.observe(c, |this, _, cx| this.refresh(cx)))
            .collect();
        if let Some(l) = cx.try_global::<LookGlobal>().map(|g| g.0.clone()) {
            observe.push(cx.observe(&l, |this, _, cx| this.refresh(cx)));
        }
        let shown = active_trees(&cores, cx);
        AgentsPane {
            cores,
            shown,
            _observe: observe,
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let shown = active_trees(&self.cores, cx);
        if shown != self.shown {
            self.shown = shown;
            cx.notify();
        }
    }
}

impl Render for AgentsPane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.weak_entity();
        tree_list(&self.shown, move |pane, cx| {
            let _ = entity.update(cx, |_, cx| cx.emit(FocusTerminal(pane)));
        })
    }
}

/// The rows of `shown`, each tree under the title of its terminal. A click on a row calls
/// `on_click` with the terminal of the row.
fn tree_list(
    shown: &[Tree],
    on_click: impl Fn(PaneRef, &mut App) + Clone + 'static,
) -> Stateful<Div> {
    let mut list = div()
        .id("agents-list")
        .debug_selector(|| "agents-list".into())
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_y_scroll()
        .pad_x(space(3));
    if shown.is_empty() {
        return list.child(
            div()
                .debug_selector(|| "agents-empty".into())
                .py(space(2))
                .text_size(size::sm())
                .text_color(text::tertiary())
                .child("No subagent runs in the terminals of this product."),
        );
    }
    let mut n: usize = 0;
    for tree in shown {
        list = list.child(
            div()
                .pt(space(2))
                .pb(space(1))
                .text_size(size::xs())
                .font_weight(weight::MEDIUM)
                .text_color(text::secondary())
                .truncate()
                .child(tree.title.clone()),
        );
        for (depth, a) in &tree.rows {
            let (pane, on_click) = (tree.pane.clone(), on_click.clone());
            let selector = format!("agent-row:{}:{}", tree.pane.id, a.id);
            list = list.child(
                div()
                    .id(("agent-row", n))
                    .debug_selector(move || selector)
                    .flex()
                    .items_center()
                    .gap(space(2))
                    .py(space(1))
                    .pl(space(3) * (*depth).min(MAX_DEPTH) as f32)
                    .rounded(radius::md())
                    .border_b_1()
                    .border_color(line::border())
                    .cursor_pointer()
                    .text_size(size::sm())
                    .child(StateMark::new(work_state(a.state)).compact())
                    .child(
                        div()
                            .flex_none()
                            .font_weight(weight::MEDIUM)
                            .text_color(text::primary())
                            .child(a.agent_type.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(text::secondary())
                            .child(a.task.clone()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(size::xs())
                            .text_color(text::tertiary())
                            .child(time_of(a)),
                    )
                    .when_some(a.tokens.as_ref(), |el, t| {
                        el.child(
                            div()
                                .flex_none()
                                .text_size(size::xs())
                                .text_color(text::tertiary())
                                .child(tokens(t)),
                        )
                    })
                    .on_click(move |_, _, cx| on_click(pane.clone(), cx)),
            );
            n += 1;
        }
    }
    list
}

/// The Agents page: the agent trees of the terminals of one product. It draws again only when
/// the trees it shows change. A click on a row shows the tab of its terminal.
pub struct AgentsScreen {
    product: String,
    core: Entity<CoreState>,
    shown: Vec<Tree>,
    _observe: Vec<Subscription>,
}

impl AgentsScreen {
    pub fn new(product: String, core: Entity<CoreState>, cx: &mut Context<Self>) -> Self {
        let mut observe = vec![cx.observe(&core, |this, _, cx| this.refresh(cx))];
        if let Some(l) = cx.try_global::<LookGlobal>().map(|g| g.0.clone()) {
            observe.push(cx.observe(&l, |this, _, cx| this.refresh(cx)));
        }
        let shown = trees(core.read(cx), &product, cx);
        AgentsScreen {
            product,
            core,
            shown,
            _observe: observe,
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let shown = trees(self.core.read(cx), &self.product, cx);
        if shown != self.shown {
            self.shown = shown;
            cx.notify();
        }
    }
}

impl Render for AgentsScreen {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let count: usize = self.shown.iter().map(|t| t.rows.len()).sum();
        div()
            .debug_selector(|| "agents-page".into())
            .size_full()
            .flex()
            .flex_col()
            .bg(surface::panel())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(space(3))
                    .h(control::TOOLBAR_HEIGHT)
                    .flex_none()
                    .pad_x(space(4))
                    .border_b_1()
                    .border_color(line::border())
                    .child(
                        div()
                            .text_size(size::md())
                            .font_weight(weight::SEMIBOLD)
                            .text_color(text::primary())
                            .child("Agents"),
                    )
                    .child(
                        div()
                            .text_size(size::sm())
                            .text_color(text::tertiary())
                            .child(format!("{count} subagents")),
                    ),
            )
            .child(tree_list(&self.shown, |pane, cx| {
                crate::nav::Terminals::focus(cx, pane)
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // `gpui_kit::*` exports gpui's `test` macro, which would shadow the built-in one here.
    use core::prelude::v1::test;
    use serde_json::json;

    fn record(id: &str, parent: &str, state: &str) -> AgentRecord {
        serde_json::from_value(json!({
            "id": id, "parent": parent, "app": "claude-code", "agent_type": "Explore",
            "task": format!("Task {id}"), "state": state, "started_ms": 1_000,
        }))
        .unwrap()
    }

    #[test]
    fn the_agents_badge_counts_the_working_ones_and_takes_the_worst_state() {
        assert_eq!(badge(&[]), None);
        let mut tree = vec![record("a", "", "done"), record("b", "", "working")];
        assert_eq!(
            badge(&tree),
            Some(Badge {
                working: 1,
                state: WorkState::Working
            })
        );
        tree.push(record("c", "", "error"));
        tree.push(record("d", "", "working"));
        assert_eq!(
            badge(&tree),
            Some(Badge {
                working: 2,
                state: WorkState::Failed
            })
        );
        tree.push(record("e", "", "blocked"));
        assert_eq!(badge(&tree).unwrap().state, WorkState::Blocked);
        let done = [record("a", "", "done")];
        assert_eq!(
            badge(&done),
            Some(Badge {
                working: 0,
                state: WorkState::Done
            })
        );
    }

    #[test]
    fn the_agents_rows_hang_each_record_under_its_parent() {
        let tree = [
            record("a", "", "working"),
            record("b", "", "working"),
            record("a/c", "a", "done"),
            record("x", "gone", "working"),
            record("a/c/d", "a/c", "working"),
            record("loop", "loop", "working"),
        ];
        let got: Vec<(usize, &str)> = ordered(&tree)
            .into_iter()
            .map(|(d, a)| (d, a.id.as_str()))
            .collect();
        assert_eq!(
            got,
            [(0, "a"), (1, "a/c"), (2, "a/c/d"), (0, "b"), (0, "x")],
            "a record that names itself as parent has no place"
        );
    }

    #[::gpui::test]
    fn the_agents_page_shows_its_product_focused_first_and_draws_only_on_a_change(
        cx: &mut gpui::TestAppContext,
    ) {
        use agentsi_proto::terminal_api::{AgentTree, TerminalInfo};
        use std::{cell::Cell, rc::Rc};

        cx.update(agentsi_ui::init);
        let t = crate::model::two_cores::two_cores(cx);
        let core = t.cores.local.clone();
        let tree = |id: &str, n: usize| AgentTree {
            id: id.into(),
            agents: (0..n)
                .map(|i| record(&format!("a{i}"), "", "working"))
                .collect(),
        };
        core.update(cx, |s, _| {
            for (id, product) in [("t1-a", "demo"), ("t2-a", "demo"), ("t3-a", "other")] {
                let info: TerminalInfo = serde_json::from_value(json!({
                    "id": id, "argv": ["claude"], "cwd": "/", "product": product, "pid": 1,
                    "cols": 80, "rows": 24, "title": id, "state": null, "running": true,
                    "code": null,
                }))
                .unwrap();
                s.put(info);
                s.set_agents(tree(id, 1));
            }
            s.focused = Some("t2-a".into());
        });
        let page_core = core.clone();
        let (pane, cx) =
            cx.add_window_view(|_, cx| AgentsScreen::new("demo".into(), page_core, cx));
        let ids = |cx: &mut gpui::VisualTestContext| {
            pane.read_with(cx, |p, _| {
                p.shown
                    .iter()
                    .map(|t| t.pane.id.clone())
                    .collect::<Vec<_>>()
            })
        };
        assert_eq!(ids(&mut *cx), ["t2-a", "t1-a"]);
        let draws = Rc::new(Cell::new(0));
        let d = draws.clone();
        cx.update(|_, cx| cx.observe(&pane, move |_, _| d.set(d.get() + 1)).detach());
        core.update(cx, |s, cx| {
            s.terminals.get_mut("t3-a").unwrap().title = "zsh".into();
            cx.notify();
        });
        assert_eq!(draws.get(), 0, "a change outside the trees draws nothing");
        core.update(cx, |s, cx| {
            s.set_agents(tree("t1-a", 0));
            cx.notify();
        });
        assert_eq!(draws.get(), 1);
        assert_eq!(ids(&mut *cx), ["t2-a"]);
    }

    #[test]
    fn agents_durations_and_tokens_read_short() {
        assert_eq!(duration(45_900), "45s");
        assert_eq!(duration(192_000), "3m 12s");
        assert_eq!(duration(3_900_000), "1h 5m");
        let t = AgentTokens {
            input_tokens: 300,
            output_tokens: 1_234,
            cache_read: 12_000,
            cache_write: 0,
        };
        assert_eq!(tokens(&t), "12.3k in \u{b7} 1.2k out");
    }
}
