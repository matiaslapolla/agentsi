//! The tab of a pane in a pane stack. The tab in front has the surface of the pane body, so the
//! two read as one sheet; a tab behind is muted over the tab strip.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::style::StyleExt as _;
use crate::tokens::{radius, size, space, surface, text, weight};

#[derive(IntoElement)]
pub struct PaneTab {
    label: SharedString,
    front: bool,
}

impl PaneTab {
    pub fn new(label: impl Into<SharedString>, front: bool) -> Self {
        PaneTab {
            label: label.into(),
            front,
        }
    }

    /// The fill of the strip that holds the tabs of a stack.
    pub fn strip() -> crate::tokens::Color {
        surface::panel()
    }
}

impl RenderOnce for PaneTab {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let r = radius::md();
        div()
            .flex()
            .items_center()
            .h_full()
            .pad_x(space(3))
            .rounded_tl(r)
            .rounded_tr(r)
            .text_size(size::xs())
            .font_weight(weight::SEMIBOLD)
            .truncate()
            .map(|el| {
                if self.front {
                    el.bg(surface::base()).text_color(text::primary())
                } else {
                    el.text_color(text::tertiary())
                        .hover(|s| s.text_color(text::secondary()))
                }
            })
            .child(self.label)
    }
}
