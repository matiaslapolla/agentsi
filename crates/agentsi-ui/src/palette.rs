//! The palette: the colors of the app, the terminal pane and the pill.
//!
//! `palette.json` is the only place that names a color. To change the palette, change that file:
//! no component changes. The tests of this file, of `tokens` and of the kit check the contrast of what it holds.
//! It has the shape of one entry of `docs/research/redesign-0.3/palettes/palettes.json`.
use std::cell::Cell;
use std::sync::LazyLock;

use gpui_kit::{Hsla, Rgba};
use serde_json::Value;

const FILE: &str = include_str!("../palette.json");

/// A color, `0xRRGGBB`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color(pub u32);

impl Color {
    pub const fn rgba(self) -> Rgba {
        let c = self.0;
        Rgba {
            r: ((c >> 16) & 0xff) as f32 / 255.0,
            g: ((c >> 8) & 0xff) as f32 / 255.0,
            b: (c & 0xff) as f32 / 255.0,
            a: 1.0,
        }
    }

    pub fn hsla(self) -> Hsla {
        self.rgba().into()
    }

    /// This color at `alpha` (0 to 1).
    pub fn alpha(self, alpha: f32) -> Hsla {
        let mut c = self.hsla();
        c.a = alpha;
        c
    }

    /// The opaque color that `self` at `alpha` gives over `below`.
    pub const fn over(self, below: Color, alpha: f32) -> Color {
        const fn channel(top: u32, below: u32, shift: u32, alpha: f32) -> u32 {
            let a = ((top >> shift) & 0xff) as f32;
            let b = ((below >> shift) & 0xff) as f32;
            let v = a * alpha + b * (1.0 - alpha) + 0.5;
            (v as u32) << shift
        }
        Color(
            channel(self.0, below.0, 16, alpha)
                | channel(self.0, below.0, 8, alpha)
                | channel(self.0, below.0, 0, alpha),
        )
    }
}

impl From<Color> for Hsla {
    fn from(c: Color) -> Self {
        c.hsla()
    }
}

/// So a component writes `.bg(ink().surface)` with no conversion.
impl From<Color> for gpui_kit::Fill {
    fn from(c: Color) -> Self {
        c.hsla().into()
    }
}

/// WCAG 2.x contrast ratio of two opaque colors.
pub fn contrast(a: Color, b: Color) -> f32 {
    fn luminance(c: Color) -> f32 {
        let ch = |shift: u32| {
            let v = ((c.0 >> shift) & 0xff) as f32 / 255.;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * ch(16) + 0.7152 * ch(8) + 0.0722 * ch(0)
    }
    let (la, lb) = (luminance(a), luminance(b));
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// The colors of one mode, light or dark.
#[derive(Clone, Debug, PartialEq)]
pub struct Palette {
    /// The window, the sidebar and the ground of a terminal.
    pub canvas: Color,
    /// The area where the owner reads and writes.
    pub surface: Color,
    /// What floats: a menu, a dialog, a toast.
    pub raised: Color,
    pub hover: Color,
    pub selected: Color,
    pub text: Color,
    pub text_2: Color,
    pub text_3: Color,
    /// A line that separates. It carries no meaning, so it has no contrast limit.
    pub line: Color,
    /// The edge of a control: 3:1 on each surface.
    pub control_border: Color,
    /// Selection, focus and running work. Nothing else.
    pub accent: Color,
    pub ok: Color,
    pub warn: Color,
    pub danger: Color,
    pub ok_tint: Color,
    pub warn_tint: Color,
    pub danger_tint: Color,
    /// The 16 colors of a terminal, normal then bright.
    pub terminal: [Color; 16],
    /// The slot of `terminal` that programs also use as a ground, so it reaches 3:1 only.
    pub terminal_ground_slot: usize,
    pub code: Code,
}

/// The colors of code, one for each kind of word. They come from the terminal colors.
#[derive(Clone, Debug, PartialEq)]
pub struct Code {
    pub word: Color,
    pub text: Color,
    pub number: Color,
    pub call: Color,
    pub kind: Color,
    pub name: Color,
}

const TERMINAL: [&str; 16] = [
    "black",
    "red",
    "green",
    "yellow",
    "blue",
    "magenta",
    "cyan",
    "white",
    "bright-black",
    "bright-red",
    "bright-green",
    "bright-yellow",
    "bright-blue",
    "bright-magenta",
    "bright-cyan",
    "bright-white",
];

/// The light and the dark colors of one palette file.
#[derive(Clone, Debug, PartialEq)]
struct Pair {
    light: Palette,
    dark: Palette,
}

impl Pair {
    fn parse(text: &str) -> Result<Pair, String> {
        let file: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
        Ok(Pair {
            // Black is the darkest text of a light terminal, and bright white the palest.
            light: Palette::parse(&file["light"], 15).map_err(|e| format!("light: {e}"))?,
            dark: Palette::parse(&file["dark"], 0).map_err(|e| format!("dark: {e}"))?,
        })
    }
}

impl Palette {
    pub fn light() -> &'static Palette {
        &PAIR.light
    }

    pub fn dark() -> &'static Palette {
        &PAIR.dark
    }

    fn parse(mode: &Value, terminal_ground_slot: usize) -> Result<Palette, String> {
        let color = |group: &str, name: &str| {
            mode[group][name]
                .as_str()
                .and_then(|s| s.strip_prefix('#'))
                .filter(|s| s.len() == 6)
                .and_then(|s| u32::from_str_radix(s, 16).ok())
                .map(Color)
                .ok_or_else(|| format!("{group}.{name} must be a color, for example \"#0a50e3\""))
        };
        let token = |name: &str| color("tokens", name);
        let mut terminal = [Color(0); 16];
        for (slot, name) in terminal.iter_mut().zip(TERMINAL) {
            *slot = color("terminal", name)?;
        }
        let mut palette = Palette {
            canvas: token("canvas")?,
            surface: token("surface")?,
            raised: token("raised")?,
            hover: token("hover")?,
            selected: token("selected")?,
            text: token("text")?,
            text_2: token("text-2")?,
            text_3: token("text-3")?,
            line: token("line")?,
            control_border: token("control-border")?,
            accent: token("accent")?,
            ok: token("ok")?,
            warn: token("warn")?,
            danger: token("danger")?,
            ok_tint: token("ok-tint")?,
            warn_tint: token("warn-tint")?,
            danger_tint: token("danger-tint")?,
            terminal,
            terminal_ground_slot,
            code: Code {
                word: Color(0),
                text: Color(0),
                number: Color(0),
                call: Color(0),
                kind: Color(0),
                name: Color(0),
            },
        };
        palette.code = palette.make_code();
        Ok(palette)
    }

    fn make_code(&self) -> Code {
        let [_, red, green, yellow, blue, magenta, cyan, ..] = self.terminal;
        let between = |a: Color, b: Color| self.readable(a.over(b, 0.5));
        Code {
            word: self.readable(blue),
            text: self.readable(yellow),
            number: between(red, yellow),
            call: between(green, cyan),
            kind: between(yellow, green),
            name: between(blue, magenta),
        }
    }

    /// `hue` moved to the text color until it reads on each surface.
    fn readable(&self, hue: Color) -> Color {
        let grounds = [self.canvas, self.surface, self.raised, self.hover];
        (0..=20)
            .map(|step| self.text.over(hue, step as f32 * 0.05))
            .find(|c| grounds.iter().all(|&g| contrast(*c, g) >= 4.5))
            .unwrap_or(self.text)
    }
}

static PAIR: LazyLock<Pair> =
    LazyLock::new(|| Pair::parse(FILE).unwrap_or_else(|e| panic!("palette.json: {e}")));

thread_local! {
    static CURRENT: Cell<Option<&'static Palette>> = const { Cell::new(None) };
}

/// The palette in effect on this thread. Before the first [`set_palette`], the dark one.
pub fn current_palette() -> &'static Palette {
    CURRENT.with(Cell::get).unwrap_or_else(Palette::dark)
}

/// Makes `palette` the one that the color functions read. GPUI draws on the main thread, so
/// the choice is thread-local, as `appearance::current` is.
pub fn set_palette(palette: &'static Palette) {
    CURRENT.with(|c| c.set(Some(palette)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_palette_is_the_one_that_the_owner_chose() {
        let file: Value = serde_json::from_str(FILE).unwrap();
        assert_eq!(file["id"], "tinta");
        assert_eq!(Palette::light().accent, Color(0x0a50e3));
        assert_eq!(Palette::dark().canvas, Color(0x161719));
        assert_eq!(Palette::dark().terminal[4], Color(0x5fa4fc));
    }

    #[test]
    fn a_new_value_in_the_file_reaches_the_palette_with_no_other_change() {
        let text = FILE.replace("#0a50e3", "#123456");
        assert_eq!(Pair::parse(&text).unwrap().light.accent, Color(0x123456));
    }

    #[test]
    fn a_missing_or_bad_color_names_its_place() {
        let text = FILE.replace("\"warn-tint\"", "\"other\"");
        let error = Pair::parse(&text).unwrap_err();
        assert!(error.starts_with("light: tokens.warn-tint"), "{error}");
        let text = FILE.replace("#fe7a6e", "red");
        let error = Pair::parse(&text).unwrap_err();
        assert!(error.starts_with("dark: terminal.red"), "{error}");
    }

    #[test]
    fn code_reads_on_each_surface() {
        for p in [Palette::light(), Palette::dark()] {
            let c = &p.code;
            for color in [c.word, c.text, c.number, c.call, c.kind, c.name] {
                for ground in [p.canvas, p.surface, p.raised, p.hover] {
                    assert!(contrast(color, ground) >= 4.5, "{color:?} on {ground:?}");
                }
            }
        }
    }

    #[test]
    fn each_surface_reads_apart_from_the_next() {
        for p in [Palette::light(), Palette::dark()] {
            // `surface` and `raised` can be equal: a line and a shadow lift what floats.
            for (name, a, b) in [
                ("canvas and surface", p.canvas, p.surface),
                ("surface and hover", p.surface, p.hover),
                ("raised and hover", p.raised, p.hover),
            ] {
                let c = contrast(a, b);
                assert!(c >= 1.06, "{name}: {c:.3} to 1");
            }
        }
    }

    #[test]
    fn contrast_matches_known_values() {
        assert!((contrast(Color(0x000000), Color(0xffffff)) - 21.0).abs() < 0.01);
        assert!((contrast(Color(0x777777), Color(0xffffff)) - 4.48).abs() < 0.01);
    }

    #[test]
    fn over_mixes_in_srgb() {
        assert_eq!(Color(0xffffff).over(Color(0x000000), 0.5), Color(0x808080));
        assert_eq!(Color(0x0a50e3).over(Color(0xffffff), 1.0), Color(0x0a50e3));
    }
}
