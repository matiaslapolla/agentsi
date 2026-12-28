//! The settings `voice.*`: the speed of the speech and ElevenLabs.
//!
//! They say where the ElevenLabs key is, and never hold it.

use crate::state::Core;
use agentsi_proto::elevenlabs_api::KeyPlace;
use agentsi_proto::settings::{self, Values};
use agentsi_proto::speech_api::{Engine, SPEED_MAX, SPEED_MIN};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Mutex;

/// It speaks Spanish and English, takes a language code, and answers fast.
pub const DEFAULT_MODEL: &str = "eleven_flash_v2_5";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VoiceConfig {
    pub speed: f32,
    pub elevenlabs: ElevenLabsConfig,
}

impl Default for VoiceConfig {
    fn default() -> VoiceConfig {
        VoiceConfig {
            speed: 1.0,
            elevenlabs: ElevenLabsConfig::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ElevenLabsConfig {
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<KeyPlace>,
    pub model: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_voice: Option<String>,
    pub agents: BTreeMap<String, String>,
}

impl Default for ElevenLabsConfig {
    fn default() -> ElevenLabsConfig {
        ElevenLabsConfig {
            enabled: false,
            key: None,
            model: DEFAULT_MODEL.into(),
            default_voice: None,
            agents: BTreeMap::new(),
        }
    }
}

impl ElevenLabsConfig {
    /// The voice of `agent`, then of the part before a `.`, then the default.
    pub fn voice_of(&self, agent: &str) -> Option<&str> {
        let base = agent.split('.').next().unwrap_or(agent);
        self.agents
            .get(agent)
            .or_else(|| self.agents.get(base))
            .or(self.default_voice.as_ref())
            .map(String::as_str)
    }
}

impl VoiceConfig {
    pub fn engine(&self) -> Engine {
        if self.elevenlabs.enabled && self.elevenlabs.key.is_some() {
            Engine::Elevenlabs
        } else {
            Engine::Local
        }
    }
}

const SPEED: &str = "voice.speed";
const ELEVENLABS: &str = "voice.elevenlabs";

/// The settings in `values`. A value that does not read gives its default: it must not make the
/// voice silent, and the defaults send no text to the network.
fn of(values: &Values) -> VoiceConfig {
    let mut config = VoiceConfig::default();
    if let Some(speed) = settings::read(values, SPEED).and_then(|v| v.as_f64()) {
        config.speed = (speed as f32).clamp(SPEED_MIN, SPEED_MAX);
    }
    if let Some(v) = values.get(ELEVENLABS) {
        config.elevenlabs = serde_json::from_value(v.clone()).unwrap_or_else(|e| {
            eprintln!("core: ElevenLabs is off, because its settings do not read: {e}");
            ElevenLabsConfig::default()
        });
    }
    config
}

/// The settings. It blocks.
pub fn load(core: &Core) -> Result<VoiceConfig, String> {
    crate::settings::all(core)
        .map(|v| of(&v))
        .map_err(|e| e.message)
}

pub fn load_or_default(core: &Core) -> VoiceConfig {
    load(core).unwrap_or_else(|e| {
        eprintln!("core: the voice uses its default settings: {e}");
        VoiceConfig::default()
    })
}

/// Changes the settings, one change at a time, and gives them. It tells the clients.
pub fn update(core: &Core, change: impl FnOnce(&mut VoiceConfig)) -> Result<VoiceConfig, String> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let before = load(core)?;
    let mut next = before.clone();
    change(&mut next);
    let mut changes = Vec::new();
    if next.speed != before.speed {
        // The setting has two decimals, and an f32 has more of its own.
        let speed = (f64::from(next.speed) * 100.).round() / 100.;
        changes.push((SPEED.into(), Some(speed.into())));
    }
    if next.elevenlabs != before.elevenlabs {
        let v = serde_json::to_value(&next.elevenlabs).map_err(|e| e.to_string())?;
        changes.push((ELEVENLABS.into(), Some(v)));
    }
    crate::settings::set(core, changes).map_err(|e| e.message)?;
    load(core)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_settings_read_back_and_a_missing_or_broken_one_is_off() {
        assert_eq!(of(&Values::new()), VoiceConfig::default());
        assert_eq!(VoiceConfig::default().engine(), Engine::Local);
        let mut config = VoiceConfig {
            speed: 1.25,
            ..VoiceConfig::default()
        };
        config.elevenlabs.enabled = true;
        config.elevenlabs.key = Some(KeyPlace::Keyring);
        config.elevenlabs.default_voice = Some("v0".into());
        config.elevenlabs.agents.insert("dev".into(), "v1".into());
        let mut values = Values::new();
        values.insert(SPEED.into(), 1.25.into());
        values.insert(
            ELEVENLABS.into(),
            serde_json::to_value(&config.elevenlabs).unwrap(),
        );
        assert_eq!(of(&values), config);
        assert_eq!(config.engine(), Engine::Elevenlabs);
        assert_eq!(config.elevenlabs.voice_of("dev.backend"), Some("v1"));
        assert_eq!(config.elevenlabs.voice_of("pm"), Some("v0"));
        values.insert(SPEED.into(), 9.0.into());
        assert_eq!(of(&values).speed, SPEED_MAX);
        values.insert(SPEED.into(), "x".into());
        values.insert(ELEVENLABS.into(), serde_json::json!({"enabled": 3}));
        assert_eq!(of(&values), VoiceConfig::default());
    }

    #[test]
    fn a_switch_with_no_key_uses_the_local_voice() {
        let mut config = VoiceConfig::default();
        config.elevenlabs.enabled = true;
        assert_eq!(config.engine(), Engine::Local);
    }
}
