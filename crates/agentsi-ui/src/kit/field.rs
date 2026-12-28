use gpui_kit::component::input::{
    Escape, IndentInline, Input, InputState, OutdentInline, Textarea, TextareaState,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::preview::{self, Preview};
use super::scale::{self, Gap, Type, ink, measure, radius};
use super::status::{Status, Work};
use super::text::Text;
use super::touch::{Ring, bar, draw_ring, error_line, probe, stack};
use super::{Handler, handler};

/// The text of a field with one line. The screen keeps it.
pub type Line = Entity<InputState>;
/// The text of a field with several lines, and of the composer.
pub type Area = Entity<TextareaState>;

/// Makes the text of a one-line field. `example` shows while it is empty.
pub fn line(example: impl Into<SharedString>, window: &mut Window, cx: &mut App) -> Line {
    let example = example.into();
    cx.new(|cx| InputState::new(window, cx).placeholder(example))
}

/// Makes the text of a one-line field for a password or a key: the letters do not show, and a
/// copy takes nothing. Drop it after its use, so its undo history goes too.
pub fn secret(example: impl Into<SharedString>, window: &mut Window, cx: &mut App) -> Line {
    let example = example.into();
    cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(example)
            .masked(true)
    })
}

/// Makes the text of a field that grows from 3 to 10 lines.
pub fn area(example: impl Into<SharedString>, window: &mut Window, cx: &mut App) -> Area {
    let example = example.into();
    cx.new(|cx| {
        TextareaState::new(window, cx)
            .placeholder(example)
            .auto_grow(3, 10)
    })
}

/// The text of a [`super::Composer`]: one line, which grows with what the owner writes.
pub fn message_area(example: impl Into<SharedString>, window: &mut Window, cx: &mut App) -> Area {
    let example = example.into();
    cx.new(|cx| {
        TextareaState::new(window, cx)
            .placeholder(example)
            .auto_grow(1, 10)
    })
}

enum Value {
    Line(Line),
    Area(Area),
}

/// Text that the owner writes, with its label.
#[derive(IntoElement)]
pub struct Field {
    id: ElementId,
    label: SharedString,
    value: Value,
    hint: Option<SharedString>,
    error: Option<SharedString>,
    loading: bool,
    read_only: bool,
    disabled: bool,
    on_cancel: Option<Handler>,
}

impl Field {
    fn of(id: impl Into<ElementId>, label: impl Into<SharedString>, value: Value) -> Field {
        Field {
            id: id.into(),
            label: label.into(),
            value,
            hint: None,
            error: None,
            loading: false,
            read_only: false,
            disabled: false,
            on_cancel: None,
        }
    }
    pub fn line(id: impl Into<ElementId>, label: impl Into<SharedString>, value: &Line) -> Field {
        Field::of(id, label, Value::Line(value.clone()))
    }
    pub fn area(id: impl Into<ElementId>, label: impl Into<SharedString>, value: &Area) -> Field {
        Field::of(id, label, Value::Area(value.clone()))
    }
    /// Says what to write. An error takes its place.
    pub fn hint(mut self, hint: impl Into<SharedString>) -> Field {
        self.hint = Some(hint.into());
        self
    }
    /// What is wrong, and what is right: "Use 3 to 40 letters".
    pub fn error(mut self, error: Option<impl Into<SharedString>>) -> Field {
        self.error = error.map(Into::into);
        self
    }
    /// The value loads or saves. The owner cannot write.
    pub fn loading(mut self, loading: bool) -> Field {
        self.loading = loading;
        self
    }
    /// The owner can read and copy the text, and not change it.
    pub fn read_only(mut self, read_only: bool) -> Field {
        self.read_only = read_only;
        self
    }
    pub fn disabled(mut self, disabled: bool) -> Field {
        self.disabled = disabled;
        self
    }
    /// Esc.
    pub fn on_cancel(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Field {
        self.on_cancel = Some(handler(f));
        self
    }
}

/// The input with no look of its own: the frame around it has the look.
pub(super) fn bare_area(area: &Area, name: SharedString) -> Textarea {
    Textarea::new(area)
        .appearance(false)
        .bordered(false)
        .aria_label(name)
}

/// The Tab key goes to the next control. An area with several lines would take it as a character,
/// so nobody could leave it with the keyboard.
pub(super) fn tab_leaves(el: Div) -> Div {
    el.capture_action(|_: &IndentInline, window, cx| {
        window.focus_next(cx);
        cx.stop_propagation();
    })
    .capture_action(|_: &OutdentInline, window, cx| {
        window.focus_prev(cx);
        cx.stop_propagation();
    })
}

/// The frame of a text: its border, its ground and its focus ring.
pub(super) fn frame(focused: bool, error: bool) -> Div {
    let c = ink();
    div()
        .relative()
        .rounded(radius::CONTROL)
        .border(measure::LINE)
        .border_color(if error { c.danger } else { c.control_border })
        .bg(c.surface)
        .debug_selector(probe("control"))
        .when(focused, |el| {
            el.child(draw_ring(Ring::Outside(radius::CONTROL)))
        })
}

impl RenderOnce for Field {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = ink();
        let focus = match &self.value {
            Value::Line(v) => v.focus_handle(cx),
            Value::Area(v) => v.focus_handle(cx),
        };
        // A text shows its focus with the pointer too, because the keys go there.
        let focused =
            !self.disabled && (preview::take() == Some(Preview::Focus) || focus.is_focused(window));
        let fixed = self.read_only || self.loading;
        let name = match &self.error {
            Some(e) => SharedString::from(format!("{}. {e}", self.label)),
            None => self.label.clone(),
        };
        let input = match &self.value {
            Value::Line(v) => Input::new(v)
                .appearance(false)
                .bordered(false)
                .focus_bordered(false)
                .aria_label(name)
                .disabled(self.disabled)
                .readonly(fixed)
                .text_size(Type::UI.size())
                .into_any_element(),
            Value::Area(v) => bare_area(v, name)
                .disabled(self.disabled)
                .readonly(fixed)
                .text_size(Type::UI.size())
                .into_any_element(),
        };
        let has_error = self.error.is_some();
        let below = match (self.error, self.hint) {
            (Some(e), _) => Some(error_line(e)),
            (None, Some(h)) => Some(bar(Gap::Tight).child(Text::meta(h))),
            _ => None,
        };
        let on_cancel = self.on_cancel;
        stack(Gap::Tight)
            .id(self.id)
            .w_full()
            .child(
                bar(Gap::Small)
                    .when(self.disabled, |el| el.opacity(scale::DISABLED))
                    .child(Text::ui(self.label).strong())
                    .when(self.read_only, |el| {
                        el.child(div().flex_none().child(Text::meta("Read only")))
                    }),
            )
            .child(
                tab_leaves(frame(focused, has_error))
                    .flex()
                    .items_center()
                    .min_h(measure::CONTROL)
                    .when(self.read_only, |el| el.bg(c.canvas))
                    // The input dims its own text.
                    .when(self.disabled, |el| {
                        el.border_color(c.control_border.alpha(scale::DISABLED))
                    })
                    .when_some(on_cancel, |el, f| {
                        el.capture_action(move |_: &Escape, window, cx| {
                            f(window, cx);
                            cx.stop_propagation();
                        })
                    })
                    .child(div().flex_1().min_w_0().child(input))
                    .when(self.loading, |el| {
                        el.child(
                            div()
                                .flex_none()
                                .pr(Gap::Small.px())
                                .child(Status::word(Work::Running).text("Loading")),
                        )
                    }),
            )
            .children(below)
    }
}

/// The search text of a list, which the kit keeps for the element `id`.
pub(super) fn keyed_line(
    id: &ElementId,
    example: &'static str,
    window: &mut Window,
    cx: &mut App,
) -> Line {
    window.use_keyed_state((id.clone(), "query"), cx, |window, cx| {
        InputState::new(window, cx).placeholder(example)
    })
}
