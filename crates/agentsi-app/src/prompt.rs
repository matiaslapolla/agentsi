//! A small question over the window: one line of text, or one choice from a short list.
//!
//! The palette and the context menus use it, so a menu entry and its palette entry ask alike. An
//! entry of the palette that asks opens the prompt as the second step of the palette.
//!
//! A text prompt has an input, and an optional list of suggestions under it. `Enter` answers with
//! the text, or with the suggestion under the cursor after `Down`. A choice prompt has the list
//! only. `Escape` and a click outside cancel.

use agentsi_ui::kit::{self, Field, Line, Row, Text, layout};
use gpui_kit::component::input::InputEvent;
use gpui_kit::*;

/// One answer in the list of a prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub label: SharedString,
    /// The answer.
    pub value: String,
}

impl Choice {
    pub fn new(label: impl Into<SharedString>, value: impl Into<String>) -> Choice {
        Choice {
            label: label.into(),
            value: value.into(),
        }
    }
}

/// How the owner left the prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PromptEvent {
    Answer(String),
    Cancel,
}

impl EventEmitter<PromptEvent> for Prompt {}

pub struct Prompt {
    title: SharedString,
    hint: Option<SharedString>,
    input: Option<Line>,
    choices: Vec<Choice>,
    /// The suggestion under the cursor, as an index into `choices`.
    cursor: Option<usize>,
    /// The owner typed: until then the list shows each suggestion, also with a value in the input.
    edited: bool,
    focus: FocusHandle,
    /// The list, which keeps the cursor in view.
    scroll: ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl Prompt {
    /// A line of text, with `initial` in it and `suggestions` under it.
    pub fn text(
        title: impl Into<SharedString>,
        hint: impl Into<SharedString>,
        initial: &str,
        suggestions: Vec<Choice>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Prompt {
        let input = kit::line("", window, cx);
        input.update(cx, |s, cx| s.set_value(initial.to_string(), window, cx));
        let subscriptions = vec![cx.subscribe(&input, |this, _, e: &InputEvent, cx| match e {
            InputEvent::PressEnter { .. } => this.answer(cx),
            InputEvent::Change => {
                this.edited = true;
                this.cursor = None;
                cx.notify();
            }
            _ => {}
        })];
        let focus = input.focus_handle(cx);
        window.defer(cx, {
            let focus = focus.clone();
            move |window, cx| window.focus(&focus, cx)
        });
        Prompt {
            title: title.into(),
            hint: Some(hint.into()),
            input: Some(input),
            choices: suggestions,
            cursor: None,
            edited: false,
            focus,
            scroll: ScrollHandle::new(),
            _subscriptions: subscriptions,
        }
    }

    /// A list of choices, with the cursor on `current`.
    pub fn pick(
        title: impl Into<SharedString>,
        choices: Vec<Choice>,
        current: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Prompt {
        let focus = cx.focus_handle();
        window.defer(cx, {
            let focus = focus.clone();
            move |window, cx| window.focus(&focus, cx)
        });
        let prompt = Prompt {
            title: title.into(),
            hint: None,
            input: None,
            cursor: Some(current.min(choices.len().saturating_sub(1))),
            choices,
            edited: false,
            focus,
            scroll: ScrollHandle::new(),
            _subscriptions: Vec::new(),
        };
        prompt.follow_cursor(cx);
        prompt
    }

    /// A line under the list, for example while the choices load.
    pub fn with_hint(mut self, hint: impl Into<SharedString>) -> Prompt {
        self.hint = Some(hint.into());
        self
    }

    /// The choices that came after the prompt opened, with the cursor on `current`. `hint`
    /// replaces the line under the list.
    pub fn set_choices(
        &mut self,
        choices: Vec<Choice>,
        current: usize,
        hint: Option<SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.cursor = (!choices.is_empty()).then(|| current.min(choices.len() - 1));
        self.choices = choices;
        self.hint = hint;
        self.follow_cursor(cx);
        cx.notify();
    }

    /// Brings the row of the cursor into view.
    fn follow_cursor(&self, cx: &App) {
        let shown = self.shown(cx);
        if let Some(at) = shown.iter().position(|i| Some(*i) == self.cursor) {
            self.scroll.scroll_to_item(at);
        }
    }

    /// The labels of the choices, for the tests.
    #[cfg(test)]
    pub fn labels(&self) -> Vec<String> {
        self.choices.iter().map(|c| c.label.to_string()).collect()
    }

    /// The text in the input, or none for a choice prompt.
    pub fn text_value(&self, cx: &App) -> Option<String> {
        self.input.as_ref().map(|i| i.read(cx).value().to_string())
    }

    /// The suggestions that match the text, as indexes into `choices`.
    fn shown(&self, cx: &App) -> Vec<usize> {
        let typed = self
            .text_value(cx)
            .filter(|_| self.edited)
            .map(|t| t.trim().to_lowercase())
            .unwrap_or_default();
        (0..self.choices.len())
            .filter(|i| typed.is_empty() || self.choices[*i].label.to_lowercase().contains(&typed))
            .collect()
    }

    fn answer(&mut self, cx: &mut Context<Self>) {
        let value = match (self.cursor, &self.input) {
            (Some(i), _) => self.choices.get(i).map(|c| c.value.clone()),
            (None, Some(_)) => self.text_value(cx),
            (None, None) => None,
        };
        if let Some(v) = value {
            cx.emit(PromptEvent::Answer(v));
        }
    }

    fn key_down(&mut self, e: &KeyDownEvent, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        if k.modifiers.modified() {
            return;
        }
        match k.key.as_str() {
            "escape" => {
                cx.emit(PromptEvent::Cancel);
                cx.stop_propagation();
            }
            "down" | "up" => {
                let shown = self.shown(cx);
                if shown.is_empty() {
                    return;
                }
                let at = self.cursor.and_then(|c| shown.iter().position(|s| *s == c));
                let to = match (at, k.key == "down") {
                    (None, true) => 0,
                    (None, false) => shown.len() - 1,
                    (Some(i), true) => (i + 1).min(shown.len() - 1),
                    (Some(i), false) => i.saturating_sub(1),
                };
                self.cursor = Some(shown[to]);
                self.follow_cursor(cx);
                cx.stop_propagation();
                cx.notify();
            }
            "enter" if self.input.is_none() => {
                self.answer(cx);
                cx.stop_propagation();
            }
            _ => {}
        }
    }
}

impl Render for Prompt {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let me = cx.weak_entity();
        let rows = self.shown(cx).into_iter().map(|i| {
            let c = &self.choices[i];
            let (me, value) = (me.clone(), c.value.clone());
            let key = if value.is_empty() {
                "none".to_string()
            } else {
                value.clone()
            };
            div()
                .debug_selector(move || format!("prompt-choice:{key}"))
                .child(
                    Row::new(("prompt-choice", i), c.label.clone())
                        .cursor(self.cursor == Some(i))
                        .on_open(move |_, cx| {
                            let value = value.clone();
                            let _ = me.update(cx, |_, cx| cx.emit(PromptEvent::Answer(value)));
                        }),
                )
        });
        let title = self.title.clone();
        let hint = self.hint.clone();
        let (field, title, hint) = match &self.input {
            Some(input) => {
                let field = Field::line("prompt-text", title, input);
                let field = match hint {
                    Some(h) => field.hint(h),
                    None => field,
                };
                (Some(field), None, None)
            }
            None => (None, Some(Text::heading(title)), hint.map(Text::meta)),
        };
        layout::over()
            .id("prompt")
            .debug_selector(|| "prompt".into())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.emit(PromptEvent::Cancel)),
            )
            .child(
                layout::question()
                    .track_focus(&self.focus)
                    .key_context("Prompt")
                    .on_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| this.key_down(e, cx)))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .children(title)
                    .children(field)
                    .child(
                        layout::choices("prompt-choices")
                            .track_scroll(&self.scroll)
                            .children(rows),
                    )
                    .children(hint),
            )
    }
}
