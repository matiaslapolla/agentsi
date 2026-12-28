//! The settings in the core: one way to read them, and one way to write and announce them.

use crate::state::{Core, NO_DATA_HINT};
use agentsi_agency::registry::Registry;
use agentsi_proto::RpcError;
use agentsi_proto::events::{DataChanged, DataChangedParams, VoiceModels, VoiceModelsParams};
use agentsi_proto::rpc::ErrorKind;
use agentsi_proto::settings::{self, Values};
use agentsi_proto::settings_api::{SettingsChanged, SettingsKeys};
use agentsi_proto::speech_api::{VoiceSettings, VoiceSettingsParams};
use agentsi_store::settings as rows;
use agentsi_voice::keep::keep_of;
use agentsi_voice::voices::builtin_values;
use serde_json::Value;

pub fn unavailable(message: String) -> RpcError {
    RpcError::new(ErrorKind::Unavailable, message, NO_DATA_HINT)
}

/// The stored settings. It blocks.
pub fn all(core: &Core) -> Result<Values, RpcError> {
    match core.store().map_err(|e| unavailable(e.to_string()))? {
        Some(store) => store
            .read(rows::all)
            .map_err(|e| RpcError::internal(e.to_string())),
        None => Ok(Values::new()),
    }
}

/// Checks and stores the changes, all of them or none, and tells the clients. `None` as a value
/// goes back to the default. It blocks.
pub fn set(core: &Core, changes: Vec<(String, Option<Value>)>) -> Result<Vec<String>, RpcError> {
    let store = core
        .store_or_create()
        .map_err(|e| unavailable(e.to_string()))?;
    let keys = store
        .try_write(move |tx| {
            let mut keys: Vec<String> = Vec::new();
            for (key, value) in changes {
                let mut failed = None;
                // A part of a voice setting changes the voices of the build.
                let old = |stored: &str| match rows::get(tx, stored) {
                    Ok(v) => v.or_else(|| builtin_values().get(stored).cloned()),
                    Err(e) => {
                        failed = Some(RpcError::internal(e.to_string()));
                        None
                    }
                };
                let changed = settings::change(&key, value, old);
                if let Some(e) = failed {
                    return Err(e);
                }
                let (stored, value) = changed.map_err(|e| {
                    RpcError::new(
                        ErrorKind::Invalid,
                        e,
                        "settings.list gives each setting and its value.",
                    )
                })?;
                let new = rows::put(tx, stored, value.as_ref())
                    .map_err(|e| RpcError::internal(e.to_string()))?;
                if new && !keys.iter().any(|k| k == stored) {
                    keys.push(stored.to_string());
                }
            }
            Ok(keys)
        })
        .map_err(|e| RpcError::internal(e.to_string()))??;
    announce(core, &keys);
    Ok(keys)
}

/// Sends the events of changed keys. The keep time, the voice and the git config have an
/// event of their own too, for the clients that follow only those.
pub fn announce(core: &Core, keys: &[String]) {
    if keys.is_empty() {
        return;
    }
    core.publish::<SettingsChanged>(&SettingsKeys {
        keys: keys.to_vec(),
    });
    if keys.iter().any(|k| k == "pill.models")
        && let Ok(values) = all(core)
    {
        core.publish::<VoiceModels>(&VoiceModelsParams {
            keep: keep_of(&values),
        });
    }
    if keys.iter().any(|k| k.starts_with("voice.")) {
        let config = crate::voice_config::load_or_default(core);
        core.publish::<VoiceSettings>(&VoiceSettingsParams {
            speed: config.speed,
            engine: config.engine(),
        });
    }
    if keys.iter().any(|k| k.starts_with("git.")) {
        let products = core.registry().map(|r: Registry| r.products);
        for p in products.unwrap_or_default() {
            core.publish::<DataChanged>(&DataChangedParams {
                product: p.id,
                kind: "git".into(),
            });
        }
    }
}
