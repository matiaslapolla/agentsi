//! A play from the button to the sound, on a real core: `voice.play`, the link of the pill, the
//! state model, the speech thread, `voice.synthesize`, and `voice.state` back at the app.
//! ElevenLabs is a fake server on this machine that works for one sentence and then has no
//! credits. The local voice and the output device are fakes.
//!
//! One test only: it sets environment variables that the whole process shares.

use agentsi_core::server::{bind, euid};
use agentsi_core::state::Core;
use agentsi_pill::keep::{KeepTime, Policy};
use agentsi_pill::link::{self, LinkEvent};
use agentsi_pill::speak::{Engine, Output, Shared, Speaker, VOICE_RATE};
use agentsi_pill::state::Model;
use agentsi_proto::client::Client;
use agentsi_proto::core_api::{Subscribe, SubscribeParams, Topic};
use agentsi_proto::elevenlabs_api::{ApiKey, KeySet, KeySetParams, Set, SetParams};
use agentsi_proto::socket::SocketPath;
use agentsi_proto::speech_api::{
    self, Play, PlayParams, PlayPart, PlayState, Stop, StopParams, VoiceFallback, VoiceState,
};
use agentsi_voice::Lang;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Answers the first request with samples of 0.5, and each later one with "no credits".
fn elevenlabs() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    std::thread::spawn(move || {
        for (n, mut stream) in listener.incoming().flatten().enumerate() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line.trim().is_empty() {
                    break;
                }
                if let Some(v) = line.to_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
            }
            reader.read_exact(&mut vec![0; length]).unwrap();
            let (status, body) = match n {
                0 => (200, 16384i16.to_le_bytes().repeat(2400)),
                _ => (
                    402,
                    br#"{"detail":{"code":"insufficient_credits"}}"#.to_vec(),
                ),
            };
            write!(
                stream,
                "HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                body.len()
            )
            .unwrap();
            stream.write_all(&body).unwrap();
        }
    });
    url
}

/// Says each sentence as samples of 0.25, and writes down what it said.
struct Local(Arc<Mutex<Vec<String>>>, Lang);

impl Engine for Local {
    fn set_language(&mut self, lang: Lang) -> Result<(), String> {
        self.1 = lang;
        Ok(())
    }

    fn voice_for(&self, agent: &str) -> (String, Vec<String>) {
        (agent.to_owned(), Vec::new())
    }

    fn render(&mut self, voice: &str, sentence: &str) -> Result<Vec<f32>, String> {
        let said = format!("{} {voice}: {sentence}", self.1.code());
        self.0.lock().unwrap().push(said);
        Ok(vec![0.25; 2400])
    }
}

/// A device that asks for a buffer of 10 ms, over and over, and keeps the samples with sound.
struct Device;

impl Output for Device {
    fn rate(&self) -> u32 {
        VOICE_RATE
    }
    fn play(&mut self) -> Result<(), String> {
        Ok(())
    }
    fn pause(&mut self) {}
}

#[test]
fn a_play_starts_with_elevenlabs_and_ends_with_the_local_voice_and_a_stop_is_silent() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("home")).unwrap();
    std::fs::write(
        root.join("home/agentsi.config.json"),
        r#"{"owner":{"name":"Ana","language":"Spanish"},"products":[]}"#,
    )
    .unwrap();
    let socket = SocketPath {
        path: root.join("run/core.sock"),
        default: false,
    };
    // SAFETY: this is the only test of this process, and no other thread runs yet.
    unsafe {
        std::env::set_var("AGENTSI_HOME", root.join("home"));
        std::env::set_var("XDG_CONFIG_HOME", root.join("config"));
        std::env::set_var("XDG_RUNTIME_DIR", root);
        std::env::set_var("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent/bus");
        std::env::set_var("AGENTSI_ELEVENLABS_URL", elevenlabs());
        std::env::set_var("AGENTSI_CORE_SOCKET", &socket.path);
    }
    let bound = bind(&socket).unwrap();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let _ = bound
                .serve(Core::new(), euid(), std::future::pending::<()>())
                .await;
        });
    });

    // The pill: the link, the model and the speaker, as its window joins them.
    let said = Arc::new(Mutex::new(Vec::new()));
    let heard = Arc::new(Mutex::new(Vec::<f32>::new()));
    let (tx, mut rx) = futures::channel::mpsc::unbounded();
    let (s, h) = (said.clone(), heard.clone());
    let speaker = Speaker::start(
        Box::new(move || Ok(Box::new(Local(s.clone(), Lang::En)) as Box<dyn Engine>)),
        Box::new(move |shared: Arc<Shared>| {
            let heard = h.clone();
            std::thread::spawn(move || {
                loop {
                    let mut buffer = [0.0f32; 240];
                    shared.fill(&mut buffer, 1);
                    heard
                        .lock()
                        .unwrap()
                        .extend(buffer.iter().filter(|s| **s != 0.0));
                    std::thread::sleep(Duration::from_millis(10));
                }
            });
            Ok(Box::new(Device) as Box<dyn Output>)
        }),
        link::remote(),
        link::reporter(),
        tx.clone(),
        Policy::new(KeepTime::default()),
        false,
    );
    link::spawn(tx, link::Follow::default());
    std::thread::spawn(move || {
        let mut model = Model::default();
        while let Some(event) = futures::executor::block_on(futures::StreamExt::next(&mut rx)) {
            if let LinkEvent::Input(input) = event {
                for effect in model.apply(input) {
                    speaker.effect(&effect);
                }
            }
        }
    });

    let mut app = Client::connect(&socket.path).unwrap();
    app.set_timeout(Some(Duration::from_secs(20))).unwrap();
    app.call::<Subscribe>(&SubscribeParams {
        topics: vec![Topic::Voice],
    })
    .unwrap();
    app.call::<KeySet>(&KeySetParams {
        key: ApiKey::new("sk_the_key_of_the_test").unwrap(),
    })
    .unwrap();
    app.call::<Set>(&SetParams {
        enabled: Some(true),
        default_voice: Some("v1".into()),
        ..SetParams::default()
    })
    .unwrap();

    let thread = PlayParams {
        parts: vec![
            PlayPart {
                agent: "dev".into(),
                text: "Uno. Dos.".into(),
            },
            PlayPart {
                agent: "qa".into(),
                text: "Tres.".into(),
            },
        ],
        local: false,
    };
    // The pill can still be on its way to the core.
    let started = std::time::Instant::now();
    while app.call::<Play>(&thread).is_err() {
        assert!(started.elapsed() < Duration::from_secs(10), "no pill");
        std::thread::sleep(Duration::from_millis(20));
    }
    let (mut states, mut reasons) = (Vec::new(), Vec::new());
    while states
        .last()
        .is_none_or(|(s, ..): &(PlayState, _, _)| !s.is_end())
    {
        let n = app.next_notification().unwrap();
        if let Some(s) = n.parse::<VoiceState>() {
            states.push((s.state, s.text, s.engine));
        } else if let Some(f) = n.parse::<VoiceFallback>() {
            reasons.push((f.reason, f.sentence));
        }
    }
    use speech_api::Engine::{Elevenlabs, Local as Kokoro};
    let want = [
        (PlayState::Starting, "Uno.", Elevenlabs),
        (PlayState::Playing, "Uno.", Elevenlabs),
        (PlayState::Playing, "Dos.", Kokoro),
        (PlayState::Playing, "Tres.", Kokoro),
        (PlayState::Done, "Tres.", Kokoro),
    ];
    assert_eq!(states, want.map(|(s, t, e)| (s, t.to_owned(), e)));
    assert_eq!(reasons, [(speech_api::FallbackReason::Quota, 1)]);
    assert_eq!(*said.lock().unwrap(), ["es dev: Dos.", "es qa: Tres."]);
    let sound = std::mem::take(&mut *heard.lock().unwrap());
    assert_eq!(sound.len(), 3 * 2400, "each sentence sounds once");
    assert_eq!((sound[0], sound[2400]), (0.5, 0.25));

    // A stop in the first sentence: the sound ends, and the app has the state at once.
    app.call::<Play>(&thread).unwrap();
    loop {
        let n = app.next_notification().unwrap();
        if n.parse::<VoiceState>()
            .is_some_and(|s| s.state == PlayState::Playing)
        {
            break;
        }
    }
    app.call::<Stop>(&StopParams::default()).unwrap();
    let state = loop {
        if let Some(s) = app.next_notification().unwrap().parse::<VoiceState>() {
            break s.state;
        }
    };
    assert_eq!(state, PlayState::Stopped);
    std::thread::sleep(Duration::from_millis(100));
    let after = heard.lock().unwrap().len();
    assert!(after < 2 * 2400, "{after}");
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(heard.lock().unwrap().len(), after, "silence");
}
