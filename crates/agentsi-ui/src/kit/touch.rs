//! What each control shares: the fill of each state, the focus ring and the disabled look. The
//! behavior (click, keys, roles) comes from `gpui-base`.
use std::cell::Cell;

use gpui_kit::base::motion::{Easing, Transition, transition};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::icon::Icon;
use super::preview::{self, Preview};
use super::scale::{self, Gap, Type, ink, measure, motion, radius};
use super::text::Text;
use crate::palette::Color;

/// The fill of a control at rest, under the pointer and pressed.
#[derive(Clone, Copy)]
pub(super) struct Skin {
    pub rest: Hsla,
    pub hover: Hsla,
    pub press: Hsla,
}

impl Skin {
    /// The fill of the main action: ink.
    pub(super) fn ink() -> Skin {
        let c = ink();
        Skin {
            rest: c.text.into(),
            hover: c.surface.over(c.text, scale::INK_HOVER).into(),
            press: c.surface.over(c.text, scale::INK_PRESS).into(),
        }
    }

    /// No fill at rest.
    pub(super) fn quiet() -> Skin {
        let c = ink();
        Skin {
            rest: c.hover.alpha(0.),
            hover: c.hover.into(),
            press: c.text.over(c.hover, scale::PRESS).into(),
        }
    }

    pub(super) fn danger() -> Skin {
        let c = ink();
        Skin {
            rest: c.danger_tint.alpha(0.),
            hover: c.danger_tint.into(),
            press: c.danger.over(c.danger_tint, scale::DANGER_PRESS).into(),
        }
    }

    /// The accent is the fill, for a control that is on.
    pub(super) fn on() -> Skin {
        let c = ink();
        let toward = |alpha| c.text.over(c.accent, alpha).into();
        Skin {
            rest: c.accent.into(),
            hover: toward(scale::INK_HOVER),
            press: toward(scale::INK_PRESS),
        }
    }

    /// One fill that does not change: the thing is selected already.
    pub(super) fn still(color: Color) -> Skin {
        let fill = color.into();
        Skin {
            rest: fill,
            hover: fill,
            press: fill,
        }
    }
}

/// Where the focus ring sits. A row in a list that scrolls has it inside, so nothing cuts it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Ring {
    Outside(Pixels),
    Inside(Pixels),
}

/// The state of one control in this frame.
pub(super) struct Touch {
    pub focus: FocusHandle,
    hovered: Entity<bool>,
    skin: Skin,
    fill: Hsla,
    ring: Option<Ring>,
    disabled: bool,
}

impl Touch {
    /// Call it once for each control and frame, in the render of the component `id`.
    pub(super) fn new(
        id: &ElementId,
        skin: Skin,
        ring: Ring,
        disabled: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Touch {
        Touch::with_focus(None, id, skin, ring, disabled, window, cx)
    }

    /// [`Touch::new`], with a focus handle that the caller keeps.
    pub(super) fn with_focus(
        focus: Option<FocusHandle>,
        id: &ElementId,
        skin: Skin,
        ring: Ring,
        disabled: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Touch {
        let part = |name: &'static str| ElementId::from((id.clone(), name));
        let focus = focus.unwrap_or_else(|| {
            window
                .use_keyed_state(part("focus"), cx, |_, cx| cx.focus_handle())
                .read(cx)
                .clone()
        });
        let hovered = window.use_keyed_state(part("hovered"), cx, |_, _| false);
        let preview = preview::take().filter(|_| !disabled);
        let target = match preview {
            Some(Preview::Press) => skin.press,
            Some(Preview::Hover) => skin.hover,
            _ if *hovered.read(cx) && !disabled => skin.hover,
            _ => skin.rest,
        };
        let fill = transition(part("fill"), target, policy(motion::HOVER), window, cx);
        let focused = preview == Some(Preview::Focus)
            || (focus.is_focused(window) && window.last_input_was_keyboard());
        Touch {
            focus,
            hovered,
            skin,
            fill,
            ring: focused.then_some(ring),
            disabled,
        }
    }

    /// The pointer is over the control.
    pub(super) fn is_hovered(&self, cx: &App) -> bool {
        *self.hovered.read(cx)
    }

    /// The control has the focus, and the keyboard is in use.
    pub(super) fn shows_focus(&self) -> bool {
        self.ring.is_some()
    }

    /// Puts the state on `el`, which has the behavior already.
    pub(super) fn dress<E>(self, el: E) -> E
    where
        E: StatefulInteractiveElement + ParentElement + Styled + FluentBuilder,
    {
        let press = self.skin.press;
        let disabled = self.disabled;
        let el = el
            .relative()
            .bg(self.fill)
            .when(!disabled, |el| el.active(move |s| s.bg(press)))
            .children(self.ring.map(draw_ring));
        let sense = Sense {
            hovered: self.hovered,
            disabled,
        };
        sense.dress(el)
    }

    /// The focus handle, the fill, whether the ring shows, and the pointer part.
    pub(super) fn apart(self) -> (FocusHandle, Hsla, bool, Sense) {
        let sense = Sense {
            hovered: self.hovered,
            disabled: self.disabled,
        };
        (self.focus, self.fill, self.ring.is_some(), sense)
    }
}

/// The part of a [`Touch`] that a control needs when its fill and ring are on a mark inside it.
pub(super) struct Sense {
    hovered: Entity<bool>,
    disabled: bool,
}

impl Sense {
    pub(super) fn dress<E>(self, el: E) -> E
    where
        E: StatefulInteractiveElement + Styled + FluentBuilder,
    {
        let hovered = self.hovered;
        el.when(self.disabled, |el| el.opacity(scale::DISABLED))
            .when(!self.disabled, |el| {
                el.cursor_pointer().on_hover(move |on, _, cx| {
                    let on = *on;
                    hovered.update(cx, |h, cx| {
                        *h = on;
                        cx.notify();
                    });
                })
            })
    }
}

/// Moves a length of the control `id` to `to`.
pub(super) fn glide(
    id: &ElementId,
    part: &'static str,
    to: Pixels,
    window: &mut Window,
    cx: &mut App,
) -> Pixels {
    let id = ElementId::from((id.clone(), part));
    transition(id, to, policy(motion::HOVER), window, cx)
}

fn policy(duration: std::time::Duration) -> Transition {
    let (x1, y1, x2, y2) = motion::EASE;
    Transition::new(duration).easing(Easing::cubic_bezier(x1, y1, x2, y2).expect("a valid curve"))
}

/// The focus ring around its parent, which must be `relative`.
pub(super) fn draw_ring(ring: Ring) -> Div {
    let (out, r) = match ring {
        Ring::Outside(r) => {
            let out = measure::RING + measure::RING_GAP;
            (-out, r + out)
        }
        Ring::Inside(r) => (scale::NONE, r),
    };
    div()
        .absolute()
        .top(out)
        .left(out)
        .right(out)
        .bottom(out)
        .rounded(r)
        .border(measure::RING)
        .border_color(ink().accent)
        .debug_selector(|| "kit-focus-ring".into())
        .child(super::page::note_focus())
}

/// Fades in what floats. With reduced motion it is there at once.
pub(super) fn appear(id: impl Into<ElementId>, el: Div) -> AnimationElement<Div> {
    let (x1, y1, x2, y2) = motion::EASE;
    let ease = Easing::cubic_bezier(x1, y1, x2, y2).expect("a valid curve");
    let animation = Animation::new(motion::OVERLAY_IN).with_easing(move |t| ease.sample(t));
    el.with_animation(id, animation, |el, t| el.opacity(t))
}

/// The surface of what floats.
pub(super) fn floating() -> Div {
    let c = ink();
    div()
        .flex()
        .flex_col()
        .bg(c.raised)
        .text_color(c.text)
        .border(measure::LINE)
        .border_color(c.line)
        .rounded(radius::SURFACE)
        .shadow(scale::overlay_shadow())
}

/// An icon in the middle of the first line of a text beside it that can have several lines.
pub(super) fn first_line(icon: Icon, small: bool, text: Type, color: Color) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .h(text.line())
        .child(icon.draw(small, Some(color.into())))
}

/// Why a value or a choice is wrong, under its control.
pub(super) fn error_line(why: SharedString) -> Div {
    let color = ink().danger;
    bar(Gap::Tight)
        .items_start()
        .child(first_line(Icon::Failed, true, Type::META, color))
        .child(Text::meta(why).color(color))
}

/// `control` at its own width, also in a column, which would stretch it.
pub(super) fn natural(control: impl IntoElement) -> Div {
    div().flex().min_w_0().max_w_full().child(control)
}

/// A row of parts, centered on one line.
pub(super) fn bar(gap: Gap) -> Div {
    div().flex().items_center().gap(gap.px()).min_w_0()
}

/// Parts, one under the other.
pub(super) fn stack(gap: Gap) -> Div {
    div().flex().flex_col().gap(gap.px()).min_w_0()
}

thread_local! {
    static PROBES: Cell<usize> = const { Cell::new(0) };
}

/// A name for the tests, which measure each text and each control: `kit-text-0`, `kit-text-1`.
/// GPUI asks for it only in a test.
pub(super) fn probe(kind: &'static str) -> impl FnOnce() -> String {
    move || {
        PROBES.with(|n| {
            let i = n.get();
            n.set(i + 1);
            format!("kit-{kind}-{i}")
        })
    }
}

/// Starts the names of [`probe`] again, before a draw.
#[doc(hidden)]
pub fn restart_probes() {
    PROBES.with(|n| n.set(0));
}
