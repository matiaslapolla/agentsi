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

/// A part that takes what is left, with its controls after it, on one line.
pub fn split() -> Div {
    bar(Gap::Small).w_full()
}

/// Takes the room between two parts of a [`line`].
pub fn spring() -> Div {
    div().flex_1()
}

/// An image that the owner added, not higher than a list.
pub fn picture(image: std::sync::Arc<Image>, name: impl Into<SharedString>) -> impl IntoElement {
    img(image)
        .id("picture")
        .role(Role::Image)
        .aria_label(name)
        .max_w_full()
        .max_h(measure::LIST_MAX_HEIGHT)
        .object_fit(ObjectFit::ScaleDown)
        .rounded(radius::CONTROL)
}

/// Lines over the composer. Many of them, or a large text, scroll in a part of the window, so the
/// composer stays in view. None gives nothing.
pub fn notices(id: &'static str, parts: Vec<Div>, window: &Window) -> Option<impl IntoElement> {
    (!parts.is_empty()).then(|| {
        super::scroll::ScrollArea::plain(
            id,
            "Notices".into(),
            stack(Gap::Small).children(parts),
            window.viewport_size().height * measure::NOTICES,
        )
    })
}

/// The parts at the foot of a conversation, in the column of its messages.
pub fn foot() -> Div {
    stack(Gap::Small)
        .flex_none()
        .w_full()
        .max_w(measure::CONVERSATION)
        .mx_auto()
        .p(Gap::Large.px())
        .pt(Gap::Tight.px())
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
    f32::from(Type::UI.size()) / f32::from(Type::UI_SIZE)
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
pub fn side_part() -> Div {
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
