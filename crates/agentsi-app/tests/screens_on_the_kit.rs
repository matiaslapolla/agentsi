//! A screen that moved to `agentsi_ui::kit` has no raw color, size or font value.
#[path = "../../agentsi-ui/tests/raw_values/mod.rs"]
mod raw_values;

use std::path::Path;

use raw_values::{Rule, find_in};

/// The files that moved, from `src/`. A unit that moves a screen adds its files here.
const MOVED: &[&str] = &[
    "files.rs",
    "grid.rs",
    "minutes_list.rs",
    "screens/activity.rs",
    "screens/activity/github.rs",
    "screens/activity/run.rs",
    "screens/add_project.rs",
    "screens/agent/definition.rs",
    "screens/agent/draft.rs",
    "screens/agent/learning.rs",
    "screens/agent/mod.rs",
    "screens/agent/triggers.rs",
    "screens/agent/versions.rs",
    "screens/agent/words.rs",
    "screens/agent_list.rs",
    "screens/changes.rs",
    "screens/chat/composer.rs",
    "screens/chat/items.rs",
    "screens/chat/meeting.rs",
    "screens/chat/mod.rs",
    "screens/chat/model.rs",
    "screens/chat/parts.rs",
    "screens/chat/rows.rs",
    "screens/chat/suggest.rs",
    "screens/decisions.rs",
    "screens/detail.rs",
    "screens/git.rs",
    "screens/git/branches.rs",
    "screens/git/history.rs",
    "screens/git/sync.rs",
    "screens/git_config.rs",
    "screens/minute.rs",
    "screens/minutes.rs",
    "screens/project.rs",
    "screens/project/forms.rs",
    "screens/sessions.rs",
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
    "screens/settings/sample.rs",
    "screens/settings/terminal.rs",
    "screens/settings/vocabulary.rs",
    "screens/settings/voice.rs",
    "screens/settings/you.rs",
    "screens/stories.rs",
    "screens/story.rs",
    "screens/ticket.rs",
    "screens/tickets.rs",
    "shell/detail.rs",
    "shell/link.rs",
    "shell/palette_actions.rs",
    "sidebar.rs",
    "verdicts.rs",
    "voice.rs",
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
