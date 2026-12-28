//! Where things go: the areas of a window and the space between their parts.
use gpui_kit::*;

use super::scale::{Gap, Type, ink, measure};
use super::touch::{bar, stack};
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
