//! The values of what does not draw with the kit: the terminal pane, which paints cells, and the
//! voice pill, which is a small window with no text. A screen uses `crate::kit` and none of these.
//!
//! The colors come from `palette.json` through [`crate::palette`].
use std::time::Duration;

pub use crate::palette::{Color, Palette, contrast, current_palette, set_palette};

/// The blink of a caret, in a terminal and in a field.
pub const CARET_BLINK: Duration = Duration::from_millis(530);
/// After this time with no typing, a caret stops blinking and stays on.
pub const CARET_IDLE: Duration = Duration::from_secs(5);

/// The colors and the metrics of a terminal pane. The Terminal section of the settings picks
/// the palette, the font size and the line height.
pub mod terminal {
    use super::{Color, Palette, current_palette};
    use crate::appearance::{TerminalPalette, with_terminal};
    use gpui_kit::{Pixels, px};

    /// The colors of one terminal palette. `ansi` holds the 16 colors, normal then bright.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Colors {
        pub background: Color,
        pub foreground: Color,
        pub cursor: Color,
        pub selection: Color,
        pub ansi: [Color; 16],
    }

    impl Colors {
        /// The terminal colors of `palette`: the canvas is the ground, and the accent is the cursor.
        pub fn of(palette: &Palette) -> Colors {
            Colors {
                background: palette.canvas,
                foreground: palette.text,
                cursor: palette.accent,
                selection: palette.selected,
                ansi: palette.terminal,
            }
        }
    }

    /// The colors in effect: the mode that the settings pick, or the one of the color theme.
    pub fn colors() -> Colors {
        Colors::of(match with_terminal(|t| t.palette) {
            TerminalPalette::AgentsiDark => Palette::dark(),
            TerminalPalette::AgentsiLight => Palette::light(),
            TerminalPalette::FollowTheme => current_palette(),
        })
    }

    /// The size of the text of a cell. The text size of the app does not move it.
    pub fn font_size() -> Pixels {
        px(f32::from(with_terminal(|t| t.font_size)))
    }

    /// The height of a row of cells, as a factor of [`font_size`].
    pub fn line_height() -> f32 {
        with_terminal(|t| t.line_height)
    }

    /// The space between the edge of a pane and its cells.
    pub const PADDING: Pixels = px(8.);
    /// The width of a bar cursor, and the height of an underline cursor.
    pub const CURSOR_BAR: Pixels = px(2.);
    /// The opacity of faint text (SGR 2).
    pub const FAINT_ALPHA: f32 = 0.6;
}

/// Font families. `theme::load_fonts` registers the bundled files.
pub mod font {
    use gpui_kit::SharedString;

    use crate::appearance::current_mono_font;

    pub const UI: &str = "Atkinson Hyperlegible Next";
    pub const MONO_DEFAULT: &str = "JetBrains Mono";
    /// The bundled families. The text system knows them on every machine.
    pub const BUNDLED: [&str; 2] = [UI, MONO_DEFAULT];

    /// The family of the text of the app.
    pub fn ui() -> SharedString {
        UI.into()
    }

    /// The family of the terminals, the ids and the code. The owner can pick another one.
    pub fn mono() -> SharedString {
        current_mono_font()
    }
}

/// The measures of the voice pill.
pub mod pill {
    use gpui_kit::{Pixels, Size, px, size};

    /// Under the top edge of the screen.
    pub const MARGIN: Pixels = px(12.);
    /// The step of the bars, the dots and the space between them.
    pub const STEP: Pixels = px(4.);
    pub const ROUND: Pixels = px(9999.);
    pub const BUBBLE: Pixels = px(6.);

    /// The window. An error has a sentence, so it needs more width.
    pub fn window(wide: bool) -> Size<Pixels> {
        size(if wide { px(320.) } else { px(168.) }, px(40.))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_of_a_terminal_reaches_4_5_to_1() {
        for p in [Palette::dark(), Palette::light()] {
            let t = terminal::Colors::of(p);
            let mut pairs = vec![
                ("the text".to_string(), t.foreground, t.background),
                ("the selected text".to_string(), t.foreground, t.selection),
            ];
            pairs.extend(
                (0..16)
                    .filter(|i| *i != p.terminal_ground_slot)
                    .map(|i| (format!("color {i}"), t.ansi[i], t.background)),
            );
            for (name, text, ground) in pairs {
                let c = contrast(text, ground);
                assert!(c >= 4.5, "{name}: {c:.2}");
            }
        }
    }

    #[test]
    fn the_terminal_reads_the_palette_in_effect() {
        for p in [Palette::light(), Palette::dark()] {
            set_palette(p);
            assert_eq!(terminal::colors().ansi, p.terminal);
        }
    }
}
