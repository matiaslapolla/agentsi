//! The part "Learning": what the agent learned in this project, from what, and the changes of the
//! owner. The owner edits or deletes one item, and turns the learning off.

use agentsi_proto::learning_api::{
    LearnedFrom, LearnedItem, LearnedKind, LearningDelete, LearningDeleteParams, LearningEdit,
    LearningEditParams, LearningResult, LearningSet, LearningSetParams,
};
use agentsi_ui::kit::{self, Button, Choice, Field, Gap, Text, layout};
use gpui_kit::*;

use super::{AgentScreen, Ask, quiet_line, said_by_agent, words};
use crate::nav::Nav;
use crate::screens::ScreenSpec;
use crate::screens::detail;
use crate::screens::parts::Flash;

const ON: &str = "On: it notes what it learns from meetings and from your verdicts, and it uses \
those notes.";
const OFF: &str = "Off: it writes nothing new, and no meeting, chat, question or trigger of this \
agent gets the stored notes. Nothing is deleted. On again uses them again.";

/// Where an item comes from, and the screen that shows it.
fn origin(product: &str, from: &LearnedFrom) -> (String, Option<(&'static str, ScreenSpec)>) {
    let word = match from.kind {
        LearnedKind::Meeting => "Meeting",
        LearnedKind::Decision => "Decision",
        LearnedKind::Reflection => "Reflection",
    };
    let text = format!("{word}: {}", from.text);
    let open = match (&from.minutes, &from.thread) {
        (Some(m), _) => Some(("Open the meeting", ScreenSpec::minute(product, m))),
        (None, Some(t)) => Some(("Open the chat", ScreenSpec::chat(product, t))),
        (None, None) => from
            .decision
            .map(|_| ("Open the decisions", ScreenSpec::desk(product))),
    };
    (text, open)
}

impl AgentScreen {
    fn learned(&mut self, r: Result<LearningResult, String>) {
        self.learning.settle(r);
    }

    fn set_learning(&mut self, on: bool, cx: &mut Context<Self>) {
        let params = LearningSetParams {
            product: self.product.clone(),
            agent: self.id.clone(),
            on,
        };
        self.send::<LearningSet>(params, cx, |this, _, cx| this.read_learning(cx));
    }

    fn start_edit(&mut self, item: &LearnedItem, window: &mut Window, cx: &mut Context<Self>) {
        let input = kit::line("What it learned", window, cx);
        input.update(cx, |s, cx| s.set_value(item.text.clone(), window, cx));
        let focus = input.focus_handle(cx);
        window.defer(cx, move |window, cx| window.focus(&focus, cx));
        self.editing = Some((item.id.clone(), input));
        cx.notify();
    }

    fn save_item(&mut self, cx: &mut Context<Self>) {
        let Some((item, input)) = &self.editing else {
            return;
        };
        let text = input.read(cx).value().trim().to_string();
        if text.is_empty() {
            return self.fail("Write the text, or delete the item.", cx);
        }
        let params = LearningEditParams {
            product: self.product.clone(),
            agent: self.id.clone(),
            item: item.clone(),
            text,
        };
        self.send::<LearningEdit>(params, cx, |this, r, _| {
            this.editing = None;
            this.learned(Ok(r));
            this.flash = Some(Flash::Done("Saved.".into()));
        });
    }

    pub(super) fn forget(&mut self, item: String, cx: &mut Context<Self>) {
        let params = LearningDeleteParams {
            product: self.product.clone(),
            agent: self.id.clone(),
            item,
        };
        self.send::<LearningDelete>(params, cx, |this, r, _| {
            this.learned(Ok(r));
            this.flash = Some(Flash::Done("Deleted.".into()));
        });
    }

    fn item(&self, i: usize, item: &LearnedItem, cx: &mut Context<Self>) -> AnyElement {
        let entity = cx.entity();
        let mut block = layout::column(Gap::Small);
        let editing = self.editing.as_ref().filter(|(id, _)| *id == item.id);
        match editing {
            Some((_, input)) => {
                let (save, cancel, escape) = (entity.clone(), entity.clone(), entity.clone());
                block = block
                    .child(
                        Field::line(("learned-text", i), "What it learned", input).on_cancel(
                            move |_, cx| {
                                escape.update(cx, |this, cx| {
                                    this.editing = None;
                                    cx.notify();
                                })
                            },
                        ),
                    )
                    .child(
                        layout::line(Gap::Small)
                            .child(Button::primary(("learned-save", i), "Save").on_press(
                                move |_, cx| save.update(cx, |this, cx| this.save_item(cx)),
                            ))
                            .child(Button::secondary(("learned-cancel", i), "Cancel").on_press(
                                move |_, cx| {
                                    cancel.update(cx, |this, cx| {
                                        this.editing = None;
                                        cx.notify();
                                    })
                                },
                            )),
                    );
            }
            None => block = block.child(said_by_agent(item.text.clone())),
        }
        let edited = item
            .edited
            .as_ref()
            .map(|_| " · edited by you")
            .unwrap_or_default();
        block = block.child(quiet_line(format!(
            "Learned {}{edited}",
            crate::format::date_of(&item.at)
        )));
        let mut actions = layout::line(Gap::Small);
        for (n, from) in item.from.iter().enumerate() {
            let (text, open) = origin(&self.product, from);
            block = block.child(quiet_line(text));
            if let Some(why) = &from.why {
                block = block.child(quiet_line(why.clone()));
            }
            if let Some((label, spec)) = open {
                actions = actions.child(
                    Button::secondary(("learned-open", i * 100 + n), label)
                        .on_press(move |_, cx| Nav::open(cx, spec.clone())),
                );
            }
        }
        if editing.is_none() {
            let (edit, forget) = (entity.clone(), entity);
            let (one, id) = (item.clone(), item.id.clone());
            actions = actions
                .child(Button::secondary(("learned-edit", i), "Edit").on_press(
                    move |window, cx| edit.update(cx, |this, cx| this.start_edit(&one, window, cx)),
                ))
                .child(
                    Button::danger(("learned-delete", i), "Delete").on_press(move |_, cx| {
                        forget.update(cx, |this, cx| {
                            this.set_ask(Some(Ask::Forget(id.clone())), cx)
                        })
                    }),
                );
        }
        block
            .child(actions)
            .child(layout::separator())
            .into_any_element()
    }

    pub(super) fn learning_part(
        &mut self,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let entity = cx.entity();
        let retry = entity.clone();
        let retry =
            move |_: &mut Window, cx: &mut App| retry.update(cx, |this, cx| this.reload(cx));
        let Some(l) = self.learning.value().cloned() else {
            return vec![
                detail::not_loaded(&self.learning, "what it learned", retry).into_any_element(),
            ];
        };
        let mut parts: Vec<AnyElement> = Vec::new();
        parts.extend(
            detail::stale(&self.learning, &self.core, cx, retry).map(IntoElement::into_any_element),
        );
        let switch = entity.clone();
        parts.push(
            Choice::switch(
                "agent-learning",
                "Learning in this project",
                l.on,
                move |on, _, cx| switch.update(cx, |this, cx| this.set_learning(on, cx)),
            )
            .hint(if l.on { ON } else { OFF })
            .disabled(self.busy)
            .into_any_element(),
        );
        parts.push(
            layout::column(Gap::Small)
                .child(Text::heading("Your verdicts"))
                .child(Text::ui(words::share(&l.decisions)))
                .into_any_element(),
        );
        parts.push(Text::heading("What it learned").into_any_element());
        if l.items.is_empty() {
            let back = entity.clone();
            parts.push(
                detail::empty(
                    "It has learned nothing here yet. It learns from meetings and verdicts.",
                    Button::secondary("learned-none", "Back to the agent").on_press(
                        move |_, cx| {
                            back.update(cx, |this, cx| this.open_part(super::Part::Definition, cx))
                        },
                    ),
                )
                .inline()
                .into_any_element(),
            );
        }
        for (i, item) in l.items.iter().enumerate() {
            parts.push(self.item(i, item, cx));
        }
        if !l.changes.is_empty() {
            parts.push(Text::heading("Your changes").into_any_element());
            for c in &l.changes {
                let what = match &c.after {
                    Some(after) => format!("Changed “{}” to “{after}”", c.before),
                    None => format!("Deleted “{}”", c.before),
                };
                parts.push(
                    layout::column(Gap::Tight)
                        .child(Text::ui(what))
                        .child(quiet_line(crate::format::date_of(&c.at)))
                        .into_any_element(),
                );
            }
        }
        parts
    }
}
