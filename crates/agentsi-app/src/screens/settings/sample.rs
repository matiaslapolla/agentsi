//! The button "Play" beside a voice. It plays one short sentence with the voice of the agent, as
//! the core has it now, and becomes "Stop" while the sentence sounds.

use agentsi_proto::rpc::Notification;
use agentsi_proto::speech_api::{
    Engine, Play, PlayParams, PlayPart, PlayState, Stop, StopParams, VoiceFallback, VoiceState,
};
use agentsi_ui::kit::{self, Gap, layout};
use gpui_kit::*;

use super::{Load, Section, SettingsScreen, named};

#[derive(Default)]
pub(super) struct SampleState {
    /// The control whose sample plays, or waits for its first sound.
    now: Option<SharedString>,
    /// The id of the play, once the core gave it.
    play: Option<String>,
    /// The last play that ended, and why it failed. A short one can end before the core answers
    /// the call.
    ended: Option<(String, Option<String>)>,
    /// The control of the last sample that failed, and why.
    error: Option<(SharedString, String)>,
    /// Grows at each press, so a late answer of an old one does nothing.
    turn: u64,
}

impl SampleState {
    /// Why the last sample of a control whose name starts with `group` failed.
    pub(super) fn error_of(&self, group: &str) -> Option<String> {
        let (id, why) = self.error.as_ref()?;
        id.starts_with(group).then(|| why.clone())
    }
}

/// The sentence of a sample, in the language that the voice speaks.
fn sentence(language: &str) -> &'static str {
    if language == "es" {
        "Hola. Así suena mi voz cuando te cuento cómo va el proyecto."
    } else {
        "Hello. This is how I sound when I tell you about the project."
    }
}

impl SettingsScreen {
    /// A choice of a voice with its button. `local` plays the local voice also with ElevenLabs on.
    pub(super) fn with_sample(
        &self,
        id: SharedString,
        label: &str,
        agent: &str,
        local: bool,
        select: kit::Select,
        cx: &mut Context<Self>,
    ) -> Div {
        let playing = self.sample.now.as_ref() == Some(&id);
        let press = {
            let (id, agent) = (id.clone(), agent.to_string());
            self.press(cx, move |this, _, cx| {
                if this.sample.now.as_ref() == Some(&id) {
                    this.stop_sample(cx);
                } else {
                    this.play_sample(id.clone(), agent.clone(), local, cx);
                }
            })
        };
        let ready = matches!(&self.voice.status, Load::Ready(s) if s.pill);
        let (icon, word) = if playing {
            (kit::Icon::Stop, "Stop")
        } else {
            (kit::Icon::Play, "Play")
        };
        let button = kit::Button::icon(
            SharedString::from(format!("play-{id}")),
            icon,
            format!("{word}: {label}"),
        )
        .disabled(!ready)
        .on_press(press);
        layout::line(Gap::Small)
            .flex_nowrap()
            .items_end()
            .child(named(id.clone(), select).flex_1())
            .child(named(format!("play-{id}"), button).flex_none())
    }

    fn play_sample(
        &mut self,
        id: SharedString,
        agent: String,
        local: bool,
        cx: &mut Context<Self>,
    ) {
        let language = match &self.voice.status {
            Load::Ready(s) => s.language.as_str(),
            _ => "en",
        };
        let params = PlayParams {
            parts: vec![PlayPart {
                agent,
                text: sentence(language).into(),
            }],
            local,
        };
        self.sample.turn += 1;
        let turn = self.sample.turn;
        (self.sample.now, self.sample.play) = (Some(id.clone()), None);
        self.sample.error = None;
        self.ask::<Play>(&params, cx, move |this, result, cx| {
            if this.sample.turn != turn {
                // The owner pressed "Stop" before the answer.
                if let (Ok(r), None) = (result, &this.sample.now) {
                    this.stop_play(r.play, cx);
                }
                return;
            }
            let ended = this.sample.ended.take();
            match result {
                Ok(r) if ended.as_ref().is_some_and(|(play, _)| *play == r.play) => {
                    this.sample.now = None;
                    this.sample.error = ended.and_then(|(_, why)| Some((id, why?)));
                }
                Ok(r) => this.sample.play = Some(r.play),
                Err(e) => {
                    this.sample.now = None;
                    this.sample.error = Some((id, e));
                }
            }
        });
        cx.notify();
    }

    fn stop_play(&self, play: String, cx: &mut Context<Self>) {
        self.ask::<Stop>(&StopParams { play: Some(play) }, cx, |_, _, _| {});
    }

    pub(super) fn stop_sample(&mut self, cx: &mut Context<Self>) {
        if self.sample.now.take().is_none() {
            return;
        }
        self.sample.turn += 1;
        if let Some(play) = self.sample.play.take() {
            self.stop_play(play, cx);
        }
        cx.notify();
    }

    /// `voice.state` and `voice.fallback`, of a sample or of any other play.
    pub(super) fn on_play_event(&mut self, n: &Notification, cx: &mut Context<Self>) {
        if let Some(f) = n.parse::<VoiceFallback>() {
            self.eleven.fell_back(&f);
            // The state at the top of the section must not say that it works.
            if self.section == Section::ElevenLabs {
                self.test_key(cx);
            }
            cx.notify();
            return;
        }
        let Some(s) = n.parse::<VoiceState>() else {
            return;
        };
        if s.state == PlayState::Done && s.engine == Engine::Elevenlabs {
            self.eleven.spoke();
            cx.notify();
        }
        if !s.state.is_end() {
            return;
        }
        if self.sample.play.as_ref() != Some(&s.play) {
            self.sample.ended = Some((s.play, s.error));
            return;
        }
        let id = self.sample.now.take();
        self.sample.play = None;
        if let (Some(id), Some(why)) = (id, s.error) {
            self.sample.error = Some((id, why));
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use agentsi_proto::rpc::Notification;
    use gpui::{TestAppContext, VisualTestContext};
    use serde_json::{Value, json};

    use crate::screens::settings::tests::support::{Setup, draw, press, sent, setup};
    use crate::screens::settings::{Load, Section};

    fn event(name: &str, params: Value) -> Notification {
        serde_json::from_value(json!({"jsonrpc": "2.0", "method": name, "params": params})).unwrap()
    }

    fn state(play: &str, state: &str, error: Option<&str>) -> Notification {
        event(
            "voice.state",
            json!({"play": play, "terminal": null, "state": state, "part": 0, "sentence": 0,
                "agent": "dev", "text": "Hello.", "engine": "local", "error": error}),
        )
    }

    /// The screen with a voice that runs, and no request in the queue.
    fn voice(cx: &mut TestAppContext) -> (Setup, &mut VisualTestContext) {
        let (mut t, cx) = setup(cx, None);
        t.open(cx, Section::Voice);
        t.screen.update(cx, |s, cx| {
            s.voice.status = Load::Ready(
                serde_json::from_value(json!({
                    "pill": true, "local_voice": true, "espeak": true, "language": "es",
                    "engine": "elevenlabs", "speed": 1.0, "now": null
                }))
                .unwrap(),
            );
            s.voices = Load::Ready(
                serde_json::from_value(json!({
                    "source": "built-in", "lang": "es-419", "default": "kokoro:ef_dora",
                    "roles": [{"role": "dev", "voice": "kokoro:em_alex"}],
                    "choices": ["kokoro:ef_dora", "kokoro:em_alex", "kokoro:em_santa"]
                }))
                .unwrap(),
            );
            cx.notify();
        });
        draw(cx);
        sent(&mut t);
        (t, cx)
    }

    #[gpui::test]
    fn play_speaks_with_the_local_voice_of_the_agent_and_becomes_stop(cx: &mut TestAppContext) {
        let (mut t, cx) = voice(cx);
        press(cx, "play-local-dev");
        let asked = sent(&mut t);
        assert_eq!(asked[0]["method"], "voice.play");
        let params = &asked[0]["params"];
        assert_eq!(params["parts"][0]["agent"], "dev");
        assert_eq!(params["local"], true, "no text leaves the machine");
        assert!(
            params["parts"][0]["text"]
                .as_str()
                .unwrap()
                .contains("Hola")
        );

        // The core answers, and the owner presses "Stop".
        t.screen
            .update(cx, |s, _| s.sample.play = Some("p1".into()));
        press(cx, "play-local-dev");
        assert_eq!(sent(&mut t)[0]["params"], json!({"play": "p1"}));
        t.screen
            .read_with(cx, |s, _| assert!(s.sample.now.is_none()));
    }

    #[gpui::test]
    fn the_button_goes_back_when_its_own_play_ends_and_a_failure_says_why(cx: &mut TestAppContext) {
        let (t, cx) = voice(cx);
        press(cx, "play-local-dev");
        t.screen.update(cx, |s, cx| {
            s.sample.play = Some("p2".into());
            s.on_play_event(&state("p1", "stopped", None), cx);
            assert!(s.sample.now.is_some(), "another play ended");
            s.on_play_event(&state("p2", "playing", None), cx);
            assert!(s.sample.now.is_some());
            s.on_play_event(&state("p2", "failed", Some("No speaker.")), cx);
            assert!(s.sample.now.is_none());
            assert_eq!(s.sample.error_of("local-").as_deref(), Some("No speaker."));
            assert_eq!(s.sample.error_of("eleven-"), None);
        });
    }

    #[gpui::test]
    fn a_new_voice_applies_at_once(cx: &mut TestAppContext) {
        use crate::screens::settings::tests::support::pick;
        let (mut t, cx) = voice(cx);
        pick(cx, "local-dev", "down enter");
        let asked = sent(&mut t);
        assert_eq!(asked[0]["method"], "settings.set");
        let change = &asked[0]["params"]["changes"][0];
        assert_eq!(change["key"], "voices.es");
        assert_eq!(change["value"]["roles"]["dev"], "kokoro:em_santa");
        assert_eq!(change["value"]["default"], "kokoro:ef_dora");
    }
}
