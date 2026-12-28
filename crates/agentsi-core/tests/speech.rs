//! The play of a message, a card and an `@all` thread on a real core. The test is the pill: it
//! reads `voice.speak` and sends the reports that the pill would send.

mod common;

use common::framed::Framed;
use common::{CoreProc, TempDir};
use serde_json::{Value, json};
use std::path::PathBuf;

struct Rig {
    core: CoreProc,
    config: PathBuf,
    dir: TempDir,
}

/// A core with its own folders, and the owner's language in the registry.
fn rig(language: &str) -> Rig {
    let dir = TempDir::new();
    let (home, config) = (dir.0.join("home"), dir.0.join("config"));
    std::fs::create_dir_all(&home).unwrap();
    let registry = json!({"owner": {"name": "Ana", "language": language}, "products": []});
    std::fs::write(home.join("agentsi.config.json"), registry.to_string()).unwrap();
    Rig {
        core: start(&dir, &home, &config),
        config,
        dir,
    }
}

fn start(dir: &TempDir, home: &std::path::Path, config: &std::path::Path) -> CoreProc {
    CoreProc::start_with(
        dir,
        &[
            ("AGENTSI_HOME", home),
            ("XDG_CONFIG_HOME", config),
            ("XDG_DATA_HOME", &dir.0.join("data")),
        ],
    )
}

impl Rig {
    fn app(&self) -> Framed {
        let mut c = Framed::connect(&self.core.socket.path);
        c.ok("core.subscribe", json!({"topics": ["voice"]}));
        c
    }

    fn pill(&self) -> Framed {
        let mut c = Framed::connect(&self.core.socket.path);
        c.ok("core.subscribe", json!({"topics": ["voice", "dictation"]}));
        c
    }
}

fn message(agent: &str, text: &str) -> Value {
    json!({"parts": [{"agent": agent, "text": text}]})
}

fn kind(r: &Value) -> &str {
    r["error"]["data"]["kind"].as_str().unwrap_or("no error")
}

/// The next `voice.state` as `state part.sentence text`.
fn state(c: &mut Framed) -> String {
    let s = c.next_event("voice.state");
    format!(
        "{} {}.{} {}",
        s["state"].as_str().unwrap(),
        s["part"],
        s["sentence"],
        s["text"].as_str().unwrap()
    )
}

#[test]
fn a_thread_plays_in_the_owners_language_with_the_agent_of_each_part_and_a_state_for_each_sentence()
{
    let rig = rig("Español (Argentina)");
    let (mut app, mut pill) = (rig.app(), rig.pill());
    let r = app.ok(
        "voice.play",
        json!({"parts": [
            {"agent": "dev", "text": "Listo. Cambié `src/a.rs`.\n\n```rust\nlet x = 1;\n```"},
            {"agent": "qa", "text": "```\nsolo código\n```"},
            {"agent": "scout", "text": "---"},
        ]}),
    );
    let play = r["play"].as_str().unwrap().to_owned();
    assert_eq!(r["sentences"], json!([3, 1, 0]));
    let speak = pill.next_event("voice.speak");
    assert_eq!(speak["play"], play);
    assert_eq!(speak["terminal"], Value::Null);
    assert_eq!(speak["language"], "es");
    assert_eq!(speak["engine"], "local", "ElevenLabs is off by default");
    assert_eq!(
        speak["parts"],
        json!([
            {"agent": "dev", "sentences": ["Listo.", "Cambié un archivo.", "Hay código en la pantalla."]},
            {"agent": "qa", "sentences": ["Hay código en la pantalla."]},
            {"agent": "scout", "sentences": []},
        ])
    );
    assert_eq!(state(&mut app), "starting 0.0 Listo.");
    let report = |pill: &mut Framed, state: &str, part: u32, sentence: u32| {
        pill.ok(
            "voice.report",
            json!({"play": play, "state": state, "part": part, "sentence": sentence}),
        );
    };
    report(&mut pill, "playing", 0, 0);
    report(&mut pill, "playing", 1, 0);
    assert_eq!(state(&mut app), "playing 0.0 Listo.");
    let second = app.next_event("voice.state");
    assert_eq!(second["agent"], "qa");
    assert_eq!(app.ok("voice.status", json!({}))["now"], second);
    app.ok("voice.skip", json!({"by": "part"}));
    assert_eq!(pill.next_event("voice.skip"), json!({"by": "part"}));
    report(&mut pill, "done", 0, 0);
    assert_eq!(app.next_event("voice.state")["state"], "done");
    // A late report changes nothing, and nothing plays now.
    report(&mut pill, "playing", 0, 1);
    app.ok("voice.stop", json!({}));
    app.ok("voice.skip", json!({"by": "sentence"}));
    assert_eq!(app.ok("voice.status", json!({}))["now"], Value::Null);
}

#[test]
fn only_one_thing_plays_and_a_stop_answers_at_once() {
    let rig = rig("English");
    let (mut app, mut pill) = (rig.app(), rig.pill());
    let first = app.ok("voice.play", message("pm", "One."))["play"].clone();
    assert_eq!(state(&mut app), "starting 0.0 One.");
    let second = app.ok("voice.play", message("pm", "Two."))["play"].clone();
    assert_ne!(first, second);
    // The first one ends before the second one starts, for the pill and for the app.
    assert_eq!(state(&mut app), "stopped 0.0 One.");
    assert_eq!(state(&mut app), "starting 0.0 Two.");
    assert_eq!(pill.next_event("voice.speak")["play"], first);
    assert_eq!(pill.next_event("voice.stop"), json!({"play": first}));
    assert_eq!(pill.next_event("voice.speak")["play"], second);
    // A stop of the old play does nothing. The stop of the new one needs no answer of the pill.
    app.ok("voice.stop", json!({"play": first}));
    app.ok("voice.stop", json!({"play": second}));
    assert_eq!(state(&mut app), "stopped 0.0 Two.");
    assert_eq!(pill.next_event("voice.stop"), json!({"play": second}));
}

#[test]
fn a_dictation_and_talk_stop_a_play_and_refuse_a_new_one() {
    let rig = rig("English");
    let (mut app, mut pill) = (rig.app(), rig.pill());
    app.ok("voice.play", message("pm", "One."));
    app.next_event("voice.state");
    app.ok("voice.dictate", json!({"action": "start"}));
    assert_eq!(state(&mut app), "stopped 0.0 One.");
    pill.next_event("voice.stop");
    pill.next_event("dictation.start");
    let r = app.call("voice.play", message("pm", "Two."));
    assert_eq!(kind(&r), "busy");
    app.ok("voice.dictate", json!({"action": "stop"}));

    let id = app.ok(
        "terminal.create",
        json!({"cwd": rig.dir.0, "argv": ["sleep", "30"]}),
    )["id"]
        .clone();
    app.ok("voice.play", message("pm", "Three."));
    assert_eq!(state(&mut app), "starting 0.0 Three.");
    app.ok("voice.converse", json!({"action": "start", "terminal": id}));
    assert_eq!(state(&mut app), "stopped 0.0 Three.");
    assert_eq!(
        kind(&app.call("voice.play", message("pm", "Four."))),
        "busy"
    );
    app.ok("voice.converse", json!({"action": "stop"}));
    app.ok("voice.play", message("pm", "Five."));
}

#[test]
fn a_play_needs_a_pill_and_something_to_say_and_ends_when_the_pill_goes() {
    let rig = rig("English");
    let mut app = rig.app();
    assert_eq!(
        kind(&app.call("voice.play", message("pm", "One."))),
        "unavailable"
    );
    let status = app.ok("voice.status", json!({}));
    assert_eq!(
        (&status["pill"], &status["local_voice"]),
        (&json!(false), &json!(false))
    );
    let pill = rig.pill();
    assert_eq!(
        kind(&app.call("voice.play", message("pm", "---\n"))),
        "invalid"
    );
    assert_eq!(
        kind(&app.call("voice.play", json!({"parts": []}))),
        "invalid"
    );
    app.ok("voice.play", message("pm", "One."));
    assert_eq!(state(&mut app), "starting 0.0 One.");
    drop(pill);
    let end = app.next_event("voice.state");
    assert_eq!(end["state"], "failed");
    assert_eq!(end["error"], "The voice stopped running.");
    // A dictation that the pill left behind does not block the next pill.
    let pill = rig.pill();
    app.ok("voice.dictate", json!({"action": "start"}));
    assert_eq!(app.next_event("voice.mic")["open"], true);
    drop(pill);
    assert_eq!(app.next_event("voice.mic")["open"], false);
    let _pill = rig.pill();
    app.ok("voice.play", message("pm", "Two."));
}

#[test]
fn the_speed_is_stored_checked_and_sent_to_the_pill() {
    let mut rig = rig("English");
    let (mut app, mut pill) = (rig.app(), rig.pill());
    assert_eq!(app.ok("voice.speed", json!({}))["speed"], 1.0);
    for bad in [json!(0.5), json!(2.5), json!(-1)] {
        assert_eq!(
            kind(&app.call("voice.speed", json!({"speed": bad}))),
            "invalid"
        );
    }
    assert_eq!(app.ok("voice.speed", json!({"speed": 1.5}))["speed"], 1.5);
    assert_eq!(
        pill.next_event("voice.settings"),
        json!({"speed": 1.5, "engine": "local"})
    );
    app.ok("voice.play", message("pm", "One."));
    assert_eq!(pill.next_event("voice.speak")["speed"], 1.5);
    // A new core reads the speed from the file.
    drop((app, pill));
    let dir = TempDir::new();
    rig.core = start(&dir, &rig.dir.0.join("home"), &rig.config);
    assert_eq!(rig.app().ok("voice.status", json!({}))["speed"], 1.5);
}

#[test]
fn a_language_that_the_voice_does_not_speak_is_said_and_not_silent() {
    let rig = rig("Klingon");
    let mut app = rig.app();
    let status = app.ok("voice.status", json!({}));
    assert_eq!(status["language"], "en");
    let note = status["language_note"].as_str().unwrap();
    assert!(
        note.contains("Klingon") && note.contains("English"),
        "{note}"
    );
}
