//! The keep time of the voice models: the setting `pill.models.keep`.

use agentsi_proto::settings::{self, Values};
use agentsi_proto::voice_api::KeepTime;

/// The setting that holds the keep time.
pub const KEY: &str = "pill.models.keep";

/// The keep time of the settings. A missing or a bad value is the default.
pub fn keep_of(values: &Values) -> KeepTime {
    settings::read(values, KEY)
        .as_ref()
        .and_then(|v| v.as_str())
        .and_then(KeepTime::from_key)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use agentsi_proto::settings_toml::values;

    #[test]
    fn the_setting_gives_the_keep_time_and_a_bad_one_the_default() {
        for (text, want) in [
            (
                "input = \"USB\"\n\n[models]\nkeep = \"1h\"\n",
                KeepTime::OneHour,
            ),
            (
                "[models]\nkeep = \"start\"\nlater = true\n",
                KeepTime::Start,
            ),
            ("[models]\n", KeepTime::FiveMinutes),
            ("", KeepTime::FiveMinutes),
            ("[models]\nkeep = \"2m\"\n", KeepTime::FiveMinutes),
            ("[models]\nkeep = 5\n", KeepTime::FiveMinutes),
        ] {
            assert_eq!(keep_of(&values("pill", text).unwrap()), want, "{text}");
        }
    }
}
