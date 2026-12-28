//! The settings screen. It belongs to no product, and it does not know where the shell shows it.
//!
//! The list of the sections is at the left, or above in a narrow area. Each section has one
//! file. A section reads the core when it opens, so the others cost nothing.
//!
//! A choice applies at once. [`SettingsScreen::write`] sends the changes of the core one after
//! the other, and a refusal shows under its control, in the words of the core.

use std::collections::{BTreeMap, VecDeque};

use agentsi_proto::Event as _;
use agentsi_proto::Method;
use agentsi_proto::events::Lagged;
use agentsi_proto::models_api::{ModelsListResult, VoicesResult};
use agentsi_proto::rpc::Notification;
use agentsi_proto::settings_api::SettingsChanged;
use agentsi_proto::speech_api::VoiceSettings;
use agentsi_proto::vocabulary_api::VocabularyList;
use agentsi_ui::kit::layout::{self, said};
use agentsi_ui::kit::{self, Gap, Work};
use gpui_kit::*;

use super::parts::Load;
use crate::columns::{self, ScreenColumn};
use crate::features::{Feature, Features};
use crate::link::CallError;
use crate::model::CoreState;

mod alerts;
mod appearance;
mod data;
mod devices;
mod dictation;
mod elevenlabs;
mod git;
mod github;
mod health;
mod keep;
mod keys;
mod models;
mod old_layout;
mod sample;
#[cfg(test)]
mod shots;
mod terminal;
#[cfg(test)]
mod tests;
mod vocabulary;
mod voice;
mod you;

pub use dictation::DictationGlobal;

/// One page of the settings screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    You,
    Appearance,
    Terminal,
    Voice,
    ElevenLabs,
    Talk,
    Alerts,
    Keys,
    Git,
    GitHub,
    Health,
    Data,
    OldLayout,
}

impl Section {
    /// The sections in the order of the list.
    pub const ALL: [Section; 13] = [
        Section::You,
        Section::Appearance,
        Section::Terminal,
        Section::Voice,
        Section::ElevenLabs,
        Section::Talk,
        Section::Alerts,
        Section::Keys,
        Section::Git,
        Section::GitHub,
        Section::Health,
        Section::Data,
        Section::OldLayout,
    ];

    /// The word in the saved layout.
    pub const fn id(self) -> &'static str {
        match self {
            Section::You => "you",
            Section::Appearance => "appearance",
            Section::Terminal => "terminal",
            Section::Voice => "voice",
            Section::ElevenLabs => "elevenlabs",
            Section::Talk => "talk",
            Section::Alerts => "alerts",
            Section::Keys => "keys",
            Section::Git => "git",
            Section::GitHub => "github",
            Section::Health => "health",
            Section::Data => "data",
            Section::OldLayout => "old-layout",
        }
    }

    pub const fn title(self) -> &'static str {
        match self {
            Section::You => "You",
            Section::Appearance => "Appearance",
            Section::Terminal => "Terminal",
            Section::Voice => "Voice",
            Section::ElevenLabs => "ElevenLabs",
            Section::Talk => "Dictate and Talk",
            Section::Alerts => "Alerts",
            Section::Keys => "Keys",
            Section::Git => "Git",
            Section::GitHub => "GitHub",
            Section::Health => "Health",
            Section::Data => "Data",
            Section::OldLayout => "Old layout",
        }
    }

    /// The one purpose of the section.
    const fn about(self) -> &'static str {
        match self {
            Section::You => "The name and the language that your agents use for you.",
            Section::Appearance => "How AgentSI looks.",
            Section::Terminal => "How each terminal looks and works.",
            Section::Voice => "How AgentSI speaks to you.",
            Section::ElevenLabs => "A second voice, from a service on the internet.",
            Section::Talk => "How you speak to AgentSI.",
            Section::Alerts => "How AgentSI tells you that something needs you.",
            Section::Keys => "The keys of the window. A new key works at once.",
            Section::Git => "The git config that AgentSI gives to git in each project.",
            Section::GitHub => "What AgentSI asks GitHub.",
            Section::Health => "The programs that AgentSI needs on this machine.",
            Section::Data => "Where your data is, its backups, and how to delete it.",
            Section::OldLayout => {
                "Choices of the present layout. They go when the new layout comes."
            }
        }
    }

    /// The section of a word in the saved layout, also of a version before this one.
    pub fn from_id(id: &str) -> Option<Section> {
        Section::ALL
            .into_iter()
            .find(|s| s.id() == id)
            .or(match id {
                "owner" => Some(Section::You),
                "fonts" => Some(Section::Appearance),
                "voice-models" | "voices" => Some(Section::Voice),
                "vocabulary" | "dictation-key" => Some(Section::Talk),
                "features" => Some(Section::OldLayout),
                _ => None,
            })
    }

    /// The sections that this app shows. A section of a feature page needs its toggle.
    pub fn shown(cx: &App) -> Vec<Section> {
        Section::shown_with(None, cx)
    }

    /// `shown`, and `open` too when only its feature toggle hides it: a section that the
    /// palette opened, or that was open when its toggle went off, stays.
    pub fn shown_with(open: Option<Section>, cx: &App) -> Vec<Section> {
        let features = Features::get(cx);
        Section::ALL
            .into_iter()
            .filter(|s| open == Some(*s) || Feature::of_section(*s).is_none_or(|f| features.on(f)))
            .collect()
    }
}

/// The section that the owner opened last. The shell saves it in the saved layout, and a new
/// settings screen opens at it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpenedSection(pub Section);

impl Global for OpenedSection {}

/// Carries the events of the models, of the voice and of the settings from the shell to the
/// settings screens. They skip `CoreState`, so a download redraws no other view.
pub struct SettingsFeed;

impl EventEmitter<Notification> for SettingsFeed {}

impl SettingsFeed {
    pub fn takes(n: &Notification) -> bool {
        n.method.starts_with("models.")
            || n.method.starts_with("voice.")
            || n.method == SettingsChanged::NAME
            || n.method == Lagged::NAME
    }
}

/// The feed of this window, set by the shell.
pub struct SettingsFeedGlobal(pub Entity<SettingsFeed>);

impl Global for SettingsFeedGlobal {}

/// The words of a refusal: what the core says, and what to do.
fn why(e: &CallError) -> String {
    match e {
        CallError::Rpc(e) => format!("{} {}", e.message, e.data.hint).trim_end().into(),
        CallError::Link(e) => format!("AgentSI does not reach its core: {e}."),
    }
}

/// The line of a problem, when there is one.
fn problem(text: Option<impl Into<SharedString>>) -> Option<Div> {
    text.map(|t| said(Work::Failed, t))
}

/// A name for the tests. In the app it is only the element.
fn named(name: impl Into<SharedString>, el: impl IntoElement) -> Div {
    let name = name.into();
    div()
        .debug_selector(move || name.to_string())
        .min_w_0()
        .child(el)
}

/// The place of `now` in `list`. A value that the list does not have goes in at its place, so
/// the owner sees each value that the CLI can set.
fn with_current<T: PartialOrd + Copy>(list: &[T], now: T) -> (Vec<T>, usize) {
    let mut all = list.to_vec();
    let at = match all.iter().position(|v| *v == now) {
        Some(at) => at,
        None => {
            let at = all.iter().position(|v| *v > now).unwrap_or(all.len());
            all.insert(at, now);
            at
        }
    };
    (all, at)
}

type Write = Box<dyn FnOnce(&mut SettingsScreen, &mut Context<SettingsScreen>)>;

pub struct SettingsScreen {
    core: Entity<CoreState>,
    /// The section in view.
    section: Section,
    /// The page takes it when the screen opens, and while a key row waits.
    focus: FocusHandle,
    /// The position of the page. Each section starts with a new one, at its top.
    scroll: ScrollHandle,
    /// Why the last change of a control did not apply, by the name of the control.
    refused: BTreeMap<SharedString, String>,
    /// The changes that wait for the one before them. The core runs two calls at once, so this
    /// keeps their order.
    writes: VecDeque<Write>,
    writing: bool,
    you: you::YouState,
    fonts: appearance::FontsState,
    terminal: terminal::TerminalState,
    voice: voice::VoiceState,
    voices: Load<VoicesResult>,
    models: models::ModelsState,
    keep: keep::KeepState,
    sample: sample::SampleState,
    eleven: elevenlabs::ElevenState,
    devices: devices::DevicesState,
    /// The dictation keys. None where the app has no `DictationEnv`: macOS.
    dictation: Option<dictation::DictationKey>,
    vocab: Load<VocabularyList>,
    vocab_form: vocabulary::VocabState,
    keys: keys::KeysState,
    git: git::GitState,
    /// The GitHub switch.
    github: Load<bool>,
    health: health::HealthState,
    clear: data::ClearState,
    _inputs: Vec<Subscription>,
    _feed: Option<Subscription>,
    _columns: Subscription,
}

impl SettingsScreen {
    pub fn new(core: Entity<CoreState>, cx: &mut Context<Self>) -> Self {
        let feed = cx.try_global::<SettingsFeedGlobal>().map(|f| f.0.clone());
        let mut screen = SettingsScreen {
            core,
            section: cx
                .try_global::<OpenedSection>()
                .map_or(Section::ALL[0], |s| s.0),
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            refused: BTreeMap::new(),
            writes: VecDeque::new(),
            writing: false,
            you: you::YouState::default(),
            fonts: appearance::FontsState::default(),
            terminal: terminal::TerminalState::default(),
            voice: voice::VoiceState::default(),
            voices: Load::Loading,
            models: models::ModelsState::default(),
            keep: keep::KeepState::default(),
            sample: sample::SampleState::default(),
            eleven: elevenlabs::ElevenState::default(),
            devices: devices::DevicesState::default(),
            dictation: cx
                .try_global::<DictationGlobal>()
                .cloned()
                .map(dictation::DictationKey::new),
            vocab: Load::Loading,
            vocab_form: vocabulary::VocabState::default(),
            keys: keys::KeysState::default(),
            git: git::GitState::default(),
            github: Load::Loading,
            health: health::HealthState::default(),
            clear: data::ClearState::default(),
            _inputs: Vec::new(),
            _feed: feed
                .map(|f| cx.subscribe(&f, |this, _, n: &Notification, cx| this.on_event(n, cx))),
            _columns: columns::observe(cx),
        };
        screen.reload(cx);
        screen
    }

    /// The page takes the focus, so the page keys reach it.
    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    /// Shows `section` from its top, and keeps it for the next start.
    pub fn open_section(&mut self, section: Section, cx: &mut Context<Self>) {
        if self.section != section {
            self.leave(cx);
            self.section = section;
            self.scroll = ScrollHandle::new();
            self.reload(cx);
        }
        if cx.try_global::<OpenedSection>() != Some(&OpenedSection(section)) {
            cx.set_global(OpenedSection(section));
        }
        cx.notify();
    }

    /// The section goes out of view. A key capture ends, and a typed API key goes.
    fn leave(&mut self, cx: &mut Context<Self>) {
        self.cancel_captures(cx);
        self.forget_typed_key(cx);
        self.stop_sample(cx);
        self.refused.clear();
    }

    /// The dock shows or hides the screen. A hidden screen takes no key.
    pub fn show(&mut self, shown: bool, cx: &mut Context<Self>) {
        if !shown {
            self.leave(cx);
        }
    }

    /// Reads what the section in view shows. The old content stays until the answer.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        match self.section {
            Section::You => self.load_you(cx),
            Section::Voice => {
                self.load_you(cx);
                self.load_voice(cx);
                self.load_devices(cx);
                self.load_models(cx);
                self.load_keep(cx);
            }
            Section::ElevenLabs => {
                self.load_voice(cx);
                self.load_eleven(cx);
            }
            Section::Talk => {
                self.load_voice(cx);
                self.load_devices(cx);
                self.load_vocabulary(cx);
                self.refresh_dictation(cx);
            }
            Section::Git => self.load_git(cx),
            Section::GitHub => self.load_github(cx),
            Section::Health => self.check_health(cx),
            Section::Data => self.load_root(cx),
            Section::Appearance
            | Section::Terminal
            | Section::Alerts
            | Section::Keys
            | Section::OldLayout => {}
        }
    }

    fn on_event(&mut self, n: &Notification, cx: &mut Context<Self>) {
        if n.method == Lagged::NAME {
            // The end of a sample can be among the lost events.
            self.stop_sample(cx);
            self.reload(cx);
        } else if n.method.starts_with("models.") {
            self.on_model_event(n, cx);
        } else if n.method == VoiceSettings::NAME || n.method == SettingsChanged::NAME {
            // The answer of a change of this screen reads the values too.
            if !self.writing {
                self.reread(cx);
            }
        } else {
            self.on_play_event(n, cx);
        }
    }

    /// Reads the values that another program, or a change of this screen, changed.
    fn reread(&mut self, cx: &mut Context<Self>) {
        match self.section {
            Section::You => self.load_you(cx),
            Section::Voice => {
                self.load_you(cx);
                self.load_voice(cx);
            }
            Section::Talk => self.load_voice(cx),
            Section::ElevenLabs => {
                self.load_voice(cx);
                self.reread_eleven(cx);
            }
            Section::GitHub => self.load_github(cx),
            _ => {}
        }
    }

    /// Calls the core. The answer comes back to the screen, and the screen draws.
    fn ask<M: Method>(
        &self,
        params: &M::Params,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, Result<M::Result, String>, &mut Context<Self>) + 'static,
    ) where
        M::Result: 'static,
    {
        let call = self.core.read(cx).link.call::<M>(params);
        cx.spawn(async move |this, cx| {
            let result = call.await.map_err(|e| why(&e));
            let _ = this.update(cx, |this, cx| {
                then(this, result, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Sends a change of the control `control`, after the changes before it. The screen shows
    /// the new value already. A refusal shows under the control. After the last change the
    /// screen reads what the core has.
    fn write<M: Method>(
        &mut self,
        control: impl Into<SharedString>,
        params: M::Params,
        cx: &mut Context<Self>,
    ) where
        M::Params: 'static,
        M::Result: 'static,
    {
        let control = control.into();
        self.refused.remove(&control);
        self.writes.push_back(Box::new(move |this, cx| {
            this.ask::<M>(&params, cx, move |this, result, cx| {
                if let Err(e) = result {
                    this.refused.insert(control, e);
                }
                this.next_write(cx);
            });
        }));
        if !self.writing {
            self.next_write(cx);
        }
        cx.notify();
    }

    fn next_write(&mut self, cx: &mut Context<Self>) {
        let next = self.writes.pop_front();
        let was = std::mem::replace(&mut self.writing, next.is_some());
        match next {
            Some(write) => write(self, cx),
            None if was => self.reread(cx),
            None => {}
        }
    }

    fn refusal(&self, control: &str) -> Option<String> {
        self.refused.get(control).cloned()
    }

    /// The list of the sections, and the guide.
    fn nav(&self, shown: &[Section], cx: &mut Context<Self>) -> Div {
        let mut rows = kit::Rows::new("settings-nav", "Sections of the settings")
            .scrolls()
            .rows(shown.iter().map(|&s| {
                kit::Row::new(s.id(), s.title())
                    .selected(s == self.section)
                    .on_open(self.opener(s, cx))
            }));
        if Features::get(cx).on(Feature::Guide) {
            rows = rows.row(
                kit::Row::new("guide", "Guide")
                    .icon(kit::Icon::Book)
                    .on_open(|window, cx| {
                        window.dispatch_action(Box::new(crate::actions::OpenGuide), cx)
                    }),
            );
        }
        layout::area()
            .debug_selector(|| "settings-nav".into())
            .size_full()
            // The page keys scroll the section from the list too. The list has Home and End.
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                if kit::scroll_page(&this.scroll, &e.keystroke, window) {
                    cx.stop_propagation();
                }
            }))
            .child(kit::Text::title("Settings"))
            .child(div().flex_1().min_h_0().child(rows))
    }

    fn opener(
        &self,
        section: Section,
        cx: &mut Context<Self>,
    ) -> impl Fn(&mut Window, &mut App) + 'static + use<> {
        let this = cx.weak_entity();
        move |_, cx| {
            let _ = this.update(cx, |this, cx| this.open_section(section, cx));
        }
    }

    /// The content of the section in view.
    fn content(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        match self.section {
            Section::You => self.you_section(window, cx),
            Section::Appearance => self.appearance_section(cx),
            Section::Terminal => self.terminal_section(window, cx),
            Section::Voice => self.voice_section(window, cx),
            Section::ElevenLabs => self.eleven_section(window, cx),
            Section::Talk => self.talk_section(window, cx),
            Section::Alerts => self.alerts_section(cx),
            Section::Keys => self.keys_section(window, cx),
            Section::Git => self.git_section(window, cx),
            Section::GitHub => self.github_section(cx),
            Section::Health => self.health_section(cx),
            Section::Data => self.data_section(window, cx),
            Section::OldLayout => self.old_layout_section(cx),
        }
    }

    /// A function for a control, which changes the screen.
    fn on<T: 'static, F>(
        &self,
        cx: &mut Context<Self>,
        f: F,
    ) -> impl Fn(T, &mut Window, &mut App) + 'static + use<T, F>
    where
        F: Fn(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    {
        let this = cx.weak_entity();
        move |value, window, cx| {
            let _ = this.update(cx, |this, cx| f(this, value, window, cx));
        }
    }

    /// The same for a button.
    fn press<F>(
        &self,
        cx: &mut Context<Self>,
        f: F,
    ) -> impl Fn(&mut Window, &mut App) + 'static + use<F>
    where
        F: Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    {
        let on = self.on(cx, move |this, (), window, cx| f(this, window, cx));
        move |window, cx| on((), window, cx)
    }

    /// Runs `f` with the text of `line` when the owner presses Enter or leaves the field.
    fn on_text(
        &mut self,
        line: &kit::Line,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl Fn(&mut Self, String, &mut Context<Self>) + 'static,
    ) {
        use gpui_kit::component::input::InputEvent;
        let taken = cx.subscribe_in(line, window, move |this, line, e: &InputEvent, _, cx| {
            if matches!(e, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                let text = line.read(cx).value().trim().to_string();
                f(this, text, cx);
            }
        });
        self._inputs.push(taken);
    }
}

impl Render for SettingsScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shown = Section::shown_with(Some(self.section), cx);
        let now = self.section;
        let nav = columns::screen_column(ScreenColumn::SettingsNav, self.nav(&shown, cx), cx);
        let picked = {
            let shown = shown.clone();
            self.on(cx, move |this, i: usize, _, cx| {
                this.open_section(shown[i], cx)
            })
        };
        let narrow = kit::Select::new(
            "settings-section",
            "Settings",
            shown.iter().map(|s| s.title()),
            shown.iter().position(|s| *s == now),
        )
        .on_choose(picked);
        let content = self.content(window, cx);
        let page = kit::Page::new(now.id())
            .focus(&self.focus)
            .scroll(&self.scroll)
            .child(
                layout::column(Gap::Small)
                    .child(kit::Text::title(now.title()))
                    .child(kit::Text::ui(now.about()).quiet()),
            )
            .child(content);
        let page = div()
            .debug_selector(move || format!("settings-page:{}", now.id()))
            .size_full()
            .child(page);
        let root = div()
            .id("settings")
            .debug_selector(|| "settings-root".into())
            .size_full()
            // A click outside the row that waits ends the capture.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.cancel_captures(cx)),
            );
        columns::on_column_drag(root, ScreenColumn::SettingsNav, cx).child(kit::Sides::new(
            "settings-sides",
            nav,
            narrow,
            page,
        ))
    }
}
