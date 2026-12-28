//! What the voice speaks: [`speech`] for a message on the screen, and [`spoken_sentences`] for a
//! reply in Talk, which Claude writes with the ear in mind ([`RULES`]).

use crate::lang::Lang;
use regex::{Captures, Regex};
use std::sync::LazyLock;

/// The line above which a reply is spoken. Below it, the reply stays on screen.
pub const SCREEN_LINE: &str = "On screen only";
/// The role whose voice speaks a reply.
pub const VOICE: &str = "pm";

/// The style rules that the hook gives to Claude while Talk runs.
pub const RULES: &str = "Voice mode is on: the owner listens to your reply through a speaker and reads the rest on screen.\n\
Write the reply in two parts. First, a short spoken part in plain sentences: at most a few sentences, no Markdown, no lists, no tables, no code, no file paths, no URLs.\n\
Then, if there is anything that needs the eyes (code, commands, paths, tables, long lists, details), put a line with exactly \"On screen only\" and write all of it below that line.\n\
Everything above the \"On screen only\" line is read aloud, so keep it short and say the result first.\n\
If the whole reply is short and plain, you do not need the \"On screen only\" line.";

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a fixed pattern")
}

static FENCE: LazyLock<Regex> = LazyLock::new(|| re(r"(?s)```.*?(?:```|\z)"));
static TILDE_FENCE: LazyLock<Regex> = LazyLock::new(|| re(r"(?s)~~~.*?(?:~~~|\z)"));
static HEADING: LazyLock<Regex> = LazyLock::new(|| re(r"^\s{0,3}#{1,6}\s"));
static TABLE: LazyLock<Regex> = LazyLock::new(|| re(r"^\s*\|"));
static RULE: LazyLock<Regex> = LazyLock::new(|| re(r"^\s*[-*_]{3,}\s*$"));
static MARKER: LazyLock<Regex> = LazyLock::new(|| re(r"^\s*(?:>|[-*+]|[0-9]+[.)])\s+"));
static IMAGE: LazyLock<Regex> = LazyLock::new(|| re(r"!\[[^\]]*\]\([^)]*\)"));
static LINK: LazyLock<Regex> = LazyLock::new(|| re(r"\[([^\]]*)\]\([^)]*\)"));
static CODE: LazyLock<Regex> = LazyLock::new(|| re(r"`[^`]*`"));
static URL: LazyLock<Regex> = LazyLock::new(|| re(r"https?://\S+"));
static PATH: LazyLock<Regex> = LazyLock::new(|| re(r"\S*/\S*"));
static FILE: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"(?-u:\b)(?-u:[\w-])+\.(?:tsx?|jsx?|mjs|cjs|json|md|mdx|py|sh|toml|ya?ml|sql|css|html|lock|log|txt|env)(?-u:\b)",
    )
});
static EMPHASIS: LazyLock<Regex> = LazyLock::new(|| re(r"\*\*|__|\*|_|~~"));
static PARAGRAPH: LazyLock<Regex> = LazyLock::new(|| re(r"\n\s*\n"));
static SPACE: LazyLock<Regex> = LazyLock::new(|| re(r"\s+"));
static BEFORE_PUNCT: LazyLock<Regex> = LazyLock::new(|| re(r"\s+([,.;:!?])"));

/// true when `line` is the "On screen only" line, with or without Markdown marks.
fn is_screen_line(line: &str) -> bool {
    let key: String = line
        .chars()
        .filter(|c| !matches!(c, '*' | '_' | '#' | '>' | ':') && !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();
    let want: String = SCREEN_LINE
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();
    key == want
}

/// Splits after `.`, `!` or `?` that is followed by white space. The input has no edge white space.
fn split_sentences(paragraph: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut skipping = false;
    let mut prev_end = false;
    for (i, c) in paragraph.char_indices() {
        if skipping {
            if c.is_whitespace() {
                continue;
            }
            skipping = false;
            start = i;
        } else if prev_end && c.is_whitespace() {
            out.push(&paragraph[start..i]);
            skipping = true;
        }
        prev_end = matches!(c, '.' | '!' | '?');
    }
    if !skipping {
        out.push(&paragraph[start..]);
    }
    out
}

/// A Markdown reply to the plain sentences to speak: only what is above the
/// "On screen only" line, with no code, tables, links, paths or marks.
pub fn spoken_sentences(reply: &str) -> Vec<String> {
    let lines: Vec<&str> = reply.split('\n').collect();
    let cut = lines.iter().position(|l| is_screen_line(l));
    let text = lines[..cut.unwrap_or(lines.len())].join("\n");
    let text = FENCE.replace_all(&text, "\n");
    let text = TILDE_FENCE.replace_all(&text, "\n");
    let text = text
        .split('\n')
        .filter(|l| !HEADING.is_match(l) && !TABLE.is_match(l) && !RULE.is_match(l))
        .map(|l| MARKER.replace(l, "").into_owned())
        .collect::<Vec<_>>()
        .join("\n");
    let text = IMAGE.replace_all(&text, " ");
    let text = LINK.replace_all(&text, "$1");
    let text = CODE.replace_all(&text, " ");
    let text = URL.replace_all(&text, " ");
    let text = PATH.replace_all(&text, " ");
    let text = FILE.replace_all(&text, " ");
    let text = EMPHASIS.replace_all(&text, "");
    PARAGRAPH
        .split(&text)
        .map(|p| SPACE.replace_all(p, " ").trim().to_string())
        .filter(|p| !p.is_empty())
        .flat_map(|p| {
            split_sentences(&p)
                .into_iter()
                .map(String::from)
                .collect::<Vec<_>>()
        })
        .map(|s| BEFORE_PUNCT.replace_all(&s, "$1").trim().to_string())
        .filter(|s| s.chars().any(char::is_alphanumeric))
        .collect()
}

static TABLE_RULE: LazyLock<Regex> =
    LazyLock::new(|| re(r"^\s*\|?\s*:?-{2,}:?\s*(\|\s*:?-{2,}:?\s*)+\|?\s*$"));
static HEAD_MARK: LazyLock<Regex> = LazyLock::new(|| re(r"^\s{0,3}#{1,6}\s+"));
static TASK: LazyLock<Regex> = LazyLock::new(|| re(r"^\[[ xX]\]\s+"));
static ANGLE_LINK: LazyLock<Regex> = LazyLock::new(|| re(r"<(https?://[^>\s]+)>"));
static BARE_URL: LazyLock<Regex> = LazyLock::new(|| re(r"https?://[^\s)>\]]*[^\s)>\].,;:!?]"));
static CODE_SPAN: LazyLock<Regex> = LazyLock::new(|| re(r"```(.+?)```|``(.+?)``|`([^`]+)`"));
static TAG: LazyLock<Regex> = LazyLock::new(|| re(r"</?[a-zA-Z][^<>]*>|<!--.*?-->"));
static FOOTNOTE: LazyLock<Regex> = LazyLock::new(|| re(r"\[\^?[0-9]+\]"));
/// A word with its edge marks apart, so that the marks stay.
static WORD: LazyLock<Regex> = LazyLock::new(|| re(r#"^([("'«“¿¡\[]*)(.*?)([)"'»”\],.;:!?…]*)$"#));
static LINE_NUMBER: LazyLock<Regex> =
    LazyLock::new(|| re(r"(:[0-9]+){1,2}(-[0-9]+)?$|#L[0-9]+(-L?[0-9]+)?$"));
static EXTENSION: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"^\.?[\w@-][\w.@-]*\.(?:[cm]?[jt]sx?|json[lc]?|md|mdx|py|rs|go|java|kt|swift|rb|php|[ch](?:pp)?|sh|toml|ya?ml|sql|css|html|svg|png|lock|log|txt|env|db|zip|service|desktop)$",
    )
});
/// `Node.js` and its like are names and not files.
static JS_NAME: LazyLock<Regex> = LazyLock::new(|| re(r"^[A-Z][A-Za-z]*\.js$"));
static COMMIT: LazyLock<Regex> = LazyLock::new(|| re(r"^[0-9a-f]{7,40}$"));
static PLAIN_WORDS: LazyLock<Regex> = LazyLock::new(|| re(r"^[\w.-]+(?: [\w.-]+){0,3}$"));
static NAME: LazyLock<Regex> = LazyLock::new(|| re(r"^[A-Za-z_$@#-][\w$.:-]*(?:\(\))?!?$"));
static NUMBER: LazyLock<Regex> =
    LazyLock::new(|| re(r"^[-+$€v~]?[0-9]+(?:[.,:][0-9]+)*\s?[%\w]{0,3}$"));
static CHORD: LazyLock<Regex> = LazyLock::new(|| re(r"^[A-Za-z]+(?:\+[A-Za-z0-9]+)+$"));
static FENCE_OPEN: LazyLock<Regex> = LazyLock::new(|| re(r"^(`{3,}[^`]*|~{3,}.*)$"));
static HUMP: LazyLock<Regex> = LazyLock::new(|| re(r"([a-z0-9])([A-Z])"));

// One character for each thing that is named and not read, until the sentence is whole.
const FILE_MARK: char = '\u{e000}';
const PATH_MARK: char = '\u{e001}';
const LINK_MARK: char = '\u{e002}';
const CODE_MARK: char = '\u{e003}';
const COMMIT_MARK: char = '\u{e004}';

/// The words for a thing that is on the screen: one, and more than one in a row.
const fn named(mark: char, lang: Lang) -> (&'static str, &'static str) {
    match (mark, lang) {
        (FILE_MARK, Lang::En) => ("a file", "several files"),
        (FILE_MARK, Lang::Es) => ("un archivo", "varios archivos"),
        (PATH_MARK, Lang::En) => ("a path", "several paths"),
        (PATH_MARK, Lang::Es) => ("una ruta", "varias rutas"),
        (LINK_MARK, Lang::En) => ("a link", "several links"),
        (LINK_MARK, Lang::Es) => ("un enlace", "varios enlaces"),
        (COMMIT_MARK, Lang::En) => ("a commit", "several commits"),
        (COMMIT_MARK, Lang::Es) => ("un commit", "varios commits"),
        (_, Lang::En) => ("some code", "some code"),
        (_, Lang::Es) => ("un código", "varios códigos"),
    }
}

static MARK_LIST: LazyLock<Regex> = LazyLock::new(|| {
    re(
        "(?:\u{e000}(?:(?:,? (?:and|or|y|o|e) |, | )\u{e000})+)|(?:\u{e001}(?:(?:,? (?:and|or|y|o|e) |, | )\u{e001})+)|(?:\u{e002}(?:(?:,? (?:and|or|y|o|e) |, | )\u{e002})+)|(?:\u{e003}(?:(?:,? (?:and|or|y|o|e) |, | )\u{e003})+)|(?:\u{e004}(?:(?:,? (?:and|or|y|o|e) |, | )\u{e004})+)",
    )
});
/// "the file `x.rs`" is "the file", and not "the file a file".
static NAMED_TWICE: LazyLock<Regex> = LazyLock::new(|| {
    re(
        "(?i)\\b(files?|archivos?|ficheros?|paths?|rutas?|folders?|director(?:y|ies|ios?)|carpetas?|modules?|módulos?|links?|enlaces?|commits?|branch|branches|ramas?|commands?|comandos?|functions?|funci[oó]n(?:es)?)\\s+[\u{e000}-\u{e004}](?:(?:,? (?:and|or|y|o|e) |, )[\u{e000}-\u{e004}])*",
    )
});

/// The words of a name in code: `readLoop()` and `read_loop` are "read loop".
fn name_words(name: &str) -> String {
    let split = HUMP.replace_all(name, "$1 $2");
    split
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// A path or a file name as its mark. `in_code` counts one `/` as a path; in prose, `and/or` is
/// not one.
fn path_mark(word: &str, in_code: bool) -> Option<char> {
    let bare = LINE_NUMBER.replace(word, "");
    let last = bare.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    let slashes = bare.matches('/').count();
    if slashes == 0 {
        return (EXTENSION.is_match(&bare) && !JS_NAME.is_match(&bare)).then_some(FILE_MARK);
    }
    if bare.chars().all(|c| c.is_ascii_digit() || c == '/') || bare.len() < 2 {
        return None;
    }
    // `$5/month` is a price, and `/compact` is a command.
    if bare.starts_with('$') && !bare[1..].starts_with(|c: char| c.is_alphabetic() || c == '{') {
        return None;
    }
    if slashes == 1 && bare.starts_with('/') && !EXTENSION.is_match(last) {
        return None;
    }
    let rooted = ["/", "~/", "./", "../", "$"]
        .iter()
        .any(|p| bare.starts_with(p));
    if EXTENSION.is_match(last) {
        Some(FILE_MARK)
    } else {
        (rooted || slashes > 1 || in_code || bare.ends_with('/')).then_some(PATH_MARK)
    }
}

/// What the voice says for the code between two backticks.
fn code_span(code: &str) -> String {
    let code = code.trim();
    if let Some(mark) = path_mark(code, true).filter(|_| !code.contains(' ')) {
        return mark.into();
    }
    if is_commit(code) {
        return COMMIT_MARK.into();
    }
    if NUMBER.is_match(code) {
        return code.into();
    }
    if CHORD.is_match(code) {
        return code.replace('+', " ").replace("Ctrl", "Control");
    }
    let code = code.strip_prefix('/').unwrap_or(code);
    if NAME.is_match(code) || (PLAIN_WORDS.is_match(code) && !code.contains(" -")) {
        let words = name_words(code);
        if !words.is_empty() && words.split(' ').count() <= 5 {
            return words;
        }
    }
    CODE_MARK.into()
}

fn is_commit(word: &str) -> bool {
    COMMIT.is_match(word)
        && word.contains(|c: char| c.is_ascii_digit())
        && word.contains(|c: char| c.is_ascii_lowercase())
}

/// One word of the prose: a path, a file or a commit gives its mark, and the marks of Markdown go.
fn prose_word(word: &str, lang: Lang) -> String {
    let caps = WORD.captures(word).expect("the pattern matches any word");
    let (head, core, tail) = (&caps[1], &caps[2], &caps[3]);
    let core = core.replace("~~", "");
    let core = core.trim_matches(['*', '_']);
    if let Some(number) = core
        .strip_prefix('~')
        .filter(|n| n.starts_with(|c: char| c.is_ascii_digit()))
    {
        let about = match lang {
            Lang::En => "about",
            Lang::Es => "unos",
        };
        return format!("{head}{about} {number}{tail}");
    }
    let said = if let Some(mark) = path_mark(core, false) {
        mark.to_string()
    } else if is_commit(core) {
        COMMIT_MARK.to_string()
    } else if core.starts_with(|c: char| c.is_ascii_digit()) {
        core.to_string()
    } else {
        core.replace(['*', '~'], "")
            .replace(['_', '/'], " ")
            .replace(".js", " js")
    };
    format!("{head}{said}{tail}")
}

/// A picture, an arrow or another sign with no sound.
fn is_sign(c: char) -> bool {
    matches!(c as u32, 0x200d | 0x2190..=0x2bff | 0xfe00..=0xfe0f | 0x1f000..=0x1faff | 0xe0020..=0xe007f)
}

/// The sentences of one paragraph, list item, heading or quote.
fn block_sentences(block: &str, lang: Lang, out: &mut Vec<String>) {
    let text = IMAGE.replace_all(block, " ");
    let text = LINK.replace_all(&text, |c: &Captures| {
        // A link whose text is its own address is a link and not a text.
        if c[1].starts_with("http") {
            LINK_MARK.to_string()
        } else {
            c[1].to_string()
        }
    });
    let text = ANGLE_LINK.replace_all(&text, LINK_MARK.to_string());
    let text = CODE_SPAN.replace_all(&text, |c: &Captures| {
        code_span(
            c.get(1)
                .or(c.get(2))
                .or(c.get(3))
                .map_or("", |m| m.as_str()),
        )
    });
    let text = BARE_URL.replace_all(&text, LINK_MARK.to_string());
    let text = TAG.replace_all(&text, " ");
    let text = FOOTNOTE.replace_all(&text, " ");
    let text: String = text
        .chars()
        .map(|c| if is_sign(c) { ' ' } else { c })
        .collect();
    let text = text
        .split_whitespace()
        .map(|word| prose_word(word, lang))
        .collect::<Vec<_>>()
        .join(" ");
    let text = NAMED_TWICE.replace_all(&text, "$1");
    let text = MARK_LIST.replace_all(&text, |c: &Captures| {
        named(c[0].chars().next().expect("a mark"), lang)
            .1
            .to_string()
    });
    let text: String = text
        .chars()
        .map(|c| match c {
            FILE_MARK..=COMMIT_MARK => named(c, lang).0.to_string(),
            c => c.to_string(),
        })
        .collect();
    let text = SPACE.replace_all(&text, " ");
    let text = BEFORE_PUNCT.replace_all(text.trim(), "$1");
    for sentence in split_sentences(&text) {
        for piece in cut_long(sentence, LONG) {
            if piece.chars().any(char::is_alphanumeric) {
                out.push(upper_first(piece));
            }
        }
    }
}

/// A sentence that starts with "a file" gets a capital, as the other sentences have.
fn upper_first(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// The longest sentence that is rendered as one, in characters.
const LONG: usize = 240;
/// The longest first sentence.
const FIRST: usize = 120;

/// Cuts a sentence of more than `limit` characters after a comma, a semicolon or a colon, else
/// at a space.
fn cut_long(sentence: &str, longest: usize) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = sentence.trim();
    while let Some((limit, _)) = rest.char_indices().nth(longest) {
        let head = &rest[..limit];
        let at = head
            .rmatch_indices([',', ';', ':'])
            .map(|(i, _)| i + 1)
            .find(|&i| i > limit / 3 && rest[i..].starts_with(' '))
            .or_else(|| head.rfind(' '))
            .unwrap_or(limit);
        out.push(rest[..at].trim());
        rest = rest[at..].trim();
    }
    if !rest.is_empty() {
        out.push(rest);
    }
    out
}

/// A message or a card in Markdown to the plain sentences to speak. The voice reads the prose. It
/// names a block of code and a table once, and says "a file", "a path" or "a link" for the text
/// of one. A name in code is read as its words. Text below the "On screen only" line stays silent.
pub fn speech(markdown: &str, lang: Lang) -> Vec<String> {
    let (code, table) = match lang {
        Lang::En => (
            "There is code on the screen.",
            "There is a table on the screen.",
        ),
        Lang::Es => (
            "Hay código en la pantalla.",
            "Hay una tabla en la pantalla.",
        ),
    };
    let lines: Vec<&str> = markdown.lines().collect();
    let end = lines
        .iter()
        .position(|l| is_screen_line(l))
        .unwrap_or(lines.len());
    let lines = &lines[..end];
    let mut out: Vec<String> = Vec::new();
    let mut block = String::new();
    let mut i = 0;
    let name_once = |out: &mut Vec<String>, what: &str| {
        if out.last().is_none_or(|last| last != what) {
            out.push(what.to_owned());
        }
    };
    // Four spaces make a block of code after an empty line, but not inside a list.
    let mut in_list = false;
    while i < lines.len() {
        let line = lines[i];
        // A block inside a list or a quote is a block too.
        let inner = unquoted(line);
        let fence = FENCE_OPEN.is_match(inner).then(|| fence_len(inner));
        let is_table = TABLE.is_match(inner)
            || (inner.contains('|')
                && lines
                    .get(i + 1)
                    .is_some_and(|l| TABLE_RULE.is_match(unquoted(l))));
        let indented = |l: &str| l.starts_with("    ") || l.starts_with('\t');
        let is_indented =
            !in_list && block.is_empty() && indented(line) && !inner.is_empty() && fence.is_none();
        if fence.is_some() || is_table || inner.is_empty() || RULE.is_match(inner) {
            block_sentences(&std::mem::take(&mut block), lang, &mut out);
        }
        if let Some(open) = fence {
            let mark = &inner[..1];
            // The fence that closes is as long as the one that opens, with nothing after it.
            let close = lines[i + 1..].iter().position(|l| {
                let l = unquoted(l).trim_end();
                l.len() >= open && l.chars().all(|c| mark.starts_with(c))
            });
            i = close.map_or(lines.len(), |n| i + n + 2);
            name_once(&mut out, code);
            continue;
        }
        if is_table {
            while i < lines.len() && lines[i].contains('|') {
                i += 1;
            }
            name_once(&mut out, table);
            continue;
        }
        if is_indented {
            while i < lines.len() && (indented(lines[i]) || lines[i].trim().is_empty()) {
                i += 1;
            }
            name_once(&mut out, code);
            continue;
        }
        if MARKER.is_match(line) {
            in_list = true;
        } else if !inner.is_empty() && !line.starts_with(char::is_whitespace) {
            in_list = false;
        }
        i += 1;
        if inner.is_empty() || RULE.is_match(inner) {
            continue;
        }
        if HEADING.is_match(line) {
            block_sentences(&std::mem::take(&mut block), lang, &mut out);
            block_sentences(&HEAD_MARK.replace(line, ""), lang, &mut out);
            continue;
        }
        let text = MARKER.replace(inner, "");
        if text.len() != inner.len() {
            block_sentences(&std::mem::take(&mut block), lang, &mut out);
        }
        block.push(' ');
        block.push_str(&TASK.replace(text.trim(), ""));
    }
    block_sentences(&block, lang, &mut out);
    // The first sound waits for the whole first sentence, so that one is short.
    if let Some(first) = out.first().filter(|s| s.chars().count() > FIRST).cloned() {
        out.splice(0..1, cut_long(&first, FIRST).into_iter().map(String::from));
    }
    out
}

/// A line without the marks of a quote and the spaces around them.
fn unquoted(line: &str) -> &str {
    let mut rest = line.trim_start();
    while let Some(inner) = rest.strip_prefix('>') {
        rest = inner.trim_start();
    }
    rest
}

/// The number of marks of the fence that `line` opens.
fn fence_len(line: &str) -> usize {
    let mark = line.chars().next();
    line.chars().take_while(|c| Some(*c) == mark).count()
}

/// The first lines of a transcript file.
pub fn transcript_head(session: &str) -> String {
    format!("# Voice session {session}\n\n")
}

/// One turn of a transcript file.
pub fn transcript_entry(
    timestamp: &str,
    prompt: &str,
    reply: &str,
    sentences: &[String],
) -> String {
    let spoken = if sentences.is_empty() {
        "> (nothing spoken)".to_string()
    } else {
        sentences
            .iter()
            .map(|s| format!("> {s}"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    format!(
        "## {timestamp}\n\n**Owner:**\n\n{prompt}\n\n**Reply:**\n\n{reply}\n\n**Spoken part (voice {VOICE}):**\n\n{spoken}\n\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPLY: &str = "The build passes now. I fixed two tests.\n\n## Heading-words\n\nI changed packages/core/src/replay.ts to do it, with **bold** care.\n\n```ts\nconst secretCode = 42;\n```\n\nOn screen only\n\nTail-details: a long table that must stay on screen.";

    #[test]
    fn it_speaks_only_the_clean_prose_above_the_line() {
        let s = spoken_sentences(REPLY);
        assert_eq!(
            s,
            [
                "The build passes now.",
                "I fixed two tests.",
                "I changed to do it, with bold care."
            ]
        );
        let joined = s.join("\n");
        for banned in [
            "secretCode",
            "const ",
            "On screen only",
            "Tail-details",
            "packages/core",
            "replay.ts",
            "**",
            "```",
            "##",
        ] {
            assert!(!joined.contains(banned), "{banned}");
        }
    }

    #[test]
    fn the_line_matches_with_marks_and_case() {
        for line in [
            "**On screen only**",
            "## on screen only:",
            "> ON SCREEN  ONLY",
        ] {
            let reply = format!("Spoken part here.\n\n{line}\n\nHidden part.");
            assert_eq!(spoken_sentences(&reply), ["Spoken part here."], "{line}");
        }
    }

    #[test]
    fn a_reply_with_no_line_is_spoken_whole() {
        assert_eq!(
            spoken_sentences("Done! Is it good? Yes."),
            ["Done!", "Is it good?", "Yes."]
        );
    }

    #[test]
    fn it_drops_lists_tables_links_and_urls() {
        let reply = "Result first.\n\n- item one here\n1. item two here\n| a | b |\n---\nSee [the docs](https://x.y/z) and https://x.y now. ![img](a.png) `inline code` end.";
        assert_eq!(
            spoken_sentences(reply),
            [
                "Result first.",
                "item one here item two here See the docs and now.",
                "end."
            ]
        );
    }

    #[test]
    fn an_open_fence_hides_the_rest() {
        assert_eq!(
            spoken_sentences("Before.\n```\ncode never closed. more"),
            ["Before."]
        );
        assert_eq!(
            spoken_sentences("Before.\n~~~\ncode never closed."),
            ["Before."]
        );
    }

    #[test]
    fn word_marks_follow_javascript_ascii_rules() {
        // JS `\w`, `\b` and `\d` are ASCII: a file name with an accent stays, an Arabic digit marker stays.
        assert_eq!(
            spoken_sentences("See café.json now."),
            ["See café.json now."]
        );
        assert_eq!(spoken_sentences("x.mdé is here."), ["é is here."]);
        assert_eq!(
            spoken_sentences("\u{661}. first item."),
            ["\u{661}.", "first item."]
        );
    }

    #[test]
    fn it_gives_nothing_for_a_reply_without_words() {
        assert!(spoken_sentences("```\nonly code\n```").is_empty());
        assert!(spoken_sentences("").is_empty());
        assert!(spoken_sentences("...\n\n!!!").is_empty());
    }

    fn en(text: &str) -> Vec<String> {
        speech(text, Lang::En)
    }

    #[test]
    fn a_message_is_read_with_its_code_and_tables_named_once() {
        let text = "# The fix\n\nThe build passes **now**. I fixed two tests:\n\n```rust\nlet secret_code = 42;\n```\n\n```sh\ncargo test\n```\n\n| a | b |\n|---|---|\n| cell | 2 |\n\nAll good.";
        assert_eq!(
            en(text),
            [
                "The fix",
                "The build passes now.",
                "I fixed two tests:",
                "There is code on the screen.",
                "There is a table on the screen.",
                "All good."
            ]
        );
        assert_eq!(
            speech("Listo.\n\n```\nx\n```\n\na | b\n--|--\n1 | 2", Lang::Es),
            [
                "Listo.",
                "Hay código en la pantalla.",
                "Hay una tabla en la pantalla."
            ]
        );
        assert_eq!(
            en("Before.\n~~~\nnever closed. more"),
            ["Before.", "There is code on the screen."]
        );
        assert_eq!(
            en("- one\n  ```\n  x\n  ```\n- two"),
            ["One", "There is code on the screen.", "Two"]
        );
    }

    #[test]
    fn a_path_a_file_a_link_and_a_commit_are_named() {
        for (text, want) in [
            (
                "I changed `crates/core/src/state.rs:12` to do it.",
                "I changed a file to do it.",
            ),
            ("See crates/core/src and ~/notes.", "See several paths."),
            ("Edit a.rs, b.toml and src/c.ts.", "Edit several files."),
            ("The file `a.rs` is new.", "The file is new."),
            ("Read https://x.y/z?a=1.", "Read a link."),
            ("Read [the docs](https://x.y/z).", "Read the docs."),
            ("It is <https://x.y>.", "It is a link."),
            ("Fixed in 24d860c.", "Fixed in a commit."),
            ("Config.toml changed.", "A file changed."),
        ] {
            assert_eq!(en(text), [want], "{text}");
        }
        for (text, want) in [
            ("Cambié `src/a.rs` ayer.", "Cambié un archivo ayer."),
            ("El archivo `src/a.rs` cambió.", "El archivo cambió."),
            ("Mirá `a.rs`, `b.rs` y `c.rs`.", "Mirá varios archivos."),
        ] {
            assert_eq!(speech(text, Lang::Es), [want], "{text}");
        }
    }

    #[test]
    fn prose_with_slashes_dots_and_names_is_not_a_path() {
        for (text, want) in [
            ("Use and/or here.", "Use and or here."),
            ("It is 3/4 done, 1.5 times.", "It is 3/4 done, 1.5 times."),
            ("Node.js runs it.", "Node js runs it."),
            (
                "Call `read_loop()` or `readLoop`.",
                "Call read loop or read Loop.",
            ),
            ("Run `cargo test` on `main`.", "Run cargo test on main."),
            ("Set `a = b[0] + 1` there.", "Set some code there."),
            ("The snake_case_name stays.", "The snake case name stays."),
            ("Done \u{2705} \u{1f680} now", "Done now"),
            ("A <b>bold</b> claim [1].", "A bold claim."),
            ("- [x] Tests pass", "Tests pass"),
        ] {
            assert_eq!(en(text), [want], "{text}");
        }
    }

    #[test]
    fn numbers_prices_commands_and_keys_keep_their_meaning() {
        for (text, want) in [
            ("Set `1.25` now.", "Set 1.25 now."),
            ("Version `0.3.0` and `-1`.", "Version 0.3.0 and -1."),
            ("It costs $5/month.", "It costs $5 month."),
            ("Run `/compact` now.", "Run compact now."),
            ("Press `Ctrl+Shift+M`.", "Press Control Shift M."),
            ("Wait (~5 minutes).", "Wait (about 5 minutes)."),
            ("See $HOME/notes.", "See a path."),
            ("This ~~old~~ new way.", "This old new way."),
        ] {
            assert_eq!(en(text), [want], "{text}");
        }
    }

    #[test]
    fn code_and_tables_in_other_forms_stay_silent_and_the_rest_is_heard() {
        let code = "There is code on the screen.";
        let table = "There is a table on the screen.";
        assert_eq!(
            en("> | a | b |\n> |---|---|\n> | secret | 2 |\n\nEnd."),
            [table, "End."]
        );
        assert_eq!(
            en("Look:\n\n    let x = foo(bar);\n\n    x.unwrap();\n\nEnd."),
            ["Look:", code, "End."]
        );
        assert_eq!(en("````md\n```sh\nls\n```\n````\nEnd."), [code, "End."]);
        assert_eq!(
            en("```cargo test``` passes now.\n\nAnd more."),
            ["Cargo test passes now.", "And more."]
        );
        assert_eq!(
            en("- one\n\n    still one\n\nEnd."),
            ["One", "Still one", "End."]
        );
    }

    #[test]
    fn each_list_item_is_a_sentence_and_the_screen_line_ends_the_speech() {
        assert_eq!(
            en(
                "Three things:\n- one\n  goes on\n2. two\n\n> quoted\n> text\n\nOn screen only\n\nhidden"
            ),
            ["Three things:", "One goes on", "Two", "Quoted text"]
        );
        assert!(en("...\n\n---").is_empty());
    }

    #[test]
    fn a_long_sentence_is_cut_so_the_first_sound_comes_early() {
        let clause = "this clause has a few words in it, ";
        let text = format!("{}and it ends.", clause.repeat(20));
        let cut = en(&text);
        assert!(cut.len() > 2);
        assert!(cut.iter().all(|s| s.chars().count() <= LONG));
        assert!(
            cut[0].ends_with(',') && cut[0].chars().count() <= FIRST,
            "{}",
            cut[0]
        );
        assert_eq!(cut.join(" ").to_lowercase(), text.to_lowercase());
        // Text with no space at all still ends.
        assert_eq!(en(&"ñ".repeat(1000)).len(), 6);
    }

    #[test]
    fn the_transcript_has_the_format_of_today() {
        let entry = transcript_entry(
            "2026-11-03T10:00:00.000Z",
            "hi",
            "Hello there.",
            &["Hello there.".into()],
        );
        assert_eq!(
            entry,
            "## 2026-11-03T10:00:00.000Z\n\n**Owner:**\n\nhi\n\n**Reply:**\n\nHello there.\n\n**Spoken part (voice pm):**\n\n> Hello there.\n\n"
        );
        assert!(transcript_entry("t", "p", "r", &[]).contains("> (nothing spoken)"));
        assert_eq!(transcript_head("s1"), "# Voice session s1\n\n");
    }
}
