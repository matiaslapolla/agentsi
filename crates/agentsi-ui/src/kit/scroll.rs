use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::scale::{Type, ink, measure, radius};
use super::text::Text;
use super::touch::{Ring, draw_ring};

/// An area with a largest height. When its content is higher, it is a stop of the Tab key, and
/// the arrows, Page Up, Page Down, Home and End scroll it.
#[derive(IntoElement)]
pub(super) struct ScrollArea {
    id: ElementId,
    name: SharedString,
    content: Div,
    fill: bool,
    most: Option<Pixels>,
    follows: bool,
    more: Option<SharedString>,
}

impl ScrollArea {
    pub(super) fn new(id: impl Into<ElementId>, name: SharedString, content: Div) -> ScrollArea {
        ScrollArea {
            id: id.into(),
            name,
            content,
            fill: false,
            most: None,
            follows: false,
            more: None,
        }
    }

    /// A line below the area while its content is higher than the area.
    pub(super) fn more(mut self, more: impl Into<SharedString>) -> ScrollArea {
        self.more = Some(more.into());
        self
    }

    /// Stays at its end while the content grows, until the owner scrolls up.
    pub(super) fn follows(mut self, follows: bool) -> ScrollArea {
        self.follows = follows;
        self
    }

    /// With no ground of its own, and at most `most` high.
    pub(super) fn plain(
        id: impl Into<ElementId>,
        name: SharedString,
        content: Div,
        most: Pixels,
    ) -> ScrollArea {
        let mut area = ScrollArea::new(id, name, content);
        area.most = Some(most);
        area
    }
}

/// The body of a panel: it fills the room that it gets and scrolls in it. When its content is
/// higher, it is a stop of the Tab key, and the arrows, Page Up, Page Down, Home and End scroll.
#[derive(IntoElement)]
pub struct Scroller(ScrollArea);

impl Scroller {
    pub fn new(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        content: impl IntoElement,
    ) -> Scroller {
        let mut area = ScrollArea::new(id, name.into(), div().child(content));
        area.fill = true;
        Scroller(area)
    }
}

impl RenderOnce for Scroller {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        self.0
    }
}

impl RenderOnce for ScrollArea {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = window
            .use_keyed_state((self.id.clone(), "focus"), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let scroll = window
            .use_keyed_state((self.id.clone(), "scroll"), cx, |_, _| ScrollHandle::new())
            .read(cx)
            .clone();
        // The offset and its limit are the ones of the last draw.
        if self.follows && -scroll.offset().y >= scroll.max_offset().y {
            scroll.scroll_to_bottom();
        }
        let scrolls = window.use_keyed_state((self.id.clone(), "scrolls"), cx, |_, _| false);
        let on = *scrolls.read(cx);
        let ring = on && focus.is_focused(window) && window.last_input_was_keyboard();
        let (measured, keys) = (scroll.clone(), scroll.clone());
        let area = self
            .content
            .id(self.id)
            .role(Role::ScrollView)
            .aria_label(self.name)
            .map(|el| {
                if self.fill {
                    el.size_full().min_h_0()
                } else if let Some(most) = self.most {
                    el.max_h(most)
                } else {
                    el.max_h(measure::LIST_MAX_HEIGHT)
                        .rounded(radius::CONTROL)
                        .bg(ink().canvas)
                }
            })
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .when(on, |el| {
                el.track_focus(&focus.tab_stop(true))
                    .on_key_down(move |event, window, cx| {
                        let line = Type::META.line();
                        let page = keys.bounds().size.height - line;
                        let most = keys.max_offset().y;
                        let at = -keys.offset().y;
                        let to = match event.keystroke.key.as_str() {
                            _ if event.keystroke.modifiers.modified() => return,
                            "up" => at - line,
                            "down" => at + line,
                            "pageup" => at - page,
                            "pagedown" => at + page,
                            "home" => Pixels::ZERO,
                            "end" => most,
                            _ => return,
                        };
                        let to = to.max(Pixels::ZERO).min(most);
                        keys.set_offset(point(keys.offset().x, -to));
                        window.refresh();
                        cx.stop_propagation();
                    })
            });
        let more = self.more.filter(|_| on);
        let area = div()
            .relative()
            .min_w_0()
            .when(self.fill, |el| el.size_full().min_h_0())
            .child(area)
            // After the area has its layout, notes whether it scrolls. It asks one draw, and only
            // when that changes.
            .child(
                canvas(
                    move |_, window, cx| {
                        let now = measured.max_offset().y > Pixels::ZERO;
                        if *scrolls.read(cx) != now {
                            window.defer(cx, move |_, cx| {
                                scrolls.update(cx, |s, cx| {
                                    *s = now;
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
            .when(ring, |el| {
                el.child(draw_ring(Ring::Inside(radius::CONTROL)))
            });
        div()
            .min_w_0()
            .when(self.fill, |el| el.size_full().min_h_0())
            .child(area)
            .children(more.map(|more| {
                div()
                    .debug_selector(|| "scroll-more".into())
                    .child(Text::meta(more))
            }))
    }
}
