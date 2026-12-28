//! Speech out: the Play button of a message, a card or an `@all` thread, and the reply of Talk.
//!
//! A client calls `voice.play` with the parts to speak, and follows `voice.state`. The core cuts
//! the text into sentences and sends `voice.speak` to the pill, which renders and plays one
//! sentence at a time. Only one play runs at a time, and none runs during a dictation.
//!
//! `voice.report` and `voice.synthesize` are for the pill only.

use crate::core_api::Empty;
use crate::method::{Catalog, Event, Method};
use crate::rpc::ErrorKind;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub fn register(c: &mut Catalog) {
    c.method::<Play>()
        .method::<Stop>()
        .method::<Skip>()
        .method::<Speed>()
        .method::<Status>()
        .method::<Report>()
        .method::<Synthesize>()
        .event::<VoiceSpeak>()
        .event::<VoiceStop>()
        .event::<VoiceSkip>()
        .event::<VoiceState>()
        .event::<VoiceFallback>()
        .event::<VoiceSettings>();
}

pub const SPEED_MIN: f32 = 0.75;
pub const SPEED_MAX: f32 = 2.0;

/// The samples per second of `voice.synthesize`.
pub const SAMPLE_RATE: u32 = 24_000;

/// What makes the sound.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Engine {
    /// Kokoro, on this machine.
    #[default]
    Local,
    /// ElevenLabs. The text leaves the machine.
    Elevenlabs,
}

pub struct Play;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PlayPart {
    /// The agent whose voice speaks the part, for example `dev`. An agent with no voice of its
    /// own gets the default voice.
    pub agent: String,
    /// The text of the message or the card, in Markdown, as it is on the screen.
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PlayParams {
    /// One part for a message or a card. For an `@all` thread, the answers in order, then the card.
    pub parts: Vec<PlayPart>,
    /// Speaks with the local voice also when ElevenLabs is on, so no text leaves the machine: a
    /// sample of a local voice.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub local: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PlayResult {
    /// The id of the play. The events of this play carry it.
    pub play: String,
    /// The number of sentences of each part, in the order of the params. A part with nothing to
    /// speak has 0.
    pub sentences: Vec<u32>,
}

impl Method for Play {
    const NAME: &'static str = "voice.play";
    const DESCRIPTION: &'static str = "Speaks the parts one after the other, one sentence at a \
        time, each part with the voice of its agent. It returns at once, and voice.state follows. \
        A play that runs stops first. Code and tables are named and not read, and a path or a link \
        is \"a file\" or \"a link\". It answers busy while a dictation or Talk runs, unavailable \
        when no pill is subscribed, and invalid when the parts hold nothing to speak. With \
        ElevenLabs on, the text leaves the machine, unless local is true.";
    const ERRORS: &'static [ErrorKind] =
        &[ErrorKind::Busy, ErrorKind::Invalid, ErrorKind::Unavailable];
    type Params = PlayParams;
    type Result = PlayResult;
}

pub struct Stop;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StopParams {
    /// The play to stop. Omit it to stop whatever plays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub play: Option<String>,
}

impl Method for Stop {
    const NAME: &'static str = "voice.stop";
    const DESCRIPTION: &'static str = "Stops the speech at once. It does nothing when the play \
        has ended.";
    const ERRORS: &'static [ErrorKind] = &[];
    type Params = StopParams;
    type Result = Empty;
}

/// How far a skip goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SkipBy {
    /// To the next sentence.
    Sentence,
    /// To the next part: the next agent of an `@all` thread.
    Part,
}

pub struct Skip;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SkipParams {
    pub by: SkipBy,
}

impl Method for Skip {
    const NAME: &'static str = "voice.skip";
    const DESCRIPTION: &'static str = "Goes to the next sentence or the next part of the play \
        that runs. A skip past the end ends the play. It does nothing when nothing plays.";
    const ERRORS: &'static [ErrorKind] = &[];
    type Params = SkipParams;
    type Result = Empty;
}

pub struct Speed;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SpeedParams {
    /// From 0.75 to 2. Omit it to read the speed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<f32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SpeedResult {
    pub speed: f32,
}

impl Method for Speed {
    const NAME: &'static str = "voice.speed";
    const DESCRIPTION: &'static str = "Sets or reads the speed of the speech. The core stores it. \
        The pitch stays, and a play that runs changes at once.";
    const ERRORS: &'static [ErrorKind] = &[ErrorKind::Invalid, ErrorKind::Unavailable];
    type Params = SpeedParams;
    type Result = SpeedResult;
}

pub struct Status;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct StatusResult {
    /// The pill runs. Without it, nothing plays.
    pub pill: bool,
    /// The local voice model is downloaded. `models.download` with the id `kokoro` gets it.
    pub local_voice: bool,
    /// The `espeak-ng` program is installed. The local voice needs it.
    pub espeak: bool,
    /// The language that the voice speaks, `en` or `es`.
    pub language: String,
    /// Why the voice speaks another language than the one of the owner, when it does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language_note: Option<String>,
    /// The engine of the next play.
    pub engine: Engine,
    pub speed: f32,
    /// The state of the play that runs, or null.
    pub now: Option<VoiceStateParams>,
}

impl Method for Status {
    const NAME: &'static str = "voice.status";
    const DESCRIPTION: &'static str = "What plays now, and whether a play can start: the pill, the \
        local voice, the language, the engine and the speed. A client reads it when it connects.";
    const ERRORS: &'static [ErrorKind] = &[];
    type Params = Empty;
    type Result = StatusResult;
}

/// The state of one play.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PlayState {
    /// The first sentence renders. There is no sound yet.
    Starting,
    /// A sentence started to sound. The event comes for each sentence.
    Playing,
    /// The last sentence played.
    Done,
    /// The owner, another play, a dictation or Talk stopped it.
    Stopped,
    Failed,
}

impl PlayState {
    /// The play has ended, and no event follows.
    pub fn is_end(self) -> bool {
        matches!(
            self,
            PlayState::Done | PlayState::Stopped | PlayState::Failed
        )
    }
}

pub struct Report;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ReportParams {
    pub play: String,
    pub state: PlayState,
    /// The index of the part and of the sentence in it, for `playing`.
    #[serde(default)]
    pub part: u32,
    #[serde(default)]
    pub sentence: u32,
    #[serde(default)]
    pub engine: Engine,
    /// Why a play failed, or stopped with no word of the owner.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl Method for Report {
    const NAME: &'static str = "voice.report";
    const DESCRIPTION: &'static str = "For the pill: the state of a play. The core sends it on as \
        voice.state. A report of a play that ended does nothing.";
    const ERRORS: &'static [ErrorKind] = &[];
    type Params = ReportParams;
    type Result = Empty;
}

pub struct Synthesize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SynthesizeParams {
    pub play: String,
    pub part: u32,
    pub sentence: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SynthesizeResult {
    /// Little-endian 16-bit samples at 24 kHz, mono, in base64.
    pub pcm: String,
}

impl Method for Synthesize {
    const NAME: &'static str = "voice.synthesize";
    const DESCRIPTION: &'static str = "For the pill: one sentence of a play that runs, spoken by \
        ElevenLabs. The text of the sentence leaves the machine. On an error, the pill speaks the \
        sentence with the local voice, and the core sends voice.fallback. It answers conflict when \
        the play has ended, already fell back to the local voice, or ElevenLabs is off now.";
    const ERRORS: &'static [ErrorKind] = &[ErrorKind::Conflict, ErrorKind::Unavailable];
    type Params = SynthesizeParams;
    type Result = SynthesizeResult;
}

pub struct VoiceSpeak;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SpeakPart {
    pub agent: String,
    /// Plain sentences: no Markdown, code, tables or paths.
    pub sentences: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct VoiceSpeakParams {
    pub play: String,
    /// The terminal whose reply this is, for Talk. Null for `voice.play`.
    pub terminal: Option<String>,
    /// `en` or `es`.
    pub language: String,
    pub speed: f32,
    pub engine: Engine,
    pub parts: Vec<SpeakPart>,
}

impl Event for VoiceSpeak {
    const NAME: &'static str = "voice.speak";
    const DESCRIPTION: &'static str = "The pill speaks these parts, each with the voice of its \
        agent. A reply of the terminal that speaks now plays after it. Any other play replaces the \
        one that runs.";
    type Params = VoiceSpeakParams;
}

pub struct VoiceStop;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct VoiceStopParams {
    /// The play to stop.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub play: Option<String>,
    /// The terminal whose replies stop.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal: Option<String>,
}

impl Event for VoiceStop {
    const NAME: &'static str = "voice.stop";
    const DESCRIPTION: &'static str =
        "The pill stops the speech of this play, or of this terminal, at once.";
    type Params = VoiceStopParams;
}

pub struct VoiceSkip;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct VoiceSkipParams {
    pub by: SkipBy,
}

impl Event for VoiceSkip {
    const NAME: &'static str = "voice.skip";
    const DESCRIPTION: &'static str = "The pill goes to the next sentence or the next part.";
    type Params = VoiceSkipParams;
}

pub struct VoiceState;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct VoiceStateParams {
    pub play: String,
    /// The terminal whose reply this is, for Talk. Null for `voice.play`.
    pub terminal: Option<String>,
    pub state: PlayState,
    /// The part that sounds, and its sentence, both from 0.
    pub part: u32,
    pub sentence: u32,
    /// The agent of the part.
    pub agent: String,
    /// The sentence, as it is spoken.
    pub text: String,
    pub engine: Engine,
    /// Why the play failed, or stopped with no word of the owner, for example because the pill
    /// still wrote down a dictation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl Event for VoiceState {
    const NAME: &'static str = "voice.state";
    const DESCRIPTION: &'static str = "A play started, moved to another sentence, or ended. A play \
        gets one starting, one playing for each sentence, and one of done, stopped and failed.";
    type Params = VoiceStateParams;
}

/// Why ElevenLabs did not speak a sentence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FallbackReason {
    /// The request did not reach ElevenLabs, or no answer came in time.
    Network,
    /// The key is wrong, expired or missing.
    BadKey,
    /// The key or the plan does not allow the request.
    NotAllowed,
    /// No credits are left.
    Quota,
    /// Too many requests at once.
    Busy,
    /// The keyring is locked, so the core cannot read the key.
    KeyringLocked,
    /// The voice or the model does not exist any more.
    BadVoice,
    /// ElevenLabs answered with another error.
    Service,
}

pub struct VoiceFallback;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct VoiceFallbackParams {
    pub play: String,
    pub part: u32,
    pub sentence: u32,
    pub reason: FallbackReason,
    /// The reason, in a sentence for the owner.
    pub message: String,
}

impl Event for VoiceFallback {
    const NAME: &'static str = "voice.fallback";
    const DESCRIPTION: &'static str = "ElevenLabs did not speak a sentence. The local voice speaks \
        it, and the rest of this play. The event comes once for a play. The next play tries \
        ElevenLabs again.";
    type Params = VoiceFallbackParams;
}

pub struct VoiceSettings;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct VoiceSettingsParams {
    pub speed: f32,
    /// The engine of the next play.
    pub engine: Engine,
}

impl Event for VoiceSettings {
    const NAME: &'static str = "voice.settings";
    const DESCRIPTION: &'static str = "The speed or a setting of ElevenLabs changed. The pill \
        applies the speed to the play that runs. A settings screen reads elevenlabs.get again.";
    type Params = VoiceSettingsParams;
}

/// Samples as the `pcm` text of `voice.synthesize`.
pub fn encode_pcm(samples: &[i16]) -> String {
    let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
    crate::base64::encode(&bytes)
}

/// The samples of a `pcm` text. `None` for text that is not valid base64 of whole samples.
pub fn decode_pcm(text: &str) -> Option<Vec<i16>> {
    let bytes = crate::base64::decode(text)?;
    if bytes.len() % 2 != 0 {
        return None;
    }
    Some(
        bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| i16::from_le_bytes(*b))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pcm_text_round_trips_for_each_length_of_padding() {
        for len in 0..9usize {
            let samples: Vec<i16> = (0..len as i16).map(|i| i * 4001 - 9000).collect();
            assert_eq!(decode_pcm(&encode_pcm(&samples)).unwrap(), samples, "{len}");
        }
    }

    #[test]
    fn pcm_text_is_standard_base64() {
        // "AQID" is the bytes 1, 2, 3 and "BA==" is 4: two samples, 0x0201 and 0x0403.
        assert_eq!(encode_pcm(&[0x0201, 0x0403]), "AQIDBA==");
        assert_eq!(decode_pcm("AQIDBA==").unwrap(), vec![0x0201, 0x0403]);
    }

    #[test]
    fn bad_pcm_text_is_refused() {
        assert_eq!(decode_pcm("AQI"), None);
        assert_eq!(decode_pcm("AQ!D"), None);
        assert_eq!(decode_pcm("AQID"), None, "an odd number of bytes");
    }
}
