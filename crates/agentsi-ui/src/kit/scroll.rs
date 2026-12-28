use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::scale::{Type, ink, measure, radius};
use super::touch::{Ring, draw_ring};

/// An area with a largest height. When its content is higher, it is a stop of the Tab key, and
/// the arrows, Page Up, Page Down, Home and End scroll it.
#[derive(IntoElement)]
pub(super) struct ScrollArea {
    id: ElementId,
    name: SharedString,
    content: Div,
}

impl ScrollArea {
    pub(super) fn new(id: impl Into<ElementId>, name: SharedString, content: Div) -> ScrollArea {
        ScrollArea {
            id: id.into(),
            name,
            content,
        }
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
        let scrolls = window.use_keyed_state((self.id.clone(), "scrolls"), cx, |_, _| false);
        let on = *scrolls.read(cx);
        let ring = on && focus.is_focused(window) && window.last_input_was_keyboard();
        let (measured, keys) = (scroll.clone(), scroll.clone());
        let area = self
            .content
            .id(self.id)
            .role(Role::ScrollView)
            .aria_label(self.name)
            .max_h(measure::LIST_MAX_HEIGHT)
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .rounded(radius::CONTROL)
            .bg(ink().canvas)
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
        div()
            .relative()
            .min_w_0()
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
            })
    }
}
