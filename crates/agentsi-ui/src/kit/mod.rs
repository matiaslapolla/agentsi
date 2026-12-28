//! The component kit of the 0.3 redesign. How to use it: `crates/agentsi-ui/KIT.md`.
//!
//! A screen says what a thing is, and the kit decides how it looks. So no name here is a color, a
//! size or a font, and a screen that uses the kit writes none. A test checks that.
//!
//! The behavior comes from `gpui-base`. The colors come from `palette.json`, and the measures
//! from `scale.rs`.
mod button;
mod chip;
mod choice;
mod code;
mod composer;
mod cursor;
mod decision;
mod field;
mod frame;
mod header;
mod icon;
pub mod layout;
mod message;
mod notice;
mod object;
mod overlay;
mod page;
mod palette;
mod permission;
#[doc(hidden)]
pub mod preview;
mod progress;
mod prose;
mod prose_cut;
mod row;
pub(crate) mod scale;
mod scroll;
mod section;
mod select;
mod signal;
mod status;
mod tab;
mod text;
mod toast;
mod tool_line;
mod touch;
mod transcript;

use std::rc::Rc;

use gpui_kit::{App, Window};

pub use button::Button;
pub use chip::Chip;
pub use choice::Choice;
pub use code::Code;
pub use composer::{Composer, Composing, Suggestions};
pub use decision::{Decision, DecisionBlock, Verdict};
pub use field::{Area, Field, Line, area, line, message_area, secret};
pub use frame::{Frame, WidthDrag};
pub use header::Header;
pub use icon::{Assets, Icon};
pub use message::{Body, CopyButton, Message, Reply, agent_text};
pub use notice::Notice;
pub use object::{Object, ObjectBlock};
pub use overlay::{Dialog, Menu, MenuItem, Popover};
pub use page::{Page, Sides, scroll_page};
pub use palette::{Found, Palette};
pub use permission::{Answer, Asked, PermissionBlock};
pub use progress::Progress;
pub use prose::Prose;
pub use row::{Row, Rows};
pub use scale::Gap;
pub use scroll::Scroller;
pub use section::Section;
pub use select::Select;
pub use signal::{glow, listening, tint_fade};
pub use status::{Badge, Status, Work};
pub use tab::{Tab, Tabs};
pub use text::{Text, Tone};
pub use toast::{Toast, Toasts};
pub use tool_line::ToolLine;
#[doc(hidden)]
pub use touch::restart_probes;
pub use transcript::{Place, Transcript};

/// What runs when the owner presses a control, with the pointer or with a key.
pub type Handler = Rc<dyn Fn(&mut Window, &mut App)>;

/// What runs at a place of the window: it opens a menu there.
type Spot = Rc<dyn Fn(gpui_kit::Point<gpui_kit::Pixels>, &mut Window, &mut App)>;

/// What runs when the owner chooses one of a list, with its place.
type Choose = Rc<dyn Fn(usize, &mut Window, &mut App)>;

fn handler(f: impl Fn(&mut Window, &mut App) + 'static) -> Handler {
    Rc::new(f)
}

#[cfg(test)]
mod tests {
    use super::scale;
    use crate::palette::{Color, Palette, contrast};

    /// Each color of a text, an icon or a control on each ground where the kit draws it.
    #[test]
    fn text_reaches_4_5_to_1_and_a_control_3_to_1() {
        let mut low = Vec::new();
        for (mode, c) in [("light", Palette::light()), ("dark", Palette::dark())] {
            let mut check = |what: &str, front: Color, ground: Color, least: f32| {
                let got = contrast(front, ground);
                if got < least {
                    low.push(format!("{mode}: {what} is {got:.2}, not {least}"));
                }
            };
            let grounds = [
                ("canvas", c.canvas),
                ("surface", c.surface),
                ("raised", c.raised),
                ("hover", c.hover),
                ("selected", c.selected),
            ];
            let texts = [
                ("text", c.text),
                ("text-2", c.text_2),
                ("text-3", c.text_3),
                ("accent", c.accent),
                ("ok", c.ok),
                ("warn", c.warn),
                ("danger", c.danger),
            ];
            for (g, ground) in grounds {
                for (t, text) in texts {
                    check(&format!("{t} on {g}"), text, ground, 4.5);
                }
                check(
                    &format!("the edge of a control on {g}"),
                    c.control_border,
                    ground,
                    3.,
                );
                check(&format!("the focus ring on {g}"), c.accent, ground, 3.);
            }
            let quiet = c.text.over(c.hover, scale::PRESS);
            for (t, text) in &texts[..3] {
                check(&format!("{t} on a pressed row"), *text, quiet, 4.5);
            }
            for (name, text, tint) in [
                ("ok", c.ok, c.ok_tint),
                ("warn", c.warn, c.warn_tint),
                ("danger", c.danger, c.danger_tint),
            ] {
                check(&format!("{name} on its tint"), text, tint, 4.5);
                check(&format!("text on the {name} tint"), c.text, tint, 4.5);
            }
            let pressed = c.danger.over(c.danger_tint, scale::DANGER_PRESS);
            check("a pressed danger button", c.danger, pressed, 4.5);
            for alpha in [0., scale::INK_HOVER, scale::INK_PRESS] {
                let ink = c.surface.over(c.text, alpha);
                check("the label of the main button", c.surface, ink, 4.5);
                let on = c.text.over(c.accent, alpha);
                check("the mark of a control that is on", c.surface, on, 3.);
            }
        }
        assert!(low.is_empty(), "{}", low.join("\n"));
    }
}
