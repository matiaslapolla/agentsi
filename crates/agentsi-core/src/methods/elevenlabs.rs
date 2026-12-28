//! `elevenlabs.*`: the settings of the second voice engine. No answer and no error holds the key.

use super::speech::{blocking, unavailable};
use super::{Ctx, Router};
use crate::elevenlabs::client::Failure;
use crate::elevenlabs::keys::KeyError;
use crate::speech::Voicing;
use crate::state::Core;
use crate::voice_config::{self, VoiceConfig};
use agentsi_proto::RpcError;
use agentsi_proto::core_api::Empty;
use agentsi_proto::elevenlabs_api::{
    ApiKey, Get, KeyRemove, KeySet, KeySetParams, KeyTest, KeyTestParams, KeyTestResult, Models,
    ModelsResult, PRIVACY, Set, SetParams, Settings, Usage, UsageResult, Voices, VoicesResult,
};
use agentsi_proto::rpc::ErrorKind;
use agentsi_proto::speech_api::FallbackReason;

pub fn register(r: Router) -> Router {
    r.add(Get, get)
        .add(Set, set)
        .add(KeySet, key_set)
        .add(KeyTest, key_test)
        .add(KeyRemove, key_remove)
        .add(Voices, voices)
        .add(Models, models)
        .add(Usage, usage)
}

fn settings(config: &VoiceConfig) -> Settings {
    let c = &config.elevenlabs;
    Settings {
        enabled: c.enabled,
        text_leaves_machine: true,
        privacy: PRIVACY.into(),
        key: c.key,
        model: c.model.clone(),
        default_voice: c.default_voice.clone(),
        agents: c.agents.clone(),
    }
}

fn key_error(e: KeyError) -> RpcError {
    let (kind, message, hint) = match e {
        KeyError::Missing | KeyError::NoKeyring => (
            ErrorKind::NotFound,
            "There is no ElevenLabs key.".to_owned(),
            "Add your key first.",
        ),
        KeyError::Locked => (
            ErrorKind::Unavailable,
            "The keyring is locked.".into(),
            "Unlock the keyring of your system, then try again.",
        ),
        KeyError::Failed(e) => (
            ErrorKind::Unavailable,
            format!("The keyring or the key file has a problem: {e}."),
            "Check the keyring of your system, then try again.",
        ),
    };
    RpcError::new(kind, message, hint)
}

fn failure(e: Failure) -> RpcError {
    let hint = match e.reason {
        FallbackReason::BadKey => "Replace the key.",
        FallbackReason::NotAllowed => {
            "Allow Text to Speech, Voices, Models and User in the settings of the key at ElevenLabs."
        }
        _ => "Try again later.",
    };
    RpcError::new(ErrorKind::Unavailable, e.message, hint)
}

/// The key for a request that the owner asked for, so a locked keyring may ask for its password.
fn stored_key(core: &Core) -> Result<ApiKey, RpcError> {
    let config = voice_config::load(core).map_err(unavailable)?;
    core.elevenlabs
        .key(&config.elevenlabs, true)
        .map_err(key_error)
}

async fn get(ctx: Ctx, _: Empty) -> Result<Settings, RpcError> {
    let config = blocking(move || voice_config::load(&ctx.core))
        .await?
        .map_err(unavailable)?;
    Ok(settings(&config))
}

/// The ids go into the path and the body of a request.
fn check_id(what: &str, id: &str) -> Result<(), RpcError> {
    let fits = (1..=128).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'));
    if fits {
        return Ok(());
    }
    Err(RpcError::new(
        ErrorKind::Invalid,
        format!("This is not the id of a {what}."),
        "Choose one from the list.",
    ))
}

async fn set(ctx: Ctx, p: SetParams) -> Result<Settings, RpcError> {
    if let Some(model) = &p.model {
        check_id("model", model)?;
    }
    for voice in p.default_voice.iter().chain(p.agents.values().flatten()) {
        check_id("voice", voice)?;
    }
    let core = ctx.core.clone();
    let config = blocking(move || {
        let now = voice_config::load(&core).map_err(unavailable)?.elevenlabs;
        let mut first = None;
        if p.enabled == Some(true) {
            if now.key.is_none() {
                return Err(key_error(KeyError::Missing));
            }
            if now.default_voice.is_none() && p.default_voice.is_none() {
                let key = stored_key(&core)?;
                let voices = core.elevenlabs.client.voices(&key).map_err(failure)?;
                let voice = voices.into_iter().next().ok_or_else(|| {
                    RpcError::new(
                        ErrorKind::Unavailable,
                        "The ElevenLabs account has no voice.",
                        "Add a voice at ElevenLabs, then turn it on again.",
                    )
                })?;
                first = Some(voice.id);
            }
        }
        voice_config::update(&core, |c| {
            let c = &mut c.elevenlabs;
            if let Some(model) = p.model {
                c.model = model;
            }
            if let Some(voice) = p.default_voice.or(first) {
                c.default_voice = Some(voice);
            }
            for (agent, voice) in p.agents {
                match voice {
                    Some(voice) => c.agents.insert(agent, voice),
                    None => c.agents.remove(&agent),
                };
            }
            if let Some(on) = p.enabled {
                // The key can have gone while the voices were read.
                c.enabled = on && c.key.is_some();
            }
        })
        .map_err(unavailable)
    })
    .await??;
    Ok(settings(&config))
}

/// The settings after a change of the key.
async fn after_key(ctx: &Ctx) -> Result<Settings, RpcError> {
    let core = ctx.core.clone();
    let config = blocking(move || voice_config::load(&core))
        .await?
        .map_err(unavailable)?;
    Ok(settings(&config))
}

async fn key_set(ctx: Ctx, p: KeySetParams) -> Result<Settings, RpcError> {
    let core = ctx.core.clone();
    blocking(move || core.elevenlabs.store_key(&core, p.key))
        .await?
        .map_err(key_error)?;
    after_key(&ctx).await
}

async fn key_remove(ctx: Ctx, _: Empty) -> Result<Settings, RpcError> {
    let core = ctx.core.clone();
    let removed = blocking(move || core.elevenlabs.remove_key(&core)).await?;
    let settings = after_key(&ctx).await?;
    removed.map_err(key_error)?;
    Ok(settings)
}

async fn key_test(ctx: Ctx, p: KeyTestParams) -> Result<KeyTestResult, RpcError> {
    let core = ctx.core.clone();
    blocking(move || {
        let key = match p.key {
            Some(key) => key,
            None => stored_key(&core)?,
        };
        Ok(match core.elevenlabs.client.usage(&key) {
            Ok(usage) => KeyTestResult {
                ok: true,
                reason: None,
                message: format!("The key works. The plan is {}.", usage.plan),
            },
            // ElevenLabs knows the key, and refuses only this question.
            Err(e) if e.reason == FallbackReason::NotAllowed => KeyTestResult {
                ok: true,
                reason: Some(e.reason),
                message: "The key works, with limits. AgentSI needs its access to Text to \
                          Speech, Voices, Models and User."
                    .into(),
            },
            Err(e) => KeyTestResult {
                ok: false,
                reason: Some(e.reason),
                message: e.message,
            },
        })
    })
    .await?
}

async fn voices(ctx: Ctx, _: Empty) -> Result<VoicesResult, RpcError> {
    let core = ctx.core.clone();
    blocking(move || {
        let key = stored_key(&core)?;
        let voices = core.elevenlabs.client.voices(&key).map_err(failure)?;
        Ok(VoicesResult { voices })
    })
    .await?
}

async fn models(ctx: Ctx, _: Empty) -> Result<ModelsResult, RpcError> {
    let core = ctx.core.clone();
    blocking(move || {
        let key = stored_key(&core)?;
        let lang = Voicing::read(&core).lang;
        let models = core.elevenlabs.client.models(&key, lang).map_err(failure)?;
        Ok(ModelsResult { models })
    })
    .await?
}

async fn usage(ctx: Ctx, _: Empty) -> Result<UsageResult, RpcError> {
    let core = ctx.core.clone();
    blocking(move || {
        let key = stored_key(&core)?;
        core.elevenlabs.client.usage(&key).map_err(failure)
    })
    .await?
}
