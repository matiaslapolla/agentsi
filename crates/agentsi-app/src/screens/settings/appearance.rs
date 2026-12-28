//! The theme, the text size, the motion and the font of the terminals. A choice applies to the
//! whole app at once, so this screen is its own sample.

use agentsi_ui::appearance::{ColorTheme, MonoFont, Motion, TEXT_OFFSETS};
use agentsi_ui::kit::{self, Gap, Work, layout};
use gpui_kit::*;

use super::{SettingsScreen, named, said};
use crate::appearance::Look;

/// Words that name a font with letters of one width. The list is short on purpose: a font that
/// it misses shows with the switch off. A measure of each font would load each font file.
const MONO_WORDS: [&str; 10] = [
    "mono", "code", "courier", "consol", "menlo", "monaco", "fixed", "term", "hack", "iosevka",
];

/// Whether the name of a font says that its letters have one width.
fn looks_monospace(name: &str) -> bool {
    let name = name.to_lowercase();
    MONO_WORDS.iter().any(|w| name.contains(w))
}

pub(super) struct FontsState {
    /// The fonts of the text system. The first draw of the section reads them.
    names: Option<Vec<SharedString>>,
    pub(super) mono_only: bool,
}

impl Default for FontsState {
    fn default() -> Self {
        FontsState {
            names: None,
            mono_only: true,
        }
    }
}

/// The text of a control at this offset: "14 px, normal".
fn size_label(offset: i8) -> String {
    let size = 14 + i32::from(offset);
    match offset {
        0 => format!("{size} px, normal"),
        _ => format!("{size} px"),
    }
}

impl SettingsScreen {
    fn change_look(
        &mut self,
        control: &'static str,
        f: impl FnOnce(&mut Look),
        cx: &mut Context<Self>,
    ) {
        match crate::appearance::change(cx, f) {
            Ok(()) => self.refused.remove(control),
            Err(e) => self.refused.insert(control.into(), e),
        };
        cx.notify();
    }

    pub(super) fn appearance_section(&mut self, cx: &mut Context<Self>) -> Div {
        let now = crate::appearance::current(cx);
        let theme = self.on(cx, |this, i: usize, _, cx| {
            this.change_look("theme", |l| l.theme = ColorTheme::ALL[i], cx)
        });
        let motion = self.on(cx, |this, i: usize, _, cx| {
            this.change_look("motion", |l| l.motion = Motion::ALL[i], cx)
        });
        let size = self.on(cx, |this, i: usize, _, cx| {
            if let Some(offset) = TEXT_OFFSETS.clone().nth(i) {
                this.change_look("text-size", |l| l.appearance.text_offset = offset, cx)
            }
        });
        layout::form()
            .children(
                crate::appearance::note(cx)
                    .map(|n| named("appearance-note", said(Work::NeedsYou, n))),
            )
            .child(named(
                "theme",
                kit::Choice::one_of(
                    "theme",
                    "Theme",
                    ColorTheme::ALL.map(ColorTheme::label),
                    ColorTheme::ALL
                        .iter()
                        .position(|t| *t == now.theme)
                        .unwrap_or(0),
                    theme,
                )
                .error(self.refusal("theme")),
            ))
            .child(named(
                "text-size",
                kit::Select::new(
                    "text-size",
                    "Text size",
                    TEXT_OFFSETS.map(size_label),
                    TEXT_OFFSETS
                        .clone()
                        .position(|o| o == now.appearance.text_offset),
                )
                .on_choose(size),
            ))
            .children(super::problem(self.refusal("text-size")))
            .child(named(
                "motion",
                kit::Choice::one_of(
                    "motion",
                    "Motion",
                    Motion::ALL.map(Motion::label),
                    Motion::ALL
                        .iter()
                        .position(|m| *m == now.motion)
                        .unwrap_or(0),
                    motion,
                )
                .hint("Reduced: nothing moves or fades.")
                .error(self.refusal("motion")),
            ))
            .child(self.choose_mono(cx))
    }

    fn choose_mono(&mut self, cx: &mut Context<Self>) -> Div {
        let now = MonoFont::get(cx).0;
        let all = self
            .fonts
            .names
            .get_or_insert_with(|| crate::appearance::families(cx));
        let mono_only = self.fonts.mono_only;
        let names: Vec<SharedString> = all
            .iter()
            .filter(|n| !mono_only || looks_monospace(n) || **n == now)
            .cloned()
            .collect();
        let chosen = names.iter().position(|n| *n == now);
        let pick = {
            let names = names.clone();
            self.on(cx, move |this, i: usize, _, cx| {
                let name = names[i].clone();
                this.change_look("font", |l| l.mono_font = MonoFont(name), cx)
            })
        };
        let only = self.on(cx, |this, on: bool, _, cx| {
            this.fonts.mono_only = on;
            cx.notify();
        });
        layout::column(Gap::Medium)
            .child(named(
                "font",
                kit::Select::new("font", "Font of the terminals and the code", names, chosen)
                    .searchable()
                    .on_choose(pick),
            ))
            .child(kit::Text::mono("0O 1lI {} [] => != fn main() 0123456789"))
            .children(super::problem(self.refusal("font")))
            .child(named(
                "mono-only",
                kit::Choice::switch(
                    "mono-only",
                    "List only fonts with letters of one width",
                    mono_only,
                    only,
                ),
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::{looks_monospace, size_label};

    #[test]
    fn the_name_of_a_font_says_that_its_letters_have_one_width() {
        for name in [
            "JetBrains Mono",
            "Fira Code",
            "Courier New",
            "Inconsolata",
            "Hack",
        ] {
            assert!(looks_monospace(name), "{name}");
        }
        for name in ["Atkinson Hyperlegible Next", "Noto Sans", "Cantarell"] {
            assert!(!looks_monospace(name), "{name}");
        }
    }

    #[test]
    fn a_text_size_is_in_px() {
        assert_eq!(size_label(0), "14 px, normal");
        assert_eq!(size_label(-2), "12 px");
        assert_eq!(size_label(4), "18 px");
    }

    use agentsi_ui::appearance::{Appearance, ColorTheme, MonoFont, Motion};
    use agentsi_ui::tokens::{Palette, current_palette};
    use gpui::{TestAppContext, VisualTestContext};

    use crate::screens::settings::Section;
    use crate::screens::settings::tests::support::{
        Setup, draw, keys, pick, press, press_at, setup,
    };
    use crate::shelf::Doc;

    fn file(t: &Setup) -> std::path::PathBuf {
        t.file.with_file_name("appearance.toml")
    }

    /// A restart: the defaults, then the file. It gives what the owner chose.
    fn restart(cx: &mut VisualTestContext, t: &Setup) {
        let saved = cx.update(|_, cx| crate::appearance::current(cx));
        let read = crate::appearance::read(&Doc::file(&file(t)));
        assert_eq!(read, (saved.clone(), None));
        cx.update(|_, cx| {
            crate::appearance::install(cx, None);
            crate::appearance::install(cx, Some(Doc::file(&file(t))));
            assert_eq!(crate::appearance::current(cx), saved);
        });
    }

    #[gpui::test]
    fn each_theme_applies_at_once_and_survives_a_restart(cx: &mut TestAppContext) {
        let (t, cx) = setup(cx, None);
        t.open(cx, Section::Appearance);
        assert!(!file(&t).exists(), "no file until the owner chooses");
        assert_eq!(current_palette(), Palette::dark(), "no file gives Dark");
        let system = cx.update(|_, cx| ColorTheme::System.palette(cx));
        // System, Dark, Light.
        for (at, palette) in [(0, system), (1, Palette::dark()), (2, Palette::light())] {
            press_at(cx, "theme", at);
            assert_eq!(current_palette(), palette, "theme {at}");
        }
        restart(cx, &t);
        assert_eq!(current_palette(), Palette::light());
    }

    #[gpui::test]
    fn each_text_size_applies_at_once_and_survives_a_restart(cx: &mut TestAppContext) {
        let (t, cx) = setup(cx, None);
        t.open(cx, Section::Appearance);
        let mut heights = Vec::new();
        for offset in agentsi_ui::appearance::TEXT_OFFSETS {
            pick(cx, "text-size", "home");
            for _ in -2..offset {
                keys(cx, "down");
            }
            keys(cx, "enter");
            let want = Appearance {
                text_offset: offset,
            };
            assert_eq!(cx.update(|_, cx| Appearance::get(cx)), want);
            heights.push(cx.debug_bounds("settings-nav").unwrap().size.height);
            heights.push(cx.debug_bounds("kit-text-0").unwrap().size.height);
        }
        let texts: Vec<_> = heights.iter().skip(1).step_by(2).collect();
        assert!(texts.windows(2).all(|w| w[0] < w[1]), "{texts:?}");
        restart(cx, &t);
    }

    #[gpui::test]
    fn each_motion_choice_applies_at_once_and_survives_a_restart(cx: &mut TestAppContext) {
        let (t, cx) = setup(cx, None);
        t.open(cx, Section::Appearance);
        // System, Reduced, Full.
        press_at(cx, "motion", 2);
        assert!(!cx.update(|_, cx| cx.reduce_motion()));
        press_at(cx, "motion", 1);
        assert_eq!(cx.update(|_, cx| Motion::get(cx)), Motion::Reduced);
        assert!(cx.update(|_, cx| cx.reduce_motion()));
        restart(cx, &t);
        assert!(cx.update(|_, cx| cx.reduce_motion()), "Reduced reads back");
    }

    #[gpui::test]
    fn a_font_applies_at_once_and_the_switch_shows_the_other_fonts(cx: &mut TestAppContext) {
        let (t, cx) = setup(cx, None);
        t.open(cx, Section::Appearance);
        let other = "Atkinson Hyperlegible Next";
        press(cx, "font");
        cx.simulate_input("atkinson hyperlegible next");
        draw(cx);
        keys(cx, "enter");
        let font = |cx: &mut VisualTestContext| cx.update(|_, cx| MonoFont::get(cx).0.to_string());
        assert_ne!(font(cx), other, "the list has only fonts of one width");
        keys(cx, "escape");
        press(cx, "mono-only");
        press(cx, "font");
        cx.simulate_input("atkinson hyperlegible next");
        draw(cx);
        keys(cx, "enter");
        assert_eq!(font(cx), other);
        assert_eq!(agentsi_ui::tokens::font::mono().as_ref(), other);
        restart(cx, &t);
    }

    #[gpui::test]
    fn a_value_that_cannot_be_used_gives_the_default_and_one_note(cx: &mut TestAppContext) {
        let (t, cx) = setup(cx, None);
        t.open(cx, Section::Appearance);
        assert!(cx.debug_bounds("appearance-note").is_none());
        std::fs::write(file(&t), "theme = \"huge\"\n").unwrap();
        cx.update(|_, cx| crate::appearance::install(cx, Some(Doc::file(&file(&t)))));
        t.screen.update(cx, |_, cx| cx.notify());
        draw(cx);
        let note = cx.update(|_, cx| crate::appearance::note(cx)).unwrap();
        assert!(note.contains("huge"), "{note}");
        assert!(cx.debug_bounds("appearance-note").is_some());

        // The rest of the file stays in use.
        std::fs::write(file(&t), "text_offset = 9\nmotion = \"full\"\n").unwrap();
        cx.update(|_, cx| crate::appearance::install(cx, Some(Doc::file(&file(&t)))));
        let (look, note) = cx.update(|_, cx| {
            (
                crate::appearance::current(cx),
                crate::appearance::note(cx).unwrap(),
            )
        });
        assert_eq!(look.appearance, Appearance::default());
        assert_eq!(look.motion, Motion::Full);
        assert!(note.contains("text_offset must be"));
    }
}
