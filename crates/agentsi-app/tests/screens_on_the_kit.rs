//! A screen that moved to `agentsi_ui::kit` has no raw color, size or font value.
#[path = "../../agentsi-ui/tests/raw_values/mod.rs"]
mod raw_values;

use std::path::Path;

use raw_values::{Rule, find_in};

/// The files that moved, from `src/`. A unit that moves a screen adds its files here.
const MOVED: &[&str] = &[
    "files.rs",
    "minutes_list.rs",
    "screens/detail.rs",
    "screens/git.rs",
    "screens/git/branches.rs",
    "screens/git/history.rs",
    "screens/git/sync.rs",
    "screens/git_config.rs",
    "screens/minute.rs",
    "screens/minutes.rs",
    "screens/stories.rs",
    "screens/story.rs",
    "screens/ticket.rs",
    "screens/tickets.rs",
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
