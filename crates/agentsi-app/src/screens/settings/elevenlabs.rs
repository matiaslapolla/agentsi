//! ElevenLabs: the switch, the API key, the voices, the model and the use of this month.
//!
//! - The key goes one way. The owner types it in a field that shows no letter, the core tests and
//!   stores it, and the field goes. The field also goes when the section leaves the view.
//! - With the switch off, the section asks ElevenLabs nothing. Only a press of "Test" or
//!   "Add key" does.

use agentsi_proto::core_api::Empty;
use agentsi_proto::elevenlabs_api::{
    ApiKey, Get, KeyPlace, KeyRemove, KeySet, KeySetParams, KeyTest, KeyTestParams, KeyTestResult,
    Model, Models, PRIVACY, Set, SetParams, Settings, Usage, UsageResult, Voice, Voices,
};
use agentsi_proto::speech_api::{FallbackReason, VoiceFallbackParams};
use agentsi_ui::kit::{self, Gap, Work, layout};
use gpui_kit::component::input;
use gpui_kit::*;

use super::voice::DEFAULT;
use super::{Load, Section, SettingsScreen, named, problem, said};
use crate::screens::parts::role_label;

#[derive(Default)]
pub(super) struct ElevenState {
    pub(super) settings: Load<Settings>,
    /// The last test of the stored key. `None`: no test yet, or the key is new.
    pub(super) check: Option<Load<KeyTestResult>>,
    /// The section asked for the voices, the models and the use of this key.
    asked: bool,
    /// Grows with each test and each new key, so a late answer about the key before does nothing.
    turn: u64,
    pub(super) voices: Load<Vec<Voice>>,
    pub(super) models: Load<Vec<Model>>,
    pub(super) usage: Load<UsageResult>,
    /// The field of a new key. It exists only while the owner adds or replaces a key.
    typed: Option<(kit::Line, Subscription)>,
    /// The owner replaces a key that works.
    replaces: bool,
    /// The core tests or stores the typed key.
    pub(super) storing: bool,
    pub(super) key_error: Option<String>,
    /// Grows when the form closes, so a key that waits for its test is not stored after that.
    form: u64,
    asks_remove: bool,
    /// Why ElevenLabs did not speak the last time.
    last_failure: Option<String>,
}

/// What the owner sees first.
#[derive(Debug, PartialEq, Eq)]
enum State {
    NoKey,
    Off,
    Checks,
    Works,
    /// The key works, and does not allow all that AgentSI asks.
    Limited,
    /// ElevenLabs answers no, or does not answer.
    Refused(FallbackReason),
    /// The core cannot read the key: a locked keyring.
    KeyUnread,
    NoCredits,
}

impl State {
    fn status(&self) -> kit::Status {
        let (work, word) = match self {
            State::NoKey => (Work::Idle, "No key"),
            State::Off => (Work::Idle, "Off"),
            State::Checks => (Work::Running, "Checks the key"),
            State::Works => (Work::Done, "On, and it works"),
            State::Limited => (Work::NeedsYou, "On, with limits"),
            State::Refused(FallbackReason::BadKey) => (Work::Failed, "The key does not work"),
            State::Refused(FallbackReason::Network) => (Work::Failed, "No answer"),
            State::Refused(_) => (Work::Failed, "It does not work now"),
            State::KeyUnread => (Work::NeedsYou, "The key cannot be read"),
            State::NoCredits => (Work::NeedsYou, "No credits are left"),
        };
        kit::Status::tag(work).text(word)
    }
}

impl ElevenState {
    fn state(&self, settings: &Settings) -> State {
        if settings.key.is_none() {
            return State::NoKey;
        }
        if !settings.enabled {
            return State::Off;
        }
        match &self.check {
            None | Some(Load::Loading) => State::Checks,
            Some(Load::Failed(_)) => State::KeyUnread,
            Some(Load::Ready(r)) if !r.ok => {
                State::Refused(r.reason.unwrap_or(FallbackReason::Service))
            }
            _ if matches!(&self.usage, Load::Ready(u) if u.limit > 0 && u.used >= u.limit) => {
                State::NoCredits
            }
            Some(Load::Ready(r)) if r.reason.is_some() => State::Limited,
            _ => State::Works,
        }
    }

    /// `voice.fallback`: the local voice spoke in place of ElevenLabs.
    pub(super) fn fell_back(&mut self, f: &VoiceFallbackParams) {
        self.last_failure = Some(f.message.clone());
    }

    /// ElevenLabs spoke a play to its end.
    pub(super) fn spoke(&mut self) {
        self.last_failure = None;
    }

    /// What the account gave belongs to the key before.
    fn new_key(&mut self) {
        self.turn += 1;
        self.check = None;
        self.asked = false;
        self.voices = Load::Loading;
        self.models = Load::Loading;
        self.usage = Load::Loading;
        self.last_failure = None;
    }

    #[cfg(test)]
    pub(super) fn replace_for_shot(&mut self, error: &str) {
        self.replaces = true;
        self.key_error = Some(error.into());
    }

    #[cfg(test)]
    pub(super) fn ask_remove_for_shot(&mut self) {
        self.asks_remove = true;
    }

    #[cfg(test)]
    pub(super) fn typed(&self) -> Option<&kit::Line> {
        self.typed.as_ref().map(|(line, _)| line)
    }
}

/// `12,345`.
fn count(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, d) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(d);
    }
    out
}

fn voice_label(v: &Voice) -> String {
    if v.labels.is_empty() {
        v.name.clone()
    } else {
        format!("{}, {}", v.name, v.labels)
    }
}

impl SettingsScreen {
    pub(super) fn load_eleven(&mut self, cx: &mut Context<Self>) {
        // A new look at the section tests the key again.
        self.eleven.check = None;
        self.reread_eleven(cx);
    }

    /// Reads the settings, which opens no keyring. With the switch on, the first read also asks
    /// ElevenLabs.
    pub(super) fn reread_eleven(&mut self, cx: &mut Context<Self>) {
        self.ask::<Get>(&Empty {}, cx, |this, result, cx| {
            if this.writing {
                return;
            }
            this.eleven.settings.settle(result);
            this.look_at_account(cx);
        });
    }

    /// Asks ElevenLabs what the section shows, once for a key, and only with the switch on.
    fn look_at_account(&mut self, cx: &mut Context<Self>) {
        let on = matches!(&self.eleven.settings, Load::Ready(s) if s.enabled && s.key.is_some());
        match &self.eleven.check {
            None if on => self.test_key(cx),
            // The test ran before the switch went on.
            Some(Load::Ready(r)) if on && r.ok && !self.eleven.asked => self.ask_account(cx),
            _ => {}
        }
    }

    /// Tests the stored key. If it works and the switch is on, reads the voices, the models and
    /// the use.
    pub(super) fn test_key(&mut self, cx: &mut Context<Self>) {
        self.eleven.turn += 1;
        let turn = self.eleven.turn;
        self.eleven.check = Some(Load::Loading);
        self.ask::<KeyTest>(&KeyTestParams::default(), cx, move |this, result, cx| {
            if this.eleven.turn == turn {
                this.key_tested(result, cx)
            }
        });
        cx.notify();
    }

    pub(super) fn key_tested(
        &mut self,
        result: Result<KeyTestResult, String>,
        cx: &mut Context<Self>,
    ) {
        let works = matches!(&result, Ok(r) if r.ok);
        let mut check = Load::Loading;
        check.settle(result);
        self.eleven.check = Some(check);
        if works && matches!(&self.eleven.settings, Load::Ready(s) if s.enabled) {
            self.ask_account(cx);
        }
        cx.notify();
    }

    fn ask_account(&mut self, cx: &mut Context<Self>) {
        self.eleven.asked = true;
        self.load_account_voices(cx);
        self.load_account_models(cx);
        self.load_usage(cx);
    }

    fn load_account_voices(&mut self, cx: &mut Context<Self>) {
        let turn = self.eleven.turn;
        self.ask::<Voices>(&Empty {}, cx, move |this, result, _| {
            if this.eleven.turn == turn {
                this.eleven.voices.settle(result.map(|r| r.voices))
            }
        });
    }

    fn load_account_models(&mut self, cx: &mut Context<Self>) {
        let turn = self.eleven.turn;
        self.ask::<Models>(&Empty {}, cx, move |this, result, _| {
            if this.eleven.turn == turn {
                this.eleven.models.settle(result.map(|r| r.models))
            }
        });
    }

    fn load_usage(&mut self, cx: &mut Context<Self>) {
        let turn = self.eleven.turn;
        self.ask::<Usage>(&Empty {}, cx, move |this, result, _| {
            if this.eleven.turn == turn {
                this.eleven.usage.settle(result)
            }
        });
    }

    pub(super) fn set_eleven(
        &mut self,
        control: impl Into<SharedString>,
        change: SetParams,
        cx: &mut Context<Self>,
    ) {
        if let Load::Ready(s) = &mut self.eleven.settings {
            if let Some(on) = change.enabled {
                s.enabled = on;
                // A key that did not work the last time gets a new test.
                if on && !matches!(&self.eleven.check, Some(Load::Ready(r)) if r.ok) {
                    self.eleven.check = None;
                }
            }
            if let Some(model) = &change.model {
                s.model.clone_from(model);
            }
            if let Some(voice) = &change.default_voice {
                s.default_voice = Some(voice.clone());
            }
            for (agent, voice) in &change.agents {
                match voice {
                    Some(voice) => s.agents.insert(agent.clone(), voice.clone()),
                    None => s.agents.remove(agent),
                };
            }
        }
        self.write::<Set>(control, change, cx);
    }

    /// The typed key goes, with the history of its field.
    pub(super) fn forget_typed_key(&mut self, cx: &mut Context<Self>) {
        self.eleven.form += 1;
        self.eleven.storing = false;
        self.eleven.typed = None;
        self.eleven.replaces = false;
        self.eleven.asks_remove = false;
        self.eleven.key_error = None;
        cx.notify();
    }

    /// Tests the typed key and stores it. A key that ElevenLabs refuses is not stored. When
    /// ElevenLabs does not answer, the key is stored and the section says that no test ran.
    pub(super) fn add_key(&mut self, cx: &mut Context<Self>) {
        let Some((line, _)) = self.eleven.typed.as_ref().filter(|_| !self.eleven.storing) else {
            return;
        };
        let Some(key) = ApiKey::new(line.read(cx).value().as_ref()) else {
            let wrong = "This is not a key. Copy the whole key, with no space in it.";
            self.eleven.key_error = Some(wrong.into());
            cx.notify();
            return;
        };
        self.eleven.storing = true;
        self.eleven.key_error = None;
        let params = KeyTestParams {
            key: Some(key.clone()),
        };
        let form = self.eleven.form;
        self.ask::<KeyTest>(&params, cx, move |this, result, cx| match result {
            // The owner left before the core had the key.
            _ if this.eleven.form != form => {}
            Ok(r) if r.reason == Some(FallbackReason::BadKey) => {
                this.eleven.storing = false;
                this.eleven.key_error = Some(format!("{} It was not stored.", r.message));
            }
            Ok(r) => this.store_key(key, r, cx),
            Err(e) => {
                this.eleven.storing = false;
                this.eleven.key_error = Some(e);
            }
        });
        cx.notify();
    }

    fn store_key(&mut self, key: ApiKey, tested: KeyTestResult, cx: &mut Context<Self>) {
        let form = self.eleven.form;
        self.ask::<KeySet>(&KeySetParams { key }, cx, move |this, result, cx| {
            let here = this.eleven.form == form;
            match result {
                Ok(settings) => {
                    this.eleven.new_key();
                    this.eleven.settings = Load::Ready(settings);
                    if here {
                        this.forget_typed_key(cx);
                    }
                    this.key_tested(Ok(tested), cx);
                }
                Err(e) if here => {
                    this.eleven.storing = false;
                    this.eleven.key_error = Some(e);
                }
                Err(e) => {
                    this.refused.insert("key".into(), e);
                }
            }
        });
    }

    fn remove_key(&mut self, cx: &mut Context<Self>) {
        self.eleven.asks_remove = false;
        self.refused.remove("key");
        self.ask::<KeyRemove>(&Empty {}, cx, |this, result, cx| {
            match result {
                Ok(settings) => {
                    this.eleven.new_key();
                    this.eleven.settings = Load::Ready(settings);
                }
                Err(e) => {
                    this.refused.insert("key".into(), e);
                    this.reread_eleven(cx);
                }
            };
        });
        cx.notify();
    }

    pub(super) fn eleven_section(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let settings = match &self.eleven.settings {
            Load::Loading => {
                return layout::form()
                    .child(kit::Notice::loading("eleven", "Loading ElevenLabs").inline());
            }
            Load::Failed(e) => {
                let retry = self.press(cx, |this, _, cx| this.load_eleven(cx));
                return layout::form().child(
                    kit::Notice::error("eleven", "ElevenLabs did not load", e, retry).inline(),
                );
            }
            Load::Ready(s) => s.clone(),
        };
        let state = self.eleven.state(&settings);
        let shows_account = matches!(state, State::Works | State::Limited | State::NoCredits);
        let page = layout::column(Gap::Page)
            .child(self.eleven_switch(&settings, &state, cx))
            .child(self.eleven_key(&settings, window, cx));
        let page = match &state {
            State::Off => page.child(
                kit::Text::ui(
                    "Turn ElevenLabs on to choose its voices and to see the use of this month.",
                )
                .quiet(),
            ),
            State::Checks => page.child(
                kit::Notice::loading("account", "Asking ElevenLabs for the voices").inline(),
            ),
            _ if shows_account => page
                .child(self.eleven_voices(&settings, cx))
                .child(self.eleven_usage(cx)),
            _ => page,
        };
        page.child(self.remove_dialog(cx))
    }

    fn eleven_switch(&self, settings: &Settings, state: &State, cx: &mut Context<Self>) -> Div {
        let change = self.on(cx, |this, on: bool, _, cx| {
            let change = SetParams {
                enabled: Some(on),
                ..SetParams::default()
            };
            this.set_eleven("eleven", change, cx)
        });
        let mut switch =
            kit::Choice::switch("eleven", "Speak with ElevenLabs", settings.enabled, change)
                .disabled(settings.key.is_none())
                .error(self.refusal("eleven"));
        if settings.key.is_none() {
            switch = switch.hint("Add a key first.");
        }
        let part = layout::form()
            .child(layout::line(Gap::Small).child(state.status()))
            .child(
                layout::column(Gap::Small)
                    .child(named("eleven", switch))
                    .child(named("eleven-privacy", kit::Text::ui(PRIVACY))),
            );
        let part = match (&self.eleven.check, state) {
            (Some(Load::Ready(r)), State::Refused(reason)) => {
                let retry = self.press(cx, |this, _, cx| this.test_key(cx));
                let what = "The local voice speaks now, because ElevenLabs does not work";
                let mut notice = kit::Notice::error("eleven-error", what, &r.message, retry);
                if *reason == FallbackReason::BadKey {
                    notice = notice.or(self.replace_button("replace-bad", cx));
                }
                part.child(notice.inline())
            }
            (Some(Load::Failed(e)), State::KeyUnread) => {
                let retry = self.press(cx, |this, _, cx| this.test_key(cx));
                let what = "The local voice speaks now, because the key cannot be read";
                part.child(kit::Notice::error("eleven-error", what, e, retry).inline())
            }
            (_, State::NoCredits) => {
                let until = match &self.eleven.usage {
                    Load::Ready(u) => u.resets_at.map(crate::format::date_from_secs),
                    _ => None,
                };
                let until = until.map_or_else(String::new, |d| format!(" until {d}"));
                part.child(said(
                    Work::NeedsYou,
                    format!("No credits are left, so the local voice speaks{until}. More credits come from your plan at elevenlabs.io."),
                ))
            }
            _ => part,
        };
        let no_local = matches!(&self.voice.status, Load::Ready(s) if !s.local_voice);
        part.child(
            kit::Text::ui(
                "When ElevenLabs fails, the local voice speaks the same text, and AgentSI says why.",
            )
            .quiet(),
        )
        .children(
            self.eleven
                .last_failure
                .as_ref()
                .filter(|_| settings.enabled)
                .map(|m| said(Work::NeedsYou, format!("The last time: {m}"))),
        )
        .children(no_local.then(|| {
            layout::column(Gap::Small)
                .child(said(
                    Work::NeedsYou,
                    "The local voice is not downloaded, so nothing speaks then.",
                ))
                .child(
                    kit::Button::secondary("open-voice", "Open Voice")
                        .on_press(self.opener(Section::Voice, cx)),
                )
        }))
    }

    fn replace_button(&self, id: &'static str, cx: &mut Context<Self>) -> kit::Button {
        kit::Button::secondary(id, "Replace key").on_press(self.press(cx, |this, _, cx| {
            this.eleven.replaces = true;
            cx.notify();
        }))
    }

    fn eleven_key(
        &mut self,
        settings: &Settings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let section = kit::Section::new("API key");
        if settings.key.is_none() || self.eleven.replaces {
            // A remove can say that the keyring still holds the key.
            return section
                .children(problem(self.refusal("key")))
                .child(self.key_form(settings.key.is_some(), window, cx));
        }
        let place = match settings.key {
            Some(KeyPlace::File) => {
                "Your key is in a file that only you can read, because this system has no keyring."
            }
            _ => "Your key is in the keyring of your system.",
        };
        let testing = matches!(self.eleven.check, Some(Load::Loading));
        let test = self.press(cx, |this, _, cx| this.test_key(cx));
        let remove = self.press(cx, |this, _, cx| {
            this.eleven.asks_remove = true;
            cx.notify();
        });
        // With the switch on, a problem of the key shows above.
        let result = match &self.eleven.check {
            Some(Load::Ready(r)) if r.ok && r.reason.is_none() => {
                Some(said(Work::Done, r.message.clone()))
            }
            Some(Load::Ready(r)) if r.ok => Some(said(Work::NeedsYou, r.message.clone())),
            Some(Load::Ready(r)) if !settings.enabled => {
                Some(said(Work::Failed, r.message.clone()))
            }
            Some(Load::Failed(e)) if !settings.enabled => Some(said(Work::Failed, e.clone())),
            _ => None,
        };
        section
            .child(kit::Text::ui(place))
            .child(
                layout::line(Gap::Small)
                    .child(named(
                        "key-test",
                        kit::Button::secondary("key-test", "Test")
                            .loading(testing)
                            .on_press(test),
                    ))
                    .child(named("key-replace", self.replace_button("key-replace", cx)))
                    .child(named(
                        "key-remove",
                        kit::Button::quiet("key-remove", "Remove").on_press(remove),
                    )),
            )
            .children(result.map(|r| named("key-result", r)))
            .children(problem(self.refusal("key")))
    }

    fn key_form(&mut self, replaces: bool, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let line = match &self.eleven.typed {
            Some((line, _)) => line.clone(),
            None => {
                let line = kit::secret("Paste the key", window, cx);
                let taken = cx.subscribe_in(&line, window, |this, _, e, _, cx| {
                    if matches!(e, input::InputEvent::PressEnter { .. }) {
                        this.add_key(cx);
                    }
                });
                self.eleven.typed = Some((line.clone(), taken));
                line
            }
        };
        let storing = self.eleven.storing;
        let add = self.press(cx, |this, _, cx| this.add_key(cx));
        let label = if replaces {
            "Replace the key"
        } else {
            "Add key"
        };
        let cancel = |this: &Self, cx: &mut Context<Self>| {
            this.press(cx, |this, _, cx| this.forget_typed_key(cx))
        };
        let mut field = kit::Field::line("api-key", "ElevenLabs key", &line)
            .hint("AgentSI tests the key, stores it in the keyring of your system, and never shows it again. Your system can ask you to unlock the keyring.")
            .error(self.eleven.key_error.clone())
            .read_only(storing);
        if replaces && !storing {
            field = field.on_cancel(cancel(self, cx));
        }
        layout::form()
            .children((!replaces).then(|| {
                kit::Text::ui("You get a key at elevenlabs.io, in the settings of your account. It needs access to Text to Speech, Voices, Models and User.").quiet()
            }))
            .child(named("api-key", field))
            .child(
                layout::line(Gap::Small)
                    .child(named(
                        "key-add",
                        kit::Button::primary("key-add", label)
                            .loading(storing)
                            .on_press(add),
                    ))
                    .children(replaces.then(|| {
                        kit::Button::quiet("key-cancel", "Keep the present key")
                            .disabled(storing)
                            .on_press(cancel(self, cx))
                    })),
            )
    }

    fn remove_dialog(&self, cx: &mut Context<Self>) -> kit::Dialog {
        let close = |this: &Self, cx: &mut Context<Self>| {
            this.press(cx, |this, _, cx| {
                this.eleven.asks_remove = false;
                cx.notify();
            })
        };
        let remove = self.press(cx, |this, _, cx| this.remove_key(cx));
        kit::Dialog::new(
            "remove-key",
            "Remove the ElevenLabs key?",
            self.eleven.asks_remove,
        )
        .text("AgentSI deletes the key from this machine and speaks with the local voice. The voices that you chose stay.")
        .action(kit::Button::secondary("remove-no", "Keep it").on_press(close(self, cx)))
        .action(kit::Button::danger("remove-yes", "Remove the key").on_press(remove))
        .on_close(close(self, cx))
    }

    fn eleven_voices(&self, settings: &Settings, cx: &mut Context<Self>) -> impl IntoElement {
        let section = kit::Section::new("Voices");
        let voices = match &self.eleven.voices {
            Load::Loading => {
                return section
                    .child(kit::Notice::loading("eleven-voices", "Loading the voices").inline());
            }
            Load::Failed(e) => {
                let retry = self.press(cx, |this, _, cx| this.load_account_voices(cx));
                let what = "The voices did not load";
                return section
                    .child(kit::Notice::error("eleven-voices", what, e, retry).inline())
                    .child(layout::form().child(self.eleven_model(settings, cx)));
            }
            Load::Ready(v) => v,
        };
        let mut agents: Vec<String> = match &self.voices {
            Load::Ready(v) => v.roles.iter().map(|r| r.role.clone()).collect(),
            _ => Vec::new(),
        };
        for agent in settings.agents.keys() {
            if !agents.contains(agent) {
                agents.push(agent.clone());
            }
        }
        let mut rows = vec![self.eleven_voice(None, settings.default_voice.as_deref(), voices, cx)];
        rows.extend(agents.iter().map(|agent| {
            let own = settings.agents.get(agent).map(String::as_str);
            self.eleven_voice(Some(agent), own, voices, cx)
        }));
        section
            .child(kit::Text::ui("Each sample costs a few credits.").quiet())
            .children(problem(self.sample.error_of("eleven-")))
            .child(
                layout::form()
                    .child(self.eleven_model(settings, cx))
                    .children(rows),
            )
    }

    fn eleven_model(&self, settings: &Settings, cx: &mut Context<Self>) -> Div {
        let id = "eleven-model";
        let select = |names: Vec<String>, at| kit::Select::new(id, "Model", names, at);
        let models = match &self.eleven.models {
            Load::Loading => return named(id, select(Vec::new(), None).loading()),
            Load::Failed(e) => {
                let retry = self.press(cx, |this, _, cx| this.load_account_models(cx));
                return named(id, select(Vec::new(), None).error(e.clone(), retry));
            }
            Load::Ready(m) => m,
        };
        let mut ids: Vec<String> = models.iter().map(|m| m.id.clone()).collect();
        let mut names: Vec<String> = models
            .iter()
            .map(|m| {
                if m.speaks_language {
                    m.name.clone()
                } else {
                    format!("{}, not in your language", m.name)
                }
            })
            .collect();
        if !ids.contains(&settings.model) {
            ids.push(settings.model.clone());
            names.push(format!("{}, not in your account", settings.model));
        }
        let at = ids.iter().position(|m| *m == settings.model);
        let about = models
            .iter()
            .find(|m| m.id == settings.model)
            .map(|m| m.description.clone())
            .filter(|d| !d.is_empty());
        let choose = self.on(cx, move |this, i: usize, _, cx| {
            let change = SetParams {
                model: Some(ids[i].clone()),
                ..SetParams::default()
            };
            this.set_eleven("eleven-model", change, cx)
        });
        layout::column(Gap::Tight)
            .child(named(id, select(names, at).searchable().on_choose(choose)))
            .children(about.map(kit::Text::meta))
            .children(problem(self.refusal(id)))
    }

    /// The voice of an agent, or the default one. `own` is what the owner chose.
    fn eleven_voice(
        &self,
        agent: Option<&str>,
        own: Option<&str>,
        voices: &[Voice],
        cx: &mut Context<Self>,
    ) -> Div {
        let name = agent.unwrap_or(DEFAULT);
        let id = SharedString::from(format!("eleven-{name}"));
        let label = agent.map_or_else(|| "Default voice".to_string(), role_label);
        // An agent can also have the default voice, which is no id.
        let mut ids: Vec<Option<String>> = Vec::new();
        let mut names = Vec::new();
        if agent.is_some() {
            ids.push(None);
            names.push("The default voice".to_string());
        }
        ids.extend(voices.iter().map(|v| Some(v.id.clone())));
        names.extend(voices.iter().map(voice_label));
        let own = own.map(String::from);
        if own.is_some() && !ids.contains(&own) {
            names.push("A voice that your account does not have".into());
            ids.push(own.clone());
        }
        let at = ids.iter().position(|v| *v == own);
        let choose = {
            let (id, agent) = (id.clone(), agent.map(String::from));
            self.on(cx, move |this, i: usize, _, cx| {
                let mut change = SetParams::default();
                match &agent {
                    None => change.default_voice.clone_from(&ids[i]),
                    Some(agent) => {
                        change.agents.insert(agent.clone(), ids[i].clone());
                    }
                }
                this.set_eleven(id.clone(), change, cx)
            })
        };
        let select = kit::Select::new(id.clone(), label.clone(), names, at)
            .searchable()
            .on_choose(choose);
        layout::column(Gap::Tight)
            .child(self.with_sample(id.clone(), &label, name, false, select, cx))
            .children(problem(self.refusal(&id)))
    }

    fn eleven_usage(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let section = kit::Section::new("Use this month");
        match &self.eleven.usage {
            Load::Loading => {
                section.child(kit::Notice::loading("usage", "Loading the use").inline())
            }
            Load::Failed(e) => {
                let retry = self.press(cx, |this, _, cx| this.load_usage(cx));
                section
                    .child(kit::Notice::error("usage", "The use did not load", e, retry).inline())
            }
            Load::Ready(u) => {
                let again = u.resets_at.map_or_else(String::new, |t| {
                    format!(
                        " The count starts again on {}.",
                        crate::format::date_from_secs(t)
                    )
                });
                section.child(
                    layout::form()
                        .child(named(
                            "usage",
                            kit::Progress::new(
                                "Characters",
                                u.used,
                                u.limit,
                                format!("{} of {}", count(u.used), count(u.limit)),
                            )
                            .limit(),
                        ))
                        .child(
                            kit::Text::ui(format!(
                                "Your plan is {}.{again} The number is of your whole account, not only of AgentSI.",
                                u.plan
                            ))
                            .quiet(),
                        ),
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ElevenState, FallbackReason, KeyTestResult, Load, PRIVACY, Settings, State, UsageResult,
        count,
    };
    use serde_json::json;

    #[test]
    fn each_state_of_elevenlabs_has_its_own_words() {
        let settings = |on: bool, key: bool| -> Settings {
            serde_json::from_value(json!({
                "enabled": on, "text_leaves_machine": true, "privacy": PRIVACY,
                "key": key.then_some("keyring"), "model": "m", "default_voice": null, "agents": {}
            }))
            .unwrap()
        };
        let result = |ok, reason| {
            Some(Load::Ready(KeyTestResult {
                ok,
                reason,
                message: String::new(),
            }))
        };
        let mut e = ElevenState::default();
        assert_eq!(e.state(&settings(false, false)), State::NoKey);
        assert_eq!(e.state(&settings(false, true)), State::Off);
        assert_eq!(e.state(&settings(true, true)), State::Checks);
        e.check = result(true, None);
        assert_eq!(e.state(&settings(true, true)), State::Works);
        // A key with limits works, and its lists say what they cannot read.
        e.check = result(true, Some(FallbackReason::NotAllowed));
        assert_eq!(e.state(&settings(true, true)), State::Limited);
        e.check = result(true, None);
        let usage = |used| {
            Load::Ready(UsageResult {
                used,
                limit: 100,
                resets_at: None,
                plan: "free".into(),
            })
        };
        e.usage = usage(99);
        assert_eq!(e.state(&settings(true, true)), State::Works);
        e.usage = usage(100);
        assert_eq!(e.state(&settings(true, true)), State::NoCredits);
        for reason in [FallbackReason::BadKey, FallbackReason::Network] {
            e.check = result(false, Some(reason));
            assert_eq!(e.state(&settings(true, true)), State::Refused(reason));
        }
        e.check = Some(Load::Failed("locked".into()));
        assert_eq!(e.state(&settings(true, true)), State::KeyUnread);
    }

    #[test]
    fn a_large_number_has_commas() {
        for (n, text) in [
            (0, "0"),
            (999, "999"),
            (1000, "1,000"),
            (30_000, "30,000"),
            (1_234_567, "1,234,567"),
        ] {
            assert_eq!(count(n), text);
        }
    }
}
