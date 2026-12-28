//! Images of each section and state, light and dark, with no display. They are for people and
//! agents to look at. No test compares them. How to make them:
//! `docs/specs/redesign-u4-settings.md`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use agentsi_ui::appearance::{Appearance, ColorTheme, Motion};
use agentsi_ui::kit::{Assets, preview};
use agentsi_ui::tokens::font;
use gpui::{AppContext as _, HeadlessAppContext, Pixels};
use gpui_kit::component::Root;
use gpui_kit::{Context, Entity, Window};
use gpui_renderer_wgpu::CosmicTextSystem;
use serde_json::{Value, json};

use super::devices::{Device, Devices};
use super::dictation::{DictationEnv, DictationGlobal};
use super::{Load, OpenedSection, Section, SettingsScreen};
use crate::dictation_bind::{Bind, CoreCall, Form, Hyprctl, Mode, Setup as BindSetup};
use crate::link::Link;
use crate::model::CoreState;

type Fill = fn(&mut SettingsScreen, &mut Window, &mut Context<SettingsScreen>);

/// A state of a section: its name and what the core said.
struct Shot {
    section: Section,
    state: &'static str,
    fill: Fill,
}

fn of<T: serde::de::DeserializeOwned>(v: Value) -> T {
    serde_json::from_value(v).unwrap()
}

fn ready<T: serde::de::DeserializeOwned>(v: Value) -> Load<T> {
    Load::Ready(of(v))
}

fn failed<T>() -> Load<T> {
    Load::Failed("AgentSI does not reach its core: the core closed the connection.".into())
}

fn status(language: &str, engine: &str) -> Value {
    json!({"pill": true, "local_voice": true, "espeak": true, "language": language,
        "engine": engine, "speed": 1.25, "now": null})
}

fn voices() -> Value {
    json!({"source": "built-in", "lang": "en-us", "default": "kokoro:af_heart",
        "roles": [
            {"role": "dev", "voice": "kokoro:am_adam"},
            {"role": "pm", "voice": "kokoro:af_heart"},
            {"role": "qa", "voice": "piper:en_US-amy", "note": "Not a Kokoro voice. The pill speaks with the default voice kokoro:af_heart."},
            {"role": "scout", "voice": "kokoro:af_aoede"},
            {"role": "social", "voice": "kokoro:af_sarah"}],
        "choices": ["kokoro:af_aoede", "kokoro:af_heart", "kokoro:af_sarah", "kokoro:am_adam"]})
}

fn owner(s: &mut SettingsScreen, language: &str, cx: &mut Context<SettingsScreen>) {
    let r = of(json!({"owner": {"name": "Ana Lovelace", "language": language}, "products": []}));
    s.you_loaded(Ok(r), cx);
}

fn voice(s: &mut SettingsScreen, _: &mut Window, cx: &mut Context<SettingsScreen>) {
    owner(s, "English", cx);
    s.voice.status = ready(status("en", "local"));
    s.voices = ready(voices());
    s.keep.set_for_shot();
    let device = |id: &str, name: &str| Device {
        id: id.into(),
        name: name.into(),
    };
    s.devices = Load::Ready(Devices {
        input: vec![device("alsa:a", "Built-in Audio Analog Stereo")],
        output: vec![device("alsa:b", "USB Headset")],
    });
    let model = |id: &str, name: &str, kind: &str, size: u64, state: Value| {
        let mut m = json!({"id": id, "name": name, "kind": kind, "license": "Apache-2.0",
            "description": "Speech to text, 25 European languages.", "size": size});
        m.as_object_mut()
            .unwrap()
            .extend(state.as_object().unwrap().clone());
        m
    };
    s.models.list = ready(
        json!({"root": "/home/ana/.local/share/agentsi/models", "models": [
            model("kokoro", "Kokoro 82M v1.0", "speech-out", 353_000_000, json!({"state": "downloaded"})),
            model("v3", "Parakeet TDT 0.6B v3, int8", "speech-in", 670_000_000, json!({"state": "downloading", "bytes": 268_000_000, "total": 670_000_000, "verifying": false})),
            model("v2", "Parakeet TDT 0.6B v2, int8", "speech-in", 660_000_000, json!({"state": "error", "error": "network", "message": "The download stopped. Check the network."})),
        ]}),
    );
}

fn voice_first(s: &mut SettingsScreen, window: &mut Window, cx: &mut Context<SettingsScreen>) {
    voice(s, window, cx);
    owner(s, "Portuguese", cx);
    let mut v = status("en", "elevenlabs");
    v["pill"] = false.into();
    v["espeak"] = false.into();
    v["language_note"] = "The local voice does not speak Portuguese. It speaks English.".into();
    s.voice.status = ready(v);
    s.models.list = ready(
        json!({"root": "/home/ana/.local/share/agentsi/models", "models": [
            {"id": "kokoro", "name": "Kokoro 82M v1.0", "kind": "speech-out", "license": "Apache-2.0",
             "description": "Text to speech.", "size": 353_000_000, "state": "missing"},
            {"id": "v3", "name": "Parakeet TDT 0.6B v3, int8", "kind": "speech-in", "license": "CC-BY-4.0",
             "description": "Speech to text.", "size": 670_000_000, "state": "partial", "bytes": 120_000_000}
        ]}),
    );
}

fn voice_failed(s: &mut SettingsScreen, window: &mut Window, cx: &mut Context<SettingsScreen>) {
    voice(s, window, cx);
    s.voice.status = failed();
    s.voices = failed();
    s.models.list = failed();
    s.devices = Load::Failed("The sound system does not answer.".into());
}

/// ElevenLabs with a key, on, and what the account gives.
fn eleven(s: &mut SettingsScreen, _: &mut Window, _: &mut Context<SettingsScreen>) {
    s.voice.status = ready(status("en", "elevenlabs"));
    s.voices = ready(voices());
    s.eleven.settings = ready(eleven_settings(true, Some("keyring")));
    s.eleven.check = Some(ready(
        json!({"ok": true, "message": "The key works. The plan is creator."}),
    ));
    s.eleven.voices = ready(json!([
        {"id": "v-ana", "name": "Ana", "category": "premade", "labels": "female, young, latin american"},
        {"id": "v-mia", "name": "Mia", "category": "premade", "labels": "female, warm, british"}]));
    s.eleven.models = ready(json!([
        {"id": "eleven_flash_v2_5", "name": "Eleven Flash v2.5", "description": "The fastest one, in 32 languages.", "speaks_language": true}]));
    s.eleven.usage = ready(
        json!({"used": 12_345, "limit": 100_000, "resets_at": 1_801_000_000, "plan": "creator"}),
    );
}

fn eleven_settings(on: bool, key: Option<&str>) -> Value {
    json!({"enabled": on, "text_leaves_machine": true, "privacy": "", "key": key,
        "model": "eleven_flash_v2_5", "default_voice": "v-ana", "agents": {"dev": "v-mia"}})
}

fn eleven_no_key(s: &mut SettingsScreen, w: &mut Window, cx: &mut Context<SettingsScreen>) {
    eleven(s, w, cx);
    s.eleven.settings = ready(eleven_settings(false, None));
    s.eleven.check = None;
}

fn eleven_off(s: &mut SettingsScreen, w: &mut Window, cx: &mut Context<SettingsScreen>) {
    eleven(s, w, cx);
    s.eleven.settings = ready(eleven_settings(false, Some("file")));
}

fn eleven_refused(s: &mut SettingsScreen, reason: &str, message: &str) {
    s.eleven.check = Some(ready(
        json!({"ok": false, "reason": reason, "message": message}),
    ));
}

fn eleven_bad_key(s: &mut SettingsScreen, w: &mut Window, cx: &mut Context<SettingsScreen>) {
    eleven(s, w, cx);
    eleven_refused(s, "bad_key", "ElevenLabs does not accept the key.");
}

fn eleven_no_network(s: &mut SettingsScreen, w: &mut Window, cx: &mut Context<SettingsScreen>) {
    eleven(s, w, cx);
    eleven_refused(
        s,
        "network",
        "ElevenLabs did not answer. Check the network.",
    );
    let mut v = status("en", "elevenlabs");
    v["local_voice"] = false.into();
    s.voice.status = ready(v);
}

fn eleven_locked(s: &mut SettingsScreen, w: &mut Window, cx: &mut Context<SettingsScreen>) {
    eleven(s, w, cx);
    s.eleven.check = Some(Load::Failed(
        "The keyring is locked. Unlock the keyring of your system, then try again.".into(),
    ));
}

fn eleven_no_credits(s: &mut SettingsScreen, w: &mut Window, cx: &mut Context<SettingsScreen>) {
    eleven(s, w, cx);
    s.eleven.usage =
        ready(json!({"used": 10_000, "limit": 10_000, "resets_at": 1_801_000_000, "plan": "free"}));
    s.eleven.fell_back(&of(
        json!({"play": "p", "part": 0, "sentence": 0, "reason": "quota",
        "message": "No ElevenLabs credits are left. The local voice speaks."}),
    ));
}

fn eleven_loading(s: &mut SettingsScreen, w: &mut Window, cx: &mut Context<SettingsScreen>) {
    eleven(s, w, cx);
    s.eleven.voices = Load::Loading;
    s.eleven.models = Load::Loading;
    s.eleven.usage = Load::Loading;
}

fn eleven_checks(s: &mut SettingsScreen, w: &mut Window, cx: &mut Context<SettingsScreen>) {
    eleven(s, w, cx);
    s.eleven.check = Some(Load::Loading);
}

fn eleven_lists_failed(s: &mut SettingsScreen, w: &mut Window, cx: &mut Context<SettingsScreen>) {
    eleven(s, w, cx);
    let why = "The key or the plan does not allow this. Allow Text to Speech, Voices, Models and User in the settings of the key at ElevenLabs.";
    s.eleven.check = Some(ready(json!({"ok": true, "reason": "not_allowed",
        "message": "The key works, with limits. AgentSI needs its access to Text to Speech, Voices, Models and User."})));
    s.eleven.voices = Load::Failed(why.into());
    s.eleven.models = Load::Failed(why.into());
    s.eleven.usage = Load::Failed(why.into());
}

fn eleven_replace(s: &mut SettingsScreen, w: &mut Window, cx: &mut Context<SettingsScreen>) {
    eleven(s, w, cx);
    s.eleven
        .replace_for_shot("ElevenLabs does not accept the key. It was not stored.");
}

fn eleven_remove(s: &mut SettingsScreen, w: &mut Window, cx: &mut Context<SettingsScreen>) {
    eleven(s, w, cx);
    s.eleven.ask_remove_for_shot();
}

fn talk(s: &mut SettingsScreen, w: &mut Window, cx: &mut Context<SettingsScreen>) {
    voice(s, w, cx);
    s.vocab = ready(json!({"path": "", "entries": [
        {"term": "AgentSI", "heard": ["Agent C", "Agent see"]},
        {"term": "Lumen", "heard": []}]}));
}

fn git(s: &mut SettingsScreen, _: &mut Window, _: &mut Context<SettingsScreen>) {
    s.git.table = ready(json!([
        {"key": "user.email", "value": "ana@example.com"},
        {"key": "core.sshCommand", "value": "ssh -i ~/.ssh/a_key_with_a_long_name_for_the_work_account -o IdentitiesOnly=yes"}]));
}

fn health(s: &mut SettingsScreen, _: &mut Window, cx: &mut Context<SettingsScreen>) {
    let check = |name: &str, level: &str, status: &str, detail: &str, blocks: &str| json!({"name": name, "level": level, "status": status, "detail": detail, "blocks": blocks});
    let checks = json!([
        check("git", "required", "ok", "git version 2.51.0", ""),
        check(
            "claude",
            "required",
            "missing",
            "",
            "meetings, stories and chat"
        ),
        check(
            "database",
            "required",
            "fail",
            "the last backup is 9 days old",
            "backups"
        ),
        check("gh", "optional", "missing", "", "checks and pull requests"),
        check("espeak-ng", "optional", "ok", "1.52", "")
    ]);
    s.finish_health(Ok(of(checks)), cx);
}

fn data(s: &mut SettingsScreen, _: &mut Window, cx: &mut Context<SettingsScreen>) {
    s.core.update(cx, |c, _| {
        c.products = of(json!([
            {"id": "lumen", "name": "Lumen", "path": null, "archived": false}]))
    });
    s.data_for_shot(false, cx);
}

fn data_question(s: &mut SettingsScreen, w: &mut Window, cx: &mut Context<SettingsScreen>) {
    data(s, w, cx);
    s.data_for_shot(true, cx);
}

fn nothing(_: &mut SettingsScreen, _: &mut Window, _: &mut Context<SettingsScreen>) {}

fn all() -> Vec<Shot> {
    let shot = |section, state, fill: Fill| Shot {
        section,
        state,
        fill,
    };
    vec![
        shot(Section::You, "", |s, _, cx| owner(s, "Spanish", cx)),
        shot(Section::You, "failed", |s, _, cx| {
            s.you_loaded(Err("The core does not answer.".into()), cx)
        }),
        shot(Section::Appearance, "", nothing),
        shot(Section::Terminal, "", nothing),
        shot(Section::Voice, "", voice),
        shot(Section::Voice, "first-start", voice_first),
        shot(Section::Voice, "failed", voice_failed),
        shot(Section::ElevenLabs, "", eleven),
        shot(Section::ElevenLabs, "no-key", eleven_no_key),
        shot(Section::ElevenLabs, "off", eleven_off),
        shot(Section::ElevenLabs, "bad-key", eleven_bad_key),
        shot(Section::ElevenLabs, "locked", eleven_locked),
        shot(Section::ElevenLabs, "no-credits", eleven_no_credits),
        shot(Section::ElevenLabs, "no-network", eleven_no_network),
        shot(Section::ElevenLabs, "checks", eleven_checks),
        shot(Section::ElevenLabs, "loading", eleven_loading),
        shot(Section::ElevenLabs, "limited-key", eleven_lists_failed),
        shot(Section::ElevenLabs, "replace", eleven_replace),
        shot(Section::ElevenLabs, "remove", eleven_remove),
        shot(Section::Talk, "", talk),
        shot(Section::Alerts, "", nothing),
        shot(Section::Keys, "", nothing),
        shot(Section::Git, "", git),
        shot(Section::GitHub, "", |s, _, _| s.github = Load::Ready(true)),
        shot(Section::Health, "", health),
        shot(Section::Data, "", data),
        shot(Section::Data, "question", data_question),
        shot(Section::OldLayout, "", nothing),
    ]
}

/// A desktop that holds the dictation key, and gives the key of Talk to another program.
struct Desktop;

impl Hyprctl for Desktop {
    fn binds(&self) -> Result<Vec<Bind>, String> {
        let bind = |key: &str, description: &str| Bind {
            key: key.into(),
            modmask: 64,
            description: description.into(),
            dispatcher: "__lua".into(),
            arg: "1".into(),
            mouse: false,
        };
        Ok(vec![
            bind("F10", crate::dictation_bind::DESCRIPTION),
            bind("F9", "Open the calculator"),
        ])
    }
    fn reload(&self) -> Result<(), String> {
        Ok(())
    }
    fn eval(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
}

/// The width, and the px added to each text size.
const WIDE: (f32, i8) = (1180., 0);

fn number(name: &str, or: f32) -> f32 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(or)
}

#[test]
fn write_the_images() {
    let Some(dir) = std::env::var_os("AGENTSI_SHOTS").map(PathBuf::from) else {
        return;
    };
    let only = std::env::var("AGENTSI_SHOTS_ONLY").unwrap_or_default();
    let width = number("AGENTSI_SHOTS_WIDTH", WIDE.0);
    let text_offset = number("AGENTSI_SHOTS_TEXT", f32::from(WIDE.1)) as i8;
    std::fs::create_dir_all(&dir).unwrap();
    let mut cx = HeadlessAppContext::with_platform(
        Arc::new(CosmicTextSystem::new(font::UI)),
        Arc::new(Assets),
        gpui_platform::current_headless_renderer,
    );
    let hypr = std::env::temp_dir().join(format!("agentsi-shots-{}/agentsi", std::process::id()));
    cx.update(|cx| {
        agentsi_ui::init(cx);
        std::fs::create_dir_all(&hypr).unwrap();
        let keys = hypr.join("keys.toml");
        let text = "[app]\nroles = \"ctrl-alt-r\"\n[dictation]\nkey = \"SUPER + F10\"\n[conversation]\nkey = \"SUPER + F9\"\n";
        std::fs::write(&keys, text).unwrap();
        crate::actions::bind_from(cx, Some(crate::shelf::Doc::file(&keys)));
        Motion::Reduced.apply(cx);
        Appearance { text_offset }.apply(cx);
        cx.set_global(DictationGlobal::Ready(DictationEnv {
            setup: BindSetup {
                mode: Mode::Hold,
                converse: None,
                form: Form::Lua,
                dir: hypr.clone(),
                core: CoreCall {
                    bin: "/usr/bin/agentsi-core".into(),
                    socket: None,
                },
            },
            hyprctl: Arc::new(Desktop),
        }));
    });
    let mut count = 0;
    for (name, theme) in [("light", ColorTheme::Light), ("dark", ColorTheme::Dark)] {
        cx.update(|cx| theme.apply(cx));
        for shot in all() {
            let state = if shot.state.is_empty() {
                shot.section.id().to_string()
            } else {
                format!("{}-{}", shot.section.id(), shot.state)
            };
            if !state.contains(&only) {
                continue;
            }
            let file = dir.join(format!("{state}-{name}.png"));
            // The first draw measures the page.
            let height = shoot(&mut cx, &shot, width, 900., None);
            shoot(&mut cx, &shot, width, height, Some(&file));
            count += 1;
        }
    }
    println!("{count} images in {}", dir.display());
}

/// Draws one state, and gives the height that shows the whole page.
fn shoot(
    cx: &mut HeadlessAppContext,
    shot: &Shot,
    width: f32,
    height: f32,
    path: Option<&Path>,
) -> f32 {
    cx.update(|cx| cx.set_global(OpenedSection(shot.section)));
    let (end, other) = std::os::unix::net::UnixStream::pair().unwrap();
    let mut screen: Option<Entity<SettingsScreen>> = None;
    let window = cx
        .open_window(
            gpui::size(Pixels::from(width), Pixels::from(height)),
            |window, cx| {
                let core = cx.new(|_| CoreState::new(Arc::new(Link::for_tests(end))));
                let view = cx.new(|cx| SettingsScreen::new(core, cx));
                screen = Some(view.clone());
                cx.new(|cx| Root::new(view, window, cx))
            },
        )
        .unwrap();
    let screen = screen.unwrap();
    cx.run_until_parked();
    let _ = cx.update_window(window.into(), |_, window, cx| {
        screen.update(cx, |s, cx| {
            (shot.fill)(s, window, cx);
            cx.notify();
        });
    });
    cx.run_until_parked();
    let draw = |cx: &mut HeadlessAppContext| {
        for _ in 0..4 {
            let _ = cx.update_window(window.into(), |_, window, cx| {
                window.simulate_next_frame(cx);
                window.refresh();
            });
            cx.run_until_parked();
        }
    };
    draw(cx);
    // A loading notice shows after a delay.
    cx.advance_clock(Duration::from_millis(400));
    draw(cx);
    if let Some(path) = path {
        let image = cx.capture_screenshot(window.into()).unwrap();
        image.save(path).unwrap();
    }
    let page = cx
        .update_window(window.into(), |_, _, _| preview::page_height())
        .unwrap();
    // The narrow form has the choice of the section above the page.
    let page = f32::from(page) + 160.;
    let _ = cx.update_window(window.into(), |_, window, _| window.remove_window());
    cx.run_until_parked();
    drop(other);
    page
}
