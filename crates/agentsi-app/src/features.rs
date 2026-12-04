//! `<config>/agentsi/features.toml`: the feature toggles. A feature page whose toggle is off shows
//! nowhere in the layout: no row in the Products tree, no menu entry, no Settings section. The
//! palette still opens it, under "Pages".
//!
//! ```toml
//! desk = true
//! git = false
//! ```
//!
//! - A missing file, or a missing key, means off.
//! - A key that names no feature, a value that is not true or false, or a file that does not parse
//!   gives off for that part and one line in [`note`]. The app starts anyway.
//! - [`change`] applies a toggle at once and saves it. A file that does not parse is not
//!   overwritten, as `keys.toml` is not.

use std::path::{Path, PathBuf};

use gpui_kit::{App, Global};
use toml_edit::{DocumentMut, value};

use crate::screens::ScreenKind;
use crate::screens::settings::Section;

pub const FILE_NAME: &str = "features.toml";

/// A feature that is not a priority of the app, with a page of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feature {
    Desk,
    Git,
    Voice,
    Setup,
    Roles,
    Memory,
    Hosts,
    Guide,
}

impl Feature {
    pub const ALL: [Feature; 8] = [
        Feature::Desk,
        Feature::Git,
        Feature::Voice,
        Feature::Setup,
        Feature::Roles,
        Feature::Memory,
        Feature::Hosts,
        Feature::Guide,
    ];

    /// The key in `features.toml`.
    pub fn key(self) -> &'static str {
        match self {
            Feature::Desk => "desk",
            Feature::Git => "git",
            Feature::Voice => "voice",
            Feature::Setup => "setup",
            Feature::Roles => "roles",
            Feature::Memory => "memory",
            Feature::Hosts => "hosts",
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
            Feature::Hosts => "Hosts",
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
            Feature::Hosts => "The SSH hosts of hosts.toml.",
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
            Section::Hosts => Some(Feature::Hosts),
            Section::Guide => Some(Feature::Guide),
            _ => None,
        }
    }
}

/// The toggles in effect. Each feature is off by default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Features([bool; 8]);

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
            .unwrap_or(Features([true; 8]))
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

/// The toggle of `f` in effect.
pub fn shown(f: Feature, cx: &App) -> bool {
    Features::get(cx).on(f)
}

/// `<config>/agentsi/features.toml`.
pub fn path() -> Option<PathBuf> {
    crate::layout::path().map(|p| p.with_file_name(FILE_NAME))
}

/// The file in `path`, and one line for the owner when something in it cannot be used.
pub fn read(path: &Path) -> (Features, Option<String>) {
    match std::fs::read_to_string(path) {
        Ok(text) => parse(&text, path),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Features::default(), None),
        Err(e) => (
            Features::default(),
            Some(format!(
                "{} cannot be read: {e}. Each feature page stays off.",
                path.display()
            )),
        ),
    }
}

fn parse(text: &str, path: &Path) -> (Features, Option<String>) {
    let doc: DocumentMut = match text.parse() {
        Ok(d) => d,
        Err(e) => {
            let e: toml_edit::TomlError = e;
            return (
                Features::default(),
                Some(format!(
                    "{} does not parse: {}. Each feature page stays off.",
                    path.display(),
                    e.message()
                )),
            );
        }
    };
    let mut problems = Vec::new();
    let mut features = Features::default();
    for (key, item) in doc.iter() {
        match (Feature::from_key(key), item.as_bool()) {
            (Some(f), Some(on)) => features.set(f, on),
            (Some(_), None) => problems.push(format!("{key} must be true or false.")),
            (None, _) => problems.push(format!("{key}: no feature has this name.")),
        }
    }
    let note = (!problems.is_empty()).then(|| {
        format!(
            "{}: {} Each of these stays off.",
            path.display(),
            problems.join(" ")
        )
    });
    (features, note)
}

fn write(path: &Path, features: Features) -> Result<(), String> {
    crate::keys::edit(path, |doc| {
        for f in Feature::ALL {
            doc[f.key()] = value(features.on(f));
        }
        Ok(())
    })
}

/// The file and the line about it, kept as a global so the settings screen shows them.
#[derive(Clone, Debug, Default)]
struct Setting {
    path: Option<PathBuf>,
    note: Option<String>,
}

impl Global for Setting {}

/// Reads the file at `path` and makes it the toggles of the app. The app calls this once, at
/// start.
pub fn install(cx: &mut App, path: Option<PathBuf>) {
    let (features, note) = match &path {
        Some(p) => read(p),
        None => (Features::default(), None),
    };
    cx.set_global(Setting { path, note });
    features.apply(cx);
}

/// The line about the file, or none when it is whole.
pub fn note(cx: &App) -> Option<String> {
    cx.try_global::<Setting>().and_then(|s| s.note.clone())
}

/// Turns `f` on or off and saves the toggles. The layout changes at once, even when the save
/// fails. The error is one line for the owner, and [`note`] shows it too.
pub fn change(cx: &mut App, f: Feature, on: bool) -> Result<(), String> {
    let mut next = Features::get(cx);
    next.set(f, on);
    next.apply(cx);
    let saved = match cx.try_global::<Setting>().and_then(|s| s.path.clone()) {
        Some(path) => write(&path, next),
        None => Err("There is no config folder, so the feature toggles cannot be saved.".into()),
    };
    let mut setting = cx.try_global::<Setting>().cloned().unwrap_or_default();
    setting.note = saved.clone().err();
    cx.set_global(setting);
    saved
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tempdir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("agentsi-features-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_missing_features_file_turns_each_of_the_eight_toggles_off() {
        let dir = tempdir("missing");
        let (features, note) = read(&dir.join(FILE_NAME));
        assert_eq!(note, None);
        assert_eq!(features, Features::default());
        for f in Feature::ALL {
            assert!(!features.on(f), "{f:?} is off");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_features_file_round_trips_and_a_bad_line_stays_off_with_a_note() {
        let dir = tempdir("round");
        let file = dir.join(FILE_NAME);
        let mut want = Features::default();
        want.set(Feature::Git, true);
        want.set(Feature::Guide, true);
        write(&file, want).unwrap();
        assert_eq!(read(&file), (want, None));
        for f in Feature::ALL {
            assert_eq!(Feature::from_key(f.key()), Some(f));
        }

        std::fs::write(&file, "git = true\ndesk = \"yes\"\nchat = true\n").unwrap();
        let (features, note) = read(&file);
        assert!(features.on(Feature::Git));
        assert!(!features.on(Feature::Desk));
        let note = note.expect("a note");
        assert!(note.contains("desk must be true or false"), "{note}");
        assert!(note.contains("chat: no feature has this name"), "{note}");

        std::fs::write(&file, "git = ").unwrap();
        let (features, note) = read(&file);
        assert_eq!(features, Features::default());
        assert!(note.unwrap().contains("does not parse"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
