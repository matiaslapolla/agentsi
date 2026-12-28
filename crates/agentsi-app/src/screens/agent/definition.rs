//! The part "Agent": the definition, the one sentence of a new agent, and the try.

use agentsi_proto::agents_api::{
    Access, ProviderId, ProviderStateKind, ProviderView, Trigger, Weekday,
};
use agentsi_ui::kit::{
    self, Area, Button, Choice, CopyButton, Field, Gap, Line, Select, Text, Work, layout,
};
use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::*;

use super::{AgentScreen, Ask, Part, quiet_line, said_by_agent, words};

/// The fields of the form. They are made again when the content changes from outside them.
pub(super) struct Form {
    name: Line,
    purpose: Line,
    prompt: Area,
    tokens: Line,
    sentence: Line,
    question: Line,
    /// For each trigger: the time of a schedule, or the branch of a commit.
    pub(super) triggers: Vec<Option<Line>>,
    pub(super) stamp: (u64, u64, u32, usize),
    _subscriptions: Vec<Subscription>,
}

impl Form {
    /// The text of the field of the name.
    #[cfg(test)]
    pub(super) fn name(&self, cx: &App) -> String {
        self.name.read(cx).value().to_string()
    }
}

fn line(example: &str, value: &str, window: &mut Window, cx: &mut Context<AgentScreen>) -> Line {
    let input = kit::line(SharedString::from(example.to_string()), window, cx);
    input.update(cx, |s: &mut InputState, cx| {
        s.set_value(value.to_string(), window, cx)
    });
    input
}

/// Calls `change` with the text of `input` on each edit of the owner.
fn on_text(
    input: &Line,
    window: &mut Window,
    cx: &mut Context<AgentScreen>,
    change: impl Fn(&mut AgentScreen, String, &mut Context<AgentScreen>) + 'static,
) -> Subscription {
    cx.subscribe_in(input, window, move |this, input, e: &InputEvent, _, cx| {
        if let InputEvent::Change = e {
            let text = input.read(cx).value().to_string();
            change(this, text, cx);
        }
    })
}

impl AgentScreen {
    /// Makes the fields, when there are none or their content came from elsewhere.
    pub(super) fn fill_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let draft = self.draft(cx);
        let revision = self.revision(cx);
        let version = self.agent().map_or(0, |a| a.agent.version);
        // The changes of the owner stay in the fields when the saved agent moves on.
        let version = if self.dirty(cx) {
            draft.base_version.unwrap_or(0)
        } else {
            version
        };
        let c = &draft.content;
        let stamp = (self.reset, revision, version, c.triggers.len());
        if self.form.as_ref().is_some_and(|f| f.stamp == stamp) {
            return;
        }
        let name = line("Release watcher", &c.name, window, cx);
        let purpose = line("What it is for, in one line", &c.purpose, window, cx);
        let prompt = kit::area("Who it is, its job and its rules", window, cx);
        prompt.update(cx, |s: &mut TextareaState, cx| {
            s.set_value(c.prompt.clone(), window, cx)
        });
        let tokens = c.turn_tokens.map(|n| n.to_string()).unwrap_or_default();
        let tokens = line("400000", &tokens, window, cx);
        let sentence = line(
            "Tell me if the next release is safe to ship",
            &draft.sentence,
            window,
            cx,
        );
        let question = line("What would you check today?", &self.asked, window, cx);
        let mut subscriptions = vec![
            on_text(&question, window, cx, |this, text, _| this.asked = text),
            on_text(&name, window, cx, |this, text, cx| {
                this.edit(cx, |d| d.content.name = text)
            }),
            on_text(&purpose, window, cx, |this, text, cx| {
                this.edit(cx, |d| d.content.purpose = text)
            }),
            on_text(&tokens, window, cx, |this, text, cx| {
                let digits: String = text.chars().filter(char::is_ascii_digit).collect();
                // Text that is no number stays wrong, so Save says it.
                let n = (!text.trim().is_empty()).then(|| digits.parse().unwrap_or(0));
                this.edit(cx, |d| d.content.turn_tokens = n)
            }),
            on_text(&sentence, window, cx, |this, text, cx| {
                this.edit(cx, |d| d.sentence = text)
            }),
        ];
        subscriptions.push(cx.subscribe(&prompt, |this, input, e: &InputEvent, cx| {
            if let InputEvent::Change = e {
                let text = input.read(cx).value().to_string();
                this.edit(cx, |d| d.content.prompt = text)
            }
        }));
        let mut triggers = Vec::new();
        for (i, t) in c.triggers.iter().enumerate() {
            let input = match t {
                Trigger::Schedule { at, .. } => Some(line("09:00", at, window, cx)),
                Trigger::Commit { branch } => {
                    Some(line("main", branch.as_deref().unwrap_or(""), window, cx))
                }
                Trigger::Ci { .. } | Trigger::Ticket {} => None,
            };
            if let Some(input) = &input {
                subscriptions.push(on_text(input, window, cx, move |this, text, cx| {
                    this.edit(cx, |d| match d.content.triggers.get_mut(i) {
                        Some(Trigger::Schedule { at, .. }) => *at = text.trim().to_string(),
                        Some(Trigger::Commit { branch }) => {
                            let text = text.trim();
                            *branch = (!text.is_empty()).then(|| text.to_string());
                        }
                        _ => {}
                    })
                }));
            }
            triggers.push(input);
        }
        self.form = Some(Form {
            name,
            purpose,
            prompt,
            tokens,
            sentence,
            question,
            triggers,
            stamp,
            _subscriptions: subscriptions,
        });
    }

    /// The question in the field of the try.
    pub(super) fn question(&self, cx: &App) -> String {
        self.form
            .as_ref()
            .map(|f| f.question.read(cx).value().to_string())
            .unwrap_or_default()
    }

    pub(super) fn definition(&self, _: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(form) = &self.form else {
            return Vec::new();
        };
        let draft = self.draft(cx);
        let c = draft.content.clone();
        let entity = cx.entity();
        let mut parts: Vec<AnyElement> = Vec::new();
        if self.is_new() {
            parts.extend(self.start(form, cx));
        }
        parts.push(Field::line("agent-name", "Name", &form.name).into_any_element());
        parts.push(Field::line("agent-purpose", "Purpose", &form.purpose).into_any_element());
        parts.extend(self.provider(form, cx));
        parts.push(
            Field::area("agent-prompt", "Prompt", &form.prompt)
                .hint("The whole instruction that the model reads.")
                .into_any_element(),
        );
        let access = entity.clone();
        parts.push(
            layout::column(Gap::Small)
                .child(Choice::one_of(
                    "agent-access",
                    "Permission",
                    ["Read", "Work"],
                    usize::from(c.access == Access::Work),
                    move |i, _, cx| {
                        let a = [Access::Read, Access::Work][i];
                        access.update(cx, |this, cx| this.edit(cx, |d| d.content.access = a))
                    },
                ))
                .child(quiet_line(words::ACCESS_READ))
                .child(quiet_line(words::ACCESS_WORK))
                .into_any_element(),
        );
        if self.is_new() {
            let scope = entity.clone();
            parts.push(
                Choice::one_of(
                    "agent-scope",
                    "Works for",
                    ["This project", "All projects"],
                    usize::from(draft.for_all),
                    move |i, _, cx| {
                        scope.update(cx, |this, cx| this.edit(cx, |d| d.for_all = i == 1))
                    },
                )
                .into_any_element(),
            );
        }
        let join = entity.clone();
        parts.push(
            Choice::switch(
                "agent-join",
                "In the meetings of this project",
                self.joins(cx),
                move |on, _, cx| join.update(cx, |this, cx| this.set_join(on, cx)),
            )
            .hint("It answers each @all question.")
            .disabled(self.busy)
            .into_any_element(),
        );
        if self.is_new() {
            parts.extend(self.trigger_editors(cx));
        } else {
            parts.push(self.memory(cx));
            let count = c.triggers.len();
            let open = entity.clone();
            parts.push(
                layout::column(Gap::Small)
                    .child(Text::heading("Triggers"))
                    .child(quiet_line(match count {
                        0 => "It starts only when you ask.".to_string(),
                        1 => format!("{}.", words::trigger(&c.triggers[0])),
                        n => format!("{n} triggers."),
                    }))
                    .child(layout::line(Gap::Small).child(
                        Button::secondary("agent-open-triggers", "Edit the triggers").on_press(
                            move |_, cx| {
                                open.update(cx, |this, cx| this.open_part(Part::Triggers, cx))
                            },
                        ),
                    ))
                    .into_any_element(),
            );
        }
        parts.extend(self.try_it(form, cx));
        if self.is_new() {
            let save = entity.clone();
            parts.push(
                layout::line(Gap::Small)
                    .child(
                        Button::primary("agent-save-end", "Save the agent")
                            .disabled(!self.dirty(cx))
                            .loading(self.busy)
                            .on_press(move |_, cx| save.update(cx, |this, cx| this.save(cx))),
                    )
                    .into_any_element(),
            );
        }
        parts
    }

    /// The two ways to start a new agent: a template, or one sentence.
    fn start(&self, form: &Form, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let draft = self.draft(cx);
        let paid = self
            .key()
            .and_then(|k| self.drafts.read(cx).paid(&k).cloned())
            .unwrap_or_default();
        let templates = self.templates.value().cloned().unwrap_or_default();
        let chosen = draft
            .template
            .as_ref()
            .and_then(|t| templates.iter().position(|x| &x.id == t))
            .map_or(0, |i| i + 1);
        let names: Vec<String> = std::iter::once("Nothing".to_string())
            .chain(
                templates
                    .iter()
                    .map(|t| format!("{} ({})", t.content.name, t.id)),
            )
            .collect();
        let entity = cx.entity();
        let pick = entity.clone();
        let mut select = Select::new("agent-template", "Start from", names, Some(chosen))
            .on_choose(move |i, _, cx| {
                let template = i.checked_sub(1).and_then(|i| templates.get(i).cloned());
                pick.update(cx, |this, cx| this.start_template(template, cx))
            });
        if self.templates.value().is_none() {
            select = match self.templates.error() {
                Some(why) => {
                    let retry = entity.clone();
                    select.error(why.to_string(), move |_, cx| {
                        retry.update(cx, |this, cx| this.reload(cx))
                    })
                }
                None => select.loading(),
            };
        }
        let ask = entity.clone();
        let mut parts = vec![
            select.into_any_element(),
            Field::line(
                "agent-sentence",
                "Or say what you want in one sentence",
                &form.sentence,
            )
            .hint("AgentSI writes a name, a prompt and triggers. You edit them.")
            .into_any_element(),
            layout::line(Gap::Small)
                .child(
                    Button::secondary("agent-draft", "Draft (costs money)")
                        .loading(paid.drafting)
                        .disabled(draft.sentence.trim().is_empty())
                        .on_press(move |_, cx| {
                            ask.update(cx, |this, cx| this.set_ask(Some(Ask::Draft), cx))
                        }),
                )
                .into_any_element(),
        ];
        if let Some(cost) = &paid.draft_cost
            && draft.drafted
        {
            let tokens = cost.usage.input_tokens + cost.usage.output_tokens;
            parts.push(
                quiet_line(format!(
                    "The draft is below. It cost {}. Nothing is saved yet.",
                    words::cost(cost.cost_usd, tokens)
                ))
                .into_any_element(),
            );
        }
        if let Some(why) = paid
            .failed
            .filter(|_| paid.trying.is_none() && paid.answer.is_none())
        {
            parts.push(layout::said(Work::Failed, why).into_any_element());
        }
        parts
    }

    fn provider(&self, form: &Form, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let c = self.draft(cx).content;
        let entity = cx.entity();
        let pick = entity.clone();
        let chosen = ProviderId::ALL.iter().position(|p| *p == c.provider);
        let mut parts = vec![
            Select::new(
                "agent-provider",
                "Provider",
                ProviderId::ALL.map(ProviderId::label),
                chosen,
            )
            .on_choose(move |i, _, cx| {
                let provider = ProviderId::ALL[i];
                pick.update(cx, |this, cx| {
                    this.edit(cx, |d| {
                        if d.content.provider != provider {
                            d.content.provider = provider;
                            // A model belongs to its provider.
                            d.content.model = None;
                            d.content.effort = None;
                            d.content.turn_tokens = None;
                        }
                    })
                })
            })
            .into_any_element(),
        ];
        let view: Option<&ProviderView> = self
            .providers
            .value()
            .and_then(|p| p.iter().find(|p| p.provider.id == c.provider));
        if let Some(state) = view.map(|v| &v.state)
            && let Some(why) = state.message.clone()
            && state.kind != ProviderStateKind::Ready
        {
            let again = entity.clone();
            parts.push(
                layout::column(Gap::Small)
                    .child(layout::said(Work::Failed, why))
                    .child(
                        layout::line(Gap::Small).child(
                            Button::secondary("agent-recheck", "Check again").on_press(
                                move |_, cx| again.update(cx, |this, cx| this.recheck(cx)),
                            ),
                        ),
                    )
                    .into_any_element(),
            );
        }
        let models = view.map(|v| v.models.as_slice()).unwrap_or_default();
        let mut ids: Vec<Option<String>> = vec![None];
        let mut names = vec!["The default of the provider".to_string()];
        for m in models {
            ids.push(Some(m.id.clone()));
            names.push(m.name.clone());
        }
        // A model that the provider does not list now stays as it is.
        if c.model.is_some() && !ids.contains(&c.model) {
            ids.push(c.model.clone());
            names.push(c.model.clone().unwrap_or_default());
        }
        let chosen = ids.iter().position(|m| *m == c.model);
        let pick = entity.clone();
        let mut model =
            Select::new("agent-model", "Model", names, chosen).on_choose(move |i, _, cx| {
                let model = ids[i].clone();
                pick.update(cx, |this, cx| this.edit(cx, |d| d.content.model = model))
            });
        if self.providers.value().is_none() && self.providers.error().is_none() {
            model = model.loading();
        }
        parts.push(model.into_any_element());
        if c.provider == ProviderId::Codex {
            parts.push(
                layout::column(Gap::Small)
                    .child(layout::said(
                        Work::NeedsYou,
                        "Codex is experimental. It has a token cap and no cost cap.",
                    ))
                    .child(
                        Field::line("agent-tokens", "Token limit of one answer", &form.tokens)
                            .hint("Input included. Empty: 400,000."),
                    )
                    .into_any_element(),
            );
        }
        parts
    }

    fn memory(&self, cx: &mut Context<Self>) -> AnyElement {
        let entity = cx.entity();
        let text = match self.learning.value() {
            Some(l) if !l.on => "Learning is off.".to_string(),
            Some(l) => match l.items.len() {
                0 => "It remembers nothing yet.".to_string(),
                1 => "It remembers 1 thing in this project.".to_string(),
                n => format!("It remembers {n} things in this project."),
            },
            None => "What it learned in this project.".to_string(),
        };
        layout::column(Gap::Small)
            .child(Text::heading("Memory"))
            .child(quiet_line(text))
            .child(layout::line(Gap::Small).child(
                Button::secondary("agent-open-learning", "See what it learned").on_press(
                    move |_, cx| entity.update(cx, |this, cx| this.open_part(Part::Learning, cx)),
                ),
            ))
            .into_any_element()
    }

    /// One question to the content on the screen.
    fn try_it(&self, form: &Form, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let paid = self
            .key()
            .and_then(|k| self.drafts.read(cx).paid(&k).cloned())
            .unwrap_or_default();
        let entity = cx.entity();
        let (ask, stop) = (entity.clone(), entity);
        let mut buttons = layout::line(Gap::Small).child(
            Button::secondary("agent-try", "Try (costs money)")
                .loading(paid.trying.is_some())
                .on_press(move |_, cx| ask.update(cx, |this, cx| this.set_ask(Some(Ask::Try), cx))),
        );
        if let Some(meeting) = paid.trying.clone() {
            buttons = buttons.child(Button::secondary("agent-try-stop", "Stop").on_press(
                move |_, cx| stop.update(cx, |this, cx| this.stop_try(meeting.clone(), cx)),
            ));
        }
        let mut parts = vec![
            layout::column(Gap::Small)
                .child(Text::heading("Try it"))
                .child(quiet_line(
                    "It answers from what is on this screen, saved or not. It only reads.",
                ))
                .child(Field::line("agent-question", "Question", &form.question))
                .child(buttons)
                .into_any_element(),
        ];
        if let Some(r) = paid.answer {
            let tokens = r.cost.usage.input_tokens + r.cost.usage.output_tokens;
            parts.push(
                layout::column(Gap::Small)
                    .child(quiet_line(format!(
                        "{} · {}",
                        r.provider.name,
                        words::cost(r.cost.cost_usd, tokens)
                    )))
                    .child(said_by_agent(r.answer.clone()))
                    .child(
                        layout::line(Gap::Small).child(CopyButton::new("agent-answer", r.answer)),
                    )
                    .into_any_element(),
            );
        } else if let Some(why) = paid.failed.filter(|_| !paid.drafting) {
            parts.push(layout::said(Work::Failed, why).into_any_element());
        }
        parts
    }

    /// The days of a schedule, as ticks.
    pub(super) fn days(&self, i: usize, days: &[Weekday], cx: &mut Context<Self>) -> Div {
        let ticks = words::DAYS.iter().enumerate().map(|(d, (day, name))| {
            let entity = cx.entity();
            let day = *day;
            Choice::check(
                ("agent-day", i * 7 + d),
                *name,
                days.is_empty() || days.contains(&day),
                move |on, _, cx| entity.update(cx, |this, cx| this.set_day(i, day, on, cx)),
            )
        });
        layout::line(Gap::Medium).children(ticks)
    }

    fn set_day(&mut self, i: usize, day: Weekday, on: bool, cx: &mut Context<Self>) {
        self.edit(cx, |d| {
            let Some(Trigger::Schedule { days, .. }) = d.content.triggers.get_mut(i) else {
                return;
            };
            // No day in the list means each day.
            let mut now: Vec<Weekday> = words::DAYS
                .iter()
                .map(|(d, _)| *d)
                .filter(|d| days.is_empty() || days.contains(d))
                .filter(|d| *d != day || on)
                .collect();
            if on && !now.contains(&day) {
                now.push(day);
                now.sort_by_key(|d| words::DAYS.iter().position(|(x, _)| x == d));
            }
            // The last day stays: a schedule with no day would mean each day.
            if !now.is_empty() {
                *days = if now.len() == words::DAYS.len() {
                    Vec::new()
                } else {
                    now
                };
            }
        });
    }
}
