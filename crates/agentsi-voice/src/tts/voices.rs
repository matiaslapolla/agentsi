//! The settings `voices` (role to `engine:voice`) and `lexicon` (spoken form of words). A setting
//! that the owner did not store comes from `voices.toml` and `lexicon.toml` of this crate.

use agentsi_proto::settings::Values;
use agentsi_proto::settings_toml;
use regex::Regex;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::sync::LazyLock;

const VOICES: &str = include_str!("../../voices.toml");
const LEXICON: &str = include_str!("../../lexicon.toml");
const ENGINES: [&str; 3] = ["kokoro", "piper", "chatterbox"];
const DEFAULT_LANG: &str = "en-us";
/// The only engine of the app.
pub const KOKORO: &str = "kokoro";

/// The settings that the build holds, for a voice or a language that the owner did not set.
pub fn builtin_values() -> &'static Values {
    static BUILTIN: LazyLock<Values> = LazyLock::new(|| {
        let read = |section, text| {
            settings_toml::values(section, text).expect("a built-in file, and a test reads it")
        };
        let mut values = read("voices", VOICES);
        values.extend(read("lexicon", LEXICON));
        values
    });
    &BUILTIN
}

fn value<'a>(values: &'a Values, key: &str) -> Option<&'a Value> {
    values.get(key).or_else(|| builtin_values().get(key))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceRef {
    pub engine: String,
    pub name: String,
}

impl VoiceRef {
    fn parse(spec: &str) -> Result<VoiceRef, String> {
        match spec.split_once(':') {
            Some((engine, name)) if ENGINES.contains(&engine) && !name.is_empty() => Ok(VoiceRef {
                engine: engine.to_owned(),
                name: name.to_owned(),
            }),
            _ => Err(format!(
                "invalid voice spec \"{spec}\", expected <{}>:<voice>",
                ENGINES.join("|")
            )),
        }
    }

    pub fn id(&self) -> String {
        format!("{}:{}", self.engine, self.name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Voices {
    pub lang: String,
    pub default: VoiceRef,
    pub roles: BTreeMap<String, VoiceRef>,
}

impl Voices {
    pub fn builtin() -> Voices {
        Voices::of(&Values::new()).expect("the built-in voices are valid, and a test checks it")
    }

    /// The voices of the settings. The error names the setting that is wrong.
    pub fn of(values: &Values) -> Result<Voices, String> {
        let spec = |key: &str, v: &Value| {
            VoiceRef::parse(v.as_str().unwrap_or_default()).map_err(|e| format!("{key}: {e}"))
        };
        let default = value(values, "voices.default").unwrap_or(&Value::Null);
        let roles = value(values, "voices.roles")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .map(|(role, v)| Ok((role.clone(), spec(&format!("voices.roles.{role}"), v)?)))
            .collect::<Result<_, String>>()?;
        Ok(Voices {
            lang: value(values, "voices.lang")
                .and_then(Value::as_str)
                .unwrap_or(DEFAULT_LANG)
                .to_owned(),
            default: spec("voices.default", default)?,
            roles,
        })
    }

    /// The role, then the part of the role before a `.`, then the default.
    pub fn lookup(&self, role: &str) -> &VoiceRef {
        let base = role.split('.').next().unwrap_or(role);
        self.roles
            .get(role)
            .or_else(|| self.roles.get(base))
            .unwrap_or(&self.default)
    }

    /// The Kokoro voice of `role`. A voice of another engine, or one that `known` rejects,
    /// falls back to the default voice, then to the default of the default file.
    /// Each fallback adds one warning.
    pub fn kokoro(&self, role: &str, known: impl Fn(&str) -> bool) -> (String, Vec<String>) {
        let builtin = Voices::builtin().default;
        let mut warnings = Vec::new();
        for (what, voice) in [
            (format!("role \"{role}\""), self.lookup(role)),
            ("the default voice".to_owned(), &self.default),
            ("the built-in default voice".to_owned(), &builtin),
        ] {
            if voice.engine == KOKORO && known(&voice.name) {
                return (voice.name.clone(), warnings);
            }
            warnings.push(format!(
                "{what} uses {}, which the app cannot speak. It falls back.",
                voice.id()
            ));
        }
        (builtin.name, warnings)
    }
}

/// Spoken forms of written words, for one language. Keys are lowercase.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Lexicon(HashMap<String, String>);

impl Lexicon {
    /// The words of the language prefix of `lang`: `en` for `en-us`.
    pub fn of(values: &Values, lang: &str) -> Lexicon {
        let key = format!("lexicon.{}", lang.split('-').next().unwrap_or(lang));
        Lexicon(
            value(values, &key)
                .and_then(Value::as_object)
                .into_iter()
                .flatten()
                .filter_map(|(k, v)| Some((k.to_lowercase(), v.as_str()?.to_owned())))
                .collect(),
        )
    }

    /// The token with its word replaced by the spoken form. The edge marks stay.
    fn speak(&self, token: &str) -> String {
        let caps = EDGE.captures(token).expect("the pattern matches any token");
        let (prefix, core, suffix) = (&caps[1], &caps[2], &caps[3]);
        match self.0.get(&core.to_lowercase()) {
            Some(spoken) => format!("{prefix}{spoken}{suffix}"),
            None => token.to_owned(),
        }
    }
}

static SENTENCE_END: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"[.!?…]["'»)]*$"#).expect("a fixed pattern"));
static EDGE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(\W*)(.*?)(\W*)$").expect("a fixed pattern"));

/// Splits on sentence-final punctuation and applies the lexicon, like `text.sentences`.
pub fn sentences(text: &str, lexicon: &Lexicon) -> Vec<String> {
    let mut out = Vec::new();
    let mut current: Vec<String> = Vec::new();
    for token in text.split_whitespace() {
        current.push(lexicon.speak(token));
        if SENTENCE_END.is_match(token) {
            out.push(current.join(" "));
            current.clear();
        }
    }
    if !current.is_empty() {
        out.push(current.join(" "));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn voices(text: &str) -> Result<Voices, String> {
        Voices::of(&settings_toml::values("voices", text).unwrap())
    }

    fn builtin_lexicon(lang: &str) -> Lexicon {
        Lexicon::of(&Values::new(), lang)
    }

    #[test]
    fn the_default_files_parse() {
        let voices = Voices::builtin();
        assert_eq!(voices.lang, "en-us");
        assert_eq!(voices.lookup("pm").id(), "kokoro:af_heart");
        assert_eq!(voices.lookup("dev.backend").id(), "kokoro:am_adam");
        assert_eq!(voices.lookup("nobody").id(), "kokoro:af_heart");
        let lexicon = builtin_lexicon("en-us");
        assert_eq!(
            lexicon.0.get("agentsi").map(String::as_str),
            Some("agent S I")
        );
    }

    #[test]
    fn a_stored_setting_replaces_the_builtin_one() {
        let mut values = settings_toml::values(
            "voices",
            "default = \"kokoro:am_puck\"\n[roles]\npm = \"kokoro:bf_emma\"\n",
        )
        .unwrap();
        values.extend(settings_toml::values("lexicon", "[en]\nfoo = \"fu\"\n").unwrap());
        let voices = Voices::of(&values).unwrap();
        assert_eq!(voices.lookup("pm").name, "bf_emma");
        assert_eq!(voices.lookup("dev").name, "am_puck");
        let lexicon = Lexicon::of(&values, &voices.lang);
        assert_eq!(sentences("Foo, AgentSI.", &lexicon), vec!["fu, AgentSI."]);
        // Only the default is stored: the roles of the build stay.
        values.shift_remove("voices.roles");
        assert_eq!(Voices::of(&values).unwrap().lookup("dev").name, "am_adam");
    }

    #[test]
    fn another_engine_falls_back_to_the_default_with_a_warning() {
        let voices =
            voices("default = \"kokoro:af_heart\"\n[roles]\nqa = \"piper:en_US-amy\"\n").unwrap();
        let (name, warnings) = voices.kokoro("qa", |_| true);
        assert_eq!(name, "af_heart");
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("piper:en_US-amy"), "{warnings:?}");
        let (name, warnings) = voices.kokoro("pm", |_| true);
        assert_eq!((name.as_str(), warnings.len()), ("af_heart", 0));
    }

    #[test]
    fn an_unknown_voice_and_a_foreign_default_fall_back_to_the_built_in_voice() {
        let voices =
            voices("default = \"chatterbox:ref\"\n[roles]\npm = \"kokoro:zz_none\"\n").unwrap();
        let (name, warnings) = voices.kokoro("pm", |n| n != "zz_none");
        assert_eq!(name, "af_heart");
        assert_eq!(warnings.len(), 2);
    }

    #[test]
    fn a_bad_spec_is_an_error() {
        assert!(voices("default = \"espeak:x\"").is_err());
        assert!(voices("default = \"kokoro:\"").is_err());
    }

    #[test]
    fn sentences_split_and_speak_like_the_python_code() {
        let lexicon = builtin_lexicon("en-us");
        assert_eq!(
            sentences("The QA run passed. Ask (AgentSI) now", &lexicon),
            vec!["The Q A run passed.", "Ask (agent S I) now"]
        );
        assert_eq!(
            sentences("He said \"done.\" Then left", &lexicon),
            vec!["He said \"done.\"", "Then left"]
        );
        assert!(sentences("  ", &lexicon).is_empty());
    }

    #[test]
    fn a_missing_section_is_an_empty_lexicon() {
        assert_eq!(builtin_lexicon("fr"), Lexicon::default());
    }
}
