//! `<config>/agentsi/voice.toml`: the speed of the speech and the settings of ElevenLabs.
//!
//! The file says where the ElevenLabs key is, and never holds it.

use agentsi_proto::elevenlabs_api::KeyPlace;
use agentsi_proto::speech_api::{Engine, SPEED_MAX, SPEED_MIN};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// It speaks Spanish and English, takes a language code, and answers fast.
pub const DEFAULT_MODEL: &str = "eleven_flash_v2_5";
const HEAD: &str = "# AgentSI writes this file. The settings screen changes it.\n";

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

/// `<config>/agentsi/<name>`.
pub fn config_file(name: &str) -> Result<PathBuf, String> {
    agentsi_voice::vocabulary::path()
        .map(|p| p.with_file_name(name))
        .ok_or_else(|| "no config folder: HOME is not set".into())
}

fn path() -> Result<PathBuf, String> {
    config_file("voice.toml")
}

fn read(path: &Path) -> Result<VoiceConfig, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(VoiceConfig::default()),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let mut config: VoiceConfig = toml::from_str(&text)
        .map_err(|e| format!("{} does not parse: {}", path.display(), e.message()))?;
    if !config.speed.is_finite() {
        config.speed = 1.0;
    }
    config.speed = config.speed.clamp(SPEED_MIN, SPEED_MAX);
    Ok(config)
}

pub fn load() -> Result<VoiceConfig, String> {
    read(&path()?)
}

/// The settings, or the defaults when the file does not read: a broken file must not make the
/// voice silent, and the defaults send no text to the network.
pub fn load_or_default() -> VoiceConfig {
    load().unwrap_or_else(|e| {
        eprintln!("core: the voice uses its default settings: {e}");
        VoiceConfig::default()
    })
}

/// Changes the settings, one change at a time, and gives them.
pub fn update(change: impl FnOnce(&mut VoiceConfig)) -> Result<VoiceConfig, String> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let path = path()?;
    let mut config = read(&path)?;
    change(&mut config);
    let text = toml::to_string(&config).map_err(|e| e.to_string())?;
    crate::pill_config::write(&path, &format!("{HEAD}{text}"), None)?;
    Ok(config)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_settings_survive_the_file_and_a_missing_file_is_off() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("voice.toml");
        assert_eq!(read(&path).unwrap(), VoiceConfig::default());
        assert_eq!(VoiceConfig::default().engine(), Engine::Local);
        let mut config = VoiceConfig {
            speed: 1.25,
            ..VoiceConfig::default()
        };
        config.elevenlabs.enabled = true;
        config.elevenlabs.key = Some(KeyPlace::Keyring);
        config.elevenlabs.default_voice = Some("v0".into());
        config.elevenlabs.agents.insert("dev".into(), "v1".into());
        std::fs::write(&path, toml::to_string(&config).unwrap()).unwrap();
        assert_eq!(read(&path).unwrap(), config);
        assert_eq!(config.engine(), Engine::Elevenlabs);
        assert_eq!(config.elevenlabs.voice_of("dev.backend"), Some("v1"));
        assert_eq!(config.elevenlabs.voice_of("pm"), Some("v0"));
        std::fs::write(&path, "speed = 9.0\n").unwrap();
        assert_eq!(read(&path).unwrap().speed, SPEED_MAX);
        std::fs::write(&path, "speed = nan\n").unwrap();
        assert_eq!(read(&path).unwrap().speed, 1.0);
        std::fs::write(&path, "speed = \"x").unwrap();
        assert!(read(&path).is_err());
    }

    #[test]
    fn a_switch_with_no_key_uses_the_local_voice() {
        let mut config = VoiceConfig::default();
        config.elevenlabs.enabled = true;
        assert_eq!(config.engine(), Engine::Local);
    }
}
