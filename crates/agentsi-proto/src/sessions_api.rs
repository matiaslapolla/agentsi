//! The `sessions` namespace: the sessions of Claude Code and Codex that the owner started
//! outside AgentSI, for one project. The core reads the files of those programs when somebody
//! asks, and never writes them. Spec: `docs/specs/redesign-c2-permissions.md`.

use crate::agents_api::{ProviderId, ProviderName};
use crate::method::{Catalog, Method};
use crate::rpc::ErrorKind;
use crate::terminal_api::TerminalInfo;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub fn register(c: &mut Catalog) {
    c.method::<SessionsList>().method::<SessionsResume>();
}

/// The sessions of a page when the request gives no limit, and the most.
pub const SESSIONS_PAGE: u32 = 50;
pub const SESSIONS_MAX: u32 = 200;

/// One session of a program on this computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LocalSession {
    /// The id for `sessions.resume`.
    pub id: String,
    /// Show its `name` as it is: it carries "Experimental".
    pub provider: ProviderName,
    /// The title of the program, else the first message. Null when it has none.
    pub title: Option<String>,
    /// The last change of its file. ISO 8601 UTC.
    pub at: String,
    /// The folder where it ran. Null when the file does not say it.
    pub folder: Option<String>,
    /// The git branch where it last ran, or where Codex started it. Null when the file does not
    /// say it.
    #[serde(default)]
    pub branch: Option<String>,
    /// Why it cannot be read or resumed, as one sentence. Null: it can.
    pub problem: Option<String>,
}

pub struct SessionsList;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SessionsListParams {
    pub product: String,
    /// The `next` of the page before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    /// 50 without it, at most 200.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SessionsListResult {
    /// The newest first.
    pub sessions: Vec<LocalSession>,
    /// For `before` of the next page. Null when this page is the last one.
    pub next: Option<String>,
    /// Why the sessions of a program are not here, one sentence each.
    pub problems: Vec<String>,
}

impl Method for SessionsList {
    const NAME: &'static str = "sessions.list";
    const DESCRIPTION: &'static str = "The sessions of Claude Code and Codex in the folders of a \
        project, without the ones of the conversations of AgentSI. It sends no event: call it \
        when the list opens.";
    const ERRORS: &'static [ErrorKind] = &[ErrorKind::NotFound, ErrorKind::Unavailable];
    type Params = SessionsListParams;
    type Result = SessionsListResult;
}

pub struct SessionsResume;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SessionsResumeParams {
    pub product: String,
    pub provider: ProviderId,
    pub id: String,
    /// True: go on in the session itself, and not in a copy. Another program can have it open.
    #[serde(default)]
    pub same: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cols: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<u16>,
}

impl Method for SessionsResume {
    const NAME: &'static str = "sessions.resume";
    const DESCRIPTION: &'static str = "Opens a terminal of the project that goes on with a \
        session. By default the program makes a copy of it, so the first one stays as it is. \
        `unavailable` when the session or its folder is gone.";
    const ERRORS: &'static [ErrorKind] = &[ErrorKind::NotFound, ErrorKind::Unavailable];
    type Params = SessionsResumeParams;
    type Result = TerminalInfo;
}
