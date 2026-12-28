//! The requests to the ElevenLabs API, as its reference of December 2026 describes them
//! (<https://elevenlabs.io/docs/api-reference>).
//!
//! No error holds the body of an answer or the headers of a request, so none can hold the key.

use agentsi_proto::elevenlabs_api::{ApiKey, Model, UsageResult, Voice};
use agentsi_proto::speech_api::FallbackReason;
use agentsi_voice::Lang;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::time::Duration;

const BASE: &str = "https://api.elevenlabs.io";
/// Another server, for the tests. Only `https`, or `http` on this machine.
const BASE_ENV: &str = "AGENTSI_ELEVENLABS_URL";
/// 16-bit samples at the rate of the local voice. Each plan can use this format.
const FORMAT: &str = "pcm_24000";
const CONNECT_LIMIT: Duration = Duration::from_secs(3);
/// One sentence. The pill waits 10 s for the first sound, and the local voice needs time after
/// a failure.
const SPEECH_LIMIT: Duration = Duration::from_secs(6);
const LIST_LIMIT: Duration = Duration::from_secs(15);
const AUDIO_MAX: u64 = 32 << 20;
const JSON_MAX: u64 = 8 << 20;
/// 100 voices on each page.
const PAGES: usize = 10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub reason: FallbackReason,
    pub message: String,
}

impl Failure {
    pub fn new(reason: FallbackReason) -> Failure {
        let message = match reason {
            FallbackReason::Network => "ElevenLabs did not answer. Check the network.",
            FallbackReason::BadKey => "ElevenLabs does not accept the key.",
            FallbackReason::NotAllowed => "The key or the plan does not allow this.",
            FallbackReason::Quota => "No ElevenLabs credits are left.",
            FallbackReason::Busy => "ElevenLabs gets too many requests now.",
            FallbackReason::KeyringLocked => "The keyring is locked, so the key cannot be read.",
            FallbackReason::BadVoice => "ElevenLabs does not have the chosen voice or model.",
            FallbackReason::Service => "ElevenLabs answered with an error.",
        };
        Failure {
            reason,
            message: message.into(),
        }
    }
}

/// What an answer with an error status means. `code` is `detail.code`, or `detail.status` of an
/// older answer.
fn reason_of(status: u16, code: &str) -> FallbackReason {
    match code {
        "insufficient_credits" | "quota_exceeded" | "payment_required" => FallbackReason::Quota,
        "insufficient_permissions"
        | "missing_permissions"
        | "subscription_required"
        | "feature_not_available"
        | "voice_access_denied"
        | "model_access_denied"
        | "workspace_access_denied"
        | "forbidden" => FallbackReason::NotAllowed,
        "voice_not_found" | "invalid_voice_id" | "model_not_found" | "unsupported_model" => {
            FallbackReason::BadVoice
        }
        _ => match status {
            401 => FallbackReason::BadKey,
            402 => FallbackReason::Quota,
            403 => FallbackReason::NotAllowed,
            404 => FallbackReason::BadVoice,
            429 => FallbackReason::Busy,
            _ => FallbackReason::Service,
        },
    }
}

fn code_of(body: &[u8]) -> String {
    let body: Value = serde_json::from_slice(body).unwrap_or_default();
    let detail = &body["detail"];
    ["code", "status"]
        .iter()
        .find_map(|k| detail[k].as_str())
        .unwrap_or_default()
        .to_owned()
}

/// `text` for a query value.
fn escaped(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (b as char).to_string(),
            b => format!("%{b:02X}"),
        })
        .collect()
}

pub struct Client {
    base: String,
}

impl Client {
    pub fn standard() -> Client {
        let base = std::env::var(BASE_ENV).ok().filter(|url| {
            url.starts_with("https://")
                || url.starts_with("http://127.0.0.1:")
                || url.starts_with("http://localhost:")
        });
        Client {
            base: base.unwrap_or_else(|| BASE.into()),
        }
    }

    #[cfg(test)]
    pub fn at(base: &str) -> Client {
        Client { base: base.into() }
    }

    fn send(
        &self,
        key: &ApiKey,
        path: &str,
        body: Option<&Value>,
        limit: Duration,
        max: u64,
    ) -> Result<Vec<u8>, Failure> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .https_only(self.base.starts_with("https://"))
            // A redirect would take the key to another server.
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_connect(Some(CONNECT_LIMIT))
            .timeout_global(Some(limit))
            .build()
            .into();
        let url = format!("{}{path}", self.base);
        let sent = match body {
            Some(body) => agent
                .post(&url)
                .header("xi-api-key", key.expose())
                .header("content-type", "application/json")
                .send(body.to_string()),
            None => agent.get(&url).header("xi-api-key", key.expose()).call(),
        };
        let network = |_| Failure::new(FallbackReason::Network);
        let mut answer = sent.map_err(network)?;
        let status = answer.status().as_u16();
        let body = answer
            .body_mut()
            .with_config()
            .limit(max)
            .read_to_vec()
            .map_err(network)?;
        if status == 200 {
            return Ok(body);
        }
        let mut failure = Failure::new(reason_of(status, &code_of(&body)));
        if failure.reason == FallbackReason::Service {
            failure.message = format!("ElevenLabs answered with an error (HTTP {status}).");
        }
        Err(failure)
    }

    fn get<T: DeserializeOwned>(&self, key: &ApiKey, path: &str) -> Result<T, Failure> {
        let body = self.send(key, path, None, LIST_LIMIT, JSON_MAX)?;
        // The error of serde can quote the answer.
        serde_json::from_slice(&body).map_err(|_| Failure::new(FallbackReason::Service))
    }

    /// One sentence as samples at 24 kHz.
    pub fn speak(
        &self,
        key: &ApiKey,
        voice: &str,
        model: &str,
        lang: Option<Lang>,
        text: &str,
    ) -> Result<Vec<i16>, Failure> {
        let mut body = json!({"text": text, "model_id": model});
        // The multilingual models find the language themselves and refuse the field.
        if let Some(lang) = lang.filter(|_| !model.contains("multilingual")) {
            body["language_code"] = lang.code().into();
        }
        let path = format!(
            "/v1/text-to-speech/{}?output_format={FORMAT}",
            escaped(voice)
        );
        let audio = self.send(key, &path, Some(&body), SPEECH_LIMIT, AUDIO_MAX)?;
        if audio.len() < 2 {
            return Err(Failure::new(FallbackReason::Service));
        }
        Ok(audio
            .as_chunks()
            .0
            .iter()
            .map(|sample| i16::from_le_bytes(*sample))
            .collect())
    }

    pub fn usage(&self, key: &ApiKey) -> Result<UsageResult, Failure> {
        #[derive(serde::Deserialize)]
        struct Subscription {
            tier: String,
            character_count: u64,
            character_limit: u64,
            next_character_count_reset_unix: Option<i64>,
        }
        let s: Subscription = self.get(key, "/v1/user/subscription")?;
        Ok(UsageResult {
            used: s.character_count,
            limit: s.character_limit,
            resets_at: s.next_character_count_reset_unix,
            plan: s.tier,
        })
    }

    pub fn voices(&self, key: &ApiKey) -> Result<Vec<Voice>, Failure> {
        #[derive(serde::Deserialize)]
        struct Page {
            voices: Vec<Row>,
            has_more: bool,
            next_page_token: Option<String>,
        }
        #[derive(serde::Deserialize)]
        struct Row {
            voice_id: String,
            name: String,
            #[serde(default)]
            category: String,
            #[serde(default)]
            labels: serde_json::Map<String, Value>,
        }
        let mut out: Vec<Voice> = Vec::new();
        let mut token = String::new();
        for _ in 0..PAGES {
            let page: Page = self.get(
                key,
                &format!("/v2/voices?page_size=100&sort=name&sort_direction=asc{token}"),
            )?;
            for row in page.voices {
                // The first page can hold a default voice that a later page holds too.
                if out.iter().any(|v| v.id == row.voice_id) {
                    continue;
                }
                let labels: Vec<&str> = row.labels.values().filter_map(Value::as_str).collect();
                out.push(Voice {
                    id: row.voice_id,
                    name: row.name,
                    category: row.category,
                    labels: labels.join(", "),
                });
            }
            match page.next_page_token.filter(|_| page.has_more) {
                Some(next) => token = format!("&next_page_token={}", escaped(&next)),
                None => break,
            }
        }
        out.sort_by_key(|v| v.name.to_lowercase());
        Ok(out)
    }

    pub fn models(&self, key: &ApiKey, lang: Option<Lang>) -> Result<Vec<Model>, Failure> {
        #[derive(serde::Deserialize)]
        struct Row {
            model_id: String,
            name: String,
            #[serde(default)]
            description: String,
            can_do_text_to_speech: bool,
            #[serde(default)]
            languages: Vec<Language>,
        }
        #[derive(serde::Deserialize)]
        struct Language {
            language_id: String,
        }
        let rows: Vec<Row> = self.get(key, "/v1/models")?;
        Ok(rows
            .into_iter()
            .filter(|m| m.can_do_text_to_speech)
            .map(|m| Model {
                speaks_language: lang
                    .is_some_and(|l| m.languages.iter().any(|x| x.language_id == l.code())),
                id: m.model_id,
                name: m.name,
                description: m.description,
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_error_of_the_api_has_its_reason() {
        for (status, code, reason) in [
            (401, "invalid_api_key", FallbackReason::BadKey),
            (401, "", FallbackReason::BadKey),
            (401, "quota_exceeded", FallbackReason::Quota),
            (402, "insufficient_credits", FallbackReason::Quota),
            (401, "missing_permissions", FallbackReason::NotAllowed),
            (403, "insufficient_permissions", FallbackReason::NotAllowed),
            (404, "voice_not_found", FallbackReason::BadVoice),
            (400, "model_not_found", FallbackReason::BadVoice),
            (429, "concurrent_limit_exceeded", FallbackReason::Busy),
            (500, "internal_error", FallbackReason::Service),
            (302, "", FallbackReason::Service),
        ] {
            assert_eq!(reason_of(status, code), reason, "{status} {code}");
        }
        assert_eq!(code_of(br#"{"detail":{"code":"a","status":"b"}}"#), "a");
        assert_eq!(code_of(br#"{"detail":{"status":"b"}}"#), "b");
        assert_eq!(code_of(br#"{"detail":[{"msg":"x"}]}"#), "");
        assert_eq!(code_of(b"<html>"), "");
    }

    #[test]
    fn a_closed_port_is_a_network_failure() {
        let key = ApiKey::new("sk_test_key").unwrap();
        let e = Client::at("http://127.0.0.1:1").usage(&key).unwrap_err();
        assert_eq!(e.reason, FallbackReason::Network);
    }
}
