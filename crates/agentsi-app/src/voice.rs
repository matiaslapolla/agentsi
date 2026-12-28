//! The voice of the app: one thing plays at a time, for all the conversations. The core and the
//! pill do the work. This module keeps what plays, so each view draws the same.
//!
//! Spec: `docs/specs/redesign-v1-voice.md` and `docs/specs/redesign-u1-chat.md`.

use agentsi_proto::core_api::Empty;
use agentsi_proto::events::{ModelsDone, ModelsError};
use agentsi_proto::models_api::{ModelParams, ModelsDownload};
use agentsi_proto::rpc::Notification;
use agentsi_proto::speech_api::{
    Engine, Play, PlayParams, PlayPart, PlayState, Skip, SkipBy, SkipParams, Speed, SpeedParams,
    Status, StatusResult, Stop, StopParams, VoiceFallback, VoiceSettings, VoiceState,
    VoiceStateParams,
};
use gpui_kit::*;

use crate::model::{ChatNotice, CoreState};

/// The local voice, for `models.download`.
const LOCAL_VOICE: &str = "kokoro";

/// The speeds that the owner chooses from. The core takes each value between the ends.
pub const SPEEDS: [f32; 6] = [0.75, 1., 1.25, 1.5, 1.75, 2.];

/// One text that a play speaks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    /// The conversation and the item, for the mark of the message.
    pub thread: String,
    pub seq: i64,
    /// The agent whose voice speaks.
    pub agent: String,
    pub text: String,
}

/// What plays now.
#[derive(Clone, Debug, PartialEq)]
pub struct Now {
    /// The id of the play, once the core gave it.
    play: Option<String>,
    parts: Vec<Part>,
    /// The first sentence did not sound yet.
    pub starting: bool,
    at: usize,
    /// The sentence that sounds, as it is spoken.
    pub sentence: SharedString,
}

impl Now {
    pub fn part(&self) -> Option<&Part> {
        self.parts.get(self.at)
    }
    pub fn has_next_part(&self) -> bool {
        self.at + 1 < self.parts.len()
    }
}

/// Why the voice cannot speak, or what the owner should know.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Say {
    /// The local voice is not on this computer. The owner can download it.
    NoVoice,
    /// The download runs.
    Downloading,
    Failed(String),
    /// Another voice speaks than the one that the owner chose. It is said one time.
    Note(String),
}

/// The voice, as one entity of the app.
pub struct Voice {
    core: Entity<CoreState>,
    now: Option<Now>,
    /// The play that ended before the core answered its call.
    ended: Option<String>,
    say: Option<Say>,
    status: Option<StatusResult>,
    speed: f32,
    /// The owner read this note of ElevenLabs already.
    told: Option<String>,
    /// Grows at each press, so a late answer of an old one does nothing.
    turn: u64,
    /// A call of `voice.play` has no answer yet.
    calling: bool,
    /// What to play when the download ends.
    waiting: Vec<Part>,
    _notices: Subscription,
}

struct Shared(Entity<Voice>);

impl Global for Shared {}

/// The one voice of the app. The first call makes it, for the core of that call.
pub fn shared(core: &Entity<CoreState>, cx: &mut App) -> Entity<Voice> {
    if let Some(shared) = cx.try_global::<Shared>()
        && shared.0.read(cx).core == *core
    {
        return shared.0.clone();
    }
    let voice = cx.new(|cx| Voice::new(core.clone(), cx));
    cx.set_global(Shared(voice.clone()));
    voice
}

impl Voice {
    fn new(core: Entity<CoreState>, cx: &mut Context<Self>) -> Voice {
        let notices = cx.subscribe(&core, |this, _, n: &ChatNotice, cx| this.take(&n.0, cx));
        let mut me = Voice {
            core,
            now: None,
            ended: None,
            say: None,
            status: None,
            speed: 1.,
            told: None,
            turn: 0,
            calling: false,
            waiting: Vec::new(),
            _notices: notices,
        };
        me.read(cx);
        me
    }

    pub fn now(&self) -> Option<&Now> {
        self.now.as_ref()
    }

    pub fn say(&self) -> Option<&Say> {
        self.say.as_ref()
    }

    pub fn speed(&self) -> f32 {
        self.speed
    }

    /// The part that sounds is the item `seq` of `thread`: its sentence, empty before the first
    /// sound.
    pub fn speaks(&self, thread: &str, seq: i64) -> Option<SharedString> {
        let now = self.now.as_ref()?;
        let part = now.part()?;
        (part.thread == thread && part.seq == seq).then(|| now.sentence.clone())
    }

    /// `voice.status`: at the start, after a new connection and after a change of the voice.
    pub fn read(&mut self, cx: &mut Context<Self>) {
        let call = self.core.read(cx).link.call::<Status>(&Empty {});
        cx.spawn(async move |this, cx| {
            let Ok(status) = call.await else { return };
            let _ = this.update(cx, |this, cx| {
                this.speed = status.speed;
                if status.now.is_none() && this.now.as_ref().is_some_and(|n| n.play.is_some()) {
                    this.now = None;
                }
                this.status = Some(status);
                cx.notify();
            });
        })
        .detach();
    }

    /// Speaks `parts`, one after the other. What played stops first.
    pub fn play(&mut self, parts: Vec<Part>, cx: &mut Context<Self>) {
        let parts: Vec<Part> = parts
            .into_iter()
            .filter(|p| !p.text.trim().is_empty())
            .collect();
        if parts.is_empty() {
            return;
        }
        if self
            .status
            .as_ref()
            .is_some_and(|s| !s.local_voice && s.engine == Engine::Local)
        {
            self.waiting = parts;
            if self.say != Some(Say::Downloading) {
                self.say = Some(Say::NoVoice);
            }
            cx.notify();
            return;
        }
        self.turn += 1;
        self.say = None;
        self.ended = None;
        self.now = Some(Now {
            play: None,
            parts,
            starting: true,
            at: 0,
            sentence: SharedString::default(),
        });
        // One call at a time, so the core gets the plays in the order of the presses.
        if !self.calling {
            self.start(cx);
        }
        cx.notify();
    }

    /// Asks the core for the play of `now`.
    fn start(&mut self, cx: &mut Context<Self>) {
        let Some(now) = &self.now else { return };
        self.calling = true;
        let turn = self.turn;
        let params = PlayParams {
            parts: now
                .parts
                .iter()
                .map(|p| PlayPart {
                    agent: p.agent.clone(),
                    text: p.text.clone(),
                })
                .collect(),
            local: false,
        };
        let call = self.core.read(cx).link.call::<Play>(&params);
        cx.spawn(async move |this, cx| {
            let result = call.await;
            let _ = this.update(cx, |this, cx| {
                this.calling = false;
                if this.turn != turn {
                    if this.now.is_some() {
                        // The next play stops this one.
                        this.start(cx);
                    } else if let Ok(r) = result {
                        this.end(r.play, cx);
                    }
                    return;
                }
                match result {
                    Ok(r) if this.ended.as_deref() == Some(&r.play) => this.now = None,
                    Ok(r) => {
                        if let Some(now) = &mut this.now {
                            now.play = Some(r.play);
                        }
                    }
                    Err(e) => {
                        this.now = None;
                        this.say = Some(Say::Failed(e.to_string()));
                        // The reason can be new: the program of the voice stopped.
                        this.read(cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn stop(&mut self, cx: &mut Context<Self>) {
        let Some(now) = self.now.take() else {
            return;
        };
        self.turn += 1;
        // Without its id, the play stops when the answer of its call comes.
        if let Some(play) = now.play {
            self.end(play, cx);
        }
        cx.notify();
    }

    fn end(&mut self, play: String, cx: &mut Context<Self>) {
        let call = self
            .core
            .read(cx)
            .link
            .call::<Stop>(&StopParams { play: Some(play) });
        cx.background_spawn(async move {
            let _ = call.await;
        })
        .detach();
    }

    pub fn skip(&mut self, by: SkipBy, cx: &mut Context<Self>) {
        if self.now.is_none() {
            return;
        }
        let call = self.core.read(cx).link.call::<Skip>(&SkipParams { by });
        cx.background_spawn(async move {
            let _ = call.await;
        })
        .detach();
    }

    pub fn set_speed(&mut self, speed: f32, cx: &mut Context<Self>) {
        let before = std::mem::replace(&mut self.speed, speed);
        let call = self
            .core
            .read(cx)
            .link
            .call::<Speed>(&SpeedParams { speed: Some(speed) });
        cx.spawn(async move |this, cx| {
            let result = call.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(r) => this.speed = r.speed,
                    Err(e) => {
                        this.speed = before;
                        this.say = Some(Say::Failed(e.to_string()));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Gets the local voice. What the owner wanted to hear plays after it.
    pub fn download(&mut self, cx: &mut Context<Self>) {
        self.say = Some(Say::Downloading);
        let call = self
            .core
            .read(cx)
            .link
            .call::<ModelsDownload>(&ModelParams {
                id: LOCAL_VOICE.into(),
            });
        cx.spawn(async move |this, cx| {
            if let Err(e) = call.await {
                let _ = this.update(cx, |this, cx| {
                    this.say = Some(Say::Failed(e.to_string()));
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    /// The owner closed the line about the voice.
    pub fn close_line(&mut self, cx: &mut Context<Self>) {
        self.say = None;
        self.waiting.clear();
        cx.notify();
    }

    fn take(&mut self, n: &Notification, cx: &mut Context<Self>) {
        if n.method == <agentsi_proto::events::Lagged as agentsi_proto::Event>::NAME {
            // The end of the play can be among the lost events.
            self.read(cx);
        } else if let Some(p) = n.parse::<VoiceState>() {
            self.moved(p, cx);
        } else if let Some(p) = n.parse::<VoiceSettings>() {
            if let Some(status) = &mut self.status {
                status.engine = p.engine;
            }
            if self.speed != p.speed {
                self.speed = p.speed;
                cx.notify();
            }
        } else if let Some(f) = n.parse::<VoiceFallback>() {
            let ours = self.now.as_ref().is_some_and(|w| w.play == Some(f.play));
            if ours && self.told.as_ref() != Some(&f.message) {
                self.told = Some(f.message.clone());
                self.say = Some(Say::Note(f.message));
                cx.notify();
            }
        } else if n.parse::<ModelsDone>().is_some_and(|m| m.id == LOCAL_VOICE) {
            if let Some(status) = &mut self.status {
                status.local_voice = true;
            }
            self.read(cx);
            if self.say == Some(Say::Downloading) {
                self.say = None;
                let parts = std::mem::take(&mut self.waiting);
                self.play(parts, cx);
            }
            cx.notify();
        } else if let Some(e) = n.parse::<ModelsError>()
            && e.id == LOCAL_VOICE
            && self.say == Some(Say::Downloading)
        {
            self.say = Some(Say::Failed(e.message));
            cx.notify();
        }
    }

    fn moved(&mut self, p: VoiceStateParams, cx: &mut Context<Self>) {
        let Some(now) = &mut self.now else { return };
        match &now.play {
            // The first event can come before the answer of the call. A play of a terminal has
            // its name, so it is never taken for this one.
            None if p.terminal.is_some() => return,
            None if p.state.is_end() => {
                self.ended = Some(p.play);
                return;
            }
            None => {}
            Some(id) if *id != p.play => return,
            Some(_) => {}
        }
        match p.state {
            PlayState::Starting => now.starting = true,
            PlayState::Playing => {
                now.starting = false;
                now.at = p.part as usize;
                now.sentence = p.text.into();
            }
            _ => {
                self.now = None;
                if let Some(why) = p.error {
                    self.say = Some(Say::Failed(why));
                }
            }
        }
        cx.notify();
    }
}
