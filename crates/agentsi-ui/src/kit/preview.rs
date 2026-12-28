//! Shows the hover, press or focus state of a control with no input, for the gallery and the
//! tests. An app does not need it.
use std::cell::Cell;

use gpui_kit::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preview {
    Hover,
    Press,
    Focus,
}

thread_local! {
    static NEXT: Cell<Option<Preview>> = const { Cell::new(None) };
}

/// The state for the control that renders now. Only the first control of a [`previewed`] element
/// gets it.
pub(super) fn take() -> Option<Preview> {
    NEXT.with(Cell::take)
}

/// `child`, with its first control in the state `state`.
pub fn previewed(state: Preview, child: impl IntoElement) -> impl IntoElement {
    Previewed {
        state,
        child: child.into_any_element(),
    }
}

struct Previewed {
    state: Preview,
    child: AnyElement,
}

/// A component renders while GPUI asks for its layout, so the state is set only for that time.
impl Element for Previewed {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        NEXT.with(|n| n.set(Some(self.state)));
        let layout = self.child.request_layout(window, cx);
        NEXT.with(|n| n.set(None));
        (layout, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}

/// The height of all the content of the [`super::Page`] that drew last.
pub fn page_height() -> gpui_kit::Pixels {
    super::page::height()
}
