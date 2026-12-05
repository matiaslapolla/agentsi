//! The vertical scroll area of the app: the area scrolls and a scrollbar shows over its right
//! edge. Each vertical scroll area of the app goes through `scroll_y`, and each virtual list
//! through `list_scrollbar`.

use std::panic::Location;

use gpui_kit::component::scroll::{Scrollbar, ScrollbarHandle};
use gpui_kit::*;

/// A vertical scroll area with a scrollbar.
#[derive(IntoElement)]
pub struct ScrollY {
    id: ElementId,
    area: Stateful<Div>,
    handle: Option<ScrollHandle>,
}

/// Makes an element a vertical scroll area with a scrollbar, in place of `overflow_y_scroll`.
/// The element keeps its id, its selectors and its children; at draw time its outer size and
/// flex go to a wrapper that also holds the scrollbar. Styles and children added after the call
/// go to the element.
pub trait ScrollYExt {
    #[track_caller]
    fn scroll_y(self) -> ScrollY;
    /// With the handle that the view keeps, to read or set the scroll offset.
    #[track_caller]
    fn scroll_y_with(self, handle: &ScrollHandle) -> ScrollY;
}

impl ScrollYExt for Stateful<Div> {
    #[track_caller]
    fn scroll_y(self) -> ScrollY {
        ScrollY {
            id: ElementId::CodeLocation(*Location::caller()),
            area: self,
            handle: None,
        }
    }

    #[track_caller]
    fn scroll_y_with(self, handle: &ScrollHandle) -> ScrollY {
        ScrollY {
            id: ElementId::CodeLocation(*Location::caller()),
            area: self,
            handle: Some(handle.clone()),
        }
    }
}

impl ScrollY {
    /// The id of the wrapper, when one call site draws several areas at once.
    pub fn scroll_id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = id.into();
        self
    }
}

impl Styled for ScrollY {
    fn style(&mut self) -> &mut StyleRefinement {
        self.area.style()
    }
}

impl ParentElement for ScrollY {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.area.extend(elements)
    }
}

impl InteractiveElement for ScrollY {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.area.interactivity()
    }
}

impl StatefulInteractiveElement for ScrollY {}

impl RenderOnce for ScrollY {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let handle = match self.handle {
            Some(h) => h,
            None => window
                .use_keyed_state(self.id.clone(), cx, |_, _| ScrollHandle::default())
                .read(cx)
                .clone(),
        };
        let style = self.area.style();
        let outer = StyleRefinement {
            size: style.size.clone(),
            min_size: style.min_size.clone(),
            max_size: style.max_size.clone(),
            flex_grow: style.flex_grow,
            flex_shrink: style.flex_shrink,
            flex_basis: style.flex_basis,
            align_self: style.align_self,
            overflow: PointRefinement {
                x: None,
                y: Some(Overflow::Hidden),
            },
            ..Default::default()
        };
        let area = self
            .area
            .size_full()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&handle);
        let mut wrapper = div().id(self.id).relative().flex().flex_col();
        wrapper.style().refine(&outer);
        wrapper.child(area).child(
            div()
                .absolute()
                .inset_0()
                .child(Scrollbar::vertical(&handle).viewport_from_layout()),
        )
    }
}

/// A virtual list (`uniform_list`, `list`) that fills the rest of its column, with a scrollbar
/// that follows `handle`.
pub fn list_scrollbar<H: ScrollbarHandle + Clone + 'static>(
    list: impl IntoElement,
    handle: &H,
) -> Div {
    div()
        .relative()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .w_full()
        .child(list)
        .child(
            div()
                .absolute()
                .inset_0()
                .child(Scrollbar::vertical(handle).viewport_from_layout()),
        )
}
