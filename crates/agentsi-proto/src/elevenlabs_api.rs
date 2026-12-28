//! The settings of ElevenLabs, the second voice engine. It is off until the owner turns it on.
//!
//! The key goes one way: into the core, with `elevenlabs.key.set` or `elevenlabs.key.test`. No
//! answer, event or error of the core holds it.

use crate::core_api::Empty;
use crate::method::{Catalog, Method};
use crate::rpc::ErrorKind;
use crate::speech_api::FallbackReason;
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeMap;
use std::fmt;

pub fn register(c: &mut Catalog) {
    c.method::<Get>()
        .method::<Set>()
        .method::<KeySet>()
        .method::<KeyTest>()
        .method::<KeyRemove>()
        .method::<Voices>()
        .method::<Models>()
        .method::<Usage>();
}

/// What the settings screen says next to the switch.
pub const PRIVACY: &str = "With ElevenLabs on, the text of each message that you play, and of \
    each reply in Talk, leaves this machine and goes to elevenlabs.io.";

/// An API key. `Debug` hides it.
#[derive(Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(transparent)]
pub struct ApiKey(String);

impl ApiKey {
    /// The key without the white space of a paste. `None` when the text cannot be a key.
    pub fn new(text: &str) -> Option<ApiKey> {
        let text = text.trim();
        let fits = (8..=256).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_graphic());
        fits.then(|| ApiKey(text.to_owned()))
    }

    /// The key itself, for the header of a request and for the keyring.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ApiKey(hidden)")
    }
}

/// The key of `params`, or an error text that does not repeat the params. The errors of serde
/// quote a value of the wrong type, and that value can be the key.
fn key_in<'de, D: Deserializer<'de>>(d: D) -> Result<Option<ApiKey>, D::Error> {
    let bad = || serde::de::Error::custom("key must be the text of an API key");
    let params = serde_json::Value::deserialize(d).map_err(|_| bad())?;
    let params = params.as_object().ok_or_else(bad)?;
    match params.get("key") {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(serde_json::Value::String(text)) => ApiKey::new(text).map(Some).ok_or_else(bad),
        Some(_) => Err(bad()),
    }
}

/// Where the core keeps the key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum KeyPlace {
    /// The keyring of the system.
    Keyring,
    /// A file that only the owner can read (mode 0600), because the system has no keyring.
    File,
}

pub struct Get;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Settings {
    /// The switch. Off by default.
    pub enabled: bool,
    /// Always true: with the switch on, the text of a play leaves the machine.
    pub text_leaves_machine: bool,
    /// The sentence that tells the owner so. A screen shows it next to the switch.
    pub privacy: String,
    /// Where the key is, or null when there is none. The key itself is never in an answer.
    pub key: Option<KeyPlace>,
    /// The id of the model, for example `eleven_flash_v2_5`.
    pub model: String,
    /// The voice of an agent with no voice of its own. Null until the first voice is chosen.
    pub default_voice: Option<String>,
    /// The voice id of each agent that has its own.
    pub agents: BTreeMap<String, String>,
}

impl Method for Get {
    const NAME: &'static str = "elevenlabs.get";
    const DESCRIPTION: &'static str = "The settings of ElevenLabs. It opens no keyring and makes \
        no request. It never gives the key.";
    const ERRORS: &'static [ErrorKind] = &[ErrorKind::Unavailable];
    type Params = Empty;
    type Result = Settings;
}

pub struct Set;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SetParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_voice: Option<String>,
    /// The voice id for each agent to change. Null gives an agent the default voice again.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub agents: BTreeMap<String, Option<String>>,
}

impl Method for Set {
    const NAME: &'static str = "elevenlabs.set";
    const DESCRIPTION: &'static str = "Changes the settings that the params name, and gives all of \
        them. The switch needs a key. With no default voice, the switch takes the first voice of \
        the account, which needs the network. With the switch on, the text of each play leaves the \
        machine.";
    const ERRORS: &'static [ErrorKind] = &[
        ErrorKind::Invalid,
        ErrorKind::NotFound,
        ErrorKind::Unavailable,
    ];
    type Params = SetParams;
    type Result = Settings;
}

pub struct KeySet;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct KeySetParams {
    pub key: ApiKey,
}

impl<'de> Deserialize<'de> for KeySetParams {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        key_in(d)?
            .map(|key| KeySetParams { key })
            .ok_or_else(|| serde::de::Error::custom("key is missing"))
    }
}

impl Method for KeySet {
    const NAME: &'static str = "elevenlabs.key.set";
    const DESCRIPTION: &'static str = "Stores the API key, in place of the one before. It goes \
        into the keyring of the system, which can ask the owner to unlock it, or into a file with \
        mode 0600 when the system has no keyring. It makes no request: elevenlabs.key.test does.";
    const ERRORS: &'static [ErrorKind] = &[ErrorKind::Unavailable];
    type Params = KeySetParams;
    type Result = Settings;
}

pub struct KeyTest;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, JsonSchema)]
pub struct KeyTestParams {
    /// A key to test before it is stored. Omit it to test the stored key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<ApiKey>,
}

impl<'de> Deserialize<'de> for KeyTestParams {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        key_in(d).map(|key| KeyTestParams { key })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct KeyTestResult {
    /// ElevenLabs accepts the key.
    pub ok: bool,
    /// Why the key does not work, or what it cannot do.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<FallbackReason>,
    /// The result, in a sentence for the owner.
    pub message: String,
}

impl Method for KeyTest {
    const NAME: &'static str = "elevenlabs.key.test";
    const DESCRIPTION: &'static str = "Asks ElevenLabs whether it accepts a key. It speaks \
        nothing and spends no credits.";
    const ERRORS: &'static [ErrorKind] = &[ErrorKind::NotFound, ErrorKind::Unavailable];
    type Params = KeyTestParams;
    type Result = KeyTestResult;
}

pub struct KeyRemove;

impl Method for KeyRemove {
    const NAME: &'static str = "elevenlabs.key.remove";
    const DESCRIPTION: &'static str = "Deletes the stored key and turns ElevenLabs off. The \
        chosen voices and the model stay.";
    const ERRORS: &'static [ErrorKind] = &[ErrorKind::Unavailable];
    type Params = Empty;
    type Result = Settings;
}

pub struct Voices;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Voice {
    pub id: String,
    pub name: String,
    /// `premade`, `cloned`, `generated`, `professional` or another kind.
    pub category: String,
    /// What ElevenLabs says of the voice, for example `female, young, american`.
    pub labels: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct VoicesResult {
    pub voices: Vec<Voice>,
}

impl Method for Voices {
    const NAME: &'static str = "elevenlabs.voices";
    const DESCRIPTION: &'static str = "The voices of the ElevenLabs account, by name.";
    const ERRORS: &'static [ErrorKind] = &[ErrorKind::NotFound, ErrorKind::Unavailable];
    type Params = Empty;
    type Result = VoicesResult;
}

pub struct Models;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Model {
    pub id: String,
    pub name: String,
    pub description: String,
    /// The model speaks the language of the owner.
    pub speaks_language: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ModelsResult {
    pub models: Vec<Model>,
}

impl Method for Models {
    const NAME: &'static str = "elevenlabs.models";
    const DESCRIPTION: &'static str = "The models of ElevenLabs that turn text into speech.";
    const ERRORS: &'static [ErrorKind] = &[ErrorKind::NotFound, ErrorKind::Unavailable];
    type Params = Empty;
    type Result = ModelsResult;
}

pub struct Usage;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct UsageResult {
    /// The characters of the billing month so far, for the whole account and not only AgentSI.
    pub used: u64,
    pub limit: u64,
    /// When the count starts again, in seconds since the Unix epoch.
    pub resets_at: Option<i64>,
    /// The plan, for example `free` or `creator`.
    pub plan: String,
}

impl Method for Usage {
    const NAME: &'static str = "elevenlabs.usage";
    const DESCRIPTION: &'static str = "The characters that the account used this billing month, \
        and its limit. A key with no user read permission gives unavailable.";
    const ERRORS: &'static [ErrorKind] = &[ErrorKind::NotFound, ErrorKind::Unavailable];
    type Params = Empty;
    type Result = UsageResult;
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const KEY: &str = "sk_0123456789abcdef";

    #[test]
    fn a_key_loses_the_white_space_of_a_paste_and_debug_hides_it() {
        let p: KeySetParams = serde_json::from_value(json!({"key": format!(" {KEY}\n")})).unwrap();
        assert_eq!(p.key.expose(), KEY);
        assert!(!format!("{p:?}").contains("0123"));
    }

    #[test]
    fn no_error_of_the_params_repeats_the_key() {
        for bad in [
            json!(KEY),
            json!([KEY]),
            json!({"key": [KEY]}),
            json!({"key": {"value": KEY}}),
            json!({"key": format!("{KEY} {KEY}")}),
            json!({"key": KEY.repeat(40)}),
            json!({"token": KEY}),
        ] {
            let e = serde_json::from_value::<KeySetParams>(bad.clone()).unwrap_err();
            assert!(!e.to_string().contains("0123"), "{bad}: {e}");
        }
        for bad in [json!(KEY), json!({"key": [KEY]})] {
            let e = serde_json::from_value::<KeyTestParams>(bad.clone()).unwrap_err();
            assert!(!e.to_string().contains("0123"), "{bad}: {e}");
        }
        assert_eq!(
            serde_json::from_value::<KeyTestParams>(json!({})).unwrap(),
            KeyTestParams::default()
        );
    }
}
