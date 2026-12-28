//! `agentsi data import <dir>` is gone. The command only says which version still imports.

use super::Fail;

pub const USAGE: &str = "agentsi data import <dir>";

pub fn run(_: &[String]) -> Result<i32, Fail> {
    Err(Fail::Error(
        "Removed. AgentSI 0.2.0 is the last version that imports data from Postgres. \
         The guide has the steps."
            .into(),
    ))
}
