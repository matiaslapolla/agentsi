//! Text of others with each character that a screen does not show as its code, so what the owner
//! reads is what is there.

/// Control characters, the ones that change the order of a text or have no width, and each space
/// that is not the one of the shell: it looks like the end of a word and is not.
pub fn is_hidden(c: char) -> bool {
    (c.is_whitespace() && !c.is_ascii())
        || (c.is_control() && c != '\n' && c != '\t')
        || matches!(c, '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}'
            | '\u{fe00}'..='\u{fe0f}' | '\u{e0000}'..='\u{e0fff}' | '\u{3164}' | '\u{115f}'
            | '\u{1160}' | '\u{17b4}' | '\u{17b5}' | '\u{2800}' | '\u{ffa0}' | '\u{fff9}'..='\u{fffb}')
}

/// The text with each hidden character as its code.
pub fn visible(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if is_hidden(c) {
            out.push_str(&format!("⟨U+{:04X}⟩", c as u32));
        } else {
            out.push(c);
        }
    }
    out
}

/// The same for the lines of a diff. The line ends of Windows stay as they are.
pub fn visible_diff(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        match line.strip_suffix("\r\n") {
            Some(line) => {
                out.push_str(&visible(line));
                out.push_str("\r\n");
            }
            None => out.push_str(&visible(line)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hidden_character_of_a_diff_shows_as_its_code() {
        assert_eq!(
            visible_diff("+a\u{202e}b\r\n+c\rd\n+\u{e0041}é\t\n"),
            "+a⟨U+202E⟩b\r\n+c⟨U+000D⟩d\n+⟨U+E0041⟩é\t\n"
        );
    }
}
