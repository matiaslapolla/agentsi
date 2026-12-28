//! How a terminal or a screen calls the owner: an edge in the color of a state, and a tint that
//! fades. Each covers its parent, which must be `relative`, and takes no room.
use gpui_kit::*;

use super::scale::{self, ink, measure, motion, radius};
use super::status::Work;

/// How many times a glow rises. What waits for the owner calls more than what failed.
fn pulses(work: Work) -> usize {
    match work {
        Work::NeedsYou => 3,
        Work::Failed => 1,
        Work::Running | Work::Done | Work::Idle => 0,
    }
}

fn cover() -> Div {
    div().absolute().top_0().left_0().size_full()
}

/// The glow of a thing that waits or failed. It fades in, rises and rests. A new `id` makes it rise
/// again. With reduced motion only the resting edge shows. Another state has none.
pub fn glow(id: impl Into<ElementId>, work: Work) -> Option<impl IntoElement> {
    let pulses = pulses(work);
    if pulses == 0 {
        return None;
    }
    let color = work.color();
    let mut steps = vec![Animation::new(motion::OVERLAY_IN)];
    steps
        .extend((0..pulses).map(|_| Animation::new(motion::PULSE).with_max_fps(motion::PULSE_FPS)));
    let edge = cover().rounded(radius::CONTROL).border(measure::RING);
    Some(edge.with_animations(id, steps, move |el, step, t| {
        let alpha = if step == 0 {
            scale::GLOW * t
        } else {
            let rise = 1. - (2. * t - 1.).abs();
            scale::GLOW + (1. - scale::GLOW) * rise
        };
        el.border_color(color.alpha(alpha))
    }))
}

/// The tint of a state that goes away: the owner just opened what called. A new `id` fades again.
pub fn tint_fade(id: impl Into<ElementId>, work: Work) -> impl IntoElement {
    let tint = work.tint();
    cover().with_animation(id, Animation::new(motion::TINT), move |el, t| {
        el.bg(tint.alpha(scale::TINT * (1. - t)))
    })
}

/// The edge of the thing that hears what the owner says.
pub fn listening(id: impl Into<ElementId>) -> impl IntoElement {
    let color = ink().accent;
    cover()
        .border(measure::LINE)
        .with_animation(id, Animation::new(motion::HOVER), move |el, t| {
            el.border_color(color.alpha(t))
        })
}

#[cfg(test)]
mod tests {
    use gpui::{
        Context, IntoElement, ParentElement as _, Render, Styled as _, TestAppContext, Window, div,
        px, size,
    };

    use super::{glow, listening, pulses, tint_fade};
    use crate::kit::Work;
    use crate::kit::scale;
    use crate::palette::{Palette, contrast};

    struct Moves;

    impl Render for Moves {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .relative()
                .children(glow("glow", Work::NeedsYou))
                .child(tint_fade("tint", Work::NeedsYou))
                .child(listening("listening"))
        }
    }

    /// The frames that the edges ask for after the first one.
    fn frames_after_the_first(cx: &mut TestAppContext, reduced: bool) -> usize {
        cx.update(|cx| cx.set_reduce_motion(reduced));
        let window = cx.open_window(size(px(200.), px(100.)), |_, _| Moves);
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

    #[test]
    fn only_what_waits_or_failed_glows() {
        assert_eq!(Work::ALL.map(pulses), [0, 3, 1, 0, 0]);
    }

    #[test]
    fn the_resting_edge_reaches_3_to_1_on_each_surface() {
        for p in [Palette::light(), Palette::dark()] {
            for color in [p.warn, p.danger] {
                for ground in [p.canvas, p.surface, p.raised, p.hover] {
                    let edge = color.over(ground, scale::GLOW);
                    assert!(contrast(edge, ground) >= 3., "{color:?} on {ground:?}");
                }
            }
        }
    }
}
