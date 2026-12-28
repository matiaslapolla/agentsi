//! The settings `appearance.*`, in the form of the old `appearance.toml`: the color theme, the text size and the motion. The font of
//! the terminals and the terminal navigation are here too.
//!
//! ```toml
//! theme = "light"       # system, dark or light
//! text_offset = 2       # -2 to 4 px
//! motion = "reduced"    # system, reduced or full
//! mono_font = "JetBrains Mono"  # a family that the text system knows
//! navigation = "top"    # sidebar or top
//! ```
//!
//! - A family that the text system does not know gives the default family and a note, as a
//!   bad value does: GPUI stops at the first line in a family that it cannot find.
//! - The old key `text = "small|medium|large"` reads as the offset -1, 0 or 2. A save writes
//!   `text_offset` in its place.
//! - The keys of [`OLD_KEYS`] have no effect. An old file loads with no note, and a save leaves
//!   them in place, so the version before the redesign still reads them.
//! - No setting means the defaults. An unknown key or an unknown value
//!   gives the default for that part and one line in [`note`]. The app starts anyway.
//! - [`change`] applies a choice at once and saves it.

use crate::shelf::Doc;

use agentsi_ui::appearance::{
    Appearance, ColorTheme, MonoFont, Motion, TEXT_OFFSETS, text_offset_of_size,
};
use agentsi_ui::tokens::font;
use gpui_kit::{App, Global, SharedString};
use toml_edit::{Item, value};

/// Everything that the settings hold.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Look {
    pub appearance: Appearance,
    pub theme: ColorTheme,
    pub motion: Motion,
    pub mono_font: MonoFont,
    pub navigation: Navigation,
}

/// Where the terminal navigation shows: in the Products pane, or in the top bar. Never in both.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Navigation {
    /// The Products pane lists the terminals of each product, and the dock draws no tab bar.
    #[default]
    Sidebar,
    /// The top bar shows a product select and the tabs, and the Products pane lists no
    /// terminal.
    Top,
}

impl Global for Navigation {}

impl Navigation {
    pub const ALL: [Navigation; 2] = [Navigation::Sidebar, Navigation::Top];

    pub fn key(self) -> &'static str {
        match self {
            Navigation::Sidebar => "sidebar",
            Navigation::Top => "top",
        }
    }

    pub fn from_key(key: &str) -> Option<Navigation> {
        Navigation::ALL.into_iter().find(|n| n.key() == key)
    }

    pub fn label(self) -> &'static str {
        match self {
            Navigation::Sidebar => "Products pane",
            Navigation::Top => "Top bar",
        }
    }

    pub fn get(cx: &App) -> Navigation {
        cx.try_global::<Navigation>().copied().unwrap_or_default()
    }

    /// Makes `self` the navigation of the app. Each window draws again, the cached views too,
    /// so the change needs no restart.
    pub(crate) fn apply(self, cx: &mut App) {
        if cx.try_global::<Navigation>() == Some(&self) {
            return;
        }
        cx.set_global(self);
        cx.refresh_windows();
    }
}

/// The choices that the redesign removed.
const OLD_KEYS: [&str; 3] = ["density", "corners", "ui_font"];

/// The settings of `from`, and one line for the owner when something in them cannot be used.
pub fn read(from: &Doc) -> (Look, Option<String>) {
    let doc = from.read();
    let mut problems = Vec::new();
    let mut look = Look::default();
    let mut offset_key = false;
    for (key, item) in doc.iter() {
        match key {
            old if OLD_KEYS.contains(&old) => {}
            // `text_offset` wins over the old key, in any order of the file.
            "text" if !offset_key => pick(
                key,
                item,
                &mut problems,
                text_offset_of_size,
                &mut look.appearance.text_offset,
                &["small", "medium", "large"],
            ),
            "text" => {}
            "text_offset" => {
                offset_key = true;
                look.appearance.text_offset = 0;
                match item.as_integer() {
                    Some(n) if TEXT_OFFSETS.contains(&n.try_into().unwrap_or(i8::MAX)) => {
                        look.appearance.text_offset = n as i8;
                    }
                    _ => problems.push(format!(
                        "text_offset must be a whole number from {} to {}.",
                        TEXT_OFFSETS.start(),
                        TEXT_OFFSETS.end()
                    )),
                }
            }
            "theme" => pick(
                key,
                item,
                &mut problems,
                ColorTheme::from_key,
                &mut look.theme,
                &ColorTheme::ALL.map(ColorTheme::key),
            ),
            "motion" => pick(
                key,
                item,
                &mut problems,
                Motion::from_key,
                &mut look.motion,
                &Motion::ALL.map(Motion::key),
            ),
            "navigation" => pick(
                key,
                item,
                &mut problems,
                Navigation::from_key,
                &mut look.navigation,
                &Navigation::ALL.map(Navigation::key),
            ),
            "mono_font" => match item.as_str().map(str::trim) {
                Some(name) if !name.is_empty() => {
                    look.mono_font = MonoFont(SharedString::from(name.to_string()));
                }
                _ => problems.push(format!("{key} must be the name of a font family.")),
            },
            other => problems.push(format!("{other}: no setting has this name.")),
        }
    }
    let note = (!problems.is_empty()).then(|| {
        format!(
            "{} The default stays for each of these.",
            problems.join(" ")
        )
    });
    (look, note)
}

/// Sets `*slot` from `item` when it names one of `options`. Otherwise adds a line to `problems`.
fn pick<T>(
    key: &str,
    item: &Item,
    problems: &mut Vec<String>,
    parse: fn(&str) -> Option<T>,
    slot: &mut T,
    options: &[&str],
) {
    match item.as_str().map(|s| (s, parse(s))) {
        Some((_, Some(v))) => *slot = v,
        Some((s, None)) => problems.push(format!(
            "{key} \"{s}\" is not a choice ({}).",
            options.join(", ")
        )),
        None => problems.push(format!("{key} must be text ({}).", options.join(", "))),
    }
}

/// The families that the text system knows: the bundled ones first, then the others, sorted.
pub fn families(cx: &App) -> Vec<SharedString> {
    let mut names: Vec<SharedString> = font::BUNDLED.iter().map(|f| (*f).into()).collect();
    for name in cx.text_system().all_font_names() {
        if !font::BUNDLED.contains(&name.as_str()) {
            names.push(name.into());
        }
    }
    names
}

/// `font`, or the default and one line when `known` does not name it.
fn known_font(font: MonoFont, known: &[SharedString]) -> (MonoFont, Option<String>) {
    if known.contains(&font.0) {
        return (font, None);
    }
    let default = MonoFont::default();
    let line = format!(
        "mono_font \"{}\" is not a font of this system, so {} stays.",
        font.0, default.0
    );
    (default, Some(line))
}

/// The settings and the line about them, kept as a global so the settings screen shows them.
#[derive(Clone, Debug, Default)]
pub struct Setting {
    doc: Option<Doc>,
    note: Option<String>,
}

impl Global for Setting {}

/// Makes the settings of `doc` the look of the app. The app calls this once, at start.
/// Reads the settings of `install` again and applies them.
pub fn reload(cx: &mut App) {
    let doc = cx.try_global::<Setting>().and_then(|s| s.doc.clone());
    install(cx, doc);
}

pub fn install(cx: &mut App, doc: Option<Doc>) {
    let (mut look, mut note) = match &doc {
        Some(d) => read(d),
        None => (Look::default(), None),
    };
    // The bundled families need no list of the system: that list costs time at each start.
    if !font::BUNDLED.contains(&look.mono_font.0.as_ref()) {
        let (font, problem) = known_font(look.mono_font, &families(cx));
        look.mono_font = font;
        note = match (note, problem) {
            (Some(n), Some(p)) => Some(format!("{n} {p}")),
            (n, p) => n.or(p),
        };
    }
    cx.set_global(Setting { doc, note });
    apply(cx, look);
}

/// The line about the settings, or none when they are whole.
pub fn note(cx: &App) -> Option<String> {
    cx.try_global::<Setting>().and_then(|s| {
        s.note
            .clone()
            .or_else(|| s.doc.as_ref().and_then(Doc::error))
    })
}

/// Applies `f` to the appearance in effect and saves the result. The look changes at once, even
/// when the save fails. The error is one line for the owner, and [`note`] shows it too.
pub fn change(cx: &mut App, f: impl FnOnce(&mut Look)) -> Result<(), String> {
    let mut next = current(cx);
    f(&mut next);
    apply(cx, next.clone());
    let saved = match cx.try_global::<Setting>().and_then(|s| s.doc.clone()) {
        Some(doc) => write(&doc, &next),
        None => Err("The settings are not open, so the look cannot be saved.".into()),
    };
    let mut setting = cx.try_global::<Setting>().cloned().unwrap_or_default();
    setting.note = saved.clone().err();
    cx.set_global(setting);
    saved
}

/// The look in effect.
pub fn current(cx: &App) -> Look {
    Look {
        appearance: Appearance::get(cx),
        theme: ColorTheme::get(cx),
        motion: Motion::get(cx),
        mono_font: MonoFont::get(cx),
        navigation: Navigation::get(cx),
    }
}

fn apply(cx: &mut App, look: Look) {
    look.appearance.apply(cx);
    look.theme.apply(cx);
    look.motion.apply(cx);
    look.mono_font.apply(cx);
    look.navigation.apply(cx);
}

fn write(to: &Doc, look: &Look) -> Result<(), String> {
    to.edit(|doc| {
        doc.remove("text");
        doc["text_offset"] = value(i64::from(look.appearance.text_offset));
        doc["theme"] = value(look.theme.key());
        doc["motion"] = value(look.motion.key());
        doc["mono_font"] = value(look.mono_font.0.as_ref());
        doc["navigation"] = value(look.navigation.key());
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tempdir(name: &str) -> std::path::PathBuf {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "agentsi-appearance-{name}-{}-{n}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn of(text: &str) -> (Look, Option<String>) {
        read(&Doc::text("appearance", text))
    }

    #[test]
    fn the_choices_and_the_defaults_are_the_ones_of_the_cli() {
        let doc = Doc::text("appearance", "");
        write(&doc, &Look::default()).unwrap();
        doc.agrees_with_the_catalogue(|d| read(d).1);
    }

    #[test]
    fn no_file_gives_the_default_look_and_no_note() {
        let (a, note) = read(&Doc::file(&tempdir("missing").join("appearance.toml")));
        assert_eq!((a, note), (Look::default(), None));
    }

    #[test]
    fn each_word_of_the_file_picks_its_choice() {
        let (a, note) = of("text_offset = 4\n");
        assert_eq!((a.appearance, note), (Appearance { text_offset: 4 }, None));
        let (a, _) = of("text_offset = -2");
        assert_eq!(a.appearance.text_offset, -2);
        assert_eq!((a.theme, a.motion), (ColorTheme::Dark, Motion::System));
        let (a, note) = of("theme = \"light\"\nmotion = \"reduced\"\n");
        assert_eq!(
            (a.theme, a.motion, note),
            (ColorTheme::Light, Motion::Reduced, None)
        );
        let (a, note) = of("theme = \"blue\"\nmotion = 1\n");
        assert_eq!((a.theme, a.motion), (ColorTheme::Dark, Motion::System));
        let note = note.unwrap();
        assert!(note.contains("theme \"blue\" is not a choice (system, dark, light)"));
        assert!(note.contains("motion must be text"));
    }

    #[test]
    fn a_file_of_the_old_look_loads_with_no_note_and_keeps_its_old_keys() {
        let old = "density = \"compact\"\ncorners = \"round\"\ntext_offset = 2\ntheme = \"light\"\n\
                   motion = \"reduced\"\nui_font = \"Inter\"\nmono_font = \"JetBrains Mono\"\n\
                   navigation = \"top\"\n";
        let (a, note) = of(old);
        assert_eq!(note, None);
        assert_eq!(
            a,
            Look {
                appearance: Appearance { text_offset: 2 },
                theme: ColorTheme::Light,
                motion: Motion::Reduced,
                mono_font: MonoFont::default(),
                navigation: Navigation::Top,
            }
        );
        let path = tempdir("old-look").join("appearance.toml");
        std::fs::write(&path, old).unwrap();
        write(&Doc::file(&path), &a).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("density = \"compact\""), "{text}");
        assert_eq!(read(&Doc::file(&path)), (a, None));
    }

    #[test]
    fn a_bad_value_keeps_its_default_and_the_good_ones_stay() {
        let (a, note) = of("theme = \"huge\"\nmotion = \"full\"\ntext_offset = 5\nfont = \"x\"\n");
        assert_eq!((a.theme, a.motion), (ColorTheme::Dark, Motion::Full));
        assert_eq!(a.appearance.text_offset, 0);
        let note = note.expect("one note");
        assert!(note.contains("theme \"huge\" is not a choice (system, dark, light)"));
        assert!(note.contains("text_offset must be a whole number from -2 to 4"));
        assert!(note.contains("font: no setting has this name"));
        assert_eq!(note.lines().count(), 1, "one note, one line: {note}");
    }

    #[test]
    fn a_saved_choice_reads_back() {
        let path = tempdir("save").join("agentsi").join("appearance.toml");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "theme = \"dark\"\n").unwrap();
        let a = Look {
            appearance: Appearance { text_offset: 3 },
            theme: ColorTheme::Light,
            motion: Motion::Full,
            mono_font: MonoFont("Fira Mono".into()),
            navigation: Navigation::Top,
        };
        write(&Doc::file(&path), &a).unwrap();
        assert_eq!(read(&Doc::file(&path)), (a, None));
    }

    #[test]
    fn the_old_text_key_reads_as_its_offset_and_a_save_replaces_it() {
        for (word, offset) in [("small", -1), ("medium", 0), ("large", 2)] {
            let (a, note) = of(&format!("text = \"{word}\""));
            assert_eq!((a.appearance.text_offset, note), (offset, None), "{word}");
        }
        let (a, _) = of("text_offset = 3\ntext = \"small\"\n");
        assert_eq!(a.appearance.text_offset, 3, "the new key wins");
        let (a, _) = of("text = \"small\"\ntext_offset = 3\n");
        assert_eq!(a.appearance.text_offset, 3, "in either order");

        let path = tempdir("old").join("appearance.toml");
        std::fs::write(&path, "text = \"large\"\n").unwrap();
        let (look, _) = read(&Doc::file(&path));
        write(&Doc::file(&path), &look).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("text ="), "{text}");
        assert!(text.contains("text_offset = 2"), "{text}");
    }

    #[test]
    fn a_font_family_reads_as_text_and_an_unknown_one_gives_the_default() {
        let (a, note) = of("mono_font = \" Fira Mono \"\n");
        assert_eq!((a.mono_font.0.as_ref(), note), ("Fira Mono", None));
        let (a, note) = of("mono_font = \"\"\n");
        assert_eq!(a.mono_font, MonoFont::default());
        assert!(
            note.unwrap()
                .contains("mono_font must be the name of a font family")
        );

        let known = ["JetBrains Mono", "Fira Mono"].map(SharedString::from);
        let fira = MonoFont("Fira Mono".into());
        assert_eq!(known_font(fira.clone(), &known), (fira, None));
        let (font, problem) = known_font(MonoFont("Comic Mono".into()), &known);
        assert_eq!(font, MonoFont::default());
        assert!(
            problem
                .unwrap()
                .contains("mono_font \"Comic Mono\" is not a font of this system")
        );
    }

    #[test]
    fn the_navigation_reads_sidebar_or_top_and_a_bad_word_keeps_the_sidebar() {
        assert_eq!(of("").0.navigation, Navigation::Sidebar);
        let (a, note) = of("navigation = \"top\"");
        assert_eq!((a.navigation, note), (Navigation::Top, None));
        let (a, note) = of("navigation = \"left\"");
        assert_eq!(a.navigation, Navigation::Sidebar);
        assert!(
            note.unwrap()
                .contains("navigation \"left\" is not a choice (sidebar, top)")
        );
    }
}
