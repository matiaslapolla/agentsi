//! ElevenLabs, the second voice engine: the key, the requests, and the settings between them.
//! It is off until the owner turns it on. All of it blocks: call it off the event loop.

pub mod client;
pub mod keys;

use crate::state::{Core, lock};
use crate::voice_config::{self, ElevenLabsConfig};
use agentsi_proto::elevenlabs_api::{ApiKey, KeyPlace};
use agentsi_proto::speech_api::FallbackReason;
use agentsi_voice::Lang;
use client::{Client, Failure};
use keys::{KeyError, Keys};
use std::sync::Mutex;

pub struct ElevenLabs {
    pub client: Client,
    keys: Keys,
    /// The key after its first read, so a play does not open the keyring for each sentence.
    cached: Mutex<Option<ApiKey>>,
}

impl ElevenLabs {
    pub fn new(client: Client, keys: Keys) -> ElevenLabs {
        ElevenLabs {
            client,
            keys,
            cached: Mutex::default(),
        }
    }

    pub fn standard() -> ElevenLabs {
        ElevenLabs::new(Client::standard(), Keys::standard())
    }

    /// The stored key. `ask`: a locked keyring may ask the owner for its password.
    pub fn key(&self, config: &ElevenLabsConfig, ask: bool) -> Result<ApiKey, KeyError> {
        if let Some(key) = &*lock(&self.cached) {
            return Ok(key.clone());
        }
        let place = config.key.ok_or(KeyError::Missing)?;
        let key = self.keys.read(place, ask)?;
        *lock(&self.cached) = Some(key.clone());
        Ok(key)
    }

    pub fn store_key(&self, core: &Core, key: ApiKey) -> Result<(), KeyError> {
        let before = voice_config::load(core)
            .map_err(KeyError::Failed)?
            .elevenlabs
            .key;
        if before == Some(KeyPlace::Keyring)
            && self.keys.read(KeyPlace::Keyring, false) == Err(KeyError::NoKeyring)
        {
            // A file now would leave the old key in a keyring that nobody looks at again.
            return Err(KeyError::Failed(
                "the keyring that holds the old key is not there. Remove the key first".into(),
            ));
        }
        let place = self.keys.store(&key)?;
        voice_config::update(core, |c| c.elevenlabs.key = Some(place)).map_err(KeyError::Failed)?;
        *lock(&self.cached) = Some(key);
        Ok(())
    }

    /// Deletes the key and turns the switch off. When the keyring does not give the key up, the
    /// switch is off anyway, and the error says that the key is still there.
    pub fn remove_key(&self, core: &Core) -> Result<(), KeyError> {
        *lock(&self.cached) = None;
        let config = voice_config::update(core, |c| c.elevenlabs.enabled = false)
            .map_err(KeyError::Failed)?;
        if let Some(place) = config.elevenlabs.key {
            let removed = self.keys.remove(place);
            if matches!(removed, Ok(()) | Err(KeyError::NoKeyring)) {
                voice_config::update(core, |c| c.elevenlabs.key = None)
                    .map_err(KeyError::Failed)?;
            }
            if removed == Err(KeyError::NoKeyring) {
                return Err(KeyError::Failed(
                    "AgentSI does not use the key any more, but the keyring is not there, so it \
                     can still hold the key"
                        .into(),
                ));
            }
            removed?;
        }
        Ok(())
    }

    /// One sentence with the voice of `agent`, as samples at 24 kHz.
    pub fn speak(
        &self,
        config: &ElevenLabsConfig,
        agent: &str,
        lang: Option<Lang>,
        text: &str,
    ) -> Result<Vec<i16>, Failure> {
        let key = self.key(config, false).map_err(|e| match e {
            KeyError::Locked => Failure::new(FallbackReason::KeyringLocked),
            KeyError::Missing | KeyError::NoKeyring => Failure {
                reason: FallbackReason::BadKey,
                message: "The ElevenLabs key is not there any more.".into(),
            },
            KeyError::Failed(e) => {
                eprintln!("core: the ElevenLabs key: {e}");
                Failure {
                    reason: FallbackReason::KeyringLocked,
                    message: "The ElevenLabs key cannot be read.".into(),
                }
            }
        })?;
        let voice = config
            .voice_of(agent)
            .ok_or_else(|| Failure::new(FallbackReason::BadVoice))?;
        let spoken = self.client.speak(&key, voice, &config.model, lang, text);
        if spoken
            .as_ref()
            .is_err_and(|e| e.reason == FallbackReason::BadKey)
        {
            // The owner can have changed the key in the keyring.
            *lock(&self.cached) = None;
        }
        spoken
    }
}
