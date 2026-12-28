//! ElevenLabs against a fake server on this machine: the requests follow the API reference, a
//! failure gives the sentence to the local voice, and the key stays where it belongs. No test
//! talks to the real service.

mod common;

use agentsi_proto::call_api::decode_pcm;
use common::framed::Framed;
use common::{CoreProc, TempDir, wait_until};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const KEY: &str = "sk_9f8e7d6c5b4a_the_secret_of_the_owner";
const OTHER: &str = "sk_1a2b3c4d5e6f_another_key_entirely";

/// What the fake server does with a request for speech.
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Works,
    Quota,
    Broken,
    /// It sends the caller to another server, which must not get the key.
    Redirects,
}

#[derive(Clone)]
struct Server {
    url: String,
    mode: Arc<Mutex<Mode>>,
    /// Each request: the line, the key, the body.
    seen: Arc<Mutex<Vec<(String, String, Value)>>>,
}

impl Server {
    fn start() -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let server = Server {
            url: format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port()),
            mode: Arc::new(Mutex::new(Mode::Works)),
            seen: Arc::default(),
        };
        let s = server.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let s = s.clone();
                std::thread::spawn(move || s.answer(stream));
            }
        });
        server
    }

    fn answer(&self, mut stream: TcpStream) {
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        let (mut key, mut length) = (String::new(), 0);
        loop {
            let mut header = String::new();
            reader.read_line(&mut header).unwrap();
            let Some((name, value)) = header.trim().split_once(':') else {
                break;
            };
            match name.to_lowercase().as_str() {
                "xi-api-key" => key = value.trim().into(),
                "content-length" => length = value.trim().parse().unwrap(),
                _ => {}
            }
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        let body = serde_json::from_slice(&body).unwrap_or(Value::Null);
        let path = line.split(' ').nth(1).unwrap().to_owned();
        let (status, kind, reply) = self.route(&path, &key);
        self.seen
            .lock()
            .unwrap()
            .push((line.trim().into(), key, body));
        let _ = write!(
            stream,
            "HTTP/1.1 {status} X\r\ncontent-type: {kind}\r\ncontent-length: {}\r\nlocation: {}/stolen\r\nconnection: close\r\n\r\n",
            reply.len(),
            self.url,
        );
        let _ = stream.write_all(&reply);
    }

    fn route(&self, path: &str, key: &str) -> (u16, &'static str, Vec<u8>) {
        // The errors repeat the key, as a careless server could.
        let error = |status: u16, code: &str| {
            let detail = json!({"detail": {"code": code, "message": format!("bad key {key}")}});
            (status, "application/json", detail.to_string().into_bytes())
        };
        let ok = |v: Value| (200, "application/json", v.to_string().into_bytes());
        if key != KEY {
            return error(401, "invalid_api_key");
        }
        if path.starts_with("/v1/user/subscription") {
            return ok(
                json!({"tier": "creator", "character_count": 1200, "character_limit": 100000,
                "next_character_count_reset_unix": 1801000000, "status": "active"}),
            );
        }
        if path.starts_with("/v1/models") {
            return ok(json!([
                {"model_id": "eleven_flash_v2_5", "name": "Flash v2.5", "description": "Fast",
                 "can_do_text_to_speech": true, "languages": [{"language_id": "en", "name": "English"}, {"language_id": "es", "name": "Spanish"}]},
                {"model_id": "eleven_flash_v2", "name": "Flash v2", "description": "Fast",
                 "can_do_text_to_speech": true, "languages": [{"language_id": "en", "name": "English"}]},
                {"model_id": "eleven_sts", "name": "Changer", "can_do_text_to_speech": false, "languages": []},
            ]));
        }
        if path.starts_with("/v2/voices") {
            let voice = |id: &str, name: &str| {
                json!({"voice_id": id, "name": name, "category": "premade",
                    "labels": {"gender": "female", "accent": "latin american"}})
            };
            return ok(if path.contains("next_page_token=p%202") {
                json!({"voices": [voice("v-ana", "Ana"), voice("v-zoe", "Zoe")], "has_more": false, "next_page_token": null, "total_count": 3})
            } else {
                json!({"voices": [voice("v-mia", "Mia"), voice("v-zoe", "Zoe")], "has_more": true, "next_page_token": "p 2", "total_count": 3})
            });
        }
        match *self.mode.lock().unwrap() {
            Mode::Works => {
                let pcm: Vec<u8> = [100i16, -200, 300]
                    .iter()
                    .flat_map(|s| s.to_le_bytes())
                    .collect();
                (200, "audio/pcm", pcm)
            }
            Mode::Quota => error(402, "insufficient_credits"),
            Mode::Broken => error(500, "internal_error"),
            Mode::Redirects => (307, "text/plain", Vec::new()),
        }
    }

    fn requests(&self, path: &str) -> Vec<(String, String, Value)> {
        let seen = self.seen.lock().unwrap();
        seen.iter()
            .filter(|r| r.0.contains(path))
            .cloned()
            .collect()
    }
}

struct Rig {
    server: Server,
    core: CoreProc,
    dir: TempDir,
}

fn rig() -> Rig {
    let server = Server::start();
    let dir = TempDir::new();
    let core = start(&dir, &server.url);
    Rig { server, core, dir }
}

/// A core with no session bus, so with no keyring.
fn start(dir: &TempDir, url: &str) -> CoreProc {
    let home = dir.0.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let registry = json!({"owner": {"name": "Ana", "language": "Spanish"}, "products": []});
    std::fs::write(home.join("agentsi.config.json"), registry.to_string()).unwrap();
    CoreProc::start_with(
        dir,
        &[
            ("AGENTSI_HOME", &home),
            ("XDG_CONFIG_HOME", &dir.0.join("config")),
            ("XDG_DATA_HOME", &dir.0.join("data")),
            ("XDG_RUNTIME_DIR", &dir.0),
            (
                "DBUS_SESSION_BUS_ADDRESS",
                Path::new("unix:path=/nonexistent/bus"),
            ),
            ("AGENTSI_ELEVENLABS_URL", Path::new(url)),
        ],
    )
}

impl Rig {
    fn client(&self) -> Client {
        let mut c = Client {
            c: Framed::connect(&self.core.socket.path),
            said: String::new(),
        };
        c.ok(
            "core.subscribe",
            json!({"topics": ["voice", "dictation", "data"]}),
        );
        c
    }

    fn key_file(&self) -> PathBuf {
        self.dir.0.join("config/agentsi/elevenlabs.key")
    }
}

/// A connection that keeps all that the core said on it.
struct Client {
    c: Framed,
    said: String,
}

impl Client {
    fn call(&mut self, method: &str, params: Value) -> Value {
        let r = self.c.call(method, params);
        self.said += &r.to_string();
        r
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        let r = self.call(method, params);
        assert!(r.get("error").is_none(), "{method}: {r}");
        r["result"].clone()
    }

    fn event(&mut self, name: &str) -> Value {
        let e = self.c.next_event(name);
        self.said += &e.to_string();
        e
    }

    /// Plays two sentences of the dev, and gives the id.
    fn play(&mut self) -> String {
        let r = self.ok(
            "voice.play",
            json!({"parts": [{"agent": "dev.backend", "text": "Hola a todos. Chau."}]}),
        );
        r["play"].as_str().unwrap().to_owned()
    }

    fn synthesize(&mut self, play: &str, sentence: u32) -> Value {
        self.call(
            "voice.synthesize",
            json!({"play": play, "part": 0, "sentence": sentence}),
        )
    }
}

/// Each file under `dir` that holds `needle`.
fn files_with(dir: &Path, needle: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(files_with(&path, needle));
        } else if path.is_file() {
            let bytes = std::fs::read(&path).unwrap_or_default();
            if bytes.windows(needle.len()).any(|w| w == needle.as_bytes()) {
                out.push(path);
            }
        }
    }
    out
}

#[test]
fn it_is_off_by_default_and_the_protocol_says_that_the_text_leaves_the_machine() {
    let rig = rig();
    let mut c = rig.client();
    let s = c.ok("elevenlabs.get", json!({}));
    assert_eq!(s["enabled"], false);
    assert_eq!(s["key"], Value::Null);
    assert_eq!(s["text_leaves_machine"], true);
    assert!(
        s["privacy"]
            .as_str()
            .unwrap()
            .contains("leaves this machine")
    );
    // The switch needs a key, and each question for the account too.
    for (method, params) in [
        ("elevenlabs.set", json!({"enabled": true})),
        ("elevenlabs.voices", json!({})),
        ("elevenlabs.models", json!({})),
        ("elevenlabs.usage", json!({})),
        ("elevenlabs.key.test", json!({})),
    ] {
        let r = c.call(method, params);
        assert_eq!(r["error"]["data"]["kind"], "not_found", "{method}: {r}");
    }
    // A play with ElevenLabs off sends no text to the network.
    c.play();
    assert_eq!(c.event("voice.speak")["engine"], "local");
    assert!(rig.server.seen.lock().unwrap().is_empty());
}

#[test]
fn the_owner_tests_stores_replaces_and_removes_a_key_and_picks_the_voices() {
    let rig = rig();
    let mut c = rig.client();
    let bad = c.ok("elevenlabs.key.test", json!({"key": OTHER}));
    assert_eq!(
        (&bad["ok"], &bad["reason"]),
        (&json!(false), &json!("bad_key"))
    );
    let good = c.ok("elevenlabs.key.test", json!({"key": KEY}));
    assert_eq!(good["ok"], true);
    assert!(!rig.key_file().exists(), "a test stores nothing");

    let s = c.ok("elevenlabs.key.set", json!({"key": OTHER}));
    assert_eq!(s["key"], "file");
    assert_eq!(c.ok("elevenlabs.key.test", json!({}))["ok"], false);
    c.ok("elevenlabs.key.set", json!({"key": KEY}));
    assert_eq!(c.ok("elevenlabs.key.test", json!({}))["ok"], true);
    let mode = std::fs::metadata(rig.key_file())
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);

    let voices = c.ok("elevenlabs.voices", json!({}));
    let names: Vec<&str> = voices["voices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Ana", "Mia", "Zoe"], "both pages, each voice once");
    let models = c.ok("elevenlabs.models", json!({}));
    assert_eq!(models["models"].as_array().unwrap().len(), 2);
    assert_eq!(models["models"][0]["speaks_language"], true);
    assert_eq!(models["models"][1]["speaks_language"], false);
    assert_eq!(
        c.ok("elevenlabs.usage", json!({})),
        json!({"used": 1200, "limit": 100000, "resets_at": 1801000000, "plan": "creator"})
    );

    let s = c.ok("elevenlabs.set", json!({"enabled": true}));
    assert_eq!(
        (&s["enabled"], &s["default_voice"]),
        (&json!(true), &json!("v-ana"))
    );
    let s = c.ok(
        "elevenlabs.set",
        json!({"model": "eleven_v4_turbo", "agents": {"dev": "v-mia", "qa": "v-zoe"}}),
    );
    assert_eq!(s["agents"], json!({"dev": "v-mia", "qa": "v-zoe"}));
    let s = c.ok("elevenlabs.set", json!({"agents": {"qa": null}}));
    assert_eq!(s["agents"], json!({"dev": "v-mia"}));
    let r = c.call("elevenlabs.set", json!({"default_voice": "../../v1/user"}));
    assert_eq!(r["error"]["data"]["kind"], "invalid");

    let s = c.ok("elevenlabs.key.remove", json!({}));
    assert_eq!((&s["enabled"], &s["key"]), (&json!(false), &Value::Null));
    assert_eq!(s["agents"], json!({"dev": "v-mia"}), "the voices stay");
    assert!(!rig.key_file().exists());
    c.play();
    assert_eq!(c.event("voice.speak")["engine"], "local");
}

fn turn_on(c: &mut Client) {
    c.ok("elevenlabs.key.set", json!({"key": KEY}));
    c.ok(
        "elevenlabs.set",
        json!({"enabled": true, "default_voice": "v-ana", "agents": {"dev": "v-mia"}}),
    );
}

#[test]
fn a_sentence_is_asked_for_as_the_api_reference_says_and_comes_back_as_samples() {
    let rig = rig();
    let mut c = rig.client();
    turn_on(&mut c);
    let play = c.play();
    assert_eq!(c.event("voice.speak")["engine"], "elevenlabs");
    let r = c.synthesize(&play, 0);
    assert_eq!(
        decode_pcm(r["result"]["pcm"].as_str().unwrap()).unwrap(),
        [100, -200, 300]
    );
    let asked = rig.server.requests("text-to-speech");
    assert_eq!(asked.len(), 1);
    assert_eq!(
        asked[0].0,
        "POST /v1/text-to-speech/v-mia?output_format=pcm_24000 HTTP/1.1"
    );
    assert_eq!(asked[0].1, KEY);
    assert_eq!(
        asked[0].2,
        json!({"text": "Hola a todos.", "model_id": "eleven_flash_v2_5", "language_code": "es"})
    );
    // The multilingual models do not take a language.
    c.ok("elevenlabs.set", json!({"model": "eleven_multilingual_v2"}));
    c.synthesize(&play, 1);
    let asked = rig.server.requests("text-to-speech");
    assert_eq!(
        asked[1].2,
        json!({"text": "Chau.", "model_id": "eleven_multilingual_v2"})
    );
    // No text leaves for a play that ended or that does not exist.
    c.ok("voice.stop", json!({}));
    for (play, sentence) in [(play.as_str(), 0), ("p99", 0)] {
        let r = c.synthesize(play, sentence);
        assert_eq!(r["error"]["data"]["kind"], "conflict");
    }
    assert_eq!(rig.server.requests("text-to-speech").len(), 2);
}

#[test]
fn a_failure_is_told_once_and_the_rest_of_the_play_is_local() {
    let rig = rig();
    let mut c = rig.client();
    turn_on(&mut c);
    for (mode, reason) in [
        (Mode::Quota, "quota"),
        (Mode::Broken, "service"),
        (Mode::Redirects, "service"),
    ] {
        *rig.server.mode.lock().unwrap() = mode;
        let play = c.play();
        let before = rig.server.requests("text-to-speech").len();
        let r = c.synthesize(&play, 0);
        assert_eq!(r["error"]["data"]["kind"], "unavailable", "{r}");
        let told = c.event("voice.fallback");
        assert_eq!(
            (&told["play"], &told["reason"]),
            (&json!(play), &json!(reason))
        );
        assert_eq!(told["sentence"], 0);
        assert!(
            told["message"]
                .as_str()
                .unwrap()
                .ends_with("The local voice speaks.")
        );
        assert_eq!(c.synthesize(&play, 1)["error"]["data"]["kind"], "conflict");
        assert_eq!(rig.server.requests("text-to-speech").len(), before + 1);
    }
    assert!(
        rig.server.requests("stolen").is_empty(),
        "the key follows no redirect"
    );
    // A key that stopped working.
    c.ok("elevenlabs.key.set", json!({"key": OTHER}));
    let play = c.play();
    c.synthesize(&play, 0);
    assert_eq!(c.event("voice.fallback")["reason"], "bad_key");
    // The next play tries again.
    *rig.server.mode.lock().unwrap() = Mode::Works;
    c.ok("elevenlabs.key.set", json!({"key": KEY}));
    let play = c.play();
    assert!(c.synthesize(&play, 0)["result"]["pcm"].is_string());
}

#[test]
fn with_no_network_the_answer_comes_fast_enough_for_the_local_voice() {
    // A port that nothing listens on.
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let dir = TempDir::new();
    let core = start(&dir, &format!("http://127.0.0.1:{port}"));
    let rig = Rig {
        server: Server::start(),
        core,
        dir,
    };
    let mut c = rig.client();
    turn_on(&mut c);
    let play = c.play();
    let started = std::time::Instant::now();
    c.synthesize(&play, 0);
    assert!(started.elapsed() < std::time::Duration::from_secs(8));
    assert_eq!(c.event("voice.fallback")["reason"], "network");
}

/// Everything that a key goes through, then a look at each place where it must not be.
#[test]
fn the_key_is_in_its_file_and_in_the_requests_and_nowhere_else() {
    let rig = rig();
    let mut c = rig.client();
    turn_on(&mut c);
    c.ok("elevenlabs.key.test", json!({"key": OTHER}));
    // A database, so that there is a backup.
    drop(agentsi_store::Store::open(&rig.dir.0.join("home/agentsi.db")).unwrap());
    for mode in [Mode::Works, Mode::Quota, Mode::Broken, Mode::Redirects] {
        *rig.server.mode.lock().unwrap() = mode;
        let play = c.play();
        c.synthesize(&play, 0);
        c.ok("voice.stop", json!({}));
    }
    // Params that a client gets wrong come back as errors.
    for bad in [
        json!(KEY),
        json!([KEY]),
        json!({"key": [KEY]}),
        json!({"key": format!("{KEY} x")}),
        json!({"value": KEY}),
    ] {
        for method in ["elevenlabs.key.set", "elevenlabs.key.test"] {
            c.call(method, bad.clone());
        }
    }
    c.call(KEY, json!({}));
    for method in [
        "elevenlabs.get",
        "elevenlabs.voices",
        "elevenlabs.models",
        "elevenlabs.usage",
        "voice.status",
        "core.status",
        "core.doctor",
        "rpc.discover",
    ] {
        c.ok(method, json!({}));
    }
    let backup = c.ok("data.backup", json!({}));
    assert!(
        Path::new(backup["file"].as_str().unwrap()).is_file(),
        "{backup}"
    );
    c.event("voice.settings");

    // The unknown method above is the only answer that may repeat a name that the client sent.
    let said = c.said.replace(&format!("unknown method \\\"{KEY}\\\""), "");
    for part in [KEY, OTHER, "9f8e7d6c5b4a", "1a2b3c4d5e6f"] {
        assert!(!said.contains(part), "an answer or an event holds the key");
    }
    wait_until("the key is on the disk", || rig.key_file().exists());
    let with = |needle: &str| files_with(&rig.dir.0, needle);
    // The database, its WAL, the backup, the logs and the settings are all under this folder.
    assert_eq!(with("9f8e7d6c5b4a"), [rig.key_file()]);
    assert!(with("1a2b3c4d5e6f").is_empty());
    // The settings are in the database, so the search above looked at the right files.
    assert!(with("eleven_flash_v2_5").iter().any(|f| {
        f.file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("agentsi.db")
    }));
    assert!(!with("ElevenLabs").is_empty(), "the log has the failures");
}
