//! Code, a patch or the output of a program: mono lines with a name and a copy button.
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::message::CopyButton;
use super::scale::{Gap, Type, ink, measure, radius};
use super::scroll::ScrollArea;
use super::text::{Text, Tone};
use super::touch::{Ring, bar, draw_ring, probe, stack};

/// Text in the mono font, with a name and a button that copies all of it. A long line wraps.
#[derive(IntoElement)]
pub struct Code {
    id: ElementId,
    name: SharedString,
    text: SharedString,
    diff: bool,
    fill: bool,
}

impl Code {
    pub fn new(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        text: impl Into<SharedString>,
    ) -> Code {
        Code {
            id: id.into(),
            name: name.into(),
            text: text.into(),
            diff: false,
            fill: false,
        }
    }
    /// It is a patch: the added and the removed lines have their colors.
    pub fn diff(mut self) -> Code {
        self.diff = true;
        self
    }
    /// It fills the room that it gets, and draws only the lines in view, so a long text stays
    /// fast. Without this it has a largest height.
    pub fn fill(mut self) -> Code {
        self.fill = true;
        self
    }
}

fn line(text: SharedString, diff: bool) -> Div {
    let tone = match text.chars().next() {
        _ if !diff => Tone::Plain,
        _ if text.starts_with("+++") || text.starts_with("---") => Tone::Quiet,
        Some('+') => Tone::Ok,
        Some('-') => Tone::Danger,
        Some('@') => Tone::Quiet,
        _ => Tone::Plain,
    };
    let shown: SharedString = if text.is_empty() { " ".into() } else { text };
    div()
        .w_full()
        .pl(Gap::Small.px())
        .pr(Gap::Small.px())
        .when(diff && matches!(tone, Tone::Ok | Tone::Danger), |el| {
            el.bg(tone.tint())
        })
        .child(Text::mono(shown).tone(tone))
}

#[derive(Default)]
struct Lines {
    text: SharedString,
    all: std::rc::Rc<Vec<SharedString>>,
}

impl RenderOnce for Code {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let diff = self.diff;
        let cache = window.use_keyed_state((self.id.clone(), "lines"), cx, |_, _| Lines::default());
        if cache.read(cx).text != self.text {
            let text = self.text.clone();
            cache.update(cx, |c, _| {
                c.all = std::rc::Rc::new(
                    text.lines()
                        .map(|l| SharedString::from(l.to_string()))
                        .collect(),
                );
                c.text = text;
            });
        }
        let lines = cache.read(cx).all.clone();
        let head = bar(Gap::Small)
            .min_h(measure::CONTROL_SMALL)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Text::mono(self.name.clone()).path()),
            )
            .child(CopyButton::new(
                (self.id.clone(), "copy"),
                self.text.clone(),
            ));
        let body = if self.fill {
            let count = lines.len();
            let state = window.use_keyed_state((self.id.clone(), "list"), cx, |_, _| {
                (
                    ListState::new(0, ListAlignment::Top, measure::LIST_MAX_HEIGHT),
                    SharedString::default(),
                )
            });
            if state.read(cx).1 != self.text {
                state.update(cx, |s, _| {
                    s.0.reset(count);
                    s.1 = self.text.clone();
                });
            }
            let scroll = state.read(cx).0.clone();
            let focus = window
                .use_keyed_state((self.id.clone(), "focus"), cx, |_, cx| cx.focus_handle())
                .read(cx)
                .clone()
                .tab_stop(true);
            let ring = focus.is_focused(window) && window.last_input_was_keyboard();
            let keys = scroll.clone();
            div()
                .id((self.id.clone(), "body"))
                .debug_selector(probe("body"))
                .role(Role::ScrollView)
                .aria_label(self.name)
                .track_focus(&focus)
                .relative()
                .flex_1()
                .min_h_0()
                .rounded(radius::CONTROL)
                .bg(ink().canvas)
                .on_key_down(move |event, window, cx| {
                    let step = Type::META.line();
                    let page = keys.viewport_bounds().size.height - step;
                    match event.keystroke.key.as_str() {
                        _ if event.keystroke.modifiers.modified() => return,
                        "up" => keys.scroll_by(-step),
                        "down" => keys.scroll_by(step),
                        "pageup" => keys.scroll_by(-page),
                        "pagedown" => keys.scroll_by(page),
                        "home" => keys.scroll_to(ListOffset::default()),
                        "end" => keys.scroll_to_end(),
                        _ => return,
                    }
                    window.refresh();
                    cx.stop_propagation();
                })
                .child(
                    list(scroll, move |i, _, _| {
                        line(lines.get(i).cloned().unwrap_or_default(), diff).into_any_element()
                    })
                    .size_full(),
                )
                .when(ring, |el| {
                    el.child(draw_ring(Ring::Inside(radius::CONTROL)))
                })
                .into_any_element()
        } else {
            let content = stack(Gap::Tight)
                .gap_0()
                .children(lines.iter().map(|l| line(l.clone(), diff)));
            // Without it, the end of a long command is out of view and nothing says so.
            let more = format!("{} lines. Scroll to see all of it.", lines.len());
            ScrollArea::new((self.id.clone(), "body"), self.name, content)
                .more(more)
                .into_any_element()
        };
        stack(Gap::Tight)
            .debug_selector(probe("code"))
            .w_full()
            .min_w_0()
            .when(self.fill, |el| el.h_full().min_h_0())
            .child(head)
            .child(body)
    }
}
