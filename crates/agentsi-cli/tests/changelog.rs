//! `scripts/changelog.sh`: the release folds the fragments of `changelog.d/` into
//! `CHANGELOG.md`, and the check of a pull request asks for a fragment.

use std::path::Path;
use std::process::Command;
use tempfile::TempDir;

const CHANGELOG: &str = "# Changelog

## [Unreleased]

## [0.2.0] - 2026-12-28

- Old.

[Unreleased]: https://example.invalid/r/compare/v0.2.0...HEAD
[0.2.0]: https://example.invalid/r/compare/v0.1.0...v0.2.0
";

/// A checkout with the script, a changelog and `changelog.d/README.md`.
fn checkout() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/changelog.sh");
    write(dir.path(), "CHANGELOG.md", CHANGELOG);
    write(dir.path(), "changelog.d/README.md", "# Fragments\n");
    write(
        dir.path(),
        "scripts/changelog.sh",
        &std::fs::read_to_string(script).unwrap(),
    );
    dir
}

fn write(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn read(root: &Path, path: &str) -> String {
    std::fs::read_to_string(root.join(path)).unwrap()
}

/// Exit success and stderr.
fn run(root: &Path, args: &[&str]) -> (bool, String) {
    let out = Command::new("sh")
        .arg(root.join("scripts/changelog.sh"))
        .args(args)
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn git(root: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
        ])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(root)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .status()
        .unwrap()
        .success();
    assert!(ok, "git {args:?}");
}

#[test]
fn a_release_folds_the_fragments_in_section_order_and_deletes_them() {
    let dir = checkout();
    let root = dir.path();
    write(
        root,
        "changelog.d/a.md",
        "Fixed\n\nA crash on start.\nIt took a long line.\n",
    );
    write(root, "changelog.d/b.md", "Added\n- A button.\n- A key.\n\n");
    write(root, "changelog.d/c.md", "Fixed\r\n\r\n- A leak.\r\n");
    let (ok, err) = run(root, &["release", "0.3.0", "2027-01-02"]);
    assert!(ok, "{err}");
    assert_eq!(
        read(root, "CHANGELOG.md"),
        "# Changelog

## [Unreleased]

## [0.3.0] - 2027-01-02

### Added

- A button.
- A key.

### Fixed

- A crash on start.
  It took a long line.
- A leak.

## [0.2.0] - 2026-12-28

- Old.

[Unreleased]: https://example.invalid/r/compare/v0.3.0...HEAD
[0.3.0]: https://example.invalid/r/compare/v0.2.0...v0.3.0
[0.2.0]: https://example.invalid/r/compare/v0.1.0...v0.2.0
"
    );
    let left: Vec<_> = std::fs::read_dir(root.join("changelog.d"))
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(left, ["README.md"]);
}

#[test]
fn a_release_that_cannot_be_right_changes_nothing() {
    let dir = checkout();
    let root = dir.path();
    let (ok, err) = run(root, &["release", "0.3.0"]);
    assert!(!ok && err.contains("no fragment"), "{err}");

    write(root, "changelog.d/a.md", "Added\n\n- A button.\n");
    for (version, why) in [("0.2.0", "already"), ("v0.3", "not a version")] {
        let (ok, err) = run(root, &["release", version]);
        assert!(!ok && err.contains(why), "{err}");
    }
    write(root, "changelog.d/b.md", "New\n\n- A key.\n");
    let (ok, err) = run(root, &["release", "0.3.0"]);
    assert!(
        !ok && err.contains("changelog.d/b.md: the first line"),
        "{err}"
    );
    write(root, "changelog.d/b.md", "Added\n\n");
    let (ok, err) = run(root, &["release", "0.3.0"]);
    assert!(!ok && err.contains("no entry"), "{err}");

    assert_eq!(read(root, "CHANGELOG.md"), CHANGELOG);
    assert!(root.join("changelog.d/a.md").exists());
}

#[test]
fn the_check_asks_for_a_fragment_when_the_code_changes() {
    let dir = checkout();
    let root = dir.path();
    git(root, &["init", "-q", "-b", "main"]);
    git(root, &["add", "-A"]);
    git(root, &["commit", "-q", "-m", "base"]);
    git(root, &["switch", "-q", "-c", "work"]);
    let commit = |path: &str, text: &str| {
        write(root, path, text);
        git(root, &["add", "-A"]);
        git(root, &["commit", "-q", "-m", path]);
    };

    commit("docs/a.md", "a\n");
    let (ok, err) = run(root, &["check", "main"]);
    assert!(ok, "{err}");

    for folder in ["crates", "plugin", "packaging"] {
        commit(&format!("{folder}/x"), "x\n");
        let (ok, err) = run(root, &["check", "main"]);
        assert!(!ok && err.contains("no fragment"), "{folder}: {err}");
        git(root, &["reset", "-q", "--hard", "HEAD~1"]);
    }

    commit("crates/x", "x\n");
    commit("changelog.d/work.md", "Fixed\n\n- A thing.\n");
    let (ok, err) = run(root, &["check", "main"]);
    assert!(ok, "{err}");

    // A release changes the plugin and deletes the fragments that it folds.
    git(root, &["switch", "-q", "-c", "release"]);
    git(root, &["branch", "-q", "-f", "main", "HEAD"]);
    commit("plugin/x", "0.3.0\n");
    git(root, &["rm", "-q", "changelog.d/work.md"]);
    git(root, &["commit", "-q", "-m", "drop"]);
    let (ok, err) = run(root, &["check", "main"]);
    assert!(!ok && err.contains("no fragment"), "{err}");
    commit("CHANGELOG.md", "folded\n");
    let (ok, err) = run(root, &["check", "main"]);
    assert!(ok, "{err}");

    commit("changelog.d/work.md", "Oops\n\n- A thing.\n");
    let (ok, err) = run(root, &["check", "main"]);
    assert!(!ok && err.contains("first line"), "{err}");

    commit("changelog.d/redesign/b2.md", "Fixed\n\n- A thing.\n");
    let (ok, err) = run(root, &["check", "main"]);
    assert!(!ok && err.contains("changelog.d/redesign/"), "{err}");
}

#[test]
fn a_release_tag_needs_one_version_in_the_manifests_and_the_changelog() {
    let dir = checkout();
    let root = dir.path();
    write(
        root,
        "Cargo.toml",
        "[workspace.package]\nversion = \"0.2.0\"\n\n[workspace.dependencies]\n",
    );
    write(
        root,
        "plugin/.claude-plugin/plugin.json",
        "{\n  \"version\": \"0.2.0\"\n}\n",
    );
    assert!(run(root, &["tag", "v0.2.0"]).0);
    let notes = Command::new("sh")
        .arg(root.join("scripts/changelog.sh"))
        .args(["notes", "0.2.0"])
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&notes.stdout), "- Old.\n");

    for tag in ["ghostty-vt-abc", "v0.3.0", "0.2.0", "v0.2"] {
        assert!(!run(root, &["tag", tag]).0, "{tag}");
    }
    write(
        root,
        "plugin/.claude-plugin/plugin.json",
        "{\n  \"version\": \"0.1.0\"\n}\n",
    );
    let (ok, err) = run(root, &["tag", "v0.2.0"]);
    assert!(!ok && err.contains("plugin.json"), "{err}");
    write(
        root,
        "plugin/.claude-plugin/plugin.json",
        "{\n  \"version\": \"0.2.0\"\n}\n",
    );
    write(
        root,
        "CHANGELOG.md",
        &CHANGELOG.replace("## [0.2.0]", "## [0.1.9]"),
    );
    let (ok, err) = run(root, &["tag", "v0.2.0"]);
    assert!(!ok && err.contains("CHANGELOG.md"), "{err}");
}
