//! The words on the screen. The owner reads Project, Chat, Terminal, Agent and Approve. The code
//! keeps its own words, so this test reads only the texts between quotes.

use std::path::{Path, PathBuf};

/// A word that a text must not have, and the one in its place.
const OLD: &[(&str, &str)] = &[
    ("product", "project"),
    ("products", "projects"),
    ("desk", "chat"),
    ("pane", "terminal"),
    ("panes", "terminals"),
    ("tab", "terminal"),
    ("tabs", "terminals"),
    ("zone", "terminal"),
    ("zones", "terminals"),
    ("space", "project"),
    ("spaces", "projects"),
    ("role", "agent"),
    ("roles", "agents"),
    ("roster", "agents"),
    ("rail", "sidebar"),
    ("favorite", ""),
    ("favorites", ""),
    ("pinned", ""),
];

/// The screens that another unit replaces, with their words. The unit deletes its line.
const LATER: &[(&str, &str)] = &[
    ("screens/desk.rs", "U1"),
    ("screens/desk_conversation.rs", "U1"),
    ("screens/desk_model.rs", "U1"),
    ("screens/desk_thread.rs", "U1"),
    ("screens/desk_tickets.rs", "U1"),
    ("screens/desk_views.rs", "U1"),
    ("agents.rs", "U2"),
    ("screens/roles.rs", "U2"),
    ("screens/roles_report.rs", "U2"),
    ("screens/setup.rs", "U3"),
    ("screens/setup_stage.rs", "U3"),
];

/// The texts that are right as they are, with the reason.
const RIGHT: &[(&str, &str)] = &[
    ("SPACE", "a key"),
    ("TAB", "a key"),
    (
        "AgentSI: press to talk to a pane",
        "it names the bind in the files of an earlier version",
    ),
    (
        "This is not a key. Copy the whole key, with no space in it.",
        "a blank",
    ),
];

/// One text between quotes, with its line.
struct Said {
    line: usize,
    text: String,
}

/// The texts of a file, without its comments and its tests.
fn texts(source: &str) -> Vec<Said> {
    let source = source
        .find("#[cfg(test)]\nmod ")
        .or_else(|| source.find("#[cfg(test)]\npub(crate) mod "))
        .map_or(source, |end| &source[..end]);
    let c: Vec<char> = source.chars().collect();
    let (mut out, mut i, mut line) = (Vec::new(), 0, 1);
    while i < c.len() {
        match c[i] {
            '\n' => line += 1,
            '/' if c.get(i + 1) == Some(&'/') => {
                while i < c.len() && c[i] != '\n' {
                    i += 1;
                }
                continue;
            }
            // A quote as a character is no start of a text.
            '\'' if c.get(i + 1) == Some(&'"') && c.get(i + 2) == Some(&'\'') => i += 2,
            '\'' if c.get(i + 1) == Some(&'\\') && c.get(i + 3) == Some(&'\'') => i += 3,
            '"' => {
                let at = line;
                let mut text = String::new();
                i += 1;
                while i < c.len() && c[i] != '"' {
                    if c[i] == '\n' {
                        line += 1;
                    }
                    if c[i] == '\\' {
                        i += 1;
                        // A line that goes on in the next one.
                        if c.get(i) == Some(&'\n') {
                            line += 1;
                        }
                        text.push(' ');
                    } else {
                        text.push(c[i]);
                    }
                    i += 1;
                }
                out.push(Said { line: at, text });
            }
            _ => {}
        }
        i += 1;
    }
    out
}

/// A text that the owner reads: it has two words, or one that starts with a capital. The others
/// are ids, methods and keys of files.
fn is_read(text: &str) -> bool {
    let first = text.trim_start().chars().next();
    text.trim().contains(' ') || first.is_some_and(char::is_uppercase)
}

fn old_word(text: &str) -> Option<(&'static str, &'static str)> {
    // What stands between braces is a name of the code.
    let mut depth = 0;
    let said: String = text
        .chars()
        .filter(|c| {
            depth += i32::from(*c == '{') - i32::from(*c == '}');
            depth == 0
        })
        .collect::<String>()
        .to_lowercase();
    let words: Vec<&str> = said
        .split(|c: char| !(c.is_alphanumeric() || "-_.:/".contains(c)))
        .map(|w| w.trim_matches(|c: char| ".:-/".contains(c)))
        .collect();
    OLD.iter().copied().find(|(old, _)| words.contains(old))
}

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let path = e.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if path.is_dir() {
            if name != "tests" {
                files(&path, out);
            }
        } else if name.ends_with(".rs")
            && !["tests.rs", "shots.rs", "fake.rs"].contains(&name.as_str())
        {
            out.push(path);
        }
    }
}

#[test]
fn no_text_of_the_app_has_an_old_word() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut all = Vec::new();
    files(&src, &mut all);
    all.sort();
    let mut found = Vec::new();
    for file in all {
        let name = file
            .strip_prefix(&src)
            .unwrap()
            .to_string_lossy()
            .into_owned();
        if LATER
            .iter()
            .any(|(later, _)| Path::new(&name).starts_with(later))
        {
            continue;
        }
        for said in texts(&std::fs::read_to_string(&file).unwrap()) {
            if !is_read(&said.text) || RIGHT.iter().any(|(right, _)| said.text == *right) {
                continue;
            }
            if let Some((old, new)) = old_word(&said.text) {
                found.push(format!(
                    "{name}:{} \"{}\": {old} -> {new}",
                    said.line, said.text
                ));
            }
        }
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}

#[test]
fn each_screen_that_waits_for_its_unit_is_still_there() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for (file, unit) in LATER {
        assert!(
            src.join(file).exists(),
            "{file} is gone: delete its line of {unit}"
        );
    }
}

#[test]
fn the_check_reads_texts_and_not_code() {
    let source = "// \"a product\"\nlet product = ask(\"Choose a product\"); let q = '\"'; f(\"product.list\")\n";
    let read: Vec<_> = texts(source)
        .into_iter()
        .filter(|t| is_read(&t.text))
        .collect();
    assert_eq!(read.len(), 1);
    assert_eq!(read[0].line, 2);
    assert_eq!(old_word(&read[0].text).unwrap().1, "project");
    assert!(old_word("The {product} is new").is_none());
    assert!(old_word("Run product.list again").is_none());
}
