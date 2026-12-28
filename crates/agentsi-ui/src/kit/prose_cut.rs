//! Where a Markdown text that grows can end one part and start the next, so that the two parts
//! draw as the whole text does.
//!
//! A cut that is missed costs time. A wrong one changes what the owner reads. So each case that
//! is not sure is no cut.

/// The room between two parts: what the renderer leaves between their blocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Between {
    Blocks,
    /// The next part starts with a heading of this level.
    Heading(u8),
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Cut {
    /// Not in this text. A longer one can have one.
    None,
    /// The next part starts at this byte.
    At(usize, Between),
    /// The line at this byte starts a part, or goes on with the block before it. Its next
    /// characters tell.
    Unsure(usize),
}

/// What a line that follows an empty one does.
#[derive(Debug, PartialEq, Eq)]
enum Start {
    Part(Between),
    Same,
    Unsure,
}

struct Fence {
    mark: char,
    len: usize,
    /// Where its mark is in the line.
    column: usize,
    /// It is in a list or in a quote, which can end before it.
    inside: bool,
}

/// The first cut of `text` at the byte `least` or after it.
pub(super) fn cut(text: &str, least: usize) -> Cut {
    // A part does not see the addresses that another part has for its links.
    if text.lines().any(has_address) {
        return Cut::None;
    }
    let mut fence: Option<Fence> = None;
    let mut list = false;
    // The last line with words, and whether an empty line came after it.
    let (mut last, mut apart) = ("", false);
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let (from, ends) = (at, line.ends_with('\n'));
        at += line.len();
        let words = line.trim();
        if words.is_empty() {
            apart |= ends;
            continue;
        }
        let flush = !line.starts_with([' ', '\t']);
        if let Some(open) = &fence {
            if open.inside && flush && !line.starts_with('>') {
                return Cut::None;
            }
            let around: &[char] = if open.inside {
                &[' ', '\t', '>']
            } else {
                &[' ']
            };
            let inner = line.trim_start_matches(around);
            // With more room before it, the mark is code.
            let near = line.len() - inner.len() <= open.column + 3;
            let inner = inner.trim_end();
            let run = inner.chars().take_while(|c| *c == open.mark).count();
            if near && run >= open.len && run == inner.chars().count() {
                fence = None;
                (last, apart) = (words, false);
            }
            continue;
        }
        // HTML and footnotes can join blocks that are far from each other.
        if words.starts_with('<') || words.contains("[^") {
            return Cut::None;
        }
        if apart && flush && from > 0 {
            let start = starts(line.trim_end_matches('\n'), ends, list);
            if from >= least && !closes_a_section(last) {
                match start {
                    Start::Part(between) => return Cut::At(from, between),
                    Start::Unsure => return Cut::Unsure(from),
                    Start::Same => {}
                }
            }
            if !is_item(line) {
                list = false;
            }
        }
        list |= is_item(words);
        fence = opens(line, list);
        (last, apart) = (words, false);
    }
    Cut::None
}

/// After a heading or a rule the renderer leaves another room.
fn closes_a_section(line: &str) -> bool {
    line.starts_with('#') || line.chars().all(|c| " -=*_".contains(c))
}

/// The line gives the address of links that are elsewhere: `[name]: https://…`.
fn has_address(line: &str) -> bool {
    line.trim_start().starts_with('[') && line.contains("]:")
}

/// The room over a part that starts with `text`. A line under a paragraph makes it a heading.
pub(super) fn over(between: Between, text: &str) -> Between {
    let first = text.lines().next().unwrap_or_default();
    if is_item(first) || first.starts_with(['>', '|', '#', '~']) || opens(first, false).is_some() {
        return between;
    }
    let lines = text.lines().skip(1).map(str::trim);
    for line in lines.take_while(|l| !l.is_empty()) {
        for (mark, level) in [('=', 1), ('-', 2)] {
            if line.chars().all(|c| c == mark) {
                return Between::Heading(level);
            }
        }
    }
    between
}

/// The line starts with the mark of a list item.
fn is_item(line: &str) -> bool {
    let rest = match line.trim_start_matches(|c: char| c.is_ascii_digit()) {
        rest if rest.len() < line.len() => rest.strip_prefix(['.', ')']),
        _ => line.strip_prefix(['-', '*', '+']),
    };
    rest.is_some_and(|r| r.is_empty() || r.starts_with([' ', '\t', '\n']))
}

/// The block of code that `line` opens.
fn opens(line: &str, list: bool) -> Option<Fence> {
    let before = line.len() - line.trim_start().len();
    if !list && (before > 3 || line.starts_with('\t')) {
        return None;
    }
    let mut inner = line.trim_end().trim_start();
    let mut inside = list && line.starts_with([' ', '\t']);
    while let Some(rest) = inner.strip_prefix('>').or_else(|| {
        is_item(inner)
            .then(|| inner.split_once([' ', '\t']).map(|(_, rest)| rest))
            .flatten()
    }) {
        inner = rest.trim_start();
        inside = true;
    }
    let mark = inner.chars().next().filter(|c| "`~$".contains(*c))?;
    let len = inner.chars().take_while(|c| *c == mark).count();
    let least = if mark == '$' { 2 } else { 3 };
    // With the same mark after it, it is code in a line of text.
    (len >= least && !inner[len..].contains(mark)).then(|| Fence {
        mark,
        len,
        column: line.trim_end().len() - inner.len(),
        inside,
    })
}

/// What `line` starts, after an empty line. `ends`: the line is whole.
fn starts(line: &str, ends: bool, list: bool) -> Start {
    let blocks = Start::Part(Between::Blocks);
    let mut chars = line.chars();
    match chars.next() {
        None => Start::Unsure,
        Some('#') => {
            let level = line.chars().take_while(|c| *c == '#').count();
            match line[level..].chars().next() {
                None if !ends => Start::Unsure,
                Some(' ') if level <= 6 => Start::Part(Between::Heading(level as u8)),
                Some(c) if c != ' ' && c != '\t' => blocks,
                _ => Start::Same,
            }
        }
        // An item, a rule, or a paragraph that starts with bold text.
        Some('-' | '*' | '+' | '_') => {
            let mut near = line.chars().filter(|c| *c != ' ').take(2);
            let rule = near.next() == near.next();
            match (chars.next(), chars.next()) {
                (_, None) if !ends => Start::Unsure,
                (Some(' ' | '\t'), Some(_)) if rule || list => Start::Same,
                (Some(' ' | '\t'), Some(_)) => blocks,
                (Some(b), Some(c)) if Some(b) == line.chars().next() && b == c => Start::Same,
                (Some(_), Some(_)) => blocks,
                _ => Start::Same,
            }
        }
        // Only in a list, a number can be the next item.
        Some('0'..='9') if list => {
            let rest = line.trim_start_matches(|c: char| c.is_ascii_digit());
            let mut rest = rest.chars();
            match (rest.next(), rest.next()) {
                (None, _) | (Some('.' | ')'), None) if !ends => Start::Unsure,
                (Some('.' | ')'), None | Some(' ' | '\t')) => Start::Same,
                _ => blocks,
            }
        }
        // A link that has its address elsewhere, and what only another line explains.
        Some('[' | '<') => Start::Same,
        Some(_) => blocks,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: Between = Between::Blocks;

    /// Where the parts of `text` start, with no least length.
    fn cuts(text: &str) -> Vec<(&str, Between)> {
        let (mut from, mut out) = (0, Vec::new());
        while let Cut::At(at, between) = cut(&text[from..], 1) {
            from += at;
            out.push((text[from..].lines().next().unwrap(), between));
        }
        out
    }

    #[test]
    fn a_part_starts_at_a_block_after_an_empty_line() {
        assert_eq!(
            cuts(
                "One\nline\n\nTwo\n\n- a\n- b\n\n| t |\n|---|\n\n```rust\nx\n\ny\n```\n\n## End\n\nz"
            ),
            [
                ("Two", P),
                ("- a", P),
                ("| t |", P),
                ("```rust", P),
                ("## End", Between::Heading(2))
            ],
            "and what follows a heading stays with it"
        );
        assert_eq!(cuts("A\n\n**Bold** b\n\n#tag\n\n1. a").len(), 2);
    }

    #[test]
    fn a_block_that_goes_on_after_an_empty_line_stays_whole() {
        for whole in [
            "- a\n\n- b\n\n  more\n\n* c\n",
            "1. a\n\n2. b\n\n   ```\n   x\n\n   y\n   ```\n",
            "```\na\n\nb\n\n# c\n",
            "~~~\na\n\n```\n\nb\n~~~\n",
            "$$\na\n\nb\n$$\n",
            "Title\n---\n\ntext",
            "text\n\n---\n\nmore",
            "text\n\n- - -\n",
            "text\n\n***\n",
            "# A\n\ntext",
            "<details>\n\na\n\nb\n\n</details>\n\nc",
            "See [^1].\n\na\n\n[^1]: b",
            "a\n\n[x]: https://a.b\n",
            "See [x][1].\n\na\n\nb\n\n[1]: https://a.b\n",
            "```md\n1. a\n\n    ```sh\n    x\n    ```\n\n2. b\n\nc\n```\n",
            "```\n> ```\n\na\n```\n",
            "- ```\n        ```\n\n  a\n  ```\n",
            "- a\n  ```\n  x\ny\n\nz\n",
            "- a\n  ```\n  x\n```\n\nz\n",
        ] {
            assert_eq!(cuts(whole), [], "{whole}");
        }
    }

    #[test]
    fn a_line_under_the_first_text_of_a_part_makes_it_a_heading() {
        assert_eq!(over(P, "Title\n==="), Between::Heading(1));
        assert_eq!(over(P, "Two\nlines\n---\n\nx"), Between::Heading(2));
        for same in ["Title", "a\n\n---", "- a\n---", "| a |\n|---|", "```\n---"] {
            assert_eq!(over(P, same), P, "{same}");
        }
    }

    #[test]
    fn the_first_characters_of_a_line_wait_until_they_say_what_it_is() {
        for (line, sure) in [
            ("#", "## T"),
            ("##", "## T"),
            ("-", "- a"),
            ("- ", "- a"),
            ("*", "**B"),
            ("**", "**B"),
        ] {
            assert_eq!(cut(&format!("a\n\n{line}"), 1), Cut::Unsure(3), "{line}");
            assert!(
                matches!(cut(&format!("a\n\n{sure}"), 1), Cut::At(3, _)),
                "{sure}"
            );
        }
        for line in ["1", "12", "12."] {
            assert_eq!(cut(&format!("1. a\n\n{line}"), 1), Cut::Unsure(6), "{line}");
        }
        assert_eq!(cut("1. a\n\n12 b", 1), Cut::At(6, P));
        assert_eq!(cut("a\n\nb\n\nc", 4), Cut::At(6, P), "not before the least");
    }
}
