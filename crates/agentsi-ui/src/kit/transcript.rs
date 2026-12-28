//! A conversation of any length: only the rows in view draw, and the end stays in view while new
//! text comes, until the owner scrolls up.
use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::button::Button;
use super::icon::Icon;
use super::scale::{Gap, Type, measure, radius};
use super::touch::{Ring, draw_ring, floating, probe};

/// The rows that a scroll can come near before the list asks for more.
const NEAR: usize = 8;

type Near = Rc<dyn Fn(&mut Window, &mut App)>;
type RowOf = Box<dyn FnMut(usize, &mut Window, &mut App) -> AnyElement>;

/// Where a [`Transcript`] is. The screen keeps it, and says which rows change.
#[derive(Clone)]
pub struct Place {
    list: ListState,
    away: Rc<Cell<bool>>,
    /// The width of the list in this frame.
    width: Rc<Cell<Pixels>>,
    /// The keyboard is in the messages, so Tab can go to a control that is out of view.
    keyboard: Rc<Cell<bool>>,
}

impl Place {
    /// `near_start` runs when the owner scrolls near the first row: older rows can load.
    pub fn new(near_start: impl Fn(&mut Window, &mut App) + 'static) -> Place {
        let list = ListState::new(0, ListAlignment::Bottom, measure::LIST_MAX_HEIGHT);
        list.set_follow_mode(FollowMode::Tail);
        let away = Rc::new(Cell::new(false));
        let (seen, near): (_, Near) = (away.clone(), Rc::new(near_start));
        list.set_scroll_handler(move |e, window, cx| {
            if seen.replace(!e.is_following_tail) == e.is_following_tail {
                window.refresh();
            }
            if e.visible_range.start < NEAR {
                let near = near.clone();
                // The list is in use until its handler ends.
                window.defer(cx, move |window, cx| near(window, cx));
            }
        });
        Place {
            list,
            away,
            width: Rc::default(),
            keyboard: Rc::default(),
        }
    }
    pub(super) fn width(&self) -> Pixels {
        self.width.get()
    }
    pub(super) fn has_keyboard(&self) -> bool {
        self.keyboard.get()
    }
    pub fn len(&self) -> usize {
        self.list.item_count()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// The rows of `old` gave way to `new` rows. The text in view stays where it is.
    pub fn splice(&self, old: Range<usize>, new: usize) {
        self.list.splice(old, new);
    }
    /// The rows changed their height.
    pub fn changed(&self, rows: Range<usize>) {
        self.list.remeasure_items(rows);
    }
    /// Shows the last row, and follows it.
    pub fn to_end(&self) {
        self.list.set_follow_mode(FollowMode::Tail);
        self.list.scroll_to_end();
        self.away.set(false);
    }
    /// The first row in view.
    pub fn first(&self) -> usize {
        self.list.logical_scroll_top().item_ix
    }
    /// Shows the row `i` at the top.
    pub fn show(&self, i: usize) {
        self.list.scroll_to(ListOffset {
            item_ix: i,
            offset_in_item: Pixels::ZERO,
        });
        self.away.set(true);
    }
    /// The end is in view, and stays there.
    pub fn follows(&self) -> bool {
        self.list.is_following_tail()
    }
}

/// The rows of a conversation. It is one stop of the Tab key before the controls in the rows: the
/// arrows, Page Up, Page Down, Home and End scroll it.
#[derive(IntoElement)]
pub struct Transcript {
    id: ElementId,
    name: SharedString,
    place: Place,
    row: RowOf,
}

impl Transcript {
    pub fn new(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        place: &Place,
        row: impl FnMut(usize, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Transcript {
        Transcript {
            id: id.into(),
            name: name.into(),
            place: place.clone(),
            row: Box::new(row),
        }
    }
}

impl RenderOnce for Transcript {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = window
            .use_keyed_state((self.id.clone(), "focus"), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone()
            .tab_stop(true);
        let keyboard = window.last_input_was_keyboard();
        let ring = focus.is_focused(window) && keyboard;
        let inside = keyboard && focus.contains_focused(window, cx);
        self.place.keyboard.set(inside);
        let width = self.place.width.clone();
        let (keys, end) = (self.place.clone(), self.place.clone());
        let on_focus = focus.clone();
        let away = self.place.away.get() && !self.place.list.is_following_tail();
        let count = self.place.len();
        let mut row = self.row;
        div()
            .id(self.id.clone())
            .debug_selector(probe("transcript"))
            .role(Role::Log)
            .aria_label(self.name)
            .track_focus(&focus)
            .relative()
            .size_full()
            .min_h_0()
            .overflow_hidden()
            .on_key_down(move |event, window, cx| {
                // The keys of a control in a row are its own.
                if event.keystroke.modifiers.modified() || !on_focus.is_focused(window) {
                    return;
                }
                let step = Type::READING.line();
                let page = keys.list.viewport_bounds().size.height - step;
                match event.keystroke.key.as_str() {
                    "up" => keys.list.scroll_by(-step),
                    "down" => keys.list.scroll_by(step),
                    "pageup" => keys.list.scroll_by(-page),
                    "pagedown" => keys.list.scroll_by(page),
                    "home" => keys.show(0),
                    "end" => keys.to_end(),
                    _ => return,
                }
                keys.away.set(keys.list.is_scrolled_to_end() == Some(false));
                window.refresh();
                cx.stop_propagation();
            })
            // Before the list, because its rows ask for the width.
            .child(
                canvas(
                    move |bounds, _, _| width.set(bounds.size.width),
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .child(
                list(self.place.list.clone(), move |i, window, cx| {
                    let column = div()
                        .w_full()
                        .max_w(measure::CONVERSATION)
                        .mx_auto()
                        .pl(Gap::Large.px())
                        .pr(Gap::Large.px())
                        .pb(Gap::Medium.px())
                        .when(i == 0, |el| el.pt(Gap::Large.px()))
                        .when(i + 1 == count, |el| el.pb(Gap::Large.px()))
                        .child(row(i, window, cx));
                    // The list ignores the margins of a row itself, which put it in the middle.
                    div().w_full().child(column).into_any_element()
                })
                .size_full(),
            )
            .when(ring, |el| {
                el.child(draw_ring(Ring::Inside(radius::CONTROL)))
            })
            .when(away, |el| {
                el.child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom(Gap::Small.px())
                        .flex()
                        .justify_center()
                        .child(
                            floating().child(
                                Button::quiet((self.id, "end"), "To the end")
                                    .small()
                                    .with_icon(Icon::Down)
                                    .on_press(move |window, _| {
                                        end.to_end();
                                        window.refresh();
                                    }),
                            ),
                        ),
                )
            })
    }
}
