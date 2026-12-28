//! What the composer of a conversation needs: the lists for `@` and `/`, the check of each
//! attachment, the names in a message, and the title that a message gives. Spec:
//! `docs/specs/redesign-c1-threads.md`.

pub mod files;
pub mod mention;
pub mod secret;
pub mod skills;

/// The characters of a title that comes from a message.
const TITLE_CHARS: usize = 60;

/// The title that the first message gives: its first line with words, cut at a word. `None` for
/// a message with no words.
pub fn title_of(text: &str) -> Option<String> {
    let line = text
        .lines()
        .map(|l| l.trim_start_matches(['#', '>', '*', '-', '`', ' ', '\t']))
        .find(|l| l.chars().any(char::is_alphanumeric))?;
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= TITLE_CHARS {
        return Some(line);
    }
    let cut: String = line.chars().take(TITLE_CHARS - 1).collect();
    let whole_words = cut
        .rfind(' ')
        // One very long word has no better place for the cut.
        .filter(|at| *at >= TITLE_CHARS / 2)
        .map_or(cut.as_str(), |at| &cut[..at]);
    Some(format!("{whole_words}…"))
}

/// The kind of an image from its first bytes. `None` for one that a provider cannot read.
pub fn image_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_is_the_first_line_with_words() {
        assert_eq!(
            title_of("\n\n## Fix  the retry\nmore"),
            Some("Fix the retry".into())
        );
        assert_eq!(title_of("```\nlet x"), Some("let x".into()));
        assert_eq!(title_of(" ?! \n"), None);
        let long = "Why does the retry rule read the limit two times when the first call fails";
        assert_eq!(
            title_of(long).unwrap(),
            "Why does the retry rule read the limit two times when the…"
        );
        let word = "ñ".repeat(80);
        assert_eq!(title_of(&word).unwrap().chars().count(), TITLE_CHARS);
    }

    #[test]
    fn an_image_is_what_its_bytes_say() {
        assert_eq!(image_type(b"\x89PNG\r\n\x1a\nrest"), Some("image/png"));
        assert_eq!(image_type(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
        assert_eq!(image_type(b"<svg xmlns"), None);
        assert_eq!(image_type(b""), None);
    }
}
