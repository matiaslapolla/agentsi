//! Speech in and out on ONNX Runtime.
//!
//! - [`text`]: what part of a message or a reply the pill speaks, and the transcript of a turn.
//! - [`lang`]: the languages of the voice.
//! - [`voices`]: the voice of each agent, and the spoken form of words.
//! - [`tts`]: Kokoro on ONNX Runtime, with phonemes from the `espeak-ng` program.
//! - [`stt`]: Parakeet TDT on ONNX Runtime, from 16 kHz samples to text.
//! - [`vad`]: Silero VAD on ONNX Runtime, and the cutter that splits speech at the pauses.
//! - [`vocabulary`]: the owner's list of terms that the transcript is corrected with.
//! - [`keep`]: the keep time of the voice models.

pub mod keep;
pub mod lang;
#[cfg(any(feature = "tts", feature = "stt"))]
mod runtime;
#[cfg(feature = "stt")]
pub mod stt;
pub mod text;
#[cfg(feature = "tts")]
pub mod tts;
pub mod vad;
pub mod vocabulary;
pub mod voices;

/// The id of the local voice, Kokoro, in the catalog of models.
pub const LOCAL_VOICE: &str = "kokoro";

/// The variable that names another phonemizer program, for tests and odd installs.
pub const ESPEAK_VAR: &str = "AGENTSI_ESPEAK";

/// The program that makes the phonemes of the local voice: `$AGENTSI_ESPEAK`, else `espeak-ng`
/// on the `PATH`. `None` when neither exists.
pub fn espeak() -> Option<std::path::PathBuf> {
    match std::env::var_os(ESPEAK_VAR).filter(|v| !v.is_empty()) {
        Some(program) => Some(program.into()),
        None => agentsi_proto::path::which("espeak-ng"),
    }
}

/// Gives the free pages of the heap back to the system. Call it after a model drops: glibc
/// keeps the freed pages of a large heap, so the resident memory would not fall.
pub fn release_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        unsafe extern "C" {
            fn malloc_trim(pad: usize) -> std::ffi::c_int;
        }
        // SAFETY: malloc_trim only returns free heap pages to the system.
        unsafe {
            malloc_trim(0);
        }
    }
}

pub use lang::Lang;
pub use text::{
    RULES, SCREEN_LINE, VOICE, speech, spoken_sentences, transcript_entry, transcript_head,
};
