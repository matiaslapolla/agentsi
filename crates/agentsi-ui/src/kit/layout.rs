//! Where things go: the areas of a window and the space between their parts.
use gpui_kit::*;

use super::scale::{Gap, Type, ink, measure, radius};
use super::status::Work;
use super::text::Text;
use super::touch::{bar, first_line, floating, stack};
use crate::tokens::font;

/// The ground of a window or of the sidebar, with the text style of the app.
pub fn canvas() -> Div {
    let c = ink();
    div()
        .flex()
        .min_w_0()
        .bg(c.canvas)
        .text_color(c.text)
        .font_family(font::ui())
        .text_size(Type::UI.size())
        .line_height(Type::UI.line())
}

/// The area where the owner reads and writes.
pub fn surface() -> Div {
    canvas().flex_col().bg(ink().surface)
}

/// Parts, one under the other.
pub fn column(gap: Gap) -> Div {
    stack(gap)
}

/// Parts on one line. They go to a second line when there is no room.
pub fn line(gap: Gap) -> Div {
    bar(gap).flex_wrap()
}

/// The column of a page: at most 880 px, in the middle.
pub fn page() -> Div {
    stack(Gap::Page)
        .w_full()
        .max_w(measure::PAGE)
        .mx_auto()
        .p(Gap::Page.px())
}

/// The column of a form: at most 560 px, so a control is near its label.
pub fn form() -> Div {
    stack(Gap::Large).w_full().max_w(measure::FORM)
}

/// The column of a conversation: at most 680 px, so a line reads well.
pub fn conversation() -> Div {
    stack(Gap::Wide)
        .w_full()
        .max_w(measure::CONVERSATION)
        .mx_auto()
        .p(Gap::Large.px())
}

/// A line that separates two parts.
pub fn separator() -> Div {
    div().w_full().h(measure::LINE).flex_none().bg(ink().line)
}

/// A side area: a title and a list, with space around them, and a line at its right.
pub fn area() -> Div {
    let c = ink();
    stack(Gap::Medium)
        .p(Gap::Medium.px())
        .bg(c.canvas)
        .border_r(measure::LINE)
        .border_color(c.line)
}

/// A part of the sidebar: rows, with a little space around them.
pub fn edge() -> Div {
    stack(Gap::Tight).w_full().flex_none().p(Gap::Small.px())
}

/// A line across an area, over its content: something about all of it.
pub fn band() -> Div {
    let c = ink();
    bar(Gap::Medium)
        .w_full()
        .flex_none()
        .flex_wrap()
        .pl(Gap::Large.px())
        .pr(Gap::Large.px())
        .pt(Gap::Tight.px())
        .pb(Gap::Tight.px())
        .min_h(measure::HEADER)
        .bg(c.canvas)
        .border_b(measure::LINE)
        .border_color(c.line)
}

/// The line over one of several terminals.
pub fn zone_line() -> Div {
    let c = ink();
    bar(Gap::Small)
        .w_full()
        .flex_none()
        .min_h(measure::ROW)
        .pl(Gap::Medium.px())
        .pr(Gap::Tight.px())
        .bg(c.canvas)
        .text_color(c.text)
        .font_family(font::ui())
        .text_size(Type::UI.size())
        .line_height(Type::UI.line())
        .border_b(measure::LINE)
        .border_color(c.line)
}

/// What follows the pointer while a thing moves.
pub fn preview() -> Div {
    floating()
        .max_w(measure::TAB_MAX)
        .overflow_hidden()
        .pl(Gap::Medium.px())
        .pr(Gap::Medium.px())
        .pt(Gap::Tight.px())
        .pb(Gap::Tight.px())
        .font_family(font::ui())
        .text_size(Type::UI.size())
}

/// The size of a [`preview`], for the place where a thing can go.
pub fn preview_size() -> Size<Pixels> {
    size(measure::TAB_MAX, measure::ROW)
}

/// The place of something that draws itself in a fixed height: a terminal.
pub fn frame() -> Div {
    div()
        .w_full()
        .h(measure::FRAME)
        .flex_none()
        .overflow_hidden()
        .rounded(radius::CONTROL)
        .border(measure::LINE)
        .border_color(ink().line)
}

/// A sentence about a state, with its mark. It takes the lines that it needs, where a
/// [`super::Status`] has a word or two on one line.
pub fn said(work: Work, text: impl Into<SharedString>) -> Div {
    bar(Gap::Small)
        .items_start()
        .child(first_line(work.icon(), true, Type::UI, work.color()))
        .child(div().flex_1().min_w_0().child(Text::ui(text)))
}
