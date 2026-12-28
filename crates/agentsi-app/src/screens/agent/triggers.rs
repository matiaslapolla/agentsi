//! The part "Triggers": when the agent starts by itself, its limits and its last runs. An
//! automatic run only reads.

use agentsi_proto::agents_api::{CiResult, Trigger};
use agentsi_proto::triggers_api::{
    AgentTriggers, Mark, RunState, TriggerRun, TriggersLimitsParams, TriggersLimitsSet,
    TriggersMark, TriggersMarkParams, TriggersRunRef, TriggersSet, TriggersSetParams, TriggersStop,
    TriggersSwitch, TriggersSwitchParams, TriggersTry, TriggersTryParams,
};
use agentsi_ui::kit::{
    self, Button, Choice, CopyButton, Field, Gap, Line, Select, Text, Work, layout,
};
use gpui_kit::*;

use super::{AgentScreen, Ask, quiet_line, said_by_agent, words};
use crate::screens::detail;
use crate::screens::parts::Flash;

const READ_ONLY: &str = "An automatic run only reads. It changes nothing in the project, also \
when the agent has the permission Work.";

const KINDS: [&str; 4] = ["At a time", "On a commit", "On a check", "On a new ticket"];

fn new_trigger(kind: usize) -> Trigger {
    match kind {
        0 => Trigger::Schedule {
            days: Vec::new(),
            at: "09:00".into(),
        },
        1 => Trigger::Commit { branch: None },
        2 => Trigger::Ci {
            result: CiResult::Failed,
        },
        _ => Trigger::Ticket {},
    }
}

/// The fields of the limits, made again when the limits change.
pub(super) struct Limits {
    stamp: (u32, u64, u64, u32, bool),
    starts: Line,
    /// Dollars for Claude, tokens for Codex.
    cap: Line,
    minutes: Line,
}

impl AgentScreen {
    fn fill_limits(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(t) = self.own_triggers() else {
            self.limits = None;
            return;
        };
        let l = t.limits;
        let codex = t.provider.experimental;
        let stamp = (l.starts_a_day, l.usd.to_bits(), l.tokens, l.minutes, codex);
        if self.limits.as_ref().is_some_and(|f| f.stamp == stamp) {
            return;
        }
        let cap = if codex {
            l.tokens.to_string()
        } else {
            format!("{:.2}", l.usd)
        };
        let mut field = |value: String| {
            let input = kit::line("", window, cx);
            input.update(cx, |s, cx| s.set_value(value, window, cx));
            input
        };
        self.limits = Some(Limits {
            stamp,
            starts: field(l.starts_a_day.to_string()),
            cap: field(cap),
            minutes: field(l.minutes.to_string()),
        });
    }

    fn save_limits(&mut self, cx: &mut Context<Self>) {
        let (Some(fields), Some(t)) = (&self.limits, self.own_triggers()) else {
            return;
        };
        let text = |l: &Line| l.read(cx).value().trim().to_string();
        let codex = t.provider.experimental;
        let starts = text(&fields.starts).parse::<u32>();
        let minutes = text(&fields.minutes).parse::<u32>();
        let cap = text(&fields.cap);
        let usd = (!codex).then(|| cap.parse::<f64>());
        let tokens = codex.then(|| cap.parse::<u64>());
        let (Ok(starts), Ok(minutes), None | Some(Ok(_)), None | Some(Ok(_))) =
            (starts, minutes, &usd, &tokens)
        else {
            return self.fail("A limit is a number.", cx);
        };
        let params = TriggersLimitsParams {
            product: self.product.clone(),
            agent: self.id.clone(),
            starts_a_day: Some(starts),
            usd: usd.and_then(Result::ok),
            tokens: tokens.and_then(Result::ok),
            minutes: Some(minutes),
        };
        self.send::<TriggersLimitsSet>(params, cx, |this, _, cx| {
            this.flash = Some(Flash::Done("Saved the limits.".into()));
            this.read_triggers(cx);
        });
    }

    fn set_trigger(&mut self, trigger: Trigger, on: bool, cx: &mut Context<Self>) {
        let params = TriggersSetParams {
            product: self.product.clone(),
            agent: self.id.clone(),
            trigger: Some(trigger),
            on,
        };
        self.send::<TriggersSet>(params, cx, |this, r, _| this.triggers.settle(Ok(r)));
    }

    fn set_switch(&mut self, on: bool, cx: &mut Context<Self>) {
        let params = TriggersSwitchParams { on: Some(on) };
        self.send::<TriggersSwitch>(params, cx, |this, _, cx| this.read_triggers(cx));
    }

    /// Runs the saved agent once. The answer comes when the run ends, and the list of runs
    /// shows it while it runs.
    pub(super) fn run_trigger(&mut self, cx: &mut Context<Self>) {
        let params = TriggersTryParams {
            product: self.product.clone(),
            agent: self.id.clone(),
        };
        let call = self.core.read(cx).link.call::<TriggersTry>(&params);
        self.flash = None;
        cx.spawn(async move |this, cx| {
            let result = call.await;
            let _ = this.update(cx, |this, cx| {
                if let Err(e) = result {
                    this.flash = Some(Flash::Failed(format!("No try: {e}")));
                }
                this.read_runs(cx);
                this.read_triggers(cx);
                cx.notify();
            });
        })
        .detach();
        self.read_runs(cx);
        cx.notify();
    }

    fn stop_run(&mut self, id: i64, cx: &mut Context<Self>) {
        self.send::<TriggersStop>(TriggersRunRef { id }, cx, |this, _, cx| this.read_runs(cx));
    }

    fn mark_run(&mut self, id: i64, mark: Mark, cx: &mut Context<Self>) {
        let params = TriggersMarkParams { id, mark };
        self.send::<TriggersMark>(params, cx, |this, _, cx| this.read_runs(cx));
    }

    /// The fields of each trigger of the content, with "Add a trigger".
    pub(super) fn trigger_editors(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(form) = &self.form else {
            return Vec::new();
        };
        let triggers = self.draft(cx).content.triggers;
        let saved = self.saved_content().map(|c| c.triggers).unwrap_or_default();
        let mut parts = vec![
            layout::column(Gap::Small)
                .child(Text::heading("When it starts by itself"))
                .child(layout::said(Work::NeedsYou, READ_ONLY))
                .into_any_element(),
        ];
        for (i, t) in triggers.iter().enumerate() {
            let mut block = layout::column(Gap::Small).child(Text::ui(words::trigger(t)).strong());
            let field = form.triggers.get(i).and_then(|f| f.as_ref());
            match t {
                Trigger::Schedule { days, at } => {
                    block = block.child(self.days(i, days, cx));
                    if let Some(input) = field {
                        block = block
                            .child(Field::line(("agent-at", i), "Time", input).error(
                                (!words::is_time(at)).then_some("A time looks like 09:00."),
                            ));
                    }
                }
                Trigger::Commit { .. } => {
                    if let Some(input) = field {
                        block = block.child(
                            Field::line(("agent-branch", i), "Branch", input)
                                .hint("Empty: the main branch."),
                        );
                    }
                }
                Trigger::Ci { result } => {
                    let entity = cx.entity();
                    let all = [CiResult::Failed, CiResult::Passed, CiResult::Any];
                    block = block.child(Choice::one_of(
                        ("agent-ci", i),
                        "The check",
                        ["Fails", "Passes", "Ends"],
                        all.iter().position(|r| r == result).unwrap_or(0),
                        move |n, _, cx| {
                            entity.update(cx, |this, cx| {
                                this.edit(cx, |d| {
                                    if let Some(Trigger::Ci { result }) =
                                        d.content.triggers.get_mut(i)
                                    {
                                        *result = all[n];
                                    }
                                })
                            })
                        },
                    ));
                }
                Trigger::Ticket {} => {}
            }
            if !self.is_new() {
                block = block.child(self.on_switch(i, t, saved.contains(t), cx));
            }
            let entity = cx.entity();
            block = block.child(layout::line(Gap::Small).child(
                Button::quiet(("agent-remove", i), "Remove").on_press(move |_, cx| {
                    entity.update(cx, |this, cx| {
                        this.edit(cx, |d| {
                            if i < d.content.triggers.len() {
                                d.content.triggers.remove(i);
                            }
                        });
                        this.reset += 1;
                    })
                }),
            ));
            parts.push(block.child(layout::separator()).into_any_element());
        }
        let entity = cx.entity();
        parts.push(
            Select::new("agent-add-trigger", "Add a trigger", KINDS, None)
                .on_choose(move |n, _, cx| {
                    entity.update(cx, |this, cx| {
                        this.edit(cx, |d| d.content.triggers.push(new_trigger(n)))
                    })
                })
                .into_any_element(),
        );
        parts
    }

    /// The switch of one trigger in this project. A trigger that is not saved has none.
    fn on_switch(
        &self,
        i: usize,
        trigger: &Trigger,
        saved: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let view = self
            .own_triggers()
            .and_then(|t| t.triggers.iter().find(|v| &v.trigger == trigger));
        let Some(view) = view.filter(|_| saved) else {
            return quiet_line("Off. Save first, then turn it on.").into_any_element();
        };
        let entity = cx.entity();
        let trigger = trigger.clone();
        let mut choice = Choice::switch(
            ("agent-on", i),
            "On in this project",
            view.on,
            move |on, _, cx| {
                entity.update(cx, |this, cx| this.set_trigger(trigger.clone(), on, cx))
            },
        )
        .disabled(self.busy);
        if let Some(next) = &view.next_at {
            choice = choice.hint(format!("Next start: {}", crate::format::date_of(next)));
        }
        choice.into_any_element()
    }

    pub(super) fn triggers_part(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        self.fill_limits(window, cx);
        let entity = cx.entity();
        let Some(list) = self.triggers.value() else {
            let retry = entity.clone();
            return vec![
                detail::not_loaded(&self.triggers, "the triggers", move |_, cx| {
                    retry.update(cx, |this, cx| this.reload(cx))
                })
                .into_any_element(),
            ];
        };
        let switch = entity.clone();
        let mut parts = vec![
            Choice::switch(
                "agent-all-triggers",
                "All triggers",
                list.enabled,
                move |on, _, cx| switch.update(cx, |this, cx| this.set_switch(on, cx)),
            )
            .hint("Off stops the triggers of all agents, in all projects.")
            .into_any_element(),
        ];
        if let Some(t) = self.own_triggers() {
            parts.push(state_of(t).into_any_element());
        }
        parts.extend(self.trigger_editors(cx));
        parts.extend(self.limits_part(cx));
        let dirty = self.dirty(cx);
        let has = self.own_triggers().is_some();
        let running = self
            .runs
            .value()
            .is_some_and(|r| r.iter().any(|r| r.state == RunState::Running));
        let ask = entity.clone();
        let mut try_it = layout::column(Gap::Small)
            .child(Text::heading("Try it"))
            .child(quiet_line(
                "Runs the saved agent once now, as a trigger would, with the same limits.",
            ))
            .child(
                layout::line(Gap::Small).child(
                    Button::secondary("agent-trigger-try", "Try (costs money)")
                        .loading(running)
                        .disabled(dirty || !has)
                        .on_press(move |_, cx| {
                            ask.update(cx, |this, cx| this.set_ask(Some(Ask::TriggerTry), cx))
                        }),
                ),
            );
        if dirty {
            try_it = try_it.child(quiet_line("Save your changes first."));
        } else if !has {
            try_it = try_it.child(quiet_line("Add a trigger and save first."));
        }
        parts.push(try_it.into_any_element());
        parts.extend(self.runs_part(cx));
        parts
    }

    fn limits_part(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (fields, t) = (self.limits.as_ref()?, self.own_triggers()?);
        let codex = t.provider.experimental;
        let cap = if codex {
            "Most tokens of one run"
        } else {
            "Most dollars of one run"
        };
        let entity = cx.entity();
        let mut block = layout::column(Gap::Small)
            .child(Text::heading("Limits"))
            .child(Field::line(
                "agent-starts",
                "Most starts in a day",
                &fields.starts,
            ))
            .child(Field::line("agent-cap", cap, &fields.cap))
            .child(Field::line(
                "agent-minutes",
                "Most minutes of one run",
                &fields.minutes,
            ));
        if codex {
            block = block.child(quiet_line("Codex has a token cap and no cost cap."));
        }
        Some(
            block
                .child(
                    layout::line(Gap::Small).child(
                        Button::secondary("agent-limits", "Save the limits").on_press(
                            move |_, cx| entity.update(cx, |this, cx| this.save_limits(cx)),
                        ),
                    ),
                )
                .into_any_element(),
        )
    }

    fn runs_part(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut parts = vec![Text::heading("Last runs").into_any_element()];
        let entity = cx.entity();
        let Some(runs) = self.runs.value() else {
            parts.push(
                detail::not_loaded(&self.runs, "the runs", move |_, cx| {
                    entity.update(cx, |this, cx| this.reload(cx))
                })
                .inline()
                .into_any_element(),
            );
            return parts;
        };
        if runs.is_empty() {
            parts.push(quiet_line("No run yet.").into_any_element());
        }
        // A run that waits for the owner stays in view, also after many runs since.
        let core = self.core.read(cx);
        let waiting: Vec<TriggerRun> = core
            .runs
            .iter()
            .filter(|r| r.agent == self.id && r.product == self.product)
            .filter(|r| runs.iter().all(|x| x.id != r.id))
            .cloned()
            .collect();
        for (i, run) in runs.clone().iter().chain(&waiting).enumerate() {
            parts.push(self.run(i, run, cx));
        }
        parts
    }

    fn run(&self, i: usize, run: &TriggerRun, cx: &mut Context<Self>) -> AnyElement {
        let mut head = format!(
            "{} · {}",
            words::run_state(run.state),
            crate::format::date_of(&run.started_at)
        );
        if run.state != RunState::Running {
            head.push_str(" · ");
            head.push_str(&words::cost(run.cost_usd, run.tokens));
        }
        if let Some(mark) = run.mark {
            head.push_str(" · ");
            head.push_str(words::mark(mark));
        }
        let mut block = layout::column(Gap::Small).child(Text::ui(head).strong());
        for reason in &run.reasons {
            block = block.child(quiet_line(reason_text(reason)));
        }
        if let Some(message) = &run.message {
            block = block.child(layout::said(Work::Failed, message.clone()));
        }
        if let Some(answer) = &run.answer
            && run.state != RunState::Nothing
        {
            block = block.child(said_by_agent(answer.clone()));
        }
        let id = run.id;
        let button = |key: &'static str, label: &'static str, mark: Option<Mark>| {
            let entity = cx.entity();
            Button::secondary((key, i), label).on_press(move |_, cx| {
                entity.update(cx, |this, cx| match mark {
                    Some(mark) => this.mark_run(id, mark, cx),
                    None => this.stop_run(id, cx),
                })
            })
        };
        let mut actions = layout::line(Gap::Small);
        if run.state == RunState::Running {
            actions = actions.child(button("run-stop", "Stop", None));
        } else if run.mark.is_none() && run.state == RunState::Done {
            actions = actions
                .child(button("run-approve", "Approve", Some(Mark::Approved)))
                .child(button("run-reject", "Reject", Some(Mark::Rejected)))
                .child(button("run-seen", "Seen", Some(Mark::Seen)));
        } else if run.mark.is_none() && !matches!(run.state, RunState::Nothing | RunState::Stopped)
        {
            actions = actions.child(button("run-seen", "Seen", Some(Mark::Seen)));
        }
        if let Some(answer) = run.answer.clone().filter(|_| run.state == RunState::Done) {
            actions = actions.child(CopyButton::new(("run-copy", i), answer));
        }
        block
            .child(actions)
            .child(layout::separator())
            .into_any_element()
    }
}

fn state_of(t: &AgentTriggers) -> Div {
    let mut block = layout::column(Gap::Small).child(quiet_line(format!(
        "{} Starts today: {} of {}.",
        t.state.message, t.starts_today, t.limits.starts_a_day
    )));
    if let Some(note) = &t.note {
        block = block.child(layout::said(Work::NeedsYou, note.clone()));
    }
    block
}

fn reason_text(r: &agentsi_proto::triggers_api::Reason) -> String {
    use agentsi_proto::triggers_api::Reason;
    match r {
        Reason::Schedule { text }
        | Reason::Commit { text }
        | Reason::Ci { text }
        | Reason::Ticket { text }
        | Reason::Try { text } => text.clone(),
    }
}
