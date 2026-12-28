//! The match of the search. The tests over the real shell are in `shell/tests.rs`.

use super::matches;

#[test]
fn each_word_is_in_the_label_or_in_a_keyword_with_no_regard_to_case() {
    assert!(matches("Git: Fetch", &["remote"], "git: f"));
    assert!(matches("Git: Fetch", &["remote"], "REMOTE fetch"));
    assert!(matches("Git: Fetch", &["remote"], ""));
    assert!(!matches("Git: Fetch", &["remote"], "git push"));
    assert!(!matches("Git: Fetch", &[] as &[&str], "remote"));
}
