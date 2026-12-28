//! The languages that the local voice speaks well enough to use: English and Spanish.

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Lang {
    #[default]
    En,
    Es,
}

impl Lang {
    /// The language of an owner's own words, such as `Spanish`, `Español (Argentina)` or `es-AR`.
    /// `None` for a language that the local voice does not speak.
    pub fn of_owner(words: &str) -> Option<Lang> {
        let first = words
            .split(|c: char| !c.is_alphabetic())
            .find(|w| !w.is_empty())?
            .to_lowercase();
        match first.as_str() {
            "en" | "eng" | "english" | "inglés" | "ingles" => Some(Lang::En),
            "es" | "spa" | "spanish" | "español" | "espanol" | "castellano" | "castilian" => {
                Some(Lang::Es)
            }
            _ => None,
        }
    }

    pub fn from_code(code: &str) -> Option<Lang> {
        match code {
            "en" => Some(Lang::En),
            "es" => Some(Lang::Es),
            _ => None,
        }
    }

    /// The code in the protocol, in `voices.toml` and in `lexicon.toml`.
    pub const fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Es => "es",
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Lang::En => "English",
            Lang::Es => "Spanish",
        }
    }

    /// The `espeak-ng` voice when `voices.toml` names none.
    pub const fn espeak(self) -> &'static str {
        match self {
            Lang::En => "en-us",
            Lang::Es => "es-419",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_of_an_owner_give_the_language() {
        for words in [
            "Spanish",
            "español",
            "Español (Argentina)",
            "es-AR",
            " Castellano ",
        ] {
            assert_eq!(Lang::of_owner(words), Some(Lang::Es), "{words}");
        }
        for words in ["English", "en", "EN_us", "inglés"] {
            assert_eq!(Lang::of_owner(words), Some(Lang::En), "{words}");
        }
        for words in ["German", "", "123", "Esperanto"] {
            assert_eq!(Lang::of_owner(words), None, "{words}");
        }
        assert_eq!(Lang::from_code("es"), Some(Lang::Es));
        assert_eq!(Lang::from_code("es-419"), None);
    }
}
