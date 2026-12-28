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

/// Functions that make a color or a length from a number, or that name one.
const MAKERS: [&str; 16] = [
    "px",
    "rems",
    "rgb",
    "rgba",
    "hsla",
    "hsl",
    "black",
    "white",
    "red",
    "green",
    "blue",
    "yellow",
    "opaque_grey",
    "transparent_black",
    "transparent_white",
    "Color",
];
/// Types of a raw value.
const TYPES: [&str; 5] = ["Hsla", "Rgba", "Pixels", "Rems", "FontWeight"];
/// Style methods that take a value, or have it in their name: `.p_4()`, `.text_sm()`.
const SIZED: [&str; 42] = [
    "p",
    "px",
    "py",
    "pt",
    "pb",
    "pl",
    "pr",
    "m",
    "mx",
    "my",
    "mt",
    "mb",
    "ml",
    "mr",
    "gap",
    "gap_x",
    "gap_y",
    "w",
    "h",
    "size",
    "min_w",
    "min_h",
    "min_size",
    "max_w",
    "max_h",
    "max_size",
    "text",
    "border",
    "border_t",
    "border_b",
    "border_l",
    "border_r",
    "border_x",
    "border_y",
    "top",
    "bottom",
    "left",
    "right",
    "inset",
    "line_height",
    "opacity",
    "leading",
];
const NAMED_SIZES: [&str; 12] = [
    "xs", "sm", "base", "md", "lg", "xl", "2xl", "3xl", "px", "bold", "semibold", "medium",
];
/// Style methods with their own names for a value.
const STYLES: [&str; 4] = ["rounded", "shadow", "border", "font"];
/// What only the kit may call.
const KIT_ONLY: [&str; 8] = [
    "bg",
    "text_color",
    "text_size",
    "line_height",
    "opacity",
    "text_bg",
    "relative",
    "refine_style",
];
/// The parts of `gpui-component` that ADR 0009 keeps.
const KEPT: [&str; 9] = [
    "chart", "command", "diff", "dock", "input", "menu", "plot", "text", "Root",
];

/// Each raw value of `source`, with its line. An item under `#[cfg(test)]` does not count.
pub fn find(source: &str, rule: Rule) -> Vec<String> {
    let code = without_tests(source);
    let mut found = Vec::new();
    for (i, line) in code.lines().enumerate() {
        for problem in problems(line, rule) {
            found.push(format!("line {}: {problem}: {}", i + 1, line.trim()));
        }
    }
    if rule == Rule::Screen {
        found.extend(old_imports(&code));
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

/// `source` with no comment and no test item. Each line keeps its number.
fn without_tests(source: &str) -> String {
    let mut out = String::new();
    // In a test item: the open braces, and whether one opened yet.
    let mut test: Option<(i32, bool)> = None;
    for line in source.lines() {
        let code = line.split("//").next().unwrap_or_default();
        if test.is_none() && code.trim_start().starts_with("#[cfg(test)]") {
            test = Some((0, false));
        }
        if let Some((depth, opened)) = &mut test {
            for c in code.chars() {
                match c {
                    '{' => (*depth, *opened) = (*depth + 1, true),
                    '}' => *depth -= 1,
                    _ => {}
                }
            }
            let ends = *depth <= 0 && (*opened || code.trim_end().ends_with(';'));
            if ends {
                test = None;
            }
        } else {
            out.push_str(code);
        }
        out.push('\n');
    }
    out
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
    for (method, name) in calls(code, '(') {
        let raw = if method {
            sized(name) || rule == Rule::Screen && styles(name)
        } else {
            MAKERS.contains(&name) || rule == Rule::Screen && name == "relative"
        };
        if raw {
            found.push(format!("`{name}`"));
        }
    }
    for ty in TYPES {
        let made = calls(code, '{').iter().any(|(_, name)| *name == ty);
        let named = rule == Rule::Screen && code.contains(&format!("{ty}::"));
        if made && !code.contains("->") || named {
            found.push(format!("`{ty}`"));
        }
    }
    found
}

/// The parts of `agentsi-ui` and `gpui-component` that a screen on the kit does not use.
fn old_imports(code: &str) -> Vec<String> {
    let mut found = Vec::new();
    // The names after `root`, up to the end of the path or of the `use`.
    let names = |root: &str| -> Vec<Vec<String>> {
        code.match_indices(root)
            .map(|(at, _)| {
                let rest = &code[at + root.len()..];
                let group = rest.starts_with('{');
                let end = rest.find(if group { ';' } else { ':' });
                let part = &rest[..end.unwrap_or(rest.len())];
                let words = part.split(|c: char| !c.is_alphanumeric() && c != '_');
                let words = words.filter(|w| !w.is_empty()).map(String::from);
                if group {
                    words.collect()
                } else {
                    words.take(1).collect()
                }
            })
            .collect()
    };
    for path in names("agentsi_ui::") {
        for old in ["tokens", "components", "style", "palette"] {
            if path.iter().any(|w| w == old) {
                found.push(format!("`agentsi_ui::{old}`"));
            }
        }
    }
    for root in ["gpui_kit::component::", "gpui_component::"] {
        for path in names(root) {
            let first = path.first().map(String::as_str).unwrap_or_default();
            // A group can mix parts, so each line imports one part.
            if !KEPT.contains(&first) || path.len() > 1 && !KEPT.contains(&path[1].as_str()) {
                found.push(format!("`{root}{}`", path.join(", ")));
            }
        }
    }
    found
}

/// Each name before `open`, and whether it is a method.
fn calls(code: &str, open: char) -> Vec<(bool, &str)> {
    code.match_indices(open)
        .filter_map(|(end, _)| {
            let before = code[..end].trim_end();
            let start = before
                .char_indices()
                .rfind(|(_, c)| !c.is_alphanumeric() && *c != '_')
                .map_or(0, |(i, c)| i + c.len_utf8());
            let name = &before[start..];
            (!name.is_empty()).then(|| (before[..start].ends_with('.'), name))
        })
        .collect()
}

/// `p_4`, `w_1_2`, `gap_0p5`, `text_sm`, `rounded_lg`: the value is in the name. Zero is not a
/// value.
fn sized(name: &str) -> bool {
    name.match_indices('_').any(|(at, _)| {
        let (method, size) = (&name[..at], &name[at + 1..]);
        let known = SIZED.contains(&method) || STYLES.iter().any(|s| method.starts_with(s));
        let number = size.starts_with(|c: char| c.is_ascii_digit()) && size != "0";
        known && (number || NAMED_SIZES.contains(&size))
    })
}

fn styles(name: &str) -> bool {
    KIT_ONLY.contains(&name) || STYLES.iter().any(|s| name.starts_with(s))
}
