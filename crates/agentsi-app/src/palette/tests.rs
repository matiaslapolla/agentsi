//! The prefixes and the match of the palette. The tests over the real shell
//! are in `shell/palette_tests.rs`.

use super::{Kind, kinds, matches, split};

#[test]
fn a_prefix_names_one_source_and_the_rest_is_the_query() {
    assert_eq!(split("@build"), (Some(Kind::Places), "build"));
    assert_eq!(split("  > git  "), (Some(Kind::Actions), "git"));
    assert_eq!(split("#term"), (Some(Kind::Settings), "term"));
    assert_eq!(split("/src/main.rs"), (Some(Kind::Files), "src/main.rs"));
    assert_eq!(split("main.rs"), (None, "main.rs"));
    assert_eq!(split("a/b"), (None, "a/b"));
    assert_eq!(split(""), (None, ""));
    assert_eq!(kinds("@"), [Kind::Places]);
    assert_eq!(kinds(" "), [Kind::Recent, Kind::Actions, Kind::Settings]);
    assert_eq!(
        kinds("git"),
        [Kind::Recent, Kind::Actions, Kind::Places, Kind::Settings]
    );
}

#[test]
fn the_match_reads_the_label_and_the_keywords_with_no_regard_to_case() {
    assert!(matches("Git: Fetch", &["remote"], "git: f"));
    assert!(matches("Git: Fetch", &["remote"], "REMOTE"));
    assert!(matches("Git: Fetch", &["remote"], ""));
    assert!(!matches("Git: Fetch", &["remote"], "push"));
    assert!(!matches("Git: Fetch", &[] as &[&str], "remote"));
}
