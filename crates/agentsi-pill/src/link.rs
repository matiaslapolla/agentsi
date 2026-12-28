//! The link to the local core: one thread reads the voice events, and a click
//! that stops a recording opens a short second connection.

use crate::config::{Config, Devices, SECTIONS, dictation_toggle};
use crate::speak::{Remote, Reporter};
use crate::state::{self, Input};
use agentsi_proto::RpcError;
use agentsi_proto::client::{Client, ClientError, connect_or_start, find_core_bin};
use agentsi_proto::core_api::{Hello, HelloParams, Subscribe, SubscribeParams, Topic};
use agentsi_proto::events::{
    ConverseState, ConverseStateKind, DictationStart, DictationStop, DictationTarget, Lagged,
    VoiceModels,
};
use agentsi_proto::rpc::Notification;
use agentsi_proto::settings::Values;
use agentsi_proto::settings_api::{SettingsChanged, SettingsGet, SettingsGetParams};
use agentsi_proto::socket::socket_path;
use agentsi_proto::speech_api::decode_pcm;
use agentsi_proto::speech_api::{
    Report, ReportParams, Synthesize, VoiceSettings, VoiceSkip, VoiceSpeak, VoiceStop,
};
use agentsi_proto::voice_api::{
    Converse, ConverseAction, ConverseParams, Dictate, DictateAction, DictateParams, Transcript,
    TranscriptParams, TranscriptResult,
};
use agentsi_voice::keep::keep_of;
use futures::channel::mpsc::UnboundedSender;
use std::sync::Arc;
use std::sync::mpsc::RecvTimeoutError;
use std::time::Duration;

const CLIENT_NAME: &str = "agentsi-pill";
const RETRY_FIRST: Duration = Duration::from_millis(500);
const RETRY_MAX: Duration = Duration::from_secs(5);
const CALL_LIMIT: Duration = Duration::from_secs(5);
/// The line that the pill shows when the core does not end a recording.
pub const STOP_FAILED: &str = "The core did not stop the recording";
/// The line that the pill shows when the core does not end conversation mode.
pub const STOP_FAILED_CONVERSATION: &str = "The core did not stop conversation mode";

/// What the link sends to the window.
#[derive(Debug, Clone, PartialEq)]
pub enum LinkEvent {
    Input(Input),
    /// `dictation.target`: the terminal that gets dictated text.
    DictationTarget(Option<String>),
    /// `voice.models`, or the keep time of the settings at a new connection to the core.
    Keep(crate::keep::KeepTime),
    /// The voices or the lexicon changed, so a loaded voice is old.
    Voices,
}

/// What the pill takes from the settings: the devices, with what the flags and the environment
/// set on top.
#[derive(Clone, Default)]
pub struct Follow {
    pub devices: Devices,
    pub over: Config,
}

pub type LinkSender = UnboundedSender<LinkEvent>;

/// Maps one notification of the core to what the window needs, or `None`.
pub fn translate(n: &Notification) -> Option<LinkEvent> {
    if let Some(p) = n.parse::<VoiceSpeak>() {
        return Some(LinkEvent::Input(Input::Speak(p)));
    }
    if let Some(p) = n.parse::<VoiceStop>() {
        return Some(LinkEvent::Input(Input::CoreStop {
            play: p.play,
            terminal: p.terminal,
        }));
    }
    if let Some(p) = n.parse::<VoiceSkip>() {
        return Some(LinkEvent::Input(Input::Skip(p.by)));
    }
    if let Some(p) = n.parse::<VoiceSettings>() {
        return Some(LinkEvent::Input(Input::Speed(p.speed)));
    }
    if let Some(p) = n.parse::<DictationStart>() {
        // The mode is not in the event. The session takes it from the settings.
        return Some(LinkEvent::Input(Input::DictationStart {
            at_us: p.at_us,
            toggle: false,
        }));
    }
    if let Some(p) = n.parse::<DictationStop>() {
        return Some(LinkEvent::Input(Input::DictationStop { at_us: p.at_us }));
    }
    if let Some(p) = n.parse::<DictationTarget>() {
        return Some(LinkEvent::DictationTarget(p.terminal));
    }
    if let Some(p) = n.parse::<VoiceModels>() {
        return Some(LinkEvent::Keep(p.keep));
    }
    if let Some(p) = n.parse::<ConverseState>() {
        let terminal = p.terminal.unwrap_or_default();
        let event = match p.state {
            ConverseStateKind::Started => state::Converse::Started { terminal },
            ConverseStateKind::Stopped => state::Converse::Stopped,
            ConverseStateKind::SilentReply => state::Converse::SilentReply { terminal },
            ConverseStateKind::NoPane => state::Converse::NoPane,
        };
        return Some(LinkEvent::Input(Input::Converse(event)));
    }
    // Events are missing. A speech in progress may be stale, so the pill hides it.
    if n.parse::<Lagged>().is_some() {
        return Some(LinkEvent::Input(Input::Lagged));
    }
    None
}

/// Starts the thread that keeps the subscription. It retries with a growing wait.
pub fn spawn(tx: LinkSender, follow: Follow) {
    std::thread::Builder::new()
        .name("core-link".into())
        .spawn(move || {
            let mut wait = RETRY_FIRST;
            // Only the first connect starts a core. A core that stops later stopped on purpose.
            let mut start = true;
            loop {
                match session(&tx, &follow, start, &mut wait) {
                    Ok(()) => return,
                    Err(e) => {
                        eprintln!("agentsi-pill: the link to the core ended: {e}");
                        if tx
                            .unbounded_send(LinkEvent::Input(Input::Disconnected))
                            .is_err()
                        {
                            return;
                        }
                    }
                }
                start = false;
                std::thread::sleep(wait);
                wait = (wait * 2).min(RETRY_MAX);
            }
        })
        .expect("the OS starts a thread");
}

/// A connection with the hello done. It starts the core if none runs.
fn connect(start: bool) -> Result<Client, String> {
    let socket = socket_path()?;
    let stream = match std::os::unix::net::UnixStream::connect(&socket.path) {
        Ok(stream) => stream,
        Err(e) if !start => return Err(e.to_string()),
        Err(_) => {
            let bin =
                find_core_bin().ok_or("agentsi-core is not on the PATH. Set AGENTSI_CORE_BIN.")?;
            connect_or_start(&socket, &bin).map_err(|e| e.to_string())?
        }
    };
    let mut client = Client::new(stream).map_err(|e| e.to_string())?;
    client
        .set_timeout(Some(CALL_LIMIT))
        .map_err(|e| e.to_string())?;
    client
        .call::<Hello>(&HelloParams {
            framed: false,
            client: Some(CLIENT_NAME.into()),
        })
        .map_err(|e| describe(&e))?;
    Ok(client)
}

fn describe(e: &ClientError) -> String {
    match e {
        ClientError::Rpc(RpcError { message, .. }) => message.clone(),
        other => other.to_string(),
    }
}

/// The settings of the core, on a connection of its own. It starts no core.
pub fn settings() -> Result<Values, String> {
    read_settings(&mut connect(false)?)
}

fn read_settings(client: &mut Client) -> Result<Values, String> {
    client
        .call::<SettingsGet>(&SettingsGetParams {
            sections: SECTIONS.map(String::from).to_vec(),
        })
        .map(|r| r.values)
        .map_err(|e| describe(&e))
}

fn voices(values: &Values) -> impl Iterator<Item = (&String, &serde_json::Value)> {
    values
        .iter()
        .filter(|(k, _)| k.starts_with("voices.") || k.starts_with("lexicon."))
}

/// One connection, until it breaks. `Ok` only when the window is gone.
/// After the subscribe, it sets `wait` back to the first retry wait.
fn session(
    tx: &LinkSender,
    follow: &Follow,
    start: bool,
    wait: &mut Duration,
) -> Result<(), String> {
    let mut client = connect(start)?;
    client
        .call::<Subscribe>(&SubscribeParams {
            topics: vec![Topic::Voice, Topic::Dictation, Topic::Settings],
        })
        .map_err(|e| describe(&e))?;
    *wait = RETRY_FIRST;
    // The first start of a new version moves the data before it answers, so this wait and the
    // wait for an event have no limit. The core sends nothing while the pill is idle.
    client.set_timeout(None).map_err(|e| e.to_string())?;
    let mut values = Values::new();
    let mut read = true;
    let mut first = true;
    loop {
        if std::mem::take(&mut read) {
            // An event that came while the link was down is lost, so each connection reads. The
            // pill goes on with the defaults when the core has no data.
            let before = std::mem::take(&mut values);
            values = read_settings(&mut client).unwrap_or_else(|e| {
                eprintln!("agentsi-pill: the settings were not read: {e}");
                Values::new()
            });
            // A voice that loads now reads the settings itself.
            if !first && voices(&before).ne(voices(&values)) {
                let _ = tx.unbounded_send(LinkEvent::Voices);
            }
            first = false;
            let config = Config::of(&values).over(follow.over.clone());
            let old = std::mem::replace(
                &mut *follow.devices.lock().unwrap_or_else(|p| p.into_inner()),
                config.clone(),
            );
            // A device that is missing or ambiguous shows as an error line, and the pill runs on.
            if old != config
                && let Some(problem) = crate::audio::problem(&config)
            {
                let _ = tx.unbounded_send(LinkEvent::Input(Input::Fail(problem)));
            }
            if tx
                .unbounded_send(LinkEvent::Keep(keep_of(&values)))
                .is_err()
            {
                return Ok(());
            }
        }
        let n = client.next_notification().map_err(|e| describe(&e))?;
        if n.parse::<SettingsChanged>().is_some() {
            read = true;
            continue;
        }
        // A change of the settings can be among the lost events.
        read |= n.parse::<Lagged>().is_some();
        if let Some(mut event) = translate(&n) {
            if let LinkEvent::Input(Input::DictationStart { toggle, .. }) = &mut event {
                *toggle = dictation_toggle(&values);
            }
            if tx.unbounded_send(event).is_err() {
                return Ok(());
            }
        }
    }
}

/// Tells the core to end the recording. The call runs in its own thread, on its
/// own connection, because the reader thread waits for events. A failure goes
/// back to the window as an error line.
pub fn stop_recording(tx: LinkSender) {
    std::thread::spawn(move || {
        let result = connect(false).and_then(|mut c| {
            c.call::<Dictate>(&DictateParams {
                action: DictateAction::Stop,
                at_us: None,
            })
            .map_err(|e| describe(&e))
        });
        if let Err(e) = result {
            eprintln!("agentsi-pill: cannot stop the recording: {e}");
            let _ = tx.unbounded_send(LinkEvent::Input(Input::Fail(STOP_FAILED.into())));
        }
    });
}

/// Tells the core to end conversation mode, for a click, the word "stop" or a failure. The call
/// runs in its own thread on its own connection, as [`stop_recording`] does.
pub fn stop_conversation(tx: LinkSender) {
    std::thread::spawn(move || {
        let result = connect(false).and_then(|mut c| {
            c.call::<Converse>(&ConverseParams {
                action: ConverseAction::Stop,
                terminal: None,
            })
            .map_err(|e| describe(&e))
        });
        if let Err(e) = result {
            eprintln!("agentsi-pill: cannot stop conversation mode: {e}");
            let _ = tx.unbounded_send(LinkEvent::Input(Input::Fail(
                STOP_FAILED_CONVERSATION.into(),
            )));
        }
    });
}

/// How long the pill waits for one sentence of ElevenLabs. The core gives up earlier, and says
/// why.
const SYNTHESIZE_LIMIT: Duration = Duration::from_secs(9);
/// How often the speech thread looks whether a stop came while it waits for the core.
const STOP_POLL: Duration = Duration::from_millis(20);

/// Asks the core for a sentence of ElevenLabs. The call runs in its own thread, so a stop does
/// not wait for the network.
pub fn remote() -> Remote {
    Box::new(|ask, stopped| {
        let (tx, rx) = std::sync::mpsc::channel();
        let ask = ask.clone();
        std::thread::spawn(move || {
            let result = connect(false).and_then(|mut c| {
                c.set_timeout(Some(SYNTHESIZE_LIMIT))
                    .map_err(|e| e.to_string())?;
                let pcm = c.call::<Synthesize>(&ask).map_err(|e| describe(&e))?.pcm;
                let samples = decode_pcm(&pcm).ok_or("the core sent samples that do not decode")?;
                Ok(samples.iter().map(|s| f32::from(*s) / 32768.0).collect())
            });
            let _ = tx.send(result);
        });
        loop {
            match rx.recv_timeout(STOP_POLL) {
                Ok(result) => return Some(result),
                Err(RecvTimeoutError::Timeout) if stopped() => return None,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    return Some(Err("the request to the core stopped".into()));
                }
            }
        }
    })
}

/// Takes the states of the plays to the core, in order, on one connection. The connection opens
/// with the first report, and again after a break.
pub fn reporter() -> Reporter {
    let (tx, rx) = std::sync::mpsc::channel::<ReportParams>();
    std::thread::Builder::new()
        .name("speech-report".into())
        .spawn(move || {
            let mut client: Option<Client> = None;
            for report in rx {
                // A connection from before a restart of the core fails once.
                for _ in 0..2 {
                    if client.is_none() {
                        client = connect(false).ok();
                    }
                    let Some(open) = client.as_mut() else { break };
                    match open.call::<Report>(&report) {
                        Ok(_) => break,
                        Err(e) => {
                            eprintln!(
                                "agentsi-pill: the state of a play is not sent: {}",
                                describe(&e)
                            );
                            client = None;
                        }
                    }
                }
            }
        })
        .expect("the OS starts a thread");
    Arc::new(move |report| {
        let _ = tx.send(report);
    })
}

/// Gives the text of a dictation to the core, which types it into the focused pane.
/// It runs on the calling thread, on its own connection.
pub fn send_transcript(text: &str) -> Result<TranscriptResult, String> {
    let mut client = connect(false)?;
    client
        .call::<Transcript>(&TranscriptParams {
            text: text.to_owned(),
        })
        .map_err(|e| describe(&e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use agentsi_proto::events::{DictationEdgeParams, DictationTargetParams, LaggedParams};
    use agentsi_proto::speech_api::{
        SkipBy, SpeakPart, VoiceSettingsParams, VoiceSkipParams, VoiceSpeakParams, VoiceStopParams,
    };

    #[test]
    fn the_dictation_events_become_inputs() {
        let start = Notification::of::<DictationStart>(&DictationEdgeParams { at_us: 5 });
        assert_eq!(
            translate(&start),
            Some(LinkEvent::Input(Input::DictationStart {
                at_us: 5,
                toggle: false
            }))
        );
        let stop = Notification::of::<DictationStop>(&DictationEdgeParams { at_us: 9 });
        assert_eq!(
            translate(&stop),
            Some(LinkEvent::Input(Input::DictationStop { at_us: 9 }))
        );
    }

    #[test]
    fn the_converse_events_become_inputs() {
        use agentsi_proto::events::ConverseStateParams;
        let n = |state, terminal: Option<&str>| {
            Notification::of::<ConverseState>(&ConverseStateParams {
                state,
                terminal: terminal.map(str::to_owned),
            })
        };
        let input = |c| Some(LinkEvent::Input(Input::Converse(c)));
        assert_eq!(
            translate(&n(ConverseStateKind::Started, Some("t1"))),
            input(state::Converse::Started {
                terminal: "t1".into()
            })
        );
        assert_eq!(
            translate(&n(ConverseStateKind::Stopped, Some("t1"))),
            input(state::Converse::Stopped)
        );
        assert_eq!(
            translate(&n(ConverseStateKind::SilentReply, Some("t1"))),
            input(state::Converse::SilentReply {
                terminal: "t1".into()
            })
        );
        assert_eq!(
            translate(&n(ConverseStateKind::NoPane, None)),
            input(state::Converse::NoPane)
        );
    }

    #[test]
    fn the_events_of_a_play_become_inputs() {
        let speech = VoiceSpeakParams {
            play: "p1".into(),
            terminal: None,
            language: "es".into(),
            speed: 1.25,
            engine: Default::default(),
            parts: vec![SpeakPart {
                agent: "pm".into(),
                sentences: vec!["Hola.".into()],
            }],
        };
        assert_eq!(
            translate(&Notification::of::<VoiceSpeak>(&speech)),
            Some(LinkEvent::Input(Input::Speak(speech)))
        );
        let stop = VoiceStopParams {
            play: Some("p1".into()),
            terminal: None,
        };
        assert_eq!(
            translate(&Notification::of::<VoiceStop>(&stop)),
            Some(LinkEvent::Input(Input::CoreStop {
                play: Some("p1".into()),
                terminal: None
            }))
        );
        let skip = VoiceSkipParams { by: SkipBy::Part };
        assert_eq!(
            translate(&Notification::of::<VoiceSkip>(&skip)),
            Some(LinkEvent::Input(Input::Skip(SkipBy::Part)))
        );
        let settings = VoiceSettingsParams {
            speed: 1.5,
            engine: Default::default(),
        };
        assert_eq!(
            translate(&Notification::of::<VoiceSettings>(&settings)),
            Some(LinkEvent::Input(Input::Speed(1.5)))
        );
    }

    #[test]
    fn a_dictation_target_keeps_its_terminal() {
        let n = Notification::of::<DictationTarget>(&DictationTargetParams { terminal: None });
        assert_eq!(translate(&n), Some(LinkEvent::DictationTarget(None)));
    }

    #[test]
    fn a_models_event_gives_the_keep_time() {
        use agentsi_proto::events::VoiceModelsParams;
        use agentsi_proto::voice_api::KeepTime;
        let n = Notification::of::<VoiceModels>(&VoiceModelsParams {
            keep: KeepTime::OneHour,
        });
        assert_eq!(translate(&n), Some(LinkEvent::Keep(KeepTime::OneHour)));
    }

    #[test]
    fn a_lagged_notice_hides_the_speech() {
        let n = Notification::of::<Lagged>(&LaggedParams { missed: 3 });
        assert_eq!(translate(&n), Some(LinkEvent::Input(Input::Lagged)));
    }

    #[test]
    fn another_event_is_ignored() {
        let n = Notification {
            jsonrpc: agentsi_proto::rpc::V2,
            method: "terminal.exit".into(),
            params: serde_json::json!({}),
        };
        assert_eq!(translate(&n), None);
    }
}
