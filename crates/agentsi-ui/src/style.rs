//! Style helpers for screens. A screen of `agentsi-app` writes no `px(…)`, so the
//! check `rg 'px\(' crates/agentsi-app/src` stays empty.

use gpui_kit::component::tooltip::Tooltip;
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

    /// One line that ends in an ellipsis when it is too long: names, titles, labels, ids and
    /// commands in a row.
    fn shrink_text(self) -> Self {
        self.min_w_0().truncate()
    }

    /// One line that starts with an ellipsis when it is too long, so the end of a path stays.
    fn shrink_path(self) -> Self {
        self.min_w_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis_start()
    }

    /// Lines that wrap inside the width of the parent, and break a long word: messages, errors
    /// and notes in a column.
    fn wrap_text(self) -> Self {
        self.min_w_0().max_w_full()
    }

    /// At most `lines` lines inside the width of the parent, and an ellipsis at the end of the
    /// last one: a long text in a fixed row.
    fn clamp_text(self, lines: usize) -> Self {
        self.min_w_0().line_clamp(lines).text_ellipsis()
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

pub trait TipExt: StatefulInteractiveElement + Sized {
    /// A tooltip with the full text of an element that can end in an ellipsis. Use it when no
    /// other place shows that text.
    fn full_text(self, text: impl Into<SharedString>) -> Self {
        let text = text.into();
        self.tooltip(move |window, cx| Tooltip::new(text.clone()).build(window, cx))
    }
}

impl<T: StatefulInteractiveElement> TipExt for T {}
