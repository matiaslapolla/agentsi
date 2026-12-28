//! The settings of the pill. Order of precedence: flags, then environment, then the settings
//! `pill.input` and `pill.output` of the core.

use agentsi_proto::settings::{self, Values};
use std::sync::{Arc, Mutex};

pub const INPUT_ENV: &str = "AGENTSI_PILL_INPUT";
pub const OUTPUT_ENV: &str = "AGENTSI_PILL_OUTPUT";
/// The sections that the pill reads from the core.
pub const SECTIONS: [&str; 4] = ["pill", "keys", "voices", "lexicon"];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Config {
    /// An id, a name or a part of a name. `None` means the default device.
    pub input: Option<String>,
    pub output: Option<String>,
}

/// The devices in use. The link changes them when the settings change, and the next recording
/// or speech opens the new device.
pub type Devices = Arc<Mutex<Config>>;

impl Config {
    pub fn of(values: &Values) -> Config {
        let text = |key| {
            settings::read(values, key)?
                .as_str()
                .filter(|v| !v.is_empty())
                .map(String::from)
        };
        Config {
            input: text("pill.input"),
            output: text("pill.output"),
        }
    }

    /// Takes each field that `over` sets.
    pub fn over(self, over: Config) -> Config {
        Config {
            input: over.input.or(self.input),
            output: over.output.or(self.output),
        }
    }

    pub fn from_env() -> Config {
        let get = |name| std::env::var(name).ok().filter(|v| !v.is_empty());
        Config {
            input: get(INPUT_ENV),
            output: get(OUTPUT_ENV),
        }
    }
}

/// Whether the dictation key works as a toggle. The window writes that setting with the bind of
/// the desktop, and the bind of the toggle form runs `dictate toggle`. Any other value is hold
/// dictation.
pub fn dictation_toggle(values: &Values) -> bool {
    settings::read(values, "keys.dictation.mode").is_some_and(|m| m == "toggle")
}

#[cfg(test)]
mod tests {
    use super::*;
    use agentsi_proto::settings_toml::values;

    #[test]
    fn the_settings_name_toggle_dictation() {
        let toggle = |text: &str| dictation_toggle(&values("keys", text).unwrap());
        assert!(toggle(
            "[dictation]\nkey = \"SUPER + F10\"\nmode = \"toggle\"\n"
        ));
        assert!(!toggle("[dictation]\nmode = \"hold\"\n"));
        assert!(!toggle("[dictation]\nkey = \"F10\"\n"));
        assert!(!toggle("[app]\nmode = \"toggle\"\n"));
        assert!(!toggle(""));
    }

    #[test]
    fn the_settings_give_the_devices_and_a_later_source_wins_only_where_it_is_set() {
        let stored = Config::of(&values("pill", "input = \"USB\"\noutput = \"alsa:x\"\n").unwrap());
        assert_eq!(stored.input.as_deref(), Some("USB"));
        let flags = Config {
            input: Some("z".into()),
            output: None,
        };
        assert_eq!(
            stored.over(flags),
            Config {
                input: Some("z".into()),
                output: Some("alsa:x".into()),
            }
        );
        // An old file can hold a value that is not text.
        assert_eq!(
            Config::of(&values("pill", "input = 3\n").unwrap()),
            Config::default()
        );
    }
}
