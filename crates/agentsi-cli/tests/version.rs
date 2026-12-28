//! One version. The workspace version of `Cargo.toml` is the source. The programs report it,
//! and the plugin manifest and the newest release of the changelog must name it.

use std::path::Path;
use std::process::Command;

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn read(path: &str) -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::fs::read_to_string(root.join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

#[test]
fn agentsi_version_prints_the_version() {
    let out = Command::new(env!("CARGO_BIN_EXE_agentsi"))
        .arg("--version")
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        format!("agentsi {VERSION}\n")
    );
}

#[test]
fn the_plugin_has_the_version_of_the_workspace() {
    let plugin: serde_json::Value =
        serde_json::from_str(&read("plugin/.claude-plugin/plugin.json")).unwrap();
    assert_eq!(plugin["version"], VERSION);
}

#[test]
fn the_newest_release_of_the_changelog_is_the_version_of_the_workspace() {
    let changelog = read("CHANGELOG.md");
    let newest = changelog
        .lines()
        .filter_map(|l| l.strip_prefix("## ["))
        .filter_map(|l| l.split_once(']'))
        .map(|(version, _)| version)
        .find(|v| *v != "Unreleased");
    assert_eq!(newest, Some(VERSION));
}
