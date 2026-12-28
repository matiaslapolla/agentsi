//! A screen that moved to `agentsi_ui::kit` has no raw color, size or font value.
#[path = "../../agentsi-ui/tests/raw_values/mod.rs"]
mod raw_values;

use std::path::Path;

use raw_values::{Rule, find_in};

/// The files that moved, from `src/`. A unit that moves a screen adds its files here.
const MOVED: &[&str] = &[
    "screens/settings.rs",
    "screens/settings/alerts.rs",
    "screens/settings/appearance.rs",
    "screens/settings/data.rs",
    "screens/settings/devices.rs",
    "screens/settings/dictation.rs",
    "screens/settings/elevenlabs.rs",
    "screens/settings/git.rs",
    "screens/settings/github.rs",
    "screens/settings/health.rs",
    "screens/settings/keep.rs",
    "screens/settings/keys.rs",
    "screens/settings/models.rs",
    "screens/settings/old_layout.rs",
    "screens/settings/sample.rs",
    "screens/settings/terminal.rs",
    "screens/settings/vocabulary.rs",
    "screens/settings/voice.rs",
    "screens/settings/you.rs",
];

#[test]
fn no_screen_on_the_kit_has_a_raw_value() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let found: Vec<String> = MOVED
        .iter()
        .flat_map(|file| find_in(&src.join(file), Rule::Screen))
        .collect();
    assert!(found.is_empty(), "{}", found.join("\n"));
}
