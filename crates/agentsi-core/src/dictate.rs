//! Dictation in the core.
//!
//! A compositor bind runs `agentsi-core dictate start` on key press and `dictate stop` on
//! release. A bind of the toggle form runs `dictate toggle` on press only. All three call
//! `voice.dictate`, and the core sends `dictation.start` or
//! `dictation.stop` to the pill. The pill records, transcribes and calls `voice.transcript`.
//! The core then applies the vocabulary and types the text into the focused pane.
//! The text ends with no Return, unless the setting `dictation.send_return` is on.

use crate::settings;
use crate::state::Core;
use agentsi_proto::RpcError;
use agentsi_proto::client::Client;
use agentsi_proto::core_api::Topic;
use agentsi_proto::events::{
    DictationEdgeParams, DictationStart, DictationStop, VoiceMic, VoiceMicParams,
};
use agentsi_proto::rpc::ErrorKind;
use agentsi_proto::settings as proto_settings;
use agentsi_proto::socket::{SOCKET_ENV, socket_path};
use agentsi_proto::vocabulary_api::{VocabularyEntry, VocabularyList};
use agentsi_proto::voice_api::{Dictate, DictateAction, DictateParams, TranscriptResult};
use agentsi_voice::vocabulary::{self, Entry, Vocabulary};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

const USAGE: &str = "usage: agentsi-core dictate <start|stop|toggle>";
const CALL_LIMIT: Duration = Duration::from_secs(5);

pub(crate) fn no_pill() -> RpcError {
    RpcError::new(
        ErrorKind::Unavailable,
        "the pill is not running",
        "Start agentsi-pill. It records and transcribes the dictation.",
    )
}

/// Tells the pill to start or stop the recording. `Toggle` starts when no dictation runs and
/// stops otherwise. The pill ends a dictation by itself only through a stop call to the core, so
/// the core state stays right.
pub fn command(core: &Core, action: DictateAction, at_us: Option<u64>) -> Result<(), RpcError> {
    if !core.has_subscriber(Topic::Dictation) {
        core.set_dictating(false);
        return Err(no_pill());
    }
    let edge = DictationEdgeParams {
        at_us: at_us.unwrap_or_else(now_us),
    };
    let start = match action {
        DictateAction::Start => true,
        DictateAction::Stop => false,
        DictateAction::Toggle => !core.dictating(),
    };
    core.set_dictating(start);
    if start {
        // One microphone, one mode: a dictation ends conversation mode.
        crate::converse::end(core, None);
        core.speech.stop(core, None);
        core.publish::<DictationStart>(&edge);
    } else {
        core.publish::<DictationStop>(&edge);
    }
    core.publish::<VoiceMic>(&VoiceMicParams { open: start });
    Ok(())
}

/// The pill is gone, and with it the microphone and the voice. Without this, a dictation or Talk
/// that it left behind would refuse each play.
pub fn pill_gone(core: &Core) {
    core.speech.pill_gone(core);
    crate::converse::end(core, None);
    if core.set_dictating(false) {
        core.publish::<VoiceMic>(&VoiceMicParams { open: false });
    }
}

/// Microseconds since the Unix epoch. The bind starts both commands on this machine, so
/// they share this clock.
fn now_us() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_micros() as u64)
}

/// The text with each control character (Return, Escape, Tab) as a space. A transcript
/// must never run a command or move the cursor of the program in the pane.
pub fn plain(text: &str) -> String {
    let spaced: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    spaced.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn blocked(e: agentsi_store::Error) -> RpcError {
    settings::unavailable(e.to_string())
}

/// The vocabulary. A core with none stores one entry for each product name.
/// It blocks: call it off the event loop.
pub fn load_vocabulary(core: &Core) -> Result<Vocabulary, RpcError> {
    let stored = settings::all(core)?.get(vocabulary::KEY).cloned();
    if let Some(value) = stored {
        return Vocabulary::of(&value).map_err(settings::unavailable);
    }
    let products = core.registry().map(|r| r.products).unwrap_or_default();
    if products.is_empty() {
        return Ok(Vocabulary::seed(&["AgentSI"]));
    }
    let names: Vec<String> = products.into_iter().map(|p| p.name).collect();
    let seed = Vocabulary::seed(&names);
    // A stored seed would count as a choice of the owner, and the corrected old file would
    // never be read.
    if !core.import_failed(vocabulary::SECTION) {
        store_vocabulary(core, &seed)?;
    }
    Ok(seed)
}

fn store_vocabulary(core: &Core, v: &Vocabulary) -> Result<(), RpcError> {
    settings::set(core, vec![(vocabulary::KEY.into(), Some(v.to_value()))]).map(|_| ())
}

pub fn list_of(v: &Vocabulary) -> Result<VocabularyList, RpcError> {
    let root = agentsi_store::paths::data_root(None).map_err(blocked)?;
    Ok(VocabularyList {
        entries: v
            .entries
            .iter()
            .map(|e| VocabularyEntry {
                term: e.term.clone(),
                heard: e.heard.clone(),
            })
            .collect(),
        path: agentsi_store::paths::db_path(&root).display().to_string(),
    })
}

pub fn save_vocabulary(
    core: &Core,
    entries: Vec<VocabularyEntry>,
) -> Result<VocabularyList, RpcError> {
    let mut v = Vocabulary {
        entries: entries
            .into_iter()
            .map(|e| Entry {
                term: e.term,
                heard: e.heard,
            })
            .collect(),
    };
    v.clean();
    store_vocabulary(core, &v)?;
    list_of(&v)
}

/// Applies the vocabulary to a transcript and types it into the focused pane. One space at the
/// start of the transcript stays: it joins a piece of toggle dictation to the piece before.
/// It blocks: call it off the event loop.
pub fn transcript(core: &Core, text: &str) -> Result<TranscriptResult, RpcError> {
    // A vocabulary that cannot be read must not lose the sentence: the text goes in as it was
    // heard.
    let vocab = load_vocabulary(core).unwrap_or_else(|e| {
        eprintln!("agentsi-core: the vocabulary is not applied: {}", e.message);
        Vocabulary::default()
    });
    // A piece of toggle dictation after the first starts with a space, which `plain` would drop.
    let joined = text.starts_with(' ');
    let mut text = plain(&vocab.apply(&plain(text)));
    if joined && !text.is_empty() {
        text.insert(0, ' ');
    }
    // In conversation mode the text is a turn: it goes to the target pane, with a Return.
    let converse = crate::converse::target(core);
    let focus = converse.clone().or_else(|| core.focus());
    let target = focus
        .clone()
        .and_then(|id| core.terminals.get(&id).ok())
        .filter(|_| !text.is_empty());
    let Some(term) = target else {
        return Ok(TranscriptResult {
            text,
            terminal: None,
        });
    };
    if converse.is_some() || send_return(core) {
        term.submit(text.as_bytes())?;
    } else {
        term.input(text.as_bytes())?;
    }
    Ok(TranscriptResult {
        terminal: focus,
        text,
    })
}

fn send_return(core: &Core) -> bool {
    settings::all(core)
        .ok()
        .and_then(|v| proto_settings::read(&v, "dictation.send_return")?.as_bool())
        .unwrap_or(false)
}

/// `agentsi-core dictate <start|stop|toggle>`. It never starts a core.
pub fn run(args: &[&str]) -> ExitCode {
    let action = match args {
        ["start"] => DictateAction::Start,
        ["stop"] => DictateAction::Stop,
        ["toggle"] => DictateAction::Toggle,
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    let result = (|| -> Result<(), String> {
        let socket = match std::env::var_os(SOCKET_ENV).filter(|v| !v.is_empty()) {
            Some(path) => PathBuf::from(path),
            None => socket_path()?.path,
        };
        let mut client =
            Client::connect(&socket).map_err(|e| format!("cannot reach the core: {e}"))?;
        client
            .set_timeout(Some(CALL_LIMIT))
            .map_err(|e| e.to_string())?;
        client
            .call::<Dictate>(&DictateParams {
                action,
                at_us: Some(now_us()),
            })
            .map(|_| ())
            .map_err(|e| e.to_string())
    })();
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("agentsi-core dictate: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_characters_never_reach_the_pane() {
        assert_eq!(plain("hello\nworld\r\x1b[31m"), "hello world [31m");
        assert_eq!(plain("  a\t b  "), "a b");
        assert_eq!(plain("\n\n"), "");
        assert_eq!(plain("¿Qué tal?"), "¿Qué tal?");
    }
}
