//! Finds raw colors, sizes and fonts in a source file. `agentsi-ui` checks the kit with it, and
//! `agentsi-app` checks each screen that moved to the kit.
use std::path::Path;

/// How much a file may do.
#[allow(dead_code, reason = "each crate that includes this file uses one rule")]
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    /// The kit styles its elements, with the names of `scale.rs` and of the palette.
    Kit,
    /// A screen styles nothing.
    Screen,
}

/// Functions that make a color or a length from a number.
const MAKERS: [&str; 10] = [
    "px",
    "rems",
    "rgb",
    "rgba",
    "hsla",
    "hsl",
    "black",
    "white",
    "Color",
    "FontWeight",
];
/// Methods whose names carry a number or a size: `.p_4()`, `.text_sm()`.
const SIZED: [&str; 26] = [
    "p", "px", "py", "pt", "pb", "pl", "pr", "m", "mx", "my", "mt", "mb", "ml", "mr", "gap",
    "gap_x", "gap_y", "w", "h", "size", "min_w", "min_h", "max_w", "max_h", "text", "border",
];
const NAMED_SIZES: [&str; 9] = ["xs", "sm", "base", "md", "lg", "xl", "2xl", "3xl", "px"];
/// Style methods with their own names for a value.
const STYLES: [&str; 4] = ["rounded", "shadow", "border", "font"];
/// What only the kit may call.
const KIT_ONLY: [&str; 6] = [
    "bg",
    "text_color",
    "text_size",
    "line_height",
    "opacity",
    "text_bg",
];

/// Each raw value of `source`, with its line. The tests at the end of the file do not count.
pub fn find(source: &str, rule: Rule) -> Vec<String> {
    let mut found = Vec::new();
    for (i, line) in source.lines().enumerate() {
        if line.trim() == "#[cfg(test)]" {
            break;
        }
        let code = line.split("//").next().unwrap_or_default();
        for problem in problems(code, rule) {
            found.push(format!("line {}: {problem}: {}", i + 1, line.trim()));
        }
    }
    found
}

/// [`find`] for a file.
pub fn find_in(path: &Path, rule: Rule) -> Vec<String> {
    let source = std::fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("{} cannot be read: {e}", path.display()));
    find(&source, rule)
        .into_iter()
        .map(|p| format!("{} {p}", path.display()))
        .collect()
}

fn problems(code: &str, rule: Rule) -> Vec<String> {
    let mut found = Vec::new();
    for (at, _) in code.match_indices('#') {
        let hex = code[at + 1..]
            .chars()
            .take_while(char::is_ascii_hexdigit)
            .count();
        if code[..at].ends_with('"') && [3, 6, 8].contains(&hex) {
            found.push("a raw color".into());
        }
    }
    for (method, name) in calls(code) {
        let raw = if method {
            sized(name) || rule == Rule::Screen && styles(name)
        } else {
            MAKERS.contains(&name)
        };
        if raw {
            found.push(format!("`{name}`"));
        }
    }
    if rule == Rule::Screen {
        for old in ["tokens::", "agentsi_ui::components", "agentsi_ui::style"] {
            if code.contains(old) {
                found.push(format!("`{old}`"));
            }
        }
    }
    found
}

/// Each name before a `(`, and whether it is a method.
fn calls(code: &str) -> Vec<(bool, &str)> {
    code.match_indices('(')
        .filter_map(|(end, _)| {
            let start = code[..end]
                .rfind(|c: char| !c.is_alphanumeric() && c != '_')
                .map_or(0, |i| i + 1);
            let name = &code[start..end];
            (!name.is_empty()).then(|| (code[..start].ends_with('.'), name))
        })
        .collect()
}

/// `p_4`, `text_sm`, `rounded_lg`, `font_bold`: the value is in the name. Zero is not a value.
fn sized(name: &str) -> bool {
    let Some((method, size)) = name.rsplit_once('_') else {
        return false;
    };
    let number = size.chars().all(|c| c.is_ascii_digit()) && size != "0";
    let named = NAMED_SIZES.contains(&size) || matches!(size, "bold" | "semibold" | "medium");
    let known = SIZED.contains(&method) || STYLES.iter().any(|s| method.starts_with(s));
    known && (number || named)
}

fn styles(name: &str) -> bool {
    KIT_ONLY.contains(&name) || STYLES.iter().any(|s| name.starts_with(s))
}
