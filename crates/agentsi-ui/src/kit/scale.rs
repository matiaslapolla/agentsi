//! The measures of the kit: type, space, radius, size and time. This is the only file of the kit
//! with a raw number. The colors are in `palette.json`.
use std::time::Duration;

use gpui_kit::{BoxShadow, FontWeight, Pixels, black, point, px};

use crate::appearance::current;
use crate::palette::{Palette, current_palette};

/// The palette in effect.
pub(crate) fn ink() -> &'static Palette {
    current_palette()
}

/// One step of the type scale: the size and the height of a line. Both follow the text size
/// that the owner picks.
#[derive(Clone, Copy)]
pub(crate) struct Type {
    size: f32,
    line: f32,
    pub(crate) weight: FontWeight,
}

impl Type {
    pub(crate) const META: Type = Type::of(12., 16., FontWeight::NORMAL);
    pub(crate) const UI: Type = Type::of(14., 20., FontWeight::NORMAL);
    pub(crate) const READING: Type = Type::of(15., 24., FontWeight::NORMAL);
    pub(crate) const HEADING: Type = Type::of(16., 24., FontWeight::SEMIBOLD);
    pub(crate) const TITLE: Type = Type::of(20., 28., FontWeight::SEMIBOLD);
    pub(crate) const UI_SIZE: Pixels = px(14.);
    pub(crate) const STRONG: FontWeight = FontWeight::MEDIUM;
    const fn of(size: f32, line: f32, weight: FontWeight) -> Type {
        Type { size, line, weight }
    }

    pub(crate) fn size(self) -> Pixels {
        px(self.size + f32::from(current().text_offset))
    }

    pub(crate) fn line(self) -> Pixels {
        let grown = self.line * f32::from(self.size()) / self.size;
        px(grown.round())
    }
}

/// The steps between elements: 4, 8, 12, 16, 24 and 32 px.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gap {
    /// Parts of one thing: an icon and its word.
    Tight,
    /// Things of one group: two buttons.
    Small,
    /// Lines of a form.
    Medium,
    /// The edge of an area.
    Large,
    /// Two groups.
    Wide,
    /// Two parts of a page.
    Page,
}

impl Gap {
    pub(crate) const fn px(self) -> Pixels {
        px(match self {
            Gap::Tight => 4.,
            Gap::Small => 8.,
            Gap::Medium => 12.,
            Gap::Large => 16.,
            Gap::Wide => 24.,
            Gap::Page => 32.,
        })
    }
}

pub(crate) mod radius {
    use super::*;
    pub const CONTROL: Pixels = px(6.);
    pub const SURFACE: Pixels = px(10.);
    pub const FULL: Pixels = px(9999.);
}

pub(crate) mod measure {
    use super::*;
    /// The least height of a control and of a row. Larger text makes them higher.
    pub const CONTROL: Pixels = px(32.);
    pub const CONTROL_SMALL: Pixels = px(28.);
    pub const ROW: Pixels = px(32.);
    pub const ROW_TWO_LINES: Pixels = px(48.);
    pub const HEADER: Pixels = px(44.);
    pub const LINE: Pixels = px(1.);
    /// The focus ring, and the gap between it and the control.
    pub const RING: Pixels = px(2.);
    pub const RING_GAP: Pixels = px(2.);
    /// The side line of a pending decision and of the selected row.
    pub const SIDE_LINE: Pixels = px(2.);
    pub const CHECKBOX: Pixels = px(16.);
    pub const SWITCH_WIDTH: Pixels = px(32.);
    pub const SWITCH_HEIGHT: Pixels = px(18.);
    pub const SWITCH_THUMB: Pixels = px(12.);
    pub const SWITCH_INSET: Pixels = px(2.);
    pub const MENU_MIN: Pixels = px(200.);
    pub const MENU_MAX: Pixels = px(360.);
    pub const LIST_MAX_HEIGHT: Pixels = px(320.);
    pub const DIALOG: Pixels = px(440.);
    /// The results of the search have more groups than a menu.
    pub const PALETTE_LIST: Pixels = px(440.);
    pub const PALETTE: Pixels = px(560.);
    pub const TOAST: Pixels = px(360.);
    pub const TAB_MAX: Pixels = px(220.);
    /// The label column of the label and value rows.
    pub const LABEL: Pixels = px(140.);
    /// The height of a sample of a terminal.
    pub const FRAME: Pixels = px(176.);
    /// The least width of an error beside its buttons.
    pub const WORDS: Pixels = px(200.);
    pub const CONVERSATION: Pixels = px(680.);
    /// The room over a heading of each level in the text of an agent, for one unit of the text
    /// size. The Markdown renderer has the same numbers, and a test compares them.
    pub const OVER_HEADING: [f32; 6] = [1.98, 32. / 15., 23.8 / 15., 1.4, 19.6 / 15., 18.2 / 15.];
    pub const PAGE: Pixels = px(880.);
    /// From this width, a panel shows a list beside its detail.
    pub const SIDE_BY_SIDE: Pixels = px(640.);
    /// The height of two lists, one under the other, with what they need around them.
    pub const LISTS: Pixels = px(600.);
    /// The column of a form.
    pub const FORM: Pixels = px(560.);
    /// The least width for a list of places beside the open place.
    pub const SIDES: Pixels = px(720.);
    /// The width of the sidebar.
    pub const SIDEBAR: Pixels = px(264.);
    /// The least width of the centre beside a detail, and the widths of the detail.
    pub const CENTRE: Pixels = px(440.);
    pub const DETAIL_LEAST: Pixels = px(360.);
    pub const DETAIL: f32 = 460.;
    /// A window with less width has no room for the sidebar beside the centre.
    pub const NARROW: Pixels = px(720.);
    /// The part of the line of a detail that takes the pointer.
    pub const GRIP: Pixels = px(8.);
    pub const CHART_LABEL: Pixels = px(120.);
    /// The part of the window that the lines over a composer can take.
    pub const NOTICES: f32 = 0.22;
    pub const CHART_BAR: Pixels = px(8.);
    pub const CHART_HEIGHT: Pixels = px(200.);
    /// The first size of the window.
    pub const WINDOW: (Pixels, Pixels) = (px(1280.), px(820.));
    /// The side columns that the owner drags: a list of places, and a list of files or commits.
    pub const PLACES: Pixels = px(200.);
    pub const LIST: Pixels = px(248.);
    pub const COLUMN_LEAST: Pixels = px(180.);
    /// The most of its row that a side column takes.
    pub const COLUMN_MOST: f32 = 0.5;
    /// From the top of the window to a question or the search.
    pub const OVER_TOP: Pixels = px(64.);
    /// A line of a loading block.
    pub const SKELETON: Pixels = px(10.);
}

/// An icon beside UI text, and one beside meta text. It grows with the text.
pub(crate) fn icon(small: bool) -> Pixels {
    let offset = f32::from(current().text_offset).max(0.);
    px(if small { 14. } else { 16. } + offset)
}

pub(crate) const DISABLED: f32 = 0.45;
/// What was true some time ago. The text still reaches 4.5:1 on the canvas.
pub(crate) const STALE: f32 = 0.85;
/// How far a hovered and a pressed ink fill move to the surface.
pub(crate) const INK_HOVER: f32 = 0.12;
pub(crate) const INK_PRESS: f32 = 0.22;
/// How far a pressed quiet fill moves to the text, and a danger fill to the danger color.
pub(crate) const PRESS: f32 = 0.04;
pub(crate) const DANGER_PRESS: f32 = 0.08;
/// The canvas behind a dialog.
pub(crate) const SCRIM: f32 = 0.7;
/// The accent over a selected text, and over a place where a thing can drop.
pub(crate) const SELECTION: f32 = 0.32;
pub(crate) const DROP: f32 = 0.12;
/// The edge of a glow at rest: it still reaches 3:1 on each surface.
pub(crate) const GLOW: f32 = 0.75;
/// The tint of a state at the start of its fade.
pub(crate) const TINT: f32 = 0.35;

pub(crate) mod motion {
    use super::Duration;
    pub const HOVER: Duration = Duration::from_millis(100);
    pub const OVERLAY_IN: Duration = Duration::from_millis(160);
    pub const EASE: (f32, f32, f32, f32) = (0.2, 0., 0., 1.);
    /// A load that ends before this shows nothing.
    pub const LOADING_DELAY: Duration = Duration::from_millis(300);
    pub const TOAST: Duration = Duration::from_secs(6);
    pub const COPIED: Duration = Duration::from_secs(2);
    /// One rise and fall of a glow, and the most frames of it in a second.
    pub const PULSE: Duration = Duration::from_millis(1200);
    pub const PULSE_FPS: f32 = 30.;
    pub const TINT: Duration = Duration::from_millis(260);
}

/// The one shadow. Only what floats has it.
pub(crate) fn overlay_shadow() -> Vec<BoxShadow> {
    let dark = std::ptr::eq(ink(), Palette::dark());
    vec![BoxShadow {
        color: black().opacity(if dark { 0.40 } else { 0.16 }),
        offset: point(px(0.), px(8.)),
        blur_radius: px(24.),
        spread_radius: px(0.),
        inset: false,
    }]
}

pub(crate) const NONE: Pixels = px(0.);
/// The part keeps its place and does not show.
pub(crate) const HIDDEN: f32 = 0.;
