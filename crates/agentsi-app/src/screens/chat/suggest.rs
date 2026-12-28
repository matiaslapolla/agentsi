//! The list of the composer: the word at the cursor that starts with `@` or `/`, and what it can
//! become.

use std::ops::Range;

use agentsi_proto::threads_api::{Attachment, SuggestKind, Suggestion};
use agentsi_ui::kit;

/// The word at the cursor that asks for a list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Word {
    /// `@` or `/`.
    pub mark: char,
    /// The bytes of the text, with the mark.
    pub range: Range<usize>,
    pub query: String,
}

/// The word that ends at `cursor`. The mark must start a word, so a mail address and a path ask
/// for nothing.
pub fn word(text: &str, cursor: usize) -> Option<Word> {
    let before = text.get(..cursor)?;
    let start = before.rfind(char::is_whitespace).map_or(0, |i| {
        i + before[i..].chars().next().map_or(1, char::len_utf8)
    });
    let query = &before[start..];
    let mark = query.chars().next().filter(|c| "@/".contains(*c))?;
    let query = &query[1..];
    // A path such as `/usr/bin` is no skill.
    if mark == '/' && query.contains('/') {
        return None;
    }
    Some(Word {
        mark,
        range: start..cursor,
        query: query.to_string(),
    })
}

/// What a mark lists, and how many of each kind.
pub fn kinds(mark: char) -> &'static [(SuggestKind, u32)] {
    match mark {
        '@' => &[
            (SuggestKind::Agent, 4),
            (SuggestKind::File, 6),
            (SuggestKind::Ticket, 4),
        ],
        _ => &[(SuggestKind::Skill, 10)],
    }
}

/// One line of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pick {
    /// `@all`: a meeting of the agents of the project.
    All,
    One(Suggestion),
}

/// `@all` goes first while its name fits.
pub fn all(word: &Word) -> Option<Pick> {
    (word.mark == '@' && "all".starts_with(&word.query.to_lowercase())).then_some(Pick::All)
}

impl Pick {
    /// The text in place of the word, and what goes with the message.
    pub fn take(&self) -> (String, Option<Attachment>) {
        match self {
            Pick::All => ("@all ".into(), None),
            Pick::One(Suggestion::Agent { id, .. }) => (format!("@{id} "), None),
            Pick::One(Suggestion::File { path }) => (
                format!("{path} "),
                Some(Attachment::File { path: path.clone() }),
            ),
            Pick::One(Suggestion::Ticket { id, .. }) => (
                format!("{id} "),
                Some(Attachment::Ticket { id: id.clone() }),
            ),
            Pick::One(Suggestion::Skill { name, .. }) => (
                String::new(),
                Some(Attachment::Skill { name: name.clone() }),
            ),
        }
    }

    pub fn row(&self, i: usize) -> kit::Row {
        let id = ("suggestion", i);
        match self {
            Pick::All => kit::Row::new(id, "@all")
                .icon(kit::Icon::Agent)
                .detail("Ask each agent of the project: a meeting"),
            Pick::One(Suggestion::Agent {
                id: agent,
                name,
                purpose,
                provider,
            }) => kit::Row::new(id, format!("{name} (@{agent})"))
                .icon(kit::Icon::Agent)
                .detail(purpose.clone())
                .note(provider.name.clone()),
            Pick::One(Suggestion::File { path }) => {
                let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
                kit::Row::new(id, name.to_string())
                    .icon(kit::Icon::File)
                    .note(folder.to_string())
            }
            Pick::One(Suggestion::Ticket {
                id: ticket, title, ..
            }) => kit::Row::new(id, title.clone())
                .icon(kit::Icon::Ticket)
                .note(ticket.clone()),
            Pick::One(Suggestion::Skill {
                name, description, ..
            }) => kit::Row::new(id, format!("/{name}"))
                .icon(kit::Icon::Book)
                .detail(description.clone()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at_end(text: &str) -> Option<(char, String)> {
        word(text, text.len()).map(|w| (w.mark, w.query))
    }

    #[test]
    fn a_mark_at_the_start_of_a_word_asks_for_a_list() {
        assert_eq!(at_end("@"), Some(('@', "".into())));
        assert_eq!(at_end("Look at @src/qu"), Some(('@', "src/qu".into())));
        assert_eq!(at_end("One\n/rev"), Some(('/', "rev".into())));
        assert_eq!(at_end("Sí\u{a0}@añ"), Some(('@', "añ".into())));
        for none in ["", "a@b", "@dev ", "/usr/bin", "and/or", "plain"] {
            assert_eq!(at_end(none), None, "{none:?}");
        }
        // The cursor is in the middle of the text.
        let w = word("@de and more", 3).unwrap();
        assert_eq!((w.range, w.query.as_str()), (0..3, "de"));
    }

    #[test]
    fn a_choice_gives_its_text_and_what_goes_with_the_message() {
        let file = Pick::One(Suggestion::File {
            path: "src/a.rs".into(),
        });
        assert_eq!(
            file.take(),
            (
                "src/a.rs ".into(),
                Some(Attachment::File {
                    path: "src/a.rs".into()
                })
            )
        );
        assert_eq!(Pick::All.take(), ("@all ".into(), None));
        let word = |q: &str| Word {
            mark: '@',
            range: 0..1,
            query: q.into(),
        };
        assert_eq!(all(&word("Al")), Some(Pick::All));
        assert_eq!(all(&word("dev")), None);
    }
}
