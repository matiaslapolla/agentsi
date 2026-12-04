//! The fit check of the golden tests: overlapping text, text cut with no ellipsis, a control
//! below its minimum size, and text outside the window.
//!
//! The golden harness reads the glyphs and the opaque fills of a drawn frame. A control records
//! its bounds and its minimum size with [`probe`] while the frame draws.
use std::cell::RefCell;

use gpui_kit::{
    App, Bounds, IntoElement, ParentElement as _, Pixels, SharedString, Size, Styled as _, Window,
    canvas, div,
};

/// A rectangle in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn right(self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(self) -> f32 {
        self.y + self.h
    }

    pub fn area(self) -> f32 {
        self.w.max(0.) * self.h.max(0.)
    }

    /// The common part, which has no area when the two do not meet.
    pub fn intersect(self, o: Rect) -> Rect {
        let x = self.x.max(o.x);
        let y = self.y.max(o.y);
        Rect {
            x,
            y,
            w: (self.right().min(o.right()) - x).max(0.),
            h: (self.bottom().min(o.bottom()) - y).max(0.),
        }
    }

    pub fn contains(self, o: Rect) -> bool {
        o.x >= self.x - SLACK
            && o.y >= self.y - SLACK
            && o.right() <= self.right() + SLACK
            && o.bottom() <= self.bottom() + SLACK
    }

    fn of(b: Bounds<Pixels>) -> Rect {
        Rect {
            x: f32::from(b.origin.x),
            y: f32::from(b.origin.y),
            w: f32::from(b.size.width),
            h: f32::from(b.size.height),
        }
    }
}

/// The antialiasing edge of a glyph and the rounding of a layout, in px.
const SLACK: f32 = 0.5;
/// Two glyphs overlap when they share more than this part of the smaller one. Neighbor glyphs
/// of one word touch, but share far less.
const OVERLAP: f32 = 0.3;

/// One drawn glyph or icon: its draw order, its bounds and the clip of its parents.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glyph {
    pub order: u32,
    pub bounds: Rect,
    pub mask: Rect,
}

/// An opaque fill, clipped to its parents. A glyph under it is hidden.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cover {
    pub order: u32,
    pub bounds: Rect,
}

/// A control as it drew, and its minimum size.
#[derive(Clone, Debug, PartialEq)]
pub struct Control {
    pub name: SharedString,
    pub bounds: Rect,
    pub min_w: f32,
    pub min_h: f32,
}

/// What one frame drew.
#[derive(Clone, Debug, Default)]
pub struct Frame {
    pub window: Option<Rect>,
    pub glyphs: Vec<Glyph>,
    pub covers: Vec<Cover>,
    pub controls: Vec<Control>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Fault {
    /// Two glyphs of one layer cover each other.
    Overlap { a: Rect, b: Rect },
    /// A glyph passes the side of its parent, so the text is cut with no ellipsis.
    Cut { glyph: Rect, parent: Rect },
    /// A control drew smaller than its minimum.
    Undersized(Control),
    /// A glyph with no clipping parent passes the edge of the window.
    OutsideWindow(Rect),
}

/// The faults of `frame`.
pub fn check(frame: &Frame) -> Vec<Fault> {
    let visible: Vec<Glyph> = frame
        .glyphs
        .iter()
        .copied()
        .filter(|g| g.bounds.intersect(g.mask).area() > 0.)
        .collect();
    let mut faults = Vec::new();
    for g in &visible {
        if g.bounds.x < g.mask.x - SLACK || g.bounds.right() > g.mask.right() + SLACK {
            faults.push(Fault::Cut {
                glyph: g.bounds,
                parent: g.mask,
            });
        }
        // A smaller mask is a scroll area or a clipped container that cuts the glyph on purpose.
        if let Some(w) = frame.window
            && g.mask.contains(w)
            && !w.contains(g.bounds)
        {
            faults.push(Fault::OutsideWindow(g.bounds));
        }
    }
    faults.extend(overlaps(&visible, &frame.covers));
    faults.extend(
        frame
            .controls
            .iter()
            .filter(|c| c.bounds.w < c.min_w - SLACK || c.bounds.h < c.min_h - SLACK)
            .cloned()
            .map(Fault::Undersized),
    );
    faults
}

fn overlaps(glyphs: &[Glyph], covers: &[Cover]) -> Vec<Fault> {
    let mut by_x = glyphs.to_vec();
    by_x.sort_by(|a, b| a.bounds.x.total_cmp(&b.bounds.x));
    let mut faults = Vec::new();
    for (i, a) in by_x.iter().enumerate() {
        for b in by_x[i + 1..]
            .iter()
            .take_while(|b| b.bounds.x < a.bounds.right())
        {
            let shared = a
                .bounds
                .intersect(b.bounds)
                .intersect(a.mask)
                .intersect(b.mask);
            let smaller = a.bounds.area().min(b.bounds.area());
            if smaller <= 0. || shared.area() <= OVERLAP * smaller {
                continue;
            }
            let (low, high) = (a.order.min(b.order), a.order.max(b.order));
            let hidden = covers.iter().any(|c| {
                c.order > low
                    && c.order < high
                    && c.bounds.intersect(shared).area() >= shared.area()
            });
            if !hidden {
                faults.push(Fault::Overlap {
                    a: a.bounds,
                    b: b.bounds,
                });
            }
        }
    }
    faults
}

thread_local! {
    static CONTROLS: RefCell<Vec<Control>> = const { RefCell::new(Vec::new()) };
}

/// An empty element over its parent that records the bounds of the parent, a control of
/// `min` size at least. The parent must be `relative`.
pub fn probe(name: impl Into<SharedString>, min: Size<Pixels>) -> impl IntoElement {
    let name = name.into();
    div().absolute().top_0().left_0().size_full().child(
        canvas(
            move |bounds: Bounds<Pixels>, _: &mut Window, _: &mut App| {
                CONTROLS.with(|c| {
                    c.borrow_mut().push(Control {
                        name,
                        bounds: Rect::of(bounds),
                        min_w: f32::from(min.width),
                        min_h: f32::from(min.height),
                    })
                })
            },
            |_, _, _, _| {},
        )
        .size_full(),
    )
}

/// The controls that drew on this thread since the last call.
pub fn take_controls() -> Vec<Control> {
    CONTROLS.with(|c| std::mem::take(&mut *c.borrow_mut()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    const SCREEN: Rect = Rect {
        x: 0.,
        y: 0.,
        w: 400.,
        h: 300.,
    };

    fn glyph(order: u32, x: f32, mask: Rect) -> Glyph {
        Glyph {
            order,
            bounds: rect(x, 10., 8., 12.),
            mask,
        }
    }

    fn frame(glyphs: Vec<Glyph>, covers: Vec<Cover>) -> Frame {
        Frame {
            window: Some(SCREEN),
            glyphs,
            covers,
            controls: Vec::new(),
        }
    }

    #[test]
    fn neighbor_glyphs_of_one_word_pass() {
        let f = frame(
            vec![glyph(1, 10., SCREEN), glyph(2, 17., SCREEN)],
            Vec::new(),
        );
        assert_eq!(check(&f), Vec::new());
    }

    #[test]
    fn two_labels_on_one_spot_overlap() {
        let f = frame(
            vec![glyph(1, 10., SCREEN), glyph(2, 12., SCREEN)],
            Vec::new(),
        );
        assert!(matches!(check(&f)[..], [Fault::Overlap { .. }]));
    }

    #[test]
    fn a_label_under_an_opaque_layer_is_hidden_not_overlapped() {
        let cover = Cover {
            order: 2,
            bounds: rect(0., 0., 100., 100.),
        };
        let f = frame(
            vec![glyph(1, 10., SCREEN), glyph(3, 12., SCREEN)],
            vec![cover],
        );
        assert_eq!(check(&f), Vec::new());
    }

    #[test]
    fn a_glyph_past_the_side_of_its_parent_is_cut() {
        let parent = rect(0., 0., 14., 100.);
        let f = frame(vec![glyph(1, 10., parent)], Vec::new());
        assert!(matches!(check(&f)[..], [Fault::Cut { .. }]));
        let f = frame(vec![glyph(1, 30., parent)], Vec::new());
        assert_eq!(check(&f), Vec::new(), "a glyph out of sight is not drawn");
    }

    #[test]
    fn a_half_row_of_a_scroll_list_at_the_window_bottom_passes() {
        let list = rect(0., 200., 400., 100.);
        let half = Glyph {
            order: 1,
            bounds: rect(10., 294., 8., 12.),
            mask: list,
        };
        assert_eq!(check(&frame(vec![half], Vec::new())), Vec::new());
    }

    #[test]
    fn an_unclipped_label_past_the_window_bottom_fails() {
        let label = Glyph {
            order: 1,
            bounds: rect(10., 294., 8., 12.),
            mask: SCREEN,
        };
        assert_eq!(
            check(&frame(vec![label], Vec::new())),
            vec![Fault::OutsideWindow(rect(10., 294., 8., 12.))]
        );
    }

    #[test]
    fn a_glyph_past_the_window_and_a_small_control_fail() {
        let f = frame(vec![glyph(1, 396., rect(0., 0., 500., 300.))], Vec::new());
        assert!(check(&f).contains(&Fault::OutsideWindow(rect(396., 10., 8., 12.))));
        let mut f = frame(Vec::new(), Vec::new());
        f.controls.push(Control {
            name: "button:ok".into(),
            bounds: rect(0., 0., 20., 20.),
            min_w: 28.,
            min_h: 28.,
        });
        assert!(matches!(check(&f)[..], [Fault::Undersized(_)]));
    }
}
