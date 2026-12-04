//! Style helpers for screens. A screen of `agentsi-app` writes no `px(…)`, so the
//! check `rg 'px\(' crates/agentsi-app/src` stays empty.

use gpui_kit::*;

use crate::tokens::{WorkState, control, motion, radius};

/// The alpha of the glow edge at the top of a pulse.
const PULSE_PEAK: f32 = 1.0;

/// The glow of `state`: an edge in the state color that covers its parent, with no fill and no
/// shadow, and takes no layout space. It fades in, then each pulse raises the alpha of the edge
/// and lowers it to rest. `key` names the animation: use a new key for each alert, so that a
/// new alert pulses again. Returns nothing for a state that has no glow.
pub fn glow(key: impl Into<ElementId>, state: WorkState) -> Option<AnimationElement<Div>> {
    let pulses = state.pulses();
    if pulses == 0 {
        return None;
    }
    let color = state.color();
    let rest = control::GLOW_REST_ALPHA;
    let mut chain = vec![Animation::new(motion::GLOW_IN)];
    chain
        .extend((0..pulses).map(|_| Animation::new(motion::PULSE).with_max_fps(motion::PULSE_FPS)));
    let overlay = div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .rounded(radius::md())
        .border(control::GLOW_EDGE);
    Some(overlay.with_animations(key, chain, move |el, ix, delta| {
        // The last frame is the resting edge, which is also what reduced motion shows.
        let alpha = if ix == 0 {
            rest * delta
        } else {
            let tri = 1. - (2. * delta - 1.).abs();
            rest + (PULSE_PEAK - rest) * tri
        };
        el.border_color(color.alpha(alpha))
    }))
}

/// The tint of `state` over its parent. It fades out in [`motion::DIALOG`] and takes no layout
/// space. Use a new `key` for each opening, so that each opening fades again. With reduced
/// motion the last frame shows at once, and that frame is clear.
pub fn tint_fade(key: impl Into<ElementId>, state: WorkState) -> AnimationElement<Div> {
    let tint = state.tint();
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .with_animation(key, Animation::new(motion::DIALOG), move |el, delta| {
            el.bg(tint.alpha(TINT_PEAK * (1. - delta)))
        })
}

/// The tint at the start of a fade.
const TINT_PEAK: f32 = 0.35;

/// A 1 px edge in the color of `state`, over its parent. It fades in during
/// [`motion::HOVER`] and takes no layout space.
pub fn edge(key: impl Into<ElementId>, state: WorkState) -> AnimationElement<Div> {
    let color = state.color();
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .border_1()
        .with_animation(key, Animation::new(motion::HOVER), move |el, delta| {
            el.border_color(color.alpha(delta))
        })
}

pub trait StyleExt: Styled + Sized {
    /// The same padding on the left and on the right.
    fn pad_x(self, v: Pixels) -> Self {
        self.pl(v).pr(v)
    }

    /// The glow of `state` around this element. See [`glow`].
    fn glow(self, key: impl Into<ElementId>, state: Option<WorkState>) -> Self
    where
        Self: ParentElement,
    {
        match state.and_then(|s| glow(key, s)) {
            Some(g) => self.relative().child(g),
            None => self,
        }
    }
}

impl<T: Styled> StyleExt for T {}

#[cfg(test)]
mod tests {
    use gpui::{
        Context, IntoElement, ParentElement as _, Render, Styled as _, TestAppContext, Window, div,
        px, size,
    };

    use super::{edge, glow, tint_fade};
    use crate::tokens::WorkState;

    struct Animated;

    impl Render for Animated {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .relative()
                .children(glow("glow", WorkState::Blocked))
                .child(tint_fade("tint", WorkState::Blocked))
                .child(edge("edge", WorkState::Blocked))
        }
    }

    /// The frames that the animations ask for after the first one.
    fn frames_after_the_first(cx: &mut TestAppContext, reduced: bool) -> usize {
        cx.update(|cx| cx.set_reduce_motion(reduced));
        let window = cx.open_window(size(px(200.), px(100.)), |_, _| Animated);
        cx.run_until_parked();
        let frames = window
            .update(cx, |_, window, cx| window.simulate_next_frame(cx))
            .expect("the window is open");
        cx.run_until_parked();
        frames
    }

    #[gpui::test]
    fn reduced_motion_draws_the_last_frame_at_once(cx: &mut TestAppContext) {
        assert_eq!(frames_after_the_first(cx, true), 0);
    }

    #[gpui::test]
    fn full_motion_draws_the_frames_between(cx: &mut TestAppContext) {
        assert!(frames_after_the_first(cx, false) > 0);
    }
}
