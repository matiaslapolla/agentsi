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

/// Parts of a panel, one under the other, with the space from its edge.
pub fn panel(gap: Gap) -> Div {
    stack(gap).w_full().p(Gap::Large.px())
}

/// The root of a panel: a surface that fills its room. It is `relative`, so an element that
/// measures it can lie over it.
pub fn fill() -> Div {
    surface().relative().size_full().min_h_0().overflow_hidden()
}

/// A part with a small space at its left and right: a row of a list at the edge of a panel.
pub fn edge() -> Div {
    div()
        .w_full()
        .min_w_0()
        .pl(Gap::Small.px())
        .pr(Gap::Small.px())
}

/// The part of a panel that takes the rest of the height, or of the width.
pub fn rest() -> Div {
    div().flex().flex_col().flex_1().min_w_0().min_h_0()
}

/// A part that starts at the same edge as the text of a row.
pub fn inset() -> Div {
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .pl(Gap::Medium.px())
        .pr(Gap::Medium.px())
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

/// Whether an area of this width has room for a list beside its detail. A larger text needs a
/// wider area.
pub fn side_by_side(width: Pixels) -> bool {
    width >= measure::SIDE_BY_SIDE * grown()
}

/// Whether a panel of this height has room for a header above two lists, one under the other.
/// When it has none, the whole panel scrolls and [`lists`] holds them.
pub fn room_for_lists(height: Pixels) -> bool {
    height >= measure::LISTS * grown()
}

/// Two lists one under the other, in a panel that scrolls: a height in which both can be read.
pub fn lists() -> Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .w_full()
        .h(measure::LISTS * grown())
}

/// How much larger the text is than before the owner changed its size.
fn grown() -> f32 {
    f32::from(Type::UI.size()) / Type::UI_SIZE
}
