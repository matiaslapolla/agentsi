//! The play that runs: the Play button of the app, and the replies of Talk.
//!
//! The core owns the rules. One play runs at a time, a new one replaces it, and none runs during
//! a dictation. The pill renders and plays, and reports each state, which goes to the clients as
//! `voice.state`. Each play gets exactly one end.

use crate::state::{Core, lock};
use crate::voice_config::{self, VoiceConfig};
use agentsi_proto::RpcError;
use agentsi_proto::core_api::Topic;
use agentsi_proto::rpc::ErrorKind;
use agentsi_proto::speech_api::{
    Engine, FallbackReason, PlayState, ReportParams, SkipBy, SpeakPart, VoiceFallback,
    VoiceFallbackParams, VoiceSkip, VoiceSkipParams, VoiceSpeak, VoiceSpeakParams, VoiceState,
    VoiceStateParams, VoiceStop, VoiceStopParams,
};
use agentsi_voice::Lang;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

struct Live {
    parts: Vec<SpeakPart>,
    now: VoiceStateParams,
    /// The owner's language, when the voice speaks it.
    lang: Option<Lang>,
    /// ElevenLabs failed in this play, so the local voice speaks the rest.
    fell_back: bool,
}

#[derive(Default)]
pub struct Speech {
    /// More than one only for the replies of one terminal, which play one after the other.
    live: Mutex<Vec<Live>>,
    next: AtomicU64,
}

/// The language and the settings of the next play. It reads two files: call it off the event loop.
pub struct Voicing {
    pub config: VoiceConfig,
    /// `None` when the local voice does not speak the language of the owner.
    pub lang: Option<Lang>,
    /// The language in the owner's words.
    pub words: String,
}

impl Voicing {
    pub fn read() -> Voicing {
        let words = agentsi_store::paths::data_root(None)
            .ok()
            .and_then(|root| agentsi_agency::registry::Registry::load(&root).ok())
            .map_or_else(|| Lang::En.name().to_owned(), |r| r.owner.language);
        Voicing {
            config: voice_config::load_or_default(),
            lang: Lang::of_owner(&words),
            words,
        }
    }

    /// The language of the local voice, and of the words that name code and tables.
    pub fn spoken(&self) -> Lang {
        self.lang.unwrap_or_default()
    }

    pub fn note(&self) -> Option<String> {
        self.lang.is_none().then(|| {
            format!(
                "The local voice does not speak {}. It speaks {}.",
                self.words,
                self.spoken().name()
            )
        })
    }
}

fn busy(what: &str, hint: &str) -> RpcError {
    RpcError::new(ErrorKind::Busy, what, hint)
}

impl Speech {
    /// Starts a play of the app, and stops the one that runs.
    pub fn play(
        &self,
        core: &Core,
        parts: Vec<SpeakPart>,
        voicing: &Voicing,
    ) -> Result<String, RpcError> {
        let mut live = lock(&self.live);
        // Under the lock, so that `pill_gone` ends a play that starts as the pill goes.
        if !core.has_subscriber(Topic::Dictation) {
            return Err(RpcError::new(
                ErrorKind::Unavailable,
                "The voice is not running.",
                "Start agentsi-pill, which speaks and listens.",
            ));
        }
        // A dictation that starts now sets its flag first and then stops the live plays, so one
        // of the two sees the other.
        if core.dictating() {
            return Err(busy(
                "You are dictating. Nothing plays until the dictation ends.",
                "End the dictation, then play again.",
            ));
        }
        if crate::converse::target(core).is_some() {
            return Err(busy(
                "Talk is on, and it would hear the voice.",
                "End Talk, then play again.",
            ));
        }
        end_all(core, &mut live, |_| true);
        Ok(self.start(core, &mut live, parts, None, voicing))
    }

    /// Speaks the reply of the terminal that Talk is on. It plays after a reply that still plays.
    pub fn reply(&self, core: &Core, terminal: &str, sentences: Vec<String>, voicing: &Voicing) {
        let mut live = lock(&self.live);
        // Talk can have ended while the transcript was written.
        if crate::converse::target(core).as_deref() != Some(terminal) || core.dictating() {
            return;
        }
        end_all(core, &mut live, |l| {
            l.now.terminal.as_deref() != Some(terminal)
        });
        let parts = vec![SpeakPart {
            agent: agentsi_voice::VOICE.into(),
            sentences,
        }];
        self.start(core, &mut live, parts, Some(terminal.into()), voicing);
    }

    fn start(
        &self,
        core: &Core,
        live: &mut Vec<Live>,
        parts: Vec<SpeakPart>,
        terminal: Option<String>,
        voicing: &Voicing,
    ) -> String {
        let play = format!("p{}", self.next.fetch_add(1, Ordering::Relaxed) + 1);
        let engine = voicing.config.engine();
        let (part, first) = parts
            .iter()
            .enumerate()
            .find(|(_, p)| !p.sentences.is_empty())
            .expect("a play has a sentence");
        let now = VoiceStateParams {
            play: play.clone(),
            terminal: terminal.clone(),
            state: PlayState::Starting,
            part: part as u32,
            sentence: 0,
            agent: first.agent.clone(),
            text: first.sentences[0].clone(),
            engine,
            error: None,
        };
        let speak = VoiceSpeakParams {
            play: play.clone(),
            terminal,
            language: voicing.spoken().code().into(),
            speed: voicing.config.speed,
            engine,
            parts: parts.clone(),
        };
        core.publish::<VoiceState>(&now);
        live.push(Live {
            parts,
            now,
            lang: voicing.lang,
            fell_back: false,
        });
        core.publish::<VoiceSpeak>(&speak);
        play
    }

    /// Stops what plays, or only the play with the id `play`. The clients get the `stopped` at
    /// once, and a late report of the pill does nothing.
    pub fn stop(&self, core: &Core, play: Option<&str>) {
        let mut live = lock(&self.live);
        if play.is_none_or(|id| live.iter().any(|l| l.now.play == id)) {
            end_all(core, &mut live, |_| true);
        }
    }

    /// Stops the replies of a terminal: its owner wrote the next prompt.
    pub fn stop_terminal(&self, core: &Core, terminal: &str) {
        let mut live = lock(&self.live);
        let mut kept = Vec::new();
        for mut l in live.drain(..) {
            if l.now.terminal.as_deref() == Some(terminal) {
                l.now.state = PlayState::Stopped;
                core.publish::<VoiceState>(&l.now);
            } else {
                kept.push(l);
            }
        }
        *live = kept;
        core.publish::<VoiceStop>(&VoiceStopParams {
            play: None,
            terminal: Some(terminal.into()),
        });
    }

    pub fn skip(&self, core: &Core, by: SkipBy) {
        if !lock(&self.live).is_empty() {
            core.publish::<VoiceSkip>(&VoiceSkipParams { by });
        }
    }

    pub fn now(&self) -> Option<VoiceStateParams> {
        lock(&self.live).first().map(|l| l.now.clone())
    }

    /// A state from the pill.
    pub fn report(&self, core: &Core, r: ReportParams) {
        let mut live = lock(&self.live);
        let Some(i) = live.iter().position(|l| l.now.play == r.play) else {
            return;
        };
        let l = &mut live[i];
        l.now.state = r.state;
        if r.state == PlayState::Playing {
            let sentence = l.parts.get(r.part as usize).and_then(|p| {
                let text = p.sentences.get(r.sentence as usize)?;
                Some((p.agent.clone(), text.clone()))
            });
            let Some((agent, text)) = sentence else {
                return;
            };
            (l.now.part, l.now.sentence) = (r.part, r.sentence);
            (l.now.agent, l.now.text) = (agent, text);
            l.now.engine = r.engine;
        }
        l.now.error = r.error;
        core.publish::<VoiceState>(&l.now);
        if r.state.is_end() {
            live.remove(i);
        }
    }

    /// The pill is gone, so nothing plays any more.
    pub fn pill_gone(&self, core: &Core) {
        for mut l in lock(&self.live).drain(..) {
            l.now.state = PlayState::Failed;
            l.now.error = Some("The voice stopped running.".into());
            core.publish::<VoiceState>(&l.now);
        }
    }

    /// The agent, the text and the language of a sentence that ElevenLabs may speak. `None` when
    /// the play has ended or fell back.
    pub fn sentence(
        &self,
        play: &str,
        part: u32,
        sentence: u32,
    ) -> Option<(String, String, Option<Lang>)> {
        let live = lock(&self.live);
        let l = live.iter().find(|l| l.now.play == play && !l.fell_back)?;
        let p = l.parts.get(part as usize)?;
        let text = p.sentences.get(sentence as usize)?;
        Some((p.agent.clone(), text.clone(), l.lang))
    }

    /// ElevenLabs did not speak a sentence. The clients learn why, once for each play.
    pub fn fell_back(
        &self,
        core: &Core,
        (play, part, sentence): (&str, u32, u32),
        reason: FallbackReason,
        message: &str,
    ) {
        let mut live = lock(&self.live);
        let Some(l) = live.iter_mut().find(|l| l.now.play == play && !l.fell_back) else {
            return;
        };
        l.fell_back = true;
        l.now.engine = Engine::Local;
        core.publish::<VoiceFallback>(&VoiceFallbackParams {
            play: play.into(),
            part,
            sentence,
            reason,
            message: format!("{message} The local voice speaks."),
        });
    }
}

/// Ends the plays that `which` picks: the pill gets a stop, and the clients a state.
fn end_all(core: &Core, live: &mut Vec<Live>, which: impl Fn(&Live) -> bool) {
    let (ended, kept): (Vec<Live>, Vec<Live>) = live.drain(..).partition(|l| which(l));
    *live = kept;
    for mut l in ended {
        core.publish::<VoiceStop>(&VoiceStopParams {
            play: Some(l.now.play.clone()),
            terminal: None,
        });
        l.now.state = PlayState::Stopped;
        core.publish::<VoiceState>(&l.now);
    }
}
