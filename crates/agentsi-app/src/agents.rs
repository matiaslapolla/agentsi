//! The page of the agents that run: the trees of the subagents of the terminals of one product.
//!
//! The core sends the whole tree of a terminal with `terminal.agents`, and `CoreState` keeps
//! it. This module only reads it.

use std::collections::BTreeSet;
use std::time::{Duration, UNIX_EPOCH};

use agentsi_proto::events::ProgramState;
use agentsi_proto::terminal_api::{AgentRecord, AgentTokens};
use agentsi_ui::kit::{Button, Header, Row, Rows, Work, layout};
use gpui_kit::*;

use crate::actions::NewClaude;
use crate::alerts_file::{format_time, local_minute};
use crate::format::compact;
use crate::model::CoreState;
use crate::screens::detail;
use crate::shell::PaneRef;

fn work(s: ProgramState) -> Work {
    match s {
        ProgramState::Blocked => Work::NeedsYou,
        ProgramState::Error => Work::Failed,
        ProgramState::Working => Work::Running,
        ProgramState::Done => Work::Done,
        ProgramState::Idle => Work::Idle,
    }
}

/// The records of a tree in the order of the pane, each with its depth: a record under its
/// parent, siblings in the order of the tree. A record whose parent is not in the tree sits
/// at the top.
fn ordered(agents: &[AgentRecord]) -> Vec<(usize, &AgentRecord)> {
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
fn duration(ms: u64) -> String {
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
fn tokens(t: &AgentTokens) -> String {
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
fn trees(core: &CoreState, product: &str) -> Vec<Tree> {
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
            pane: PaneRef { id: id.clone() },
            title: crate::pane::title(core, id),
            rows: ordered(agents)
                .into_iter()
                .map(|(depth, a)| (depth, a.clone()))
                .collect(),
        })
        .collect();
    out.sort_by_key(|t| Some(t.pane.id.as_str()) != focused);
    out
}

/// One row for each agent, each tree under the title of its terminal. A row opens its terminal.
fn rows(shown: &[Tree]) -> Rows {
    let mut rows = Rows::new("agents-list", "Running agents").scrolls();
    for tree in shown {
        let id = |part: &str| SharedString::from(format!("agent-row:{}:{part}", tree.pane.id));
        rows = rows.row(Row::heading(id("title"), tree.title.clone()));
        for (depth, a) in &tree.rows {
            let pane = tree.pane.clone();
            let mut detail = vec![a.task.clone(), time_of(a)];
            detail.extend(a.tokens.as_ref().map(tokens));
            detail.retain(|part| !part.is_empty());
            rows = rows.row(
                Row::new(id(&a.id), a.agent_type.clone())
                    .detail(detail.join(" \u{b7} "))
                    .status(work(a.state))
                    .depth(*depth)
                    .on_open(move |_, cx| crate::nav::Terminals::focus(cx, pane.clone())),
            );
        }
    }
    rows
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
        let observe = vec![cx.observe(&core, |this, _, cx| this.refresh(cx))];
        let shown = trees(core.read(cx), &product);
        AgentsScreen {
            product,
            core,
            shown,
            _observe: observe,
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let shown = trees(self.core.read(cx), &self.product);
        if shown != self.shown {
            self.shown = shown;
            cx.notify();
        }
    }
}

impl Render for AgentsScreen {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let count: usize = self.shown.iter().map(|t| t.rows.len()).sum();
        let list = if self.shown.is_empty() {
            detail::empty(
                "No subagent runs in the terminals of this project.",
                Button::secondary("new-claude", "New Claude session")
                    .on_press(|window, cx| window.dispatch_action(Box::new(NewClaude), cx)),
            )
            .into_any_element()
        } else {
            rows(&self.shown).into_any_element()
        };
        detail::frame()
            .debug_selector(|| "agents-page".into())
            .child(Header::new("Running agents").meta(match count {
                1 => "1 subagent".to_string(),
                n => format!("{n} subagents"),
            }))
            .child(layout::rest().child(list))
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
        let t = crate::model::test_core::test_core(cx);
        let core = t.core.clone();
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
