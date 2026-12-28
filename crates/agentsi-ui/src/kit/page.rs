use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::layout;
use super::scale::{Gap, Type, ink, measure};

thread_local! {
    /// Where the last focus ring of this draw is.
    static RING: Cell<Option<Bounds<Pixels>>> = const { Cell::new(None) };
}

thread_local! {
    static HEIGHT: Cell<Pixels> = const { Cell::new(Pixels::ZERO) };
}

/// The height of all the content of the page that drew last, for the images.
pub(super) fn height() -> Pixels {
    HEIGHT.get()
}

/// Notes the place of its parent, which has the focus.
pub(super) fn note_focus() -> impl IntoElement {
    canvas(|bounds, _, _| RING.set(Some(bounds)), |_, _, _, _| {})
        .absolute()
        .top_0()
        .left_0()
        .size_full()
}

/// A page that scrolls. The control that gets the focus from a key comes into view, and Page Up,
/// Page Down, Home and End scroll.
#[derive(IntoElement)]
pub struct Page {
    id: ElementId,
    focus: Option<FocusHandle>,
    scroll: Option<ScrollHandle>,
    children: Vec<AnyElement>,
}

/// Page Up, Page Down, Home and End move the page of `scroll`. False: another key.
pub fn scroll_page(scroll: &ScrollHandle, key: &Keystroke, window: &mut Window) -> bool {
    if key.modifiers.modified() {
        return false;
    }
    let page = scroll.bounds().size.height - Type::UI.line();
    let most = scroll.max_offset().y;
    let at = -scroll.offset().y;
    let to = match key.key.as_str() {
        "pageup" => at - page,
        "pagedown" => at + page,
        "home" => Pixels::ZERO,
        "end" => most,
        _ => return false,
    };
    let to = to.max(Pixels::ZERO).min(most);
    scroll.set_offset(point(scroll.offset().x, -to));
    window.refresh();
    true
}

impl Page {
    /// A new `id` starts at the top.
    pub fn new(id: impl Into<ElementId>) -> Page {
        Page {
            id: id.into(),
            focus: None,
            scroll: None,
            children: Vec::new(),
        }
    }
    /// The page takes this focus when it opens, so the page keys reach it.
    pub fn focus(mut self, focus: &FocusHandle) -> Page {
        self.focus = Some(focus.clone());
        self
    }
    /// The screen keeps the position, for keys that come from outside: [`scroll_page`].
    pub fn scroll(mut self, scroll: &ScrollHandle) -> Page {
        self.scroll = Some(scroll.clone());
        self
    }
}

impl ParentElement for Page {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

/// The offset that shows `ring` in `view`, from the offset `now`. An offset is zero at the top.
fn offset_to_show(ring: Bounds<Pixels>, view: Bounds<Pixels>, now: Pixels, room: Pixels) -> Pixels {
    let (top, bottom) = (view.top() + room, view.bottom() - room);
    if ring.top() < top {
        now + (top - ring.top())
    } else if ring.bottom() > bottom {
        // The start of a part that is higher than the view stays in it.
        now - (ring.bottom() - bottom).min(ring.top() - top)
    } else {
        now
    }
}

impl RenderOnce for Page {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = self.id;
        let own = window.use_keyed_state((id.clone(), "scroll"), cx, |_, _| ScrollHandle::new());
        let scroll = self.scroll.unwrap_or_else(|| own.read(cx).clone());
        let seen = window
            .use_keyed_state((id.clone(), "seen"), cx, |_, _| {
                Rc::new(RefCell::new(None::<FocusHandle>))
            })
            .read(cx)
            .clone();
        let (keys, shown) = (scroll.clone(), scroll.clone());
        let page = layout::page().children(self.children);
        div()
            .relative()
            .size_full()
            .min_w_0()
            .min_h_0()
            // Before the content, so a ring of another page of this draw does not count.
            .child(canvas(|_, _, _| RING.set(None), |_, _, _, _| {}).absolute())
            .child(
                div()
                    .id(id)
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .when_some(self.focus, |el, f| el.track_focus(&f))
                    .on_key_down(move |event, window, cx| {
                        if scroll_page(&keys, &event.keystroke, window) {
                            cx.stop_propagation();
                        }
                    })
                    .child(page),
            )
            // After the content: a focus that moved asks one more draw, and only out of view.
            .child(
                canvas(
                    move |_, window, cx| {
                        HEIGHT.set(shown.bounds().size.height + shown.max_offset().y);
                        let now = window.focused(cx);
                        let moved = *seen.borrow() != now;
                        seen.replace(now);
                        if !moved || !window.last_input_was_keyboard() {
                            return;
                        }
                        let Some(ring) = RING.get() else {
                            return;
                        };
                        let at = shown.offset();
                        let to = offset_to_show(ring, shown.bounds(), at.y, Gap::Wide.px());
                        let to = to.min(Pixels::ZERO).max(-shown.max_offset().y);
                        if to != at.y {
                            shown.set_offset(point(at.x, to));
                            window.defer(cx, |window, _| window.refresh());
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute(),
            )
    }
}

/// A list of places at the left and the open place at the right. In a narrow area, the list
/// gives its room to `narrow` above the place: a [`super::Select`] of the same places.
#[derive(IntoElement)]
pub struct Sides {
    id: ElementId,
    side: AnyElement,
    narrow: AnyElement,
    content: AnyElement,
}

impl Sides {
    /// `side` has its own width.
    pub fn new(
        id: impl Into<ElementId>,
        side: impl IntoElement,
        narrow: impl IntoElement,
        content: impl IntoElement,
    ) -> Sides {
        Sides {
            id: id.into(),
            side: side.into_any_element(),
            narrow: narrow.into_any_element(),
            content: content.into_any_element(),
        }
    }
}

impl RenderOnce for Sides {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // `None` before the first layout, which draws nothing.
        let wide = window.use_keyed_state((self.id.clone(), "wide"), cx, |_, _| None::<bool>);
        let now = *wide.read(cx);
        // Larger text needs more room for the same words.
        let least = measure::SIDES * (Type::UI.size() / Type::UI_SIZE);
        layout::surface()
            .id(self.id)
            .relative()
            .size_full()
            .min_h_0()
            .child(
                canvas(
                    move |bounds, window, cx| {
                        let now = Some(bounds.size.width >= least);
                        if *wide.read(cx) != now {
                            window.defer(cx, move |_, cx| {
                                wide.update(cx, |w, cx| {
                                    *w = now;
                                    cx.notify();
                                });
                            });
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .map(|el| match now {
                None => el,
                Some(true) => el
                    .flex_row()
                    .child(self.side)
                    .child(div().flex_1().min_w_0().h_full().child(self.content)),
                Some(false) => el
                    .child(
                        div()
                            .flex_none()
                            .w_full()
                            .p(Gap::Large.px())
                            .border_b(measure::LINE)
                            .border_color(ink().line)
                            .child(self.narrow),
                    )
                    .child(div().flex_1().min_h_0().w_full().child(self.content)),
            })
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{Bounds, point, px, size};

    use super::offset_to_show;

    #[test]
    fn a_page_moves_only_as_much_as_the_focus_needs() {
        let view = Bounds::new(point(px(0.), px(0.)), size(px(300.), px(200.)));
        let ring =
            |top: f32, high: f32| Bounds::new(point(px(0.), px(top)), size(px(100.), px(high)));
        let to = |ring, now: f32| f32::from(offset_to_show(ring, view, px(now), px(10.)));
        assert_eq!(to(ring(50., 30.), -40.), -40., "it is in view");
        assert_eq!(to(ring(190., 30.), -40.), -70., "down");
        assert_eq!(to(ring(-20., 30.), -40.), -10., "up");
        assert_eq!(to(ring(100., 900.), 0.), -90., "its start stays in view");
    }
}
