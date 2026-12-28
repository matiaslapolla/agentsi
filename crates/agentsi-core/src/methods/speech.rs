//! `voice.play` and its controls, and the two methods of the pill that go with them.

use super::{Ctx, Router};
use crate::speech::Voicing;
use crate::voice_config::{self, VoiceConfig};
use agentsi_proto::RpcError;
use agentsi_proto::call_api::encode_pcm;
use agentsi_proto::core_api::{Empty, Topic};
use agentsi_proto::rpc::ErrorKind;
use agentsi_proto::speech_api::{
    Engine, Play, PlayParams, PlayResult, Report, ReportParams, SPEED_MAX, SPEED_MIN, Skip,
    SkipParams, SpeakPart, Speed, SpeedParams, SpeedResult, Status, StatusResult, Stop, StopParams,
    Synthesize, SynthesizeParams, SynthesizeResult, VoiceSettings, VoiceSettingsParams,
};

pub fn register(r: Router) -> Router {
    r.add(Play, play)
        .add(Stop, stop)
        .add(Skip, skip)
        .add(Speed, speed)
        .add(Status, status)
        .add(Report, report)
        .add(Synthesize, synthesize)
}

pub(super) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, RpcError> {
    crate::blocking::spawn(work)
        .await
        .map_err(|e| RpcError::internal(e.to_string()))
}

pub(super) fn unavailable(message: String) -> RpcError {
    RpcError::new(
        ErrorKind::Unavailable,
        message,
        "Fix or remove voice.toml in the config folder of AgentSI, then try again.",
    )
}

/// Tells the clients and the pill about new settings.
pub(super) fn changed(ctx: &Ctx, config: &VoiceConfig) {
    ctx.core.publish::<VoiceSettings>(&VoiceSettingsParams {
        speed: config.speed,
        engine: config.engine(),
    });
}

async fn play(ctx: Ctx, p: PlayParams) -> Result<PlayResult, RpcError> {
    let core = ctx.core.clone();
    blocking(move || {
        let voicing = Voicing::read();
        let parts: Vec<SpeakPart> = p
            .parts
            .into_iter()
            .map(|part| SpeakPart {
                agent: part.agent,
                sentences: agentsi_voice::speech(&part.text, voicing.spoken()),
            })
            .collect();
        let sentences: Vec<u32> = parts.iter().map(|p| p.sentences.len() as u32).collect();
        if sentences.iter().all(|n| *n == 0) {
            return Err(RpcError::new(
                ErrorKind::Invalid,
                "There is nothing to say in this message.",
                "Play a message with text.",
            ));
        }
        let play = core.speech.play(&core, parts, &voicing)?;
        Ok(PlayResult { play, sentences })
    })
    .await?
}

async fn stop(ctx: Ctx, p: StopParams) -> Result<Empty, RpcError> {
    ctx.core.speech.stop(&ctx.core, p.play.as_deref());
    Ok(Empty {})
}

async fn skip(ctx: Ctx, p: SkipParams) -> Result<Empty, RpcError> {
    ctx.core.speech.skip(&ctx.core, p.by);
    Ok(Empty {})
}

async fn speed(ctx: Ctx, p: SpeedParams) -> Result<SpeedResult, RpcError> {
    let Some(speed) = p.speed else {
        let config = blocking(voice_config::load_or_default).await?;
        return Ok(SpeedResult {
            speed: config.speed,
        });
    };
    if !(SPEED_MIN..=SPEED_MAX).contains(&speed) {
        return Err(RpcError::new(
            ErrorKind::Invalid,
            format!("The speed goes from {SPEED_MIN} to {SPEED_MAX}."),
            "Choose a speed in that range.",
        ));
    }
    let config = blocking(move || voice_config::update(|c| c.speed = speed))
        .await?
        .map_err(unavailable)?;
    changed(&ctx, &config);
    Ok(SpeedResult {
        speed: config.speed,
    })
}

async fn status(ctx: Ctx, _: Empty) -> Result<StatusResult, RpcError> {
    let core = ctx.core.clone();
    blocking(move || {
        let voicing = Voicing::read();
        StatusResult {
            pill: core.has_subscriber(Topic::Dictation),
            local_voice: core.models.is_downloaded(agentsi_voice::tts::MODEL_ID),
            espeak: agentsi_voice::tts::Espeak::find(voicing.spoken().espeak()).is_some(),
            language: voicing.spoken().code().into(),
            language_note: voicing.note(),
            engine: voicing.config.engine(),
            speed: voicing.config.speed,
            now: core.speech.now(),
        }
    })
    .await
}

async fn report(ctx: Ctx, p: ReportParams) -> Result<Empty, RpcError> {
    ctx.core.speech.report(&ctx.core, p);
    Ok(Empty {})
}

async fn synthesize(ctx: Ctx, p: SynthesizeParams) -> Result<SynthesizeResult, RpcError> {
    let core = ctx.core.clone();
    blocking(move || {
        let Some((agent, text, lang)) = core.speech.sentence(&p.play, p.part, p.sentence) else {
            return Err(RpcError::new(
                ErrorKind::Conflict,
                "The play has ended, or the local voice speaks it.",
                "Speak the sentence with the local voice if the play still runs.",
            ));
        };
        let config = voice_config::load_or_default();
        if config.engine() != Engine::Elevenlabs {
            return Err(RpcError::new(
                ErrorKind::Conflict,
                "ElevenLabs is off now.",
                "Speak the rest of the play with the local voice.",
            ));
        }
        match core
            .elevenlabs
            .speak(&config.elevenlabs, &agent, lang, &text)
        {
            Ok(samples) => Ok(SynthesizeResult {
                pcm: encode_pcm(&samples),
            }),
            Err(e) => {
                eprintln!("core: ElevenLabs: {} The local voice speaks.", e.message);
                let place = (p.play.as_str(), p.part, p.sentence);
                core.speech.fell_back(&core, place, e.reason, &e.message);
                Err(RpcError::new(
                    ErrorKind::Unavailable,
                    e.message,
                    "The local voice speaks this sentence.",
                ))
            }
        }
    })
    .await?
}
