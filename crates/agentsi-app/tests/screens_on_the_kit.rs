//! The app draws with `agentsi_ui::kit`, so none of its files has a raw color, size or font value.
#[path = "../../agentsi-ui/tests/raw_values/mod.rs"]
mod raw_values;

use std::path::{Path, PathBuf};

use raw_values::{Rule, find_in};

/// What draws no screen: the bench turns the wheel by a number, and a test sets the size of its
/// window.
const NO_SCREEN: [&str; 3] = ["bench.rs", "shots.rs", "tests.rs"];

/// What a file needs and the kit does not have, with the reason.
const NEEDED: [(&str, &str, &str); 7] = [
    ("keys.rs", "`gpui_kit::component::kbd`", "the name of a key"),
    (
        "columns.rs",
        "`gpui_kit::component::resizable`",
        "the edge that the owner drags",
    ),
    (
        "centre.rs",
        "`gpui_kit::component::Placement`",
        "a side of a terminal",
    ),
    (
        "menu_actions.rs",
        "`gpui_kit::component::Placement`",
        "a side of a terminal",
    ),
    (
        "appearance.rs",
        "`agentsi_ui::tokens`",
        "the names of the bundled fonts",
    ),
    (
        "alert_actions.rs",
        "`gpui_kit::component::WindowExt`",
        "a notification of the system",
    ),
    (
        "alert_actions.rs",
        "`gpui_kit::component::notification`",
        "a notification of the system",
    ),
];

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap().to_string();
        if path.is_dir() {
            if name != "tests" {
                files(&path, out);
            }
        } else if name.ends_with(".rs") && !NO_SCREEN.contains(&name.as_str()) {
            out.push(path);
        }
    }
}

#[test]
fn no_file_of_the_app_has_a_raw_value() {
    let mut all = Vec::new();
    files(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut all);
    assert!(all.len() > 80, "{} files", all.len());
    for moved in ["agents.rs", "pane.rs", "prompt.rs", "screens/meeting.rs"] {
        assert!(all.iter().any(|f| f.ends_with(moved)), "{moved}");
    }
    let found: Vec<String> = all
        .iter()
        .flat_map(|f| find_in(f, Rule::Screen))
        .filter(|problem| {
            !NEEDED.iter().any(|(file, what, _)| {
                problem.contains(&format!("/{file} ")) && problem.ends_with(what)
            })
        })
        .collect();
    assert!(found.is_empty(), "{}", found.join("\n"));
}
