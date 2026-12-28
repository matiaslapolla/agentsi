//! The settings: their names, their values and their defaults. The core checks each write with
//! this list, and the window, the pill and the CLI read the same one.
//!
//! A setting is one JSON value with the key `<section>.<name>`. A section is the name of the
//! file that held it before 0.3.0. A key can go deeper, for one part of a value that is an
//! object: `pill.models.keep`, or `voices.roles.dev.backend`.

use crate::voice_api::KeepTime;
use serde_json::{Map, Value};

/// The settings by key, as the core stores them.
pub type Values = Map<String, Value>;

/// The sections of the old files in the config folder. `layout` was JSON, the others TOML.
pub const CONFIG_SECTIONS: [&str; 13] = [
    "layout",
    "look",
    "favorites",
    "features",
    "appearance",
    "terminal",
    "alerts",
    "keys",
    "pill",
    "vocabulary",
    "dictation",
    "git",
    "voice",
];
/// The sections of the old files in the data folder.
pub const DATA_SECTIONS: [&str; 2] = ["voices", "lexicon"];

/// The values that a setting takes.
#[derive(Debug, Clone, Copy)]
pub enum Rule {
    Bool,
    Text,
    Choice(&'static [&'static str]),
    /// A whole number, from and to.
    Whole(i64, i64),
    /// A number from and to, in hundredths, in steps of so many hundredths.
    Hundredths(i64, i64, i64),
    /// A value with parts, and the check of it.
    Parts(fn(&Value) -> Result<(), String>),
    /// A value that only the window writes.
    Window,
    /// The same, with a check of its parts.
    WindowParts(fn(&Value) -> Result<(), String>),
}

impl Rule {
    pub fn is_window(&self) -> bool {
        matches!(self, Window | WindowParts(_))
    }
}

#[derive(Debug)]
pub struct Setting {
    /// The stored key. `*` as the name stands for each name of the section.
    pub key: &'static str,
    pub rule: Rule,
    /// The default as JSON. `null`: none.
    pub default: &'static str,
    pub about: &'static str,
}

const fn s(key: &'static str, rule: Rule, default: &'static str, about: &'static str) -> Setting {
    Setting {
        key,
        rule,
        default,
        about,
    }
}

use Rule::*;

pub const SETTINGS: &[Setting] = &[
    s(
        "owner.name",
        Text,
        "\"the owner\"",
        "Your name, as the roles use it",
    ),
    s(
        "owner.language",
        Text,
        "\"English\"",
        "The language of the roles",
    ),
    s(
        "appearance.theme",
        Choice(&["system", "dark", "light"]),
        "\"dark\"",
        "The color theme",
    ),
    s(
        "appearance.text_offset",
        Whole(-2, 4),
        "0",
        "Larger or smaller text, in pixels",
    ),
    s(
        "appearance.motion",
        Choice(&["system", "reduced", "full"]),
        "\"system\"",
        "The motion",
    ),
    s(
        "appearance.mono_font",
        Text,
        "\"JetBrains Mono\"",
        "The font of the terminals",
    ),
    s(
        "appearance.navigation",
        Choice(&["sidebar", "top"]),
        "\"sidebar\"",
        "Where the terminals are listed",
    ),
    s(
        "terminal.font_size",
        Whole(9, 24),
        "13",
        "The text size, in pixels",
    ),
    s(
        "terminal.line_height",
        Hundredths(100, 160, 5),
        "1.25",
        "The line height",
    ),
    s(
        "terminal.cursor_style",
        Choice(&["program", "block", "bar", "underline"]),
        "\"program\"",
        "The cursor",
    ),
    s(
        "terminal.cursor_blink",
        Choice(&["program", "on", "off"]),
        "\"program\"",
        "The blink of the cursor",
    ),
    s(
        "terminal.scrollback_mb",
        Whole(1, 100),
        "10",
        "The history of a new terminal, in MB",
    ),
    s(
        "terminal.shell",
        Text,
        "\"\"",
        "The program of a new terminal. Empty: your shell",
    ),
    s(
        "terminal.palette",
        Choice(&["agentsi-dark", "agentsi-light", "follow-theme"]),
        "\"follow-theme\"",
        "The colors",
    ),
    s(
        "terminal.copy_on_select",
        Bool,
        "false",
        "A selection copies the text",
    ),
    s(
        "terminal.option_as_meta",
        Bool,
        "true",
        "Option works as Meta, on a Mac",
    ),
    s(
        "terminal.link_modifier",
        Choice(&["ctrl", "none"]),
        "\"ctrl\"",
        "The key for a click on a link",
    ),
    s("features.desk", Bool, "false", "Show the desk"),
    s("features.git", Bool, "false", "Show Git"),
    s("features.voice", Bool, "false", "Show Voice"),
    s("features.setup", Bool, "false", "Show Setup"),
    s("features.roles", Bool, "false", "Show Roles"),
    s("features.memory", Bool, "false", "Show Memory"),
    s("features.guide", Bool, "false", "Show the guide"),
    s("alerts.mute", Bool, "false", "No tones"),
    s(
        "alerts.volume",
        Whole(0, 100),
        "50",
        "The volume of the tones",
    ),
    s("alerts.done", Bool, "false", "A tone when an agent is done"),
    s("alerts.system", Bool, "true", "System notifications"),
    s(
        "alerts.quiet",
        Parts(quiet),
        "null",
        "The quiet hours: [\"22:00\", \"08:00\"]",
    ),
    s(
        "pill.input",
        Text,
        "null",
        "The microphone. None: the default one",
    ),
    s(
        "pill.output",
        Text,
        "null",
        "The speaker. None: the default one",
    ),
    s(
        "pill.models",
        Parts(models),
        "{}",
        "keep: how long a voice model stays after its last use",
    ),
    s(
        "dictation.send_return",
        Bool,
        "false",
        "Dictation presses Return at the end",
    ),
    s(
        "keys.app",
        Parts(texts),
        "{}",
        "The keys of the window that differ from the defaults",
    ),
    s(
        "keys.dictation",
        WindowParts(dictation_key),
        "{}",
        "The dictation key. Change it in Settings, because the desktop has it too",
    ),
    s(
        "keys.conversation",
        WindowParts(conversation_key),
        "{}",
        "The conversation key. Change it in Settings, because the desktop has it too",
    ),
    s(
        "git.shared",
        Parts(git_keys),
        "{}",
        "The git config of each product",
    ),
    s(
        "git.product",
        Parts(git_products),
        "{}",
        "The git config of one product, by its id",
    ),
    s(
        "voice.speed",
        Hundredths(75, 200, 1),
        "1.0",
        "How fast the voice speaks",
    ),
    s(
        "voice.elevenlabs",
        WindowParts(check_elevenlabs),
        "{}",
        "The second voice, which sends text to ElevenLabs. Change it in the window",
    ),
    s(
        "voices.lang",
        Text,
        "\"en-us\"",
        "The language of the voices",
    ),
    s(
        "voices.default",
        Parts(voice),
        "null",
        "The voice of a role with no voice of its own",
    ),
    s(
        "voices.roles",
        Parts(voices),
        "{}",
        "The voice of each role",
    ),
    s(
        "voices.en",
        Parts(voice_table),
        "null",
        "The English voices, when voices.lang is another language",
    ),
    s(
        "voices.es",
        Parts(voice_table),
        "null",
        "The Spanish voices, when voices.lang is another language",
    ),
    s(
        "lexicon.*",
        Parts(texts),
        "null",
        "The spoken form of words, by language: lexicon.en",
    ),
    s(
        "vocabulary.entry",
        Parts(vocabulary),
        "[]",
        "The terms that dictation corrects",
    ),
    s(
        "look.*",
        Window,
        "null",
        "The labels, colors and groups of the window",
    ),
    s("favorites.*", Window, "null", "The favorites of the window"),
    s(
        "layout.*",
        Window,
        "null",
        "The panes and tabs of the window",
    ),
];

/// The stored key of `key`, and the rest of it: the name of a part, which can have dots.
pub fn split(key: &str) -> Option<(&str, Option<&str>)> {
    let (section, rest) = key.split_once('.')?;
    let name = rest.split('.').next().filter(|n| !n.is_empty())?;
    let stored = &key[..section.len() + 1 + name.len()];
    let part = key[stored.len()..].strip_prefix('.');
    (!section.is_empty() && part != Some("")).then_some((stored, part))
}

/// The setting of a stored key.
pub fn find(stored: &str) -> Option<&'static Setting> {
    SETTINGS.iter().find(|s| match s.key.strip_suffix('*') {
        Some(section) => stored.starts_with(section),
        None => s.key == stored,
    })
}

/// The parts of `git.product` are a product and then a git key. The ones of a language of the
/// voices are `default`, or `roles` and then a role.
fn steps<'a>(stored: &str, part: &'a str) -> Vec<&'a str> {
    match part.split_once('.') {
        Some((first, rest)) if ["git.product", "voices.en", "voices.es"].contains(&stored) => {
            vec![first, rest]
        }
        _ => vec![part],
    }
}

/// The value of `key` in `values`, or its default. `None`: it has neither.
pub fn read(values: &Values, key: &str) -> Option<Value> {
    let (stored, part) = split(key)?;
    let whole = values.get(stored).cloned().or_else(|| default(stored))?;
    match part {
        None => Some(whole),
        Some(part) => steps(stored, part)
            .iter()
            .try_fold(&whole, |v, step| v.get(step))
            .cloned(),
    }
}

/// The default of a stored key.
pub fn default(stored: &str) -> Option<Value> {
    let v: Value = serde_json::from_str(find(stored)?.default).ok()?;
    (!v.is_null()).then_some(v)
}

/// The stored key and its new value after a write of `value` to `key`. `None` as the value
/// removes the setting, or the part. `old` gives the stored value.
pub fn change(
    key: &str,
    value: Option<Value>,
    old: impl FnOnce(&str) -> Option<Value>,
) -> Result<(&str, Option<Value>), String> {
    let unknown = || format!("There is no setting \"{key}\".");
    let (stored, part) = split(key).ok_or_else(unknown)?;
    let value = value.filter(|v| !v.is_null());
    // An old file can hold a setting that this version does not know. It can go.
    if value.is_none() && part.is_none() {
        return Ok((stored, None));
    }
    let setting = find(stored).ok_or_else(unknown)?;
    let whole = match part {
        None => value,
        Some(part) => {
            if !matches!(setting.rule, Parts(_) | Window | WindowParts(_)) {
                return Err(unknown());
            }
            let mut whole = old(stored).unwrap_or_else(|| Value::Object(Map::new()));
            let steps = steps(stored, part);
            let (last, folders) = steps.split_last().ok_or_else(unknown)?;
            let mut at = &mut whole;
            for f in folders {
                at = at
                    .as_object_mut()
                    .ok_or_else(unknown)?
                    .entry(*f)
                    .or_insert_with(|| Value::Object(Map::new()));
            }
            let at = at.as_object_mut().ok_or_else(unknown)?;
            match value {
                Some(v) => {
                    at.insert((*last).to_string(), v);
                }
                None => {
                    at.shift_remove(*last);
                }
            }
            Some(whole)
        }
    };
    if let Some(whole) = &whole {
        check(setting, whole).map_err(|why| format!("{key}: {why}"))?;
    }
    Ok((stored, whole))
}

/// The value that a word of the command line gives for `key`: text for a setting that takes
/// text, and JSON for the others. A word that is not JSON stays text, and the check refuses it.
pub fn from_word(key: &str, word: &str) -> Value {
    let text = split(key).is_some_and(|(stored, part)| {
        part.is_some() || find(stored).is_some_and(|s| matches!(s.rule, Text | Choice(_)))
    });
    match serde_json::from_str(word) {
        Ok(v) if !text => v,
        _ => word.into(),
    }
}

/// Why `value` is not a value of `setting`.
pub fn check(setting: &Setting, value: &Value) -> Result<(), String> {
    let (ok, why) = match setting.rule {
        Bool => (value.is_boolean(), "use true or false.".into()),
        Text => (value.is_string(), "use text.".into()),
        Choice(all) => (
            value.as_str().is_some_and(|v| all.contains(&v)),
            format!("use one of {}.", all.join(", ")),
        ),
        Whole(from, to) => (
            value.as_i64().is_some_and(|v| (from..=to).contains(&v)),
            format!("use a whole number from {from} to {to}."),
        ),
        Hundredths(from, to, step) => (
            value.as_f64().is_some_and(|v| {
                let n = (v * 100.).round();
                (v * 100. - n).abs() < 1e-3
                    && (from..=to).contains(&(n as i64))
                    && n as i64 % step == 0
            }),
            format!(
                "use a number from {} to {}, in steps of {}.",
                from as f64 / 100.,
                to as f64 / 100.,
                step as f64 / 100.
            ),
        ),
        Parts(check) | WindowParts(check) => return check(value),
        Window => (true, String::new()),
    };
    if ok { Ok(()) } else { Err(why) }
}

fn object(v: &Value) -> Result<&Map<String, Value>, String> {
    v.as_object()
        .ok_or_else(|| "use an object, such as {\"name\": \"value\"}.".into())
}

fn texts(v: &Value) -> Result<(), String> {
    match object(v)?.iter().find(|(_, v)| !v.is_string()) {
        Some((k, _)) => Err(format!("the value of {k} must be text.")),
        None => Ok(()),
    }
}

/// Refuses each part that `known` does not have.
fn only(v: &Value, known: &[&str]) -> Result<(), String> {
    match object(v)?.keys().find(|k| !known.contains(&k.as_str())) {
        Some(_) => Err(format!("use only the parts {}.", known.join(", "))),
        None => Ok(()),
    }
}

fn dictation_key(v: &Value) -> Result<(), String> {
    only(v, &["key", "mode"])?;
    texts(v)?;
    match v.get("mode").and_then(Value::as_str) {
        None | Some("hold" | "toggle") => Ok(()),
        Some(_) => Err("use hold or toggle for mode.".into()),
    }
}

fn conversation_key(v: &Value) -> Result<(), String> {
    only(v, &["key"])?;
    texts(v)
}

/// The key itself never goes here: `key` says where it is. No message holds a value.
pub fn check_elevenlabs(v: &Value) -> Result<(), String> {
    only(v, &["enabled", "key", "model", "default_voice", "agents"])?;
    let part = |name: &str, ok: fn(&Value) -> bool| v.get(name).is_none_or(ok);
    let id = |v: &Value| {
        v.as_str()
            .is_some_and(|v| v.len() <= 128 && !v.starts_with("sk_"))
    };
    if !part("enabled", Value::is_boolean)
        || !part("key", |v| matches!(v.as_str(), Some("keyring" | "file")))
        || !v.get("model").is_none_or(id)
        || !v.get("default_voice").is_none_or(id)
        || !v
            .get("agents")
            .is_none_or(|a| a.as_object().is_some_and(|a| a.values().all(id)))
    {
        return Err("a part of the ElevenLabs settings is not valid.".into());
    }
    Ok(())
}

fn quiet(v: &Value) -> Result<(), String> {
    let time = |v: &Value| {
        v.as_str()
            .and_then(|t| t.split_once(':'))
            .is_some_and(|(h, m)| {
                let part = |t: &str, below: u8| {
                    t.len() == 2
                        && t.bytes().all(|b| b.is_ascii_digit())
                        && t.parse::<u8>().is_ok_and(|n| n < below)
                };
                part(h, 24) && part(m, 60)
            })
    };
    match v.as_array() {
        Some(a) if a.len() == 2 && a.iter().all(time) => Ok(()),
        _ => Err("use two times, such as [\"22:00\", \"08:00\"].".into()),
    }
}

fn models(v: &Value) -> Result<(), String> {
    match object(v)?.get("keep") {
        None => Ok(()),
        Some(k) if k.as_str().and_then(KeepTime::from_key).is_some() => Ok(()),
        Some(_) => Err(format!(
            "use one of {} for keep.",
            KeepTime::ALL.map(KeepTime::key).join(", ")
        )),
    }
}

fn voice(v: &Value) -> Result<(), String> {
    match v.as_str().and_then(|v| v.split_once(':')) {
        Some(("kokoro" | "piper" | "chatterbox", name)) if !name.is_empty() => Ok(()),
        _ => Err("use a voice such as \"kokoro:af_heart\".".into()),
    }
}

fn voices(v: &Value) -> Result<(), String> {
    object(v)?.values().try_for_each(voice)
}

fn voice_table(v: &Value) -> Result<(), String> {
    let all = object(v)?;
    match all
        .keys()
        .find(|k| !["lang", "default", "roles"].contains(&k.as_str()))
    {
        Some(other) => return Err(format!("{other} is not a part of the voices.")),
        None => all
            .get("default")
            .map_or_else(|| Err("give the default voice too.".to_string()), voice)?,
    }
    all.get("roles").map_or(Ok(()), voices)
}

fn vocabulary(v: &Value) -> Result<(), String> {
    let ok = v.as_array().is_some_and(|entries| {
        entries.iter().all(|e| {
            e.get("term").is_some_and(Value::is_string)
                && e.get("heard")
                    .is_none_or(|h| h.as_array().is_some_and(|h| h.iter().all(Value::is_string)))
        })
    });
    if ok {
        Ok(())
    } else {
        Err("use a list of {\"term\": \"AgentSI\", \"heard\": [\"Agent C\"]}.".into())
    }
}

fn git_keys(v: &Value) -> Result<(), String> {
    for (key, value) in object(v)? {
        check_git_key(key)?;
        let Some(text) = value.as_str() else {
            return Err(format!("the value of {key} must be text."));
        };
        if text.contains('\0') {
            return Err(format!("the value of {key} holds a NUL character."));
        }
        if git_secret(key, text) {
            return Err(format!(
                "{key} holds a password or a token. AgentSI does not store one. Use the credential helper of git."
            ));
        }
    }
    Ok(())
}

fn git_products(v: &Value) -> Result<(), String> {
    object(v)?.values().try_for_each(git_keys)
}

/// `section.name` or `section.subsection.name`.
pub fn check_git_key(key: &str) -> Result<(), String> {
    let bad = |why: &str| Err(format!("\"{key}\" is not a git config key: {why}."));
    let (Some(a), Some(b)) = (key.find('.'), key.rfind('.')) else {
        return bad("write section.name");
    };
    let (section, name) = (&key[..a], &key[b + 1..]);
    let word = |s: &str| {
        s.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
            && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    };
    if !word(section) || !word(name) {
        return bad("the section and the name use letters, digits and dashes");
    }
    if a < b && key[a + 1..b].chars().any(|c| c == '\n' || c == '\0') {
        return bad("the subsection holds a control character");
    }
    Ok(())
}

/// True for a git config entry with a password or a token in it: an extra HTTP header, a
/// secret by its name, or an address with a password.
pub fn git_secret(key: &str, value: &str) -> bool {
    let name = key.rsplit('.').next().unwrap_or(key).to_ascii_lowercase();
    if value.is_empty() {
        return false;
    }
    let text = value.to_ascii_lowercase();
    let names = [
        "extraheader",
        "password",
        "passwd",
        "passphrase",
        "token",
        "secret",
        "oauth",
        "apikey",
        "api-key",
    ];
    // A helper can be a small program with the secret in it.
    let inside = [
        "password=",
        "token=",
        "secret=",
        "authorization:",
        "bearer ",
    ];
    names.iter().any(|n| name.contains(n))
        || name.ends_with("pass")
        || inside.iter().any(|p| text.contains(p))
        || has_password(key)
        || has_password(value)
}

/// True when `text` holds an address with a user part that has a password, or a user part of a
/// web address: a token works as the user name there.
fn has_password(text: &str) -> bool {
    text.match_indices("://").any(|(at, _)| {
        let host = text[at + 3..].split(['/', ' ', '"', '\'']).next();
        let web = text[..at].ends_with("http") || text[..at].ends_with("https");
        host.and_then(|h| h.rsplit_once('@'))
            .is_some_and(|(user, _)| web || user.contains(':'))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn set(values: &mut Values, key: &str, value: Value) -> Result<(), String> {
        let (stored, value) = change(key, Some(value), |k| values.get(k).cloned())?;
        let stored = stored.to_string();
        match value {
            Some(v) => values.insert(stored, v),
            None => values.shift_remove(&stored),
        };
        Ok(())
    }

    #[test]
    fn each_default_is_a_value_of_its_setting() {
        for s in SETTINGS {
            let v: Value = serde_json::from_str(s.default).unwrap();
            if !v.is_null() {
                check(s, &v).unwrap_or_else(|e| panic!("{}: {e}", s.key));
            }
        }
    }

    #[test]
    fn a_write_checks_the_value_and_names_what_works() {
        let mut v = Values::new();
        for (key, value) in [
            ("appearance.theme", json!("dark")),
            ("appearance.text_offset", json!(-2)),
            ("terminal.line_height", json!(1.15)),
            ("alerts.quiet", json!(["22:00", "08:00"])),
            ("pill.models.keep", json!("1h")),
            ("voices.roles.dev.backend", json!("kokoro:am_adam")),
            ("lexicon.en.agentsi", json!("agent S I")),
            ("git.shared.user.name", json!("Ada")),
            ("git.product.demo.url.git@x.y:.insteadOf", json!("gh:")),
            (
                "vocabulary.entry",
                json!([{"term": "AgentSI", "heard": ["Agent C"]}]),
            ),
        ] {
            set(&mut v, key, value.clone()).unwrap_or_else(|e| panic!("{e}"));
            assert_eq!(read(&v, key), Some(value), "{key}");
        }
        assert_eq!(v["git.product"]["demo"]["url.git@x.y:.insteadOf"], "gh:");
        for (key, value, why) in [
            ("appearance.theme", json!("purple"), "system, dark, light"),
            ("appearance.text_offset", json!(9), "-2 to 4"),
            ("terminal.line_height", json!(1.13), "steps of 0.05"),
            ("alerts.mute", json!("yes"), "true or false"),
            ("alerts.quiet", json!(["25:00", "08:00"]), "two times"),
            ("alerts.quiet", json!(["+1:00", "08:00"]), "two times"),
            ("pill.models.keep", json!("2m"), "one of 1m"),
            ("voices.default", json!("af_heart"), "kokoro:"),
            ("git.shared.user", json!("x"), "not a git config key"),
            ("appearance.colour", json!("x"), "no setting"),
            ("appearance.theme.deep", json!("x"), "no setting"),
            ("theme", json!("x"), "no setting"),
            ("appearance.", json!("x"), "no setting"),
        ] {
            let e = set(&mut v, key, value).unwrap_err();
            assert!(e.contains(why), "{key}: {e}");
        }
    }

    #[test]
    fn a_word_becomes_the_kind_of_value_that_its_setting_takes() {
        for (key, word, want) in [
            ("alerts.mute", "true", json!(true)),
            ("terminal.font_size", "15", json!(15)),
            (
                "alerts.quiet",
                r#"["22:00","08:00"]"#,
                json!(["22:00", "08:00"]),
            ),
            ("owner.name", "42", json!("42")),
            ("appearance.theme", "dark", json!("dark")),
            ("git.shared.core.abbrev", "9", json!("9")),
            ("alerts.volume", "loud", json!("loud")),
        ] {
            assert_eq!(from_word(key, word), want, "{key}");
        }
    }

    #[test]
    fn a_removed_setting_reads_as_its_default() {
        let mut v = Values::new();
        assert_eq!(read(&v, "appearance.theme"), Some(json!("dark")));
        assert_eq!(read(&v, "pill.input"), None);
        set(&mut v, "appearance.theme", json!("light")).unwrap();
        set(&mut v, "appearance.theme", Value::Null).unwrap();
        assert!(v.is_empty());
        set(
            &mut v,
            "git.shared",
            json!({"user.name": "Ada", "a.b": "c"}),
        )
        .unwrap();
        set(&mut v, "git.shared.user.name", Value::Null).unwrap();
        assert_eq!(v["git.shared"], json!({"a.b": "c"}));
        v.insert("appearance.density".into(), json!("compact"));
        set(&mut v, "appearance.density", Value::Null).unwrap();
        assert!(!v.contains_key("appearance.density"));
    }

    #[test]
    fn a_git_entry_with_a_secret_is_refused() {
        for (key, value) in [
            ("http.extraHeader", "Authorization: Basic abc"),
            ("http.https://github.com/.extraheader", "x"),
            ("url.https://me:tok@github.com/.insteadOf", "gh:"),
            ("remote.origin.url", "https://ghp_token@github.com/a/b"),
            ("sendemail.smtpPass", "x"),
            ("remote.origin.url", "ssh://me:pw@host/a"),
        ] {
            assert!(git_secret(key, value), "{key} = {value}");
        }
        for (key, value) in [
            ("user.name", "Ada"),
            ("url.git@github.com:.insteadOf", "https://github.com/"),
            ("remote.origin.url", "ssh://git@host/a"),
            ("credential.helper", "store"),
            ("http.extraHeader", ""),
        ] {
            assert!(!git_secret(key, value), "{key} = {value}");
        }
    }
}
