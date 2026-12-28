//! `agentsi transcript [<session>]`: the text that Talk saved, by session.

use super::Fail;
use crate::core::Core;
use agentsi_proto::voice_api::{Transcripts, TranscriptsParams};

pub const USAGE: &str = "agentsi transcript [<session>]";

pub fn run(argv: &[String]) -> Result<i32, Fail> {
    let session = match argv {
        [] => None,
        [id] if !id.starts_with('-') => Some(id),
        _ => return Err(Fail::Usage(USAGE.into())),
    };
    let done = Core::connect()?.call::<Transcripts>(&TranscriptsParams {
        session: session.cloned(),
    })?;
    match (session, done.text) {
        (_, Some(text)) => print!("{text}"),
        (Some(id), None) => {
            return Err(Fail::Error(format!("there is no transcript of {id}")));
        }
        (None, None) => done.sessions.iter().for_each(|s| println!("{s}")),
    }
    Ok(0)
}
