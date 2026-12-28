//! What AgentSI says: the language, the speed, the local voice of each agent, the speaker and
//! the downloads. ElevenLabs has its own section.
//!
//! The voices of the owner's language are the settings `voices.default` and `voices.roles` when
//! `voices.lang` is that language, else the table `voices.en` or `voices.es`. A write sends the
//! whole table, because a stored one replaces the voices of the build.

use agentsi_proto::core_api::Empty;
use agentsi_proto::models_api::{ModelsVoices, VoicesResult};
use agentsi_proto::settings::{self, Values};
use agentsi_proto::settings_api::{
    SettingChange, SettingsGet, SettingsGetParams, SettingsSet, SettingsSetParams,
};
use agentsi_proto::speech_api::{Engine, Speed, SpeedParams, Status, StatusResult};
use agentsi_ui::kit::{self, Gap, Work, layout};
use gpui_kit::*;
use serde_json::{Map, Value, json};

use super::devices::Way;
use super::{Load, Section, SettingsScreen, named, problem, said, with_current};
use crate::screens::parts::role_label;

/// The agent of a sample of the default voice. No agent has this name.
pub(super) const DEFAULT: &str = "default";
/// The speeds of the choice, in hundredths.
const SPEEDS: [u16; 7] = [75, 100, 110, 125, 150, 175, 200];

#[derive(Default)]
pub(super) struct VoiceState {
    pub(super) status: Load<StatusResult>,
    /// The stored settings of the sections `voices` and `pill`.
    pub(super) values: Values,
}

/// "Heart, American, female" for `kokoro:af_heart`: the first letter is the accent, the second
/// is the sex.
pub(super) fn voice_name(id: &str) -> String {
    let name = id.strip_prefix("kokoro:").unwrap_or(id);
    let Some((code, own)) = name.split_once('_') else {
        return id.into();
    };
    let kind = match code {
        "af" => "American, female",
        "am" => "American, male",
        "bf" => "British, female",
        "bm" => "British, male",
        "ef" => "Spanish, female",
        "em" => "Spanish, male",
        _ => return id.into(),
    };
    let mut letters = own.chars();
    let first = letters.next().map(char::to_uppercase);
    let own: String = first.into_iter().flatten().chain(letters).collect();
    format!("{own}, {kind}")
}

fn speed_name(speed: u16) -> String {
    let number = f32::from(speed) / 100.;
    match speed {
        100 => "1x, normal".into(),
        _ => format!("{number}x"),
    }
}

/// The changes that store the voices of `v`. `spoken` is the language of the voice, `en` or `es`.
fn voice_changes(v: &VoicesResult, stored: &Values, spoken: &str) -> Vec<SettingChange> {
    let roles: Map<String, Value> = v
        .roles
        .iter()
        .map(|r| (r.role.clone(), r.voice.clone().into()))
        .collect();
    let change = |key: String, value: Value| SettingChange { key, value };
    let top = settings::read(stored, "voices.lang")
        .and_then(|l| l.as_str().map(|l| l.split('-').next() == Some(spoken)))
        .unwrap_or(false);
    if top {
        vec![
            change("voices.default".into(), v.default.clone().into()),
            change("voices.roles".into(), roles.into()),
        ]
    } else {
        vec![change(
            format!("voices.{spoken}"),
            json!({"lang": v.lang, "default": v.default, "roles": roles}),
        )]
    }
}

impl SettingsScreen {
    pub(super) fn load_voice(&mut self, cx: &mut Context<Self>) {
        self.ask::<Status>(&Empty {}, cx, |this, result, _| {
            if !this.writing {
                this.voice.status.settle(result);
            }
        });
        self.ask::<ModelsVoices>(&Empty {}, cx, |this, result, _| {
            if !this.writing {
                this.voices.settle(result);
            }
        });
        let sections = SettingsGetParams {
            sections: vec!["voices".into(), "pill".into()],
        };
        self.ask::<SettingsGet>(&sections, cx, |this, result, _| {
            // When the core does not answer, the two calls above say so.
            if let (Ok(r), false) = (result, this.writing) {
                this.voice.values = r.values;
            }
        });
    }

    fn set_speed(&mut self, speed: u16, cx: &mut Context<Self>) {
        let speed = f32::from(speed) / 100.;
        if let Load::Ready(s) = &mut self.voice.status {
            s.speed = speed;
        }
        self.write::<Speed>("speed", SpeedParams { speed: Some(speed) }, cx);
    }

    /// Gives `role` the local voice `voice`. No role: the default voice.
    pub(super) fn set_local_voice(
        &mut self,
        role: Option<&str>,
        voice: &str,
        cx: &mut Context<Self>,
    ) {
        let (Load::Ready(v), Load::Ready(status)) = (&mut self.voices, &self.voice.status) else {
            return;
        };
        match role {
            None => {
                v.default = voice.into();
                v.default_note = None;
            }
            Some(role) => {
                for r in v.roles.iter_mut().filter(|r| r.role == role) {
                    r.voice = voice.into();
                    r.note = None;
                }
            }
        }
        let changes = voice_changes(v, &self.voice.values, &status.language);
        let control = format!("local-{}", role.unwrap_or(DEFAULT));
        self.write::<SettingsSet>(control, SettingsSetParams { changes }, cx);
    }

    /// Stores one setting of the voice, for example `pill.output`. Null brings the default back.
    pub(super) fn set_voice_value(
        &mut self,
        key: &'static str,
        value: Value,
        cx: &mut Context<Self>,
    ) {
        match &value {
            Value::Null => {
                self.voice.values.remove(key);
            }
            v => {
                self.voice.values.insert(key.into(), v.clone());
            }
        }
        let changes = vec![SettingChange {
            key: key.into(),
            value,
        }];
        self.write::<SettingsSet>(key, SettingsSetParams { changes }, cx);
    }

    /// What stops every sound, with the way to repair it.
    pub(super) fn voice_problems(&self, cx: &mut Context<Self>) -> Vec<Div> {
        let Load::Ready(s) = &self.voice.status else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if !s.pill {
            out.push(said(
                Work::NeedsYou,
                "The voice does not run, so nothing sounds. It starts when you log in to your desktop.",
            ));
        }
        if !s.espeak {
            out.push(
                layout::column(Gap::Small)
                    .child(said(
                        Work::NeedsYou,
                        "The local voice needs the program espeak-ng, and this machine does not have it.",
                    ))
                    .child(
                        kit::Button::secondary("open-health", "Open Health")
                            .on_press(self.opener(Section::Health, cx)),
                    ),
            );
        }
        out
    }

    pub(super) fn voice_section(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let page = layout::column(Gap::Page).children(self.voice_problems(cx));
        let language = self.language_choice(window, cx);
        let note = match &self.voice.status {
            Load::Ready(s) => s.language_note.clone(),
            _ => None,
        };
        let first = layout::form()
            .child(language)
            .children(note.map(|n| said(Work::NeedsYou, n)))
            .child(self.speed_choice(cx))
            .children(problem(self.refusal("speed")))
            .child(self.device_choice(Way::Output, cx));
        page.child(first)
            .child(self.local_voices(cx))
            .child(self.downloads(cx))
            .child(kit::Section::new("Memory").child(layout::form().child(self.keep_choice(cx))))
    }

    fn speed_choice(&self, cx: &mut Context<Self>) -> Div {
        let speed = match &self.voice.status {
            Load::Ready(s) => s.speed,
            Load::Loading => {
                return div().child(
                    kit::Select::new("speed", "Speed", Vec::<SharedString>::new(), None).loading(),
                );
            }
            Load::Failed(e) => {
                let retry = self.press(cx, |this, _, cx| this.load_voice(cx));
                return div().child(
                    kit::Select::new("speed", "Speed", Vec::<SharedString>::new(), None)
                        .error(e.clone(), retry),
                );
            }
        };
        let (speeds, at) = with_current(&SPEEDS, (speed * 100.).round() as u16);
        let names: Vec<String> = speeds.iter().map(|s| speed_name(*s)).collect();
        let choose = self.on(cx, move |this, i: usize, _, cx| {
            this.set_speed(speeds[i], cx)
        });
        named(
            "speed",
            layout::column(Gap::Tight)
                .child(kit::Select::new("speed", "Speed", names, Some(at)).on_choose(choose))
                .child(kit::Text::meta(
                    "The voice keeps its pitch. A change is heard at once.",
                )),
        )
    }

    fn local_voices(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let section = kit::Section::new("Local voices");
        let voices = match &self.voices {
            Load::Loading => {
                return section
                    .child(kit::Notice::loading("voices", "Loading the voices").inline());
            }
            Load::Failed(e) => {
                let retry = self.press(cx, |this, _, cx| this.load_voice(cx));
                return section.child(
                    kit::Notice::error("voices", "The voices did not load", e, retry).inline(),
                );
            }
            Load::Ready(v) => v,
        };
        let eleven = matches!(&self.voice.status, Load::Ready(s) if s.engine == Engine::Elevenlabs);
        let mut rows =
            vec![self.local_voice(None, &voices.default, &voices.default_note, voices, cx)];
        rows.extend(
            voices
                .roles
                .iter()
                .map(|r| self.local_voice(Some(&r.role), &r.voice, &r.note, voices, cx)),
        );
        section
            .child(
                kit::Text::ui(if eleven {
                    "ElevenLabs speaks now. These voices speak when it does not work."
                } else {
                    "They speak on this machine. No text leaves it."
                })
                .quiet(),
            )
            .children(problem(self.sample.error_of("local-")))
            .child(layout::form().children(rows))
    }

    fn local_voice(
        &self,
        role: Option<&str>,
        voice: &str,
        note: &Option<String>,
        all: &VoicesResult,
        cx: &mut Context<Self>,
    ) -> Div {
        let agent = role.unwrap_or(DEFAULT);
        let id = SharedString::from(format!("local-{agent}"));
        let label = match role {
            Some(role) => role_label(role),
            None => "Default voice".into(),
        };
        // An old file can name a voice that this version does not have.
        let mut choices = all.choices.clone();
        if !choices.iter().any(|c| c == voice) {
            choices.push(voice.into());
        }
        let at = choices.iter().position(|c| c == voice);
        let names: Vec<String> = choices.iter().map(|c| voice_name(c)).collect();
        let owner = role.map(String::from);
        let choose = self.on(cx, move |this, i: usize, _, cx| {
            this.set_local_voice(owner.as_deref(), &choices[i], cx)
        });
        let select = kit::Select::new(id.clone(), label.clone(), names, at)
            .searchable()
            .on_choose(choose);
        layout::column(Gap::Tight)
            .child(self.with_sample(id.clone(), &label, agent, true, select, cx))
            .children(note.clone().map(|n| said(Work::NeedsYou, n)))
            .children(problem(self.refusal(&id)))
    }
}

#[cfg(test)]
mod tests {
    use super::{Values, VoicesResult, json, settings, speed_name, voice_changes, voice_name};

    #[test]
    fn a_voice_has_a_name_for_people() {
        assert_eq!(voice_name("kokoro:af_heart"), "Heart, American, female");
        assert_eq!(voice_name("kokoro:bm_george"), "George, British, male");
        assert_eq!(voice_name("kokoro:em_santa"), "Santa, Spanish, male");
        assert_eq!(voice_name("piper:en_US-amy"), "piper:en_US-amy");
        assert_eq!(speed_name(75), "0.75x");
        assert_eq!(speed_name(150), "1.5x");
    }

    #[test]
    fn a_new_voice_goes_to_the_table_of_its_language_and_keeps_the_others() {
        let v: VoicesResult = serde_json::from_value(json!({
            "source": "built-in", "lang": "es-419", "default": "kokoro:ef_dora",
            "roles": [{"role": "dev", "voice": "kokoro:em_santa"}, {"role": "qa.unit", "voice": "kokoro:em_alex"}],
        }))
        .unwrap();
        let mut stored = Values::new();
        let changes = voice_changes(&v, &stored, "es");
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].key, "voices.es");
        assert_eq!(changes[0].value["roles"]["qa.unit"], "kokoro:em_alex");
        // The core takes each one.
        for c in &changes {
            settings::change(&c.key, Some(c.value.clone()), |_| None).unwrap();
        }
        stored.insert("voices.lang".into(), "es".into());
        let changes = voice_changes(&v, &stored, "es");
        let keys: Vec<&str> = changes.iter().map(|c| c.key.as_str()).collect();
        assert_eq!(keys, ["voices.default", "voices.roles"]);
        for c in &changes {
            settings::change(&c.key, Some(c.value.clone()), |_| None).unwrap();
        }
    }
}
