//! The three parts of a window: the sidebar, the centre and the detail.
use std::rc::Rc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::layout;
use super::scale::{self, Gap, NONE, Type, ink, measure};
use super::touch::{Ring, draw_ring};
use super::{Handler, handler};

/// The pointer holds the line of the detail.
pub struct WidthDrag;

impl Render for WidthDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

type OnWidth = Rc<dyn Fn(f32, &mut Window, &mut App)>;

/// Where each part of a frame goes.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Fit {
    /// The sidebar has its own room. Without it, an open sidebar covers the centre.
    side_beside: bool,
    /// The width of the detail beside the centre. `None`: it covers the centre.
    detail: Option<Pixels>,
}

fn fit(width: Pixels, side: bool, wanted: f32, wide: bool, scale: f32) -> Fit {
    let side_beside = width >= measure::NARROW * scale;
    let room = width
        - if side && side_beside {
            measure::SIDEBAR * scale
        } else {
            NONE
        };
    let (centre, least) = (measure::CENTRE * scale, measure::DETAIL_LEAST * scale);
    let detail = (!wide && room >= centre + least)
        .then(|| Pixels::from(wanted).max(least).min(room - centre));
    Fit {
        side_beside,
        detail,
    }
}

/// How much larger the text is than normal. The parts need more room for the same words.
fn text_scale() -> f32 {
    (Type::UI.size() / Type::UI_SIZE).max(1.)
}

/// The sidebar at the left, the centre, and one detail at the right. In a narrow window the
/// sidebar covers the centre while it is open, and so does the detail when it has no room.
#[derive(IntoElement)]
pub struct Frame {
    id: ElementId,
    side: Option<AnyElement>,
    centre: AnyElement,
    detail: Option<AnyElement>,
    width: f32,
    wide: bool,
    on_width: Option<OnWidth>,
    on_fold: Option<Handler>,
}

impl Frame {
    /// The width of a detail that the owner did not change.
    pub const DETAIL: f32 = measure::DETAIL;

    /// The window has no room for a sidebar beside the centre, so the sidebar starts closed.
    pub fn is_narrow(window: &Window) -> bool {
        window.viewport_size().width < measure::NARROW * text_scale()
    }

    /// The window has room for a detail beside the centre. `side`: the sidebar is open. With no
    /// room, a detail covers the centre.
    pub fn has_room(window: &Window, side: bool) -> bool {
        let width = window.viewport_size().width;
        fit(width, side, Frame::DETAIL, false, text_scale())
            .detail
            .is_some()
    }

    pub fn new(id: impl Into<ElementId>, centre: impl IntoElement) -> Frame {
        Frame {
            id: id.into(),
            side: None,
            centre: centre.into_any_element(),
            detail: None,
            width: Frame::DETAIL,
            wide: false,
            on_width: None,
            on_fold: None,
        }
    }
    /// The sidebar, while it is open. `fold` closes it, when it covers the centre and the owner
    /// presses beside it.
    pub fn side(
        mut self,
        side: impl IntoElement,
        fold: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Frame {
        self.side = Some(side.into_any_element());
        self.on_fold = Some(handler(fold));
        self
    }
    /// The detail, while it is open. `width` is what the owner chose, and `on_width` gets a new
    /// one. `wide` gives it the place of the centre.
    pub fn detail(
        mut self,
        detail: impl IntoElement,
        width: f32,
        wide: bool,
        on_width: impl Fn(f32, &mut Window, &mut App) + 'static,
    ) -> Frame {
        self.detail = Some(detail.into_any_element());
        self.width = width;
        self.wide = wide;
        self.on_width = Some(Rc::new(on_width));
        self
    }
}

impl RenderOnce for Frame {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = ink();
        let scale = text_scale();
        let width = window.viewport_size().width;
        let fit = fit(width, self.side.is_some(), self.width, self.wide, scale);
        let covered = self.detail.is_some() && fit.detail.is_none();
        let on_fold = self.on_fold;
        let side = self.side.map(|side| {
            layout::canvas()
                .debug_selector(|| "frame-side".into())
                .flex_col()
                .flex_none()
                .h_full()
                .w(measure::SIDEBAR * scale)
                .max_w_full()
                .border_r(measure::LINE)
                .border_color(c.line)
                .child(side)
        });
        let (beside, over) = if fit.side_beside {
            (side, None)
        } else {
            (None, side)
        };
        let grip = fit
            .detail
            .zip(self.on_width.clone())
            .map(|(now, on_width)| {
                grip((self.id.clone(), "grip").into(), now, on_width, window, cx)
            });
        let part = |name: &'static str, el: AnyElement| {
            layout::surface()
                .debug_selector(move || name.into())
                .h_full()
                .min_h_0()
                .child(el)
        };
        div()
            .id(self.id)
            .relative()
            .flex()
            .size_full()
            .min_h_0()
            .when_some(self.on_width, |el, on_width| {
                el.on_drag_move(move |e: &DragMoveEvent<WidthDrag>, window, cx| {
                    let width = e.bounds.right() - e.event.position.x;
                    on_width(width.as_f32(), window, cx)
                })
            })
            .children(beside)
            .when(!covered, |el| {
                el.child(part("frame-centre", self.centre).flex_1())
            })
            .when_some(self.detail, |el, detail| {
                let detail = part("frame-detail", detail);
                match fit.detail {
                    Some(width) => el.child(
                        detail
                            .relative()
                            .flex_none()
                            .w(width)
                            .border_l(measure::LINE)
                            .border_color(c.line)
                            .children(grip),
                    ),
                    None => el.child(detail.flex_1()),
                }
            })
            .when_some(over, |el, side| {
                el.child(
                    div()
                        .id("fold")
                        .occlude()
                        .absolute()
                        .size_full()
                        .bg(c.canvas.alpha(scale::SCRIM))
                        .when_some(on_fold, |el, fold| {
                            el.on_click(move |_, window, cx| fold(window, cx))
                        }),
                )
                .child(side.occlude().absolute().left_0().top_0().bottom_0())
            })
    }
}

/// The line of the detail. The pointer moves it, and so do the arrows when it has the focus.
fn grip(
    id: ElementId,
    now: Pixels,
    on_width: OnWidth,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let focus = window
        .use_keyed_state((id.clone(), "focus"), cx, |_, cx| {
            cx.focus_handle().tab_stop(true)
        })
        .read(cx)
        .clone();
    let shown = focus.is_focused(window) && window.last_input_was_keyboard();
    div()
        .id(id)
        .debug_selector(|| "frame-grip".into())
        .aria_label("Width of the detail")
        .role(Role::Splitter)
        .track_focus(&focus)
        .absolute()
        .top_0()
        .bottom_0()
        .left(-measure::GRIP / 2.)
        .w(measure::GRIP)
        .cursor_col_resize()
        .on_drag(WidthDrag, |_, _, _, cx| {
            cx.stop_propagation();
            cx.new(|_| WidthDrag)
        })
        .on_key_down(move |e, window, cx| {
            let step = match e.keystroke.key.as_str() {
                "left" => Gap::Wide.px(),
                "right" => -Gap::Wide.px(),
                _ => return,
            };
            cx.stop_propagation();
            on_width((now + step).as_f32(), window, cx)
        })
        .when(shown, |el| el.child(draw_ring(Ring::Inside(NONE))))
}

#[cfg(test)]
mod tests {
    use gpui_kit::px;

    use super::{Fit, fit};

    #[test]
    fn the_detail_keeps_the_width_of_the_owner_while_the_centre_has_room() {
        let at = |w: f32, wanted: f32, wide: bool| fit(px(w), true, wanted, wide, 1.);
        let beside = |w: f32| Fit {
            side_beside: true,
            detail: Some(px(w)),
        };
        assert_eq!(at(1280., 460., false), beside(460.));
        assert_eq!(at(1280., 900., false), beside(1280. - 264. - 440.));
        assert_eq!(at(1280., 10., false), beside(360.));
        assert_eq!(at(1280., 460., true).detail, None);
        let small = at(900., 460., false);
        assert_eq!((small.side_beside, small.detail), (true, None));
        let phone = at(420., 460., false);
        assert_eq!((phone.side_beside, phone.detail), (false, None));
        assert_eq!(fit(px(900.), false, 460., false, 1.).detail, Some(px(460.)));
    }
}
