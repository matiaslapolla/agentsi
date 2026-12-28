//! The settings `features.*`, in the form of the old `features.toml`: the feature toggles. A feature page whose toggle is off shows
//! nowhere in the layout: no row in the Products tree, no menu entry, no Settings section. The
//! palette still opens it, under "Pages".
//!
//! ```toml
//! desk = true
//! git = false
//! ```
//!
//! - A missing key means off.
//! - A key that names no feature or a value that is not true or false
//!   gives off for that part and one line in [`note`]. The app starts anyway.
//! - [`change`] applies a toggle at once and saves it.

use crate::shelf::Doc;

use gpui_kit::{App, Global};
use toml_edit::value;

use crate::screens::ScreenKind;
use crate::screens::settings::Section;

/// A feature that is not a priority of the app, with a page of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feature {
    Desk,
    Git,
    Voice,
    Setup,
    Roles,
    Memory,
    Guide,
}

impl Feature {
    pub const ALL: [Feature; 7] = [
        Feature::Desk,
        Feature::Git,
        Feature::Voice,
        Feature::Setup,
        Feature::Roles,
        Feature::Memory,
        Feature::Guide,
    ];

    /// The key of the setting.
    pub fn key(self) -> &'static str {
        match self {
            Feature::Desk => "desk",
            Feature::Git => "git",
            Feature::Voice => "voice",
            Feature::Setup => "setup",
            Feature::Roles => "roles",
            Feature::Memory => "memory",
            Feature::Guide => "guide",
        }
    }

    pub fn from_key(key: &str) -> Option<Feature> {
        Feature::ALL.into_iter().find(|f| f.key() == key)
    }

    pub fn title(self) -> &'static str {
        match self {
            Feature::Desk => "Desk",
            Feature::Git => "Git",
            Feature::Voice => "Voice",
            Feature::Setup => "Setup",
            Feature::Roles => "Roles",
            Feature::Memory => "Memory",
            Feature::Guide => "Guide",
        }
    }

    /// One line on what the feature is.
    pub fn line(self) -> &'static str {
        match self {
            Feature::Desk => "The front desk of a product: its decisions and its conversation.",
            Feature::Git => "The git panel of a product, and the shared git config.",
            Feature::Voice => "The voice models, the voices, the vocabulary and the dictation key.",
            Feature::Setup => "The setup of a new product, and the update of a brief.",
            Feature::Roles => {
                "The roles of a product: the roster, the overlays and the specialists."
            }
            Feature::Memory => "The memory of the agents of a product, and its reflections.",
            Feature::Guide => "The guide of the program.",
        }
    }

    /// The feature of a screen, or `None` for a screen of no feature page.
    pub fn of_screen(kind: ScreenKind) -> Option<Feature> {
        match kind {
            ScreenKind::Desk => Some(Feature::Desk),
            ScreenKind::Git => Some(Feature::Git),
            ScreenKind::Roles => Some(Feature::Roles),
            ScreenKind::Memory => Some(Feature::Memory),
            ScreenKind::Setup => Some(Feature::Setup),
            ScreenKind::Guide => Some(Feature::Guide),
            _ => None,
        }
    }

    /// The feature of a Settings section, or `None` for a section of no feature page.
    pub fn of_section(section: Section) -> Option<Feature> {
        match section {
            Section::VoiceModels
            | Section::Vocabulary
            | Section::Voices
            | Section::DictationKey => Some(Feature::Voice),
            Section::Git => Some(Feature::Git),
            Section::Guide => Some(Feature::Guide),
            _ => None,
        }
    }
}

/// The toggles in effect. Each feature is off by default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Features([bool; 7]);

impl Global for Features {}

impl Features {
    pub fn on(self, f: Feature) -> bool {
        self.0[f as usize]
    }

    pub fn set(&mut self, f: Feature, on: bool) {
        self.0[f as usize] = on;
    }

    /// The toggles of the app. Without the global, as in a test that does not install it, each
    /// feature shows: the layout is the one from before the toggles.
    pub fn get(cx: &App) -> Features {
        cx.try_global::<Features>()
            .copied()
            .unwrap_or(Features([true; 7]))
    }

    /// Makes `self` the toggles of the app. Each window draws again, the cached views too, so
    /// the change needs no restart.
    pub fn apply(self, cx: &mut App) {
        if cx.try_global::<Features>() == Some(&self) {
            return;
        }
        cx.set_global(self);
        cx.refresh_windows();
    }
}

/// The settings of `from`, and one line for the owner when something in them cannot be used.
pub fn read(from: &Doc) -> (Features, Option<String>) {
    let doc = from.read();
    let mut problems = Vec::new();
    let mut features = Features::default();
    for (key, item) in doc.iter() {
        match (Feature::from_key(key), item.as_bool()) {
            (Some(f), Some(on)) => features.set(f, on),
            (Some(_), None) => problems.push(format!("{key} must be true or false.")),
            // The toggle of the SSH hosts of version 0.2.0: it stays in the file.
            (None, _) if key == "hosts" => {}
            (None, _) => problems.push(format!("{key}: no feature has this name.")),
        }
    }
    let note =
        (!problems.is_empty()).then(|| format!("{} Each of these stays off.", problems.join(" ")));
    (features, note)
}

fn write(to: &Doc, features: Features) -> Result<(), String> {
    to.edit(|doc| {
        for f in Feature::ALL {
            doc[f.key()] = value(features.on(f));
        }
        Ok(())
    })
}

/// The settings and the line about them, kept as a global so the settings screen shows them.
#[derive(Clone, Debug, Default)]
struct Setting {
    doc: Option<Doc>,
    note: Option<String>,
}

impl Global for Setting {}

/// Reads the settings of `install` again and applies them.
pub fn reload(cx: &mut App) {
    let doc = cx.try_global::<Setting>().and_then(|s| s.doc.clone());
    install(cx, doc);
}

/// Makes the settings of `doc` the toggles of the app. The app calls this once, at start.
pub fn install(cx: &mut App, doc: Option<Doc>) {
    let (features, note) = match &doc {
        Some(d) => read(d),
        None => (Features::default(), None),
    };
    cx.set_global(Setting { doc, note });
    features.apply(cx);
}

/// The line about the settings, or none when they are whole.
pub fn note(cx: &App) -> Option<String> {
    cx.try_global::<Setting>().and_then(|s| {
        s.note
            .clone()
            .or_else(|| s.doc.as_ref().and_then(Doc::error))
    })
}

/// Turns `f` on or off and saves the toggles. The layout changes at once, even when the save
/// fails. The error is one line for the owner, and [`note`] shows it too.
pub fn change(cx: &mut App, f: Feature, on: bool) -> Result<(), String> {
    let mut next = Features::get(cx);
    next.set(f, on);
    next.apply(cx);
    let saved = match cx.try_global::<Setting>().and_then(|s| s.doc.clone()) {
        Some(doc) => write(&doc, next),
        None => Err("The settings are not open, so the feature toggles cannot be saved.".into()),
    };
    let mut setting = cx.try_global::<Setting>().cloned().unwrap_or_default();
    setting.note = saved.clone().err();
    cx.set_global(setting);
    saved
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tempdir(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("agentsi-features-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_choices_and_the_defaults_are_the_ones_of_the_cli() {
        let doc = Doc::text("features", "");
        write(&doc, Features::default()).unwrap();
        doc.agrees_with_the_catalogue(|d| read(d).1);
    }

    #[test]
    fn a_missing_features_file_turns_each_of_the_eight_toggles_off() {
        let dir = tempdir("missing");
        let (features, note) = read(&Doc::file(&dir.join("features.toml")));
        assert_eq!(note, None);
        assert_eq!(features, Features::default());
        for f in Feature::ALL {
            assert!(!features.on(f), "{f:?} is off");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_features_round_trip_and_a_bad_line_stays_off_with_a_note() {
        let dir = tempdir("round");
        let file = dir.join("features.toml");
        let mut want = Features::default();
        want.set(Feature::Git, true);
        want.set(Feature::Guide, true);
        write(&Doc::file(&file), want).unwrap();
        assert_eq!(read(&Doc::file(&file)), (want, None));
        for f in Feature::ALL {
            assert_eq!(Feature::from_key(f.key()), Some(f));
        }

        std::fs::write(&file, "git = true\ndesk = \"yes\"\nchat = true\n").unwrap();
        let (features, note) = read(&Doc::file(&file));
        assert!(features.on(Feature::Git));
        assert!(!features.on(Feature::Desk));
        let note = note.expect("a note");
        assert!(note.contains("desk must be true or false"), "{note}");
        assert!(note.contains("chat: no feature has this name"), "{note}");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
