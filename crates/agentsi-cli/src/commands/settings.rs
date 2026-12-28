//! `agentsi settings list|get|set`: the settings of the program, in place of an edit of a file.
//! The core checks each value, and the window and the pill follow a change at once.

use super::Fail;
use crate::args::{self, Kind};
use crate::core::Core;
use agentsi_proto::core_api::Empty;
use agentsi_proto::settings::{self, Rule};
use agentsi_proto::settings_api::{
    SettingChange, SettingInfo, SettingsList, SettingsSet, SettingsSetParams,
};
use serde_json::Value;

pub const USAGE: &str = "agentsi settings list | agentsi settings get <name> | agentsi settings set <name> <value> | agentsi settings set <name> --default";

/// A text with no quotes, and any other value as JSON.
fn word(v: &Value) -> String {
    match v {
        Value::Null => "-".into(),
        Value::String(s) if !s.is_empty() => s.clone(),
        other => other.to_string(),
    }
}

/// `value` is the one in use. A star marks a value that differs from the default.
fn row(s: &SettingInfo, width: usize) -> String {
    let mark = if s.stored { "*" } else { " " };
    let value = if s.window {
        "(change it in the window)".into()
    } else {
        word(&s.value)
    };
    format!("{mark} {:width$}  {value}", s.key)
}

pub fn run(argv: &[String]) -> Result<i32, Fail> {
    let (a, words) =
        args::parse_positional(argv, &[("default", Kind::Flag)]).map_err(Fail::Error)?;
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    match (words.as_slice(), a.flag("default")) {
        (["list"], false) => {
            let all = Core::connect()?.call::<SettingsList>(&Empty {})?.settings;
            let width = all.iter().map(|s| s.key.len()).max().unwrap_or(0);
            for s in &all {
                println!("{}", row(s, width));
            }
            Ok(0)
        }
        (["get", key], false) => {
            let unknown = || Fail::Error(format!("there is no setting \"{key}\""));
            let (stored, _) = settings::split(key).ok_or_else(unknown)?;
            settings::find(stored).ok_or_else(unknown)?;
            let all = Core::connect()?.call::<SettingsList>(&Empty {})?.settings;
            let values = all.into_iter().map(|s| (s.key, s.value)).collect();
            println!(
                "{}",
                word(&settings::read(&values, key).unwrap_or(Value::Null))
            );
            Ok(0)
        }
        (["set", key, value], false) => set(key, settings::from_word(key, value)),
        (["set", key], true) => set(key, Value::Null),
        _ => Err(Fail::Usage("Give list, get or set.".into())),
    }
}

fn set(key: &str, value: Value) -> Result<i32, Fail> {
    let setting = settings::split(key).and_then(|(stored, _)| settings::find(stored));
    if let Some(s) = setting
        && matches!(s.rule, Rule::Window)
    {
        return Err(Fail::Error(format!(
            "{key} changes only in the window. {}",
            s.about
        )));
    }
    let done = Core::connect()?.call::<SettingsSet>(&SettingsSetParams {
        changes: vec![SettingChange {
            key: key.into(),
            value,
        }],
    })?;
    println!(
        "{}",
        if done.keys.is_empty() {
            "No change."
        } else {
            "Saved."
        }
    );
    Ok(0)
}
