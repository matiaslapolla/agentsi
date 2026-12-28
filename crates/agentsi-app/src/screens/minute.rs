//! One minutes: the header with the check result, the figures, and views for the
//! priorities, the disagreements, the decisions, the answer of each agent and the
//! usage. The decision status comes from the store tables.
//!
//! Approve and Reject of a decision take one press, with 5 s to Undo (`crate::verdicts`). An
//! approved decision with an action has "Run in Claude". A button archives or restores the
//! minutes, and the palette has an entry for each action.
//!
//! "Listen" shows when the minutes have a call, and "Make the call" when they have a script and
//! no call. "Make the call" runs `call.render` and reads `call.get` each second to show the progress that
//! `meeting.render` reports, as the Call screen does.

use agentsi_proto::desk_api::{MinutesDecision, MinutesDetail, MinutesGet, MinutesGetParams};
use agentsi_proto::marks_api::{ArchiveArchive, ArchiveKind, ArchiveParams, ArchiveRestore};
use agentsi_ui::kit::{Badge, Button, Choice, Gap, Header, Icon, Status, Text, Tone, Work, layout};
use gpui_kit::component::text::TextViewState;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::detail::{self, Fetch};
use super::parts::{Flash, Live, Writes, first_screen_ready, role_label, write_through};
use crate::format;
use crate::model::CoreState;
use crate::nav::{Nav, Runs, ScreenRequest};
use crate::verdicts;
use crate::voice;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Priorities,
    Disagreements,
    Decisions,
    Roles,
    Usage,
}

impl Tab {
    fn label(self) -> &'static str {
        match self {
            Tab::Priorities => "Priorities",
            Tab::Disagreements => "Disagreements",
            Tab::Decisions => "Decisions",
            Tab::Roles => "Agents",
            Tab::Usage => "Usage",
        }
    }

    /// The tabs that a minutes shows, with the count of each. Disagreements and roles
    /// are left out when empty, as the web page does.
    fn of(m: &MinutesDetail) -> Vec<(Tab, usize)> {
        let mut tabs = vec![(Tab::Priorities, m.priorities.len())];
        if !m.disagreements.is_empty() {
            tabs.push((Tab::Disagreements, m.disagreements.len()));
        }
        tabs.push((Tab::Decisions, m.decisions.len()));
        if !m.roles.is_empty() {
            tabs.push((Tab::Roles, m.roles.len()));
        }
        tabs.push((Tab::Usage, m.usage.len()));
        tabs
    }
}

pub struct MinuteScreen {
    pub(super) id: String,
    pub(super) core: Entity<CoreState>,
    data: Fetch<Box<MinutesDetail>>,
    pub(super) tab: Tab,
    /// The answer of each agent as Markdown, so code has a copy button.
    answers: Vec<(String, Entity<TextViewState>)>,
    focus: FocusHandle,
    /// False while the dock hides this tab.
    shown: bool,
    /// The order of use among the minutes screens, for the palette actions.
    stamp: u64,
    pub(super) busy: bool,
    flash: Option<Flash>,
    _subs: [Subscription; 2],
}

impl Writes for MinuteScreen {
    fn state(&mut self) -> (&mut bool, &mut Option<Flash>) {
        (&mut self.busy, &mut self.flash)
    }
}

impl MinuteScreen {
    pub fn new(id: String, core: Entity<CoreState>, cx: &mut Context<Self>) -> Self {
        let verdicts = verdicts::shared(&core, cx);
        let verdicts = cx.observe(&verdicts, |_, _, cx| cx.notify());
        let voice = voice::shared(&core, cx);
        let voice = cx.observe(&voice, |_, _, cx| cx.notify());
        let mut screen = MinuteScreen {
            id,
            core,
            data: Fetch::default(),
            tab: Tab::Priorities,
            answers: Vec::new(),
            _subs: [verdicts, voice],
            focus: cx.focus_handle().tab_stop(true),
            stamp: 0,
            shown: true,
            busy: false,
            flash: None,
        };
        screen.stamp = Live::tick(cx);
        let me = cx.weak_entity();
        Live::add_minute(cx, me);
        screen.reload(cx);
        screen
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    pub fn stamp(&self) -> u64 {
        self.stamp
    }

    pub(super) fn touch(&mut self, cx: &mut Context<Self>) {
        self.stamp = Live::tick(cx);
    }

    pub fn shown(&self) -> bool {
        self.shown
    }

    pub fn show(&mut self, shown: bool, cx: &mut Context<Self>) {
        self.shown = shown;
        if shown {
            self.touch(cx);
        }
    }

    pub(super) fn detail(&self) -> Option<&MinutesDetail> {
        self.data.value().map(|m| &**m)
    }

    /// Archives or restores these minutes. The record stays in the store.
    pub fn archive_minutes(&mut self, archive: bool, cx: &mut Context<Self>) {
        self.touch(cx);
        let Some(product) = self.detail().map(|m| m.product.clone()) else {
            return;
        };
        if self.busy {
            return;
        }
        let params = ArchiveParams {
            product,
            kind: ArchiveKind::Minutes,
            id: Some(self.id.clone()),
        };
        let link = &self.core.read(cx).link;
        let done = if archive {
            format!("Archived {}. It is out of the lists.", self.id)
        } else {
            format!("Restored {}.", self.id)
        };
        if archive {
            let call = link.call::<ArchiveArchive>(&params);
            write_through(self, call, done, cx);
        } else {
            let call = link.call::<ArchiveRestore>(&params);
            write_through(self, call, done, cx);
        }
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let call = self
            .core
            .read(cx)
            .link
            .call::<MinutesGet>(&MinutesGetParams {
                id: self.id.clone(),
            });
        cx.spawn(async move |this, cx| {
            let result = call.await.map(Box::new).map_err(|e| e.to_string());
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                this.data.settle(result);
                first_screen_ready();
                cx.notify();
            });
        })
        .detach();
    }

    /// Makes the Markdown of the answers again when they changed.
    fn sync_answers(&mut self, cx: &mut Context<Self>) {
        let texts: Vec<String> = self
            .detail()
            .into_iter()
            .flat_map(|m| &m.roles)
            .map(|r| {
                if r.answer.is_empty() {
                    "No answer.".to_string()
                } else {
                    r.answer.clone()
                }
            })
            .collect();
        if self.answers.len() == texts.len()
            && self.answers.iter().zip(&texts).all(|((t, _), n)| t == n)
        {
            return;
        }
        self.answers = texts
            .into_iter()
            .map(|t| {
                let page = cx.new(|cx| TextViewState::markdown(&t, cx));
                (t, page)
            })
            .collect();
    }
}

fn bullets(title: &'static str, items: &[String]) -> Option<Div> {
    (!items.is_empty()).then(|| {
        layout::column(Gap::Tight)
            .child(Text::meta(title).strong())
            .children(items.iter().map(|i| Text::ui(format!("• {i}")).quiet()))
    })
}

fn meetings_button(product: &str) -> Button {
    let product = product.to_string();
    Button::primary("minute-ask", "Ask the agents")
        .on_press(move |_, cx| Nav::open(cx, ScreenRequest::meeting(&product)))
}

fn priorities(m: &MinutesDetail) -> AnyElement {
    if m.priorities.is_empty() {
        return detail::empty(
            "This minutes has no priorities.",
            meetings_button(&m.product),
        )
        .into_any_element();
    }
    layout::column(Gap::Wide)
        .children(m.priorities.iter().map(|p| {
            layout::column(Gap::Medium)
                .child(Text::meta(format!("Priority {}", p.idx + 1)))
                .child(Text::heading(p.title.clone()))
                .child(
                    layout::line(Gap::Small)
                        .children(p.owner_role.as_deref().map(|r| Badge::new(role_label(r))))
                        .children(
                            p.objective
                                .as_deref()
                                .map(|o| Badge::new(format!("objective {o}"))),
                        ),
                )
                .child(Text::reading(p.why.clone()).quiet())
                .when(!p.sources.is_empty(), |el| {
                    el.child(
                        layout::column(Gap::Tight).children(
                            p.sources
                                .iter()
                                .map(|s| Text::mono(format!("{} {}", s.kind, s.reference)).quiet()),
                        ),
                    )
                })
        }))
        .into_any_element()
}

fn disagreements(m: &MinutesDetail) -> AnyElement {
    layout::column(Gap::Wide)
        .children(m.disagreements.iter().map(|d| {
            layout::column(Gap::Medium)
                .child(Text::heading(d.topic.clone()))
                .children(d.positions.iter().map(|p| {
                    layout::column(Gap::Tight)
                        .child(layout::line(Gap::Small).child(Badge::new(role_label(&p.role))))
                        .child(Text::reading(p.view.clone()).quiet())
                }))
        }))
        .into_any_element()
}

fn decision(
    i: usize,
    d: &MinutesDecision,
    product: &str,
    core: &Entity<CoreState>,
    cx: &mut Context<MinuteScreen>,
) -> Div {
    let known = matches!(d.status.as_str(), "pending" | "approved" | "rejected");
    let mut approved = d.status == "approved";
    let block = match (d.id, known) {
        (Some(id), true) => {
            let (block, now) = verdicts::block(core, product, id, d.text.clone(), &d.status, cx);
            approved = now;
            match &d.why {
                Some(why) => block.reason(why.clone()),
                None => block,
            }
            .into_any_element()
        }
        // A decision that the store does not have cannot be decided.
        _ => layout::column(Gap::Tight)
            .child(
                layout::line(Gap::Small).child(Badge::new(if d.id.is_none() {
                    "not recorded".to_string()
                } else {
                    d.status.clone()
                })),
            )
            .child(Text::reading(d.text.clone()).strong())
            .children(d.why.clone().map(|w| Text::ui(w).quiet()))
            .into_any_element(),
    };
    let action = d.action.clone().filter(|a| !a.is_empty());
    let run = action.clone().filter(|_| approved);
    let product = product.to_string();
    layout::column(Gap::Small)
        .child(block)
        .children(action.map(|a| Text::meta(format!("Action: {a}"))))
        .children(run.map(|text| {
            layout::line(Gap::Small).child(
                div()
                    .debug_selector(move || format!("button:decision-run-{i}"))
                    .child(
                        Button::secondary(("decision-run", i), "Run in Claude")
                            .with_icon(Icon::Terminal)
                            .on_press(move |_, cx| Runs::run(cx, &product, &text)),
                    ),
            )
        }))
}

fn decisions(
    m: &MinutesDetail,
    core: &Entity<CoreState>,
    cx: &mut Context<MinuteScreen>,
) -> AnyElement {
    if m.decisions.is_empty() {
        return detail::empty(
            "This minutes proposes no decisions.",
            meetings_button(&m.product),
        )
        .into_any_element();
    }
    layout::column(Gap::Wide)
        .children(
            m.decisions
                .iter()
                .enumerate()
                .map(|(i, d)| decision(i, d, &m.product, core, cx)),
        )
        .into_any_element()
}

fn agents(m: &MinutesDetail, answers: &[(String, Entity<TextViewState>)]) -> AnyElement {
    layout::column(Gap::Wide)
        .children(m.roles.iter().zip(answers).map(|(r, (_, page))| {
            layout::column(Gap::Small)
                .child(
                    layout::line(Gap::Small)
                        .child(Text::heading(role_label(&r.role)))
                        .children(r.model.clone().map(|m| Text::mono(m).quiet())),
                )
                .child(detail::markdown(page))
                .children(bullets("Concerns", &r.concerns))
                .children(bullets("Notes for its memory", &r.memory_notes))
        }))
        .into_any_element()
}

/// One row for each agent, with its figures in one line that wraps.
fn usage(m: &MinutesDetail) -> AnyElement {
    if m.usage.is_empty() {
        let product = m.product.clone();
        return detail::empty(
            "No usage is stored for this minutes.",
            meetings_button(&product),
        )
        .into_any_element();
    }
    let figures = |input, output, read, write, cost| {
        Text::meta(format!(
            "In {} · Out {} · Cache read {} · Cache write {} · Cost {}",
            format::compact(input),
            format::compact(output),
            format::compact(read),
            format::compact(write),
            format::usd(cost)
        ))
    };
    let t = &m.usage_totals;
    layout::column(Gap::Medium)
        .children(m.usage.iter().map(|u| {
            layout::column(Gap::Tight)
                .child(
                    layout::line(Gap::Small)
                        .child(Text::ui(role_label(&u.role)).strong())
                        .child(Text::mono(u.model.clone()).quiet()),
                )
                .child(figures(
                    u.input_tokens,
                    u.output_tokens,
                    u.cache_read,
                    u.cache_write,
                    u.cost_usd,
                ))
        }))
        .child(layout::separator())
        .child(Text::ui("Total").strong())
        .child(figures(
            t.input_tokens,
            t.output_tokens,
            t.cache_read,
            t.cache_write,
            t.cost_usd,
        ))
        .into_any_element()
}

impl Render for MinuteScreen {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_answers(cx);
        let root = detail::frame()
            .id("minute")
            .track_focus(&self.focus)
            .key_context("Minute")
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.touch(cx)),
            );
        let retry = {
            let me = cx.weak_entity();
            move |_: &mut Window, cx: &mut App| {
                let _ = me.update(cx, |this, cx| this.reload(cx));
            }
        };
        let Some(m) = self.data.value() else {
            return root
                .child(Header::new("Minutes").meta(self.id.clone()))
                .child(detail::not_loaded(&self.data, "these minutes", retry))
                .into_any_element();
        };
        let stale = detail::stale(&self.data, &self.core, cx, retry);
        let busy = self.busy;
        let archived = m.archived;
        let tabs = Tab::of(m);
        let tab = if tabs.iter().any(|(t, _)| *t == self.tab) {
            self.tab
        } else {
            Tab::Priorities
        };
        let decided = m.decisions.iter().filter(|d| d.status != "pending").count();

        let facts = layout::line(Gap::Small)
            .children(m.status.as_deref().map(|s| {
                Badge::new(s.to_string()).tone(match s {
                    "valid" => Tone::Ok,
                    "invalid" => Tone::Danger,
                    _ => Tone::Quiet,
                })
            }))
            .children(
                m.created_at
                    .as_deref()
                    .map(|at| Text::meta(format::date_of(at))),
            )
            .children(m.scope.clone().map(Badge::new))
            .when(m.heard, |el| el.child(Badge::new("heard")))
            .when(m.archived, |el| el.child(Badge::new("archived")))
            .when(m.check.as_ref().is_some_and(|c| c.passed), |el| {
                el.child(Badge::new("check passed").tone(Tone::Ok))
            })
            .when(
                m.check.as_ref().is_some_and(|c| c.passed && c.repaired),
                |el| el.child(Badge::new("repaired once")),
            );

        let archive = {
            let me = cx.weak_entity();
            Button::quiet(
                "minute-archive",
                if archived { "Restore" } else { "Archive" },
            )
            .disabled(busy)
            .on_press(move |_, cx| {
                let _ = me.update(cx, |this, cx| this.archive_minutes(!archived, cx));
            })
        };

        let flash = self.flash.as_ref().map(|f| match f {
            Flash::Done(line) => Text::ui(line.clone()).tone(Tone::Ok),
            Flash::Failed(line) => Text::ui(line.clone()).tone(Tone::Danger),
        });

        let failed_check = m.check.as_ref().filter(|c| !c.passed).map(|c| {
            layout::column(Gap::Tight)
                .child(Status::word(Work::Failed).text(if c.repaired {
                    "The check failed. The PM repaired it once."
                } else {
                    "The check failed."
                }))
                .children(
                    c.failures
                        .iter()
                        .map(|f| Text::ui(format!("• {f}")).quiet()),
                )
        });

        // A label and its value wrap, so that a large text breaks no word.
        let figure = |name: &'static str, value: String| {
            layout::line(Gap::Small)
                .child(Text::ui(name).quiet())
                .child(Text::ui(value).strong())
        };
        let cost = if m.usage.is_empty() {
            "—".to_string()
        } else {
            format::usd(m.usage_totals.cost_usd)
        };
        let figures = layout::column(Gap::Tight)
            .child(figure("Priorities", m.priorities.len().to_string()))
            .child(figure(
                "Decisions decided",
                format!("{decided}/{}", m.decisions.len()),
            ))
            .child(figure("Disagreements", m.disagreements.len().to_string()))
            .child(figure("Cost", cost));

        let chosen = tabs.iter().position(|(t, _)| *t == tab).unwrap_or(0);
        let views = {
            let me = cx.weak_entity();
            let kinds: Vec<Tab> = tabs.iter().map(|(t, _)| *t).collect();
            Choice::one_of(
                "minute-tab",
                "View",
                tabs.iter().map(|(t, n)| format!("{} {n}", t.label())),
                chosen,
                move |i, _, cx| {
                    let _ = me.update(cx, |this, cx| {
                        this.tab = kinds[i];
                        cx.notify();
                    });
                },
            )
        };

        let content = match tab {
            Tab::Priorities => priorities(m),
            Tab::Disagreements => disagreements(m),
            Tab::Decisions => decisions(m, &self.core, cx),
            Tab::Roles => agents(m, &self.answers),
            Tab::Usage => usage(m),
        };

        // The answers of the meeting, each one with the voice of its agent.
        let parts: Vec<voice::Part> = m
            .roles
            .iter()
            .enumerate()
            .filter(|(_, r)| !r.answer.is_empty())
            .map(|(i, r)| voice::Part {
                thread: self.id.clone(),
                seq: i as i64,
                agent: r.role.clone(),
                text: r.answer.clone(),
            })
            .collect();
        let play = (!parts.is_empty()).then(|| {
            let voice = voice::shared(&self.core, cx);
            let plays = parts
                .iter()
                .any(|p| voice.read(cx).speaks(&p.thread, p.seq).is_some());
            let (name, icon) = if plays {
                ("Stop", Icon::Stop)
            } else {
                ("Play", Icon::Play)
            };
            Button::secondary("minute-play", name)
                .with_icon(icon)
                .on_press(move |_, cx| {
                    voice.update(cx, |v, cx| {
                        if plays {
                            v.stop(cx)
                        } else {
                            v.play(parts.clone(), cx)
                        }
                    })
                })
        });

        let page = layout::column(Gap::Wide)
            .child(Text::title(m.question.clone()))
            .child(facts)
            .child(layout::line(Gap::Small).children(play).child(archive))
            .children(flash)
            .children(failed_check)
            .child(figures)
            .child(views)
            .child(content);

        root.child(Header::new("Minutes").meta(m.id.clone()))
            .children(stale.map(|s| layout::panel(Gap::Small).flex_none().child(s)))
            .child(detail::body("minute-body", "Minutes", page))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    // Not `use super::*`: it would bring in the `test` macro of `gpui_kit`.
    use super::{MinutesDetail, Tab};
    use serde_json::Value;

    const EMPTY: &str = r#"{
        "id": "m1", "product": "demo", "scope": null, "question": "Q?", "status": "valid",
        "created_at": null, "archived": false, "heard": false, "check": null,
        "priorities": [], "disagreements": [], "decisions": [], "roles": [], "usage": [],
        "usage_totals": {"rows": 0, "input_tokens": 0, "output_tokens": 0,
                         "cache_read": 0, "cache_write": 0, "cost_usd": 0.0}
    }"#;

    fn detail(extra: &str) -> MinutesDetail {
        let mut v: Value = serde_json::from_str(EMPTY).unwrap();
        let extra: Value = serde_json::from_str(extra).unwrap();
        v.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn the_tabs_leave_out_empty_disagreements_and_roles() {
        let tabs: Vec<Tab> = Tab::of(&detail("{}")).into_iter().map(|(t, _)| t).collect();
        assert_eq!(tabs, [Tab::Priorities, Tab::Decisions, Tab::Usage]);
        let m = detail(
            r#"{"disagreements": [{"topic": "T", "positions": []}],
                "roles": [{"role": "pm", "model": null, "answer": "", "concerns": [], "memory_notes": []}]}"#,
        );
        assert_eq!(
            Tab::of(&m),
            [
                (Tab::Priorities, 0),
                (Tab::Disagreements, 1),
                (Tab::Decisions, 0),
                (Tab::Roles, 1),
                (Tab::Usage, 0)
            ]
        );
    }

    #[gpui::test]
    fn one_minutes_draws_each_tab_and_a_failed_check(cx: &mut gpui::TestAppContext) {
        use crate::link::Link;
        use crate::model::CoreState;
        use gpui_kit::AppContext as _;
        cx.update(agentsi_ui::init);
        let (end, _other) = std::os::unix::net::UnixStream::pair().unwrap();
        let core = cx.new(|_| CoreState::new(std::sync::Arc::new(Link::for_tests(end))));
        let (screen, cx) =
            cx.add_window_view(|_, cx| super::MinuteScreen::new("m1".into(), core, cx));
        let full = detail(
            r#"{"check": {"passed": false, "repaired": true, "failures": ["f1"]},
                "priorities": [{"idx": 0, "title": "P", "why": "w", "owner_role": "pm", "objective": "o1",
                                "sources": [{"type": "url", "ref": "https://x"}]}],
                "disagreements": [{"topic": "T", "positions": [{"role": "pm", "view": "yes"}]}],
                "decisions": [{"id": null, "text": "D", "why": null, "action": null, "status": "pending"}],
                "roles": [{"role": "dev.backend", "model": "m", "answer": "a", "concerns": ["c"], "memory_notes": ["n"]}],
                "usage": [{"role": "pm", "model": "m", "input_tokens": 1, "output_tokens": 2,
                           "cache_read": 3, "cache_write": 4, "cost_usd": 0.5}],
                "usage_totals": {"rows": 1, "input_tokens": 1, "output_tokens": 2,
                                 "cache_read": 3, "cache_write": 4, "cost_usd": 0.5}}"#,
        );
        screen.update(cx, |s, cx| {
            s.data.settle(Ok(Box::new(full)));
            cx.notify();
        });
        for tab in [
            Tab::Priorities,
            Tab::Disagreements,
            Tab::Decisions,
            Tab::Roles,
            Tab::Usage,
        ] {
            screen.update(cx, |s, cx| {
                s.tab = tab;
                cx.notify();
            });
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }
    }

    fn full_minutes() -> MinutesDetail {
        let long = "Reminders without a date stay in the queue for ever and nobody sees them, \
                    because the screen sorts them after the last page of the list. ";
        let mut m = detail(
            r#"{"question": "Why do reminders get lost when the date field stays empty?",
                "created_at": "2026-12-01T10:00:00.000Z", "scope": "backend",
                "check": {"passed": true, "repaired": true, "failures": []},
                "priorities": [
                  {"idx": 0, "title": "Keep reminders that have no date in view", "why": "w",
                   "owner_role": "dev.backend", "objective": "o1", "sources": [{"type": "url",
                   "ref": "https://example.invalid/a/very/long/path/to/the/report/of/the/queue"}]},
                  {"idx": 1, "title": "Sort by the next date", "why": "w", "owner_role": "qa",
                   "objective": null, "sources": []}],
                "disagreements": [{"topic": "Sort order", "positions": [
                  {"role": "pm", "view": "By date."}, {"role": "qa", "view": "By age."}]}],
                "decisions": [
                  {"id": 1, "text": "Show reminders with no date at the top of the list",
                   "why": "They wait for the longest time.", "action": "Change the sort of the list",
                   "status": "pending"},
                  {"id": 2, "text": "Add a date to each old reminder", "why": null,
                   "action": "Write a migration", "status": "approved"},
                  {"id": null, "text": "Delete the old queue", "why": null, "action": null,
                   "status": "pending"}],
                "roles": [{"role": "dev.backend", "model": "opus",
                  "answer": "The queue drops them.\n\n```rust\nqueue.retain(|r| r.date.is_some());\n```",
                  "concerns": ["No test covers it."], "memory_notes": ["The queue sorts by date."]}],
                "usage": [{"role": "pm", "model": "claude-opus-5-6", "input_tokens": 120000,
                  "output_tokens": 2000, "cache_read": 300000, "cache_write": 40000,
                  "cost_usd": 1.52}],
                "usage_totals": {"rows": 1, "input_tokens": 120000, "output_tokens": 2000,
                  "cache_read": 300000, "cache_write": 40000, "cost_usd": 1.52}}"#,
        );
        m.priorities[0].why = long.repeat(3);
        m
    }

    #[gpui::test]
    fn one_press_approves_a_decision_after_the_delay_and_undo_takes_it_back(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::delayed::{DELAY, shared, undo};
        use crate::model::test_core::{methods, test_core};
        use agentsi_ui::kit::{Decision, Verdict};
        cx.update(agentsi_ui::init);
        let mut t = test_core(cx);
        let core = t.core.clone();
        let (screen, cx) =
            cx.add_window_view(|_, cx| super::MinuteScreen::new("m1".into(), core, cx));
        assert_eq!(methods(&mut t.sent), ["minutes.get"]);
        let core = t.core.clone();
        screen.update(cx, |s, cx| {
            s.data.settle(Ok(Box::new(full_minutes())));
            s.tab = Tab::Decisions;
            cx.notify();
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let send = cx.update(|_, cx| super::dispatch(&core, 1, cx));
        let decide = |cx: &mut gpui::VisualTestContext| {
            let send = send.clone();
            cx.update(|_, cx| crate::delayed::decide("decision:1", Verdict::Approve, send, cx));
        };
        decide(cx);
        cx.update(|_, cx| undo("decision:1", cx));
        cx.executor().advance_clock(DELAY);
        cx.run_until_parked();
        assert!(methods(&mut t.sent).is_empty(), "Undo sends nothing");

        decide(cx);
        cx.update(|_, cx| {
            assert_eq!(
                shared(cx).read(cx).decision("decision:1"),
                Some(Decision::Saving(Verdict::Approve))
            );
        });
        cx.executor().advance_clock(DELAY);
        cx.run_until_parked();
        assert_eq!(methods(&mut t.sent), ["decision.decide"]);
    }

    #[test]
    #[ignore = "writes images"]
    fn shots_of_minutes_one() {
        use crate::shots::{core, take};
        let show = |state: &str, tab: Tab, setup: fn(&mut super::MinuteScreen)| {
            take(state, move |_, cx| {
                let (core, other) = core(cx);
                let screen = cx.new(|cx| super::MinuteScreen::new("m1".into(), core, cx));
                screen.update(cx, |s, _| {
                    s.tab = tab;
                    setup(s);
                });
                (screen.into(), other)
            });
        };
        let full: fn(&mut super::MinuteScreen) = |s| {
            s.data.settle(Ok(Box::new(full_minutes())));
            s.call = Some(super::CallInfo::default());
        };
        show("minute-loading", Tab::Priorities, |_| {});
        show("minute-error", Tab::Priorities, |s| {
            s.data.settle(Err("The core did not answer.".into()));
        });
        show("minute-stale", Tab::Priorities, |s| {
            s.data.settle(Ok(Box::new(full_minutes())));
            s.data.settle(Err("The core did not answer.".into()));
        });
        show("minute-empty", Tab::Priorities, |s| {
            s.data.settle(Ok(Box::new(detail("{}"))));
        });
        show("minute-priorities", Tab::Priorities, full);
        show("minute-disagreements", Tab::Disagreements, full);
        show("minute-decisions", Tab::Decisions, full);
        show("minute-agents", Tab::Roles, full);
        show("minute-usage", Tab::Usage, full);
    }

    use gpui_kit::AppContext as _;

    fn sent(other: &mut std::os::unix::net::UnixStream) -> Option<Value> {
        other.set_nonblocking(true).unwrap();
        let frame = agentsi_proto::frame::read_frame(other).ok().flatten()?;
        serde_json::from_slice(&frame.payload).ok()
    }

    #[gpui::test]
    fn the_archive_button_archives_and_restores(cx: &mut gpui::TestAppContext) {
        use crate::link::Link;
        use crate::model::CoreState;
        use gpui_kit::AppContext as _;
        use serde_json::json;
        cx.update(agentsi_ui::init);
        let (end, mut other) = std::os::unix::net::UnixStream::pair().unwrap();
        let core = cx.new(|_| CoreState::new(std::sync::Arc::new(Link::for_tests(end))));
        let (screen, cx) =
            cx.add_window_view(|_, cx| super::MinuteScreen::new("m1".into(), core, cx));
        sent(&mut other);
        let one = detail(
            r#"{"priorities": [{"idx": 0, "title": "A", "why": "w", "owner_role": "pm",
                "objective": null, "sources": []}]}"#,
        );
        screen.update(cx, |s, cx| {
            s.data.settle(Ok(Box::new(one)));
            s.tab = Tab::Decisions;
            cx.notify();
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.update(|window, cx| window.focus_next(cx));
        screen.update(cx, |s, cx| s.archive_minutes(true, cx));
        let request = sent(&mut other).expect("a request");
        assert_eq!(request["method"], "archive.archive");
        assert_eq!(
            request["params"],
            json!({"product": "demo", "kind": "minutes", "id": "m1"})
        );
        screen.update(cx, |s, _| s.busy = false);
        screen.update(cx, |s, cx| s.archive_minutes(false, cx));
        assert_eq!(sent(&mut other).unwrap()["method"], "archive.restore");
    }

    fn call_get(extra: &str) -> super::CallGetResult {
        let mut v = json!({
            "product": "demo", "minutes_id": "m1", "question": "Q?", "segments": [{"idx": 0, "role": "pm", "text": "Hi.", "start": 0.0, "end": 0.0}],
            "timed": true, "heard": false
        });
        v.as_object_mut().unwrap().extend(
            serde_json::from_str::<Value>(extra)
                .unwrap()
                .as_object()
                .unwrap()
                .clone(),
        );
        serde_json::from_value(v).unwrap()
    }

    use serde_json::json;

    /// A minutes screen with its minutes loaded, and the core end of its link.
    fn with_minutes(
        cx: &mut gpui::TestAppContext,
    ) -> (
        gpui::Entity<super::MinuteScreen>,
        &mut gpui::VisualTestContext,
        std::os::unix::net::UnixStream,
        futures::channel::mpsc::UnboundedReceiver<crate::nav::ScreenRequest>,
    ) {
        use crate::link::Link;
        use crate::model::CoreState;
        use gpui_kit::AppContext as _;
        cx.update(agentsi_ui::init);
        let (nav, requests) = crate::nav::Nav::channel();
        cx.update(|cx| cx.set_global(nav));
        let (end, mut other) = std::os::unix::net::UnixStream::pair().unwrap();
        let core = cx.new(|_| CoreState::new(std::sync::Arc::new(Link::for_tests(end))));
        let (screen, cx) =
            cx.add_window_view(|_, cx| super::MinuteScreen::new("m1".into(), core, cx));
        assert_eq!(sent(&mut other).unwrap()["method"], "minutes.get");
        screen.update(cx, |s, cx| {
            s.data.settle(Ok(Box::new(detail("{}"))));
            cx.notify();
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        (screen, cx, other, requests)
    }

    #[gpui::test]
    fn listen_shows_with_a_call_and_opens_the_call_screen(cx: &mut gpui::TestAppContext) {
        let (screen, cx, mut other, mut requests) = with_minutes(cx);
        // Nothing shows until the core has answered.
        assert!(cx.debug_bounds("button:minute-listen").is_none());
        assert!(cx.debug_bounds("button:minute-make-call").is_none());
        screen.update(cx, |s, cx| {
            s.call_loaded(
                Ok(call_get(r#"{"audio": {"format": "opus", "bytes": 10}}"#)),
                cx,
            )
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("button:minute-make-call").is_none());
        let listen = cx
            .debug_bounds("button:minute-listen")
            .expect("a Listen button");
        cx.simulate_click(listen.center(), gpui::Modifiers::none());
        assert_eq!(
            requests.try_recv().unwrap(),
            crate::nav::ScreenRequest::call("demo", "m1")
        );
        assert!(
            sent(&mut other).is_none(),
            "Listen sends nothing to the core"
        );
    }

    #[gpui::test]
    fn make_the_call_shows_with_no_call_and_runs_call_render(cx: &mut gpui::TestAppContext) {
        let (screen, cx, mut other, _requests) = with_minutes(cx);
        screen.update(cx, |s, cx| s.call_loaded(Ok(call_get("{}")), cx));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("button:minute-listen").is_none());
        let make = cx
            .debug_bounds("button:minute-make-call")
            .expect("a Make the call button");
        cx.simulate_click(make.center(), gpui::Modifiers::none());
        let request = sent(&mut other).expect("a request");
        assert_eq!(request["method"], "call.render");
        assert_eq!(request["params"]["product"], "demo");
        assert_eq!(request["params"]["minutes_id"], "m1");
        assert!(
            request["params"]["render"]
                .as_str()
                .unwrap()
                .starts_with("app-")
        );
        // It reads the call at once, to show the progress.
        assert_eq!(sent(&mut other).unwrap()["method"], "call.get");
        // A second click while it renders runs nothing.
        screen.update(cx, |s, cx| s.make_call(cx));
        assert!(sent(&mut other).is_none());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("button:minute-make-call").is_none());
    }

    #[gpui::test]
    fn minutes_with_no_script_offer_no_render(cx: &mut gpui::TestAppContext) {
        let (screen, cx, mut other, _requests) = with_minutes(cx);
        screen.update(cx, |s, cx| {
            s.call_loaded(Ok(call_get(r#"{"segments": []}"#)), cx)
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("button:minute-make-call").is_none());
        // The palette action says why, and sends nothing.
        screen.update(cx, |s, cx| s.make_call(cx));
        assert!(sent(&mut other).is_none());
        assert!(screen.read_with(cx, |s, _| matches!(
            &s.flash,
            Some(super::Flash::Failed(m)) if m.contains("no script")
        )));
    }

    #[test]
    fn a_running_render_shows_its_segments() {
        use super::call_progress;
        let info = |render| CallInfo {
            audio: false,
            render,
            no_script: false,
        };
        assert_eq!(
            call_progress(&info(Some((3, 12))), false).as_deref(),
            Some("Making the call: segment 3 of 12…")
        );
        assert_eq!(
            call_progress(&info(None), true).as_deref(),
            Some("Making the call…")
        );
        assert_eq!(call_progress(&info(None), false), None);
    }
}
