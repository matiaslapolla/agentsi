//! A fake ElevenLabs on this machine, as the API reference describes it. The tests of the core and
//! of the settings screen use it. No test talks to the real service.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

/// The one key that the server takes.
pub const KEY: &str = "sk_9f8e7d6c5b4a_the_secret_of_the_owner";

/// What the fake server does with a request for speech.
#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Works,
    Quota,
    Broken,
    /// It sends the caller to another server, which must not get the key.
    Redirects,
}

#[derive(Clone)]
pub struct Server {
    pub url: String,
    pub mode: Arc<Mutex<Mode>>,
    /// Each request: the line, the key, the body.
    pub seen: Arc<Mutex<Vec<(String, String, Value)>>>,
}

impl Server {
    pub fn start() -> Server {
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

    pub fn requests(&self, path: &str) -> Vec<(String, String, Value)> {
        let seen = self.seen.lock().unwrap();
        seen.iter()
            .filter(|r| r.0.contains(path))
            .cloned()
            .collect()
    }
}
