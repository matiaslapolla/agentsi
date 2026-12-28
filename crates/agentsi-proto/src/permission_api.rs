//! The modes of a conversation, the permission requests of its agent, and the changes that it
//! made in its work copy. The methods belong to the namespace `threads`. Spec:
//! `docs/specs/redesign-c2-permissions.md`.
//!
//! A client keeps "Needs you" current with `threads.permission`: a request with the state
//! `waiting` is new, and each other state takes it off the list. After `core.lagged`, it calls
//! `threads.permissions` again.

use crate::core_api::Empty;
use crate::method::{Catalog, Event, Method};
use crate::rpc::ErrorKind;
use crate::threads_api::{ThreadIdParams, ThreadView};
use crate::work_api::Folder;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub fn register(c: &mut Catalog) {
    c.method::<ThreadsMode>()
        .method::<ThreadsPermissions>()
        .method::<ThreadsPermissionAnswer>()
        .method::<ThreadsAllowed>()
        .method::<ThreadsAllowedRemove>()
        .method::<ThreadsChanges>()
        .method::<ThreadsApply>()
        .method::<ThreadsDiscard>()
        .event::<ThreadsPermission>();
}

/// What the agent of a conversation may do, from the strictest to the widest.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// It reads the project and changes nothing.
    #[default]
    Read,
    /// It works in a copy of the project, and asks before each change and each command.
    Ask,
    /// It works in a copy of the project, changes files there, and asks for the rest.
    AutoEdit,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::Read, Mode::Ask, Mode::AutoEdit];

    /// The word in the protocol and in the database.
    pub fn key(self) -> &'static str {
        match self {
            Mode::Read => "read",
            Mode::Ask => "ask",
            Mode::AutoEdit => "auto_edit",
        }
    }

    /// The mode of a word. An unknown word gives the strictest one.
    pub fn parse(word: &str) -> Mode {
        Mode::ALL
            .into_iter()
            .find(|m| m.key() == word)
            .unwrap_or_default()
    }

    /// True for the modes with a work copy.
    pub fn works(self) -> bool {
        self != Mode::Read
    }
}

/// The work copy of a conversation: a git worktree on a branch of its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WorkCopy {
    /// The absolute folder. It is outside the project.
    pub path: String,
    pub branch: String,
    /// The changes in the project folder that were not committed when the copy was made, so
    /// they are not in it. 0: none.
    pub not_in_copy: u32,
}

/// The mode of a conversation, in its row of the list.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ModeView {
    /// What counts now: the stricter one of the choice of the owner and of the agent.
    pub now: Mode,
    /// The modes that the owner can choose, the strictest first.
    pub can: Vec<Mode>,
    /// Why the owner cannot choose the other ones, as one sentence. Null: all are there.
    pub why: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PermissionKind {
    /// `detail` is the exact command.
    Command,
    /// `detail` is the diff.
    Edit,
    /// `detail` says what it is.
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PermissionState {
    /// The agent waits for the owner. No time limit turns this into a yes.
    Waiting,
    Allowed,
    AllowedInChat,
    Denied,
    /// It ended with no answer, and nothing was done. `ended` says why.
    Ended,
}

impl PermissionState {
    pub fn key(self) -> &'static str {
        match self {
            PermissionState::Waiting => "waiting",
            PermissionState::Allowed => "allowed",
            PermissionState::AllowedInChat => "allowed_in_chat",
            PermissionState::Denied => "denied",
            PermissionState::Ended => "ended",
        }
    }
}

/// A question of an agent to the owner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Permission {
    pub id: String,
    pub product: String,
    pub thread: String,
    /// The id and the name of the agent that asks.
    pub agent: String,
    pub agent_name: String,
    /// ISO 8601 UTC.
    pub at: String,
    pub kind: PermissionKind,
    /// The action in plain words, written by AgentSI.
    pub title: String,
    /// The exact command, or the diff. Show it as code, all of it.
    pub detail: String,
    /// Why the agent asks, in its own words. Show it as a quote: the agent can be wrong, and a
    /// text that it read can have put the words there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// What the owner must know before a yes, one sentence each. Written by AgentSI.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    /// What "Allow in this chat" covers, as a sentence. Null: do not offer it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_chat: Option<String>,
    /// The changes of the project folder that are not in the work copy.
    #[serde(default)]
    pub not_in_copy: u32,
    pub state: PermissionState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<String>,
}

const ERRORS: &[ErrorKind] = &[ErrorKind::NotFound, ErrorKind::Unavailable];
const WORK_ERRORS: &[ErrorKind] = &[
    ErrorKind::NotFound,
    ErrorKind::Conflict,
    ErrorKind::Busy,
    ErrorKind::Unavailable,
];

pub struct ThreadsMode;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsModeParams {
    pub thread: String,
    pub mode: Mode,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsModeResult {
    pub thread: ThreadView,
    /// The project folder now, for a mode that works in a copy: the changes that the copy does
    /// not have, and the lockfiles that are missing. Null for `read`.
    pub folder: Option<Folder>,
}

impl Method for ThreadsMode {
    const NAME: &'static str = "threads.mode";
    const DESCRIPTION: &'static str = "Chooses the mode of a conversation. A wider mode counts \
        from the next message. A stricter one counts at once, also for a run, and `read` denies \
        each request that waits. `conflict` for a mode that is not in `mode.can`.";
    const ERRORS: &'static [ErrorKind] = WORK_ERRORS;
    type Params = ThreadsModeParams;
    type Result = ThreadsModeResult;
}

pub struct ThreadsPermissions;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsPermissionsParams {
    /// Null: all projects.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product: Option<String>,
    /// Only the ones of this conversation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsPermissionsResult {
    /// The oldest first.
    pub permissions: Vec<Permission>,
}

impl Method for ThreadsPermissions {
    const NAME: &'static str = "threads.permissions";
    const DESCRIPTION: &'static str = "The permission requests that wait for the owner.";
    const ERRORS: &'static [ErrorKind] = ERRORS;
    type Params = ThreadsPermissionsParams;
    type Result = ThreadsPermissionsResult;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PermissionAnswer {
    Allow,
    /// Only for a request with `in_chat`.
    AllowInChat,
    Deny,
}

pub struct ThreadsPermissionAnswer;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsPermissionAnswerParams {
    pub id: String,
    pub answer: PermissionAnswer,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PermissionResult {
    pub permission: Permission,
}

impl Method for ThreadsPermissionAnswer {
    const NAME: &'static str = "threads.permission_answer";
    const DESCRIPTION: &'static str = "Answers a permission request. `conflict` when it has an \
        answer already, when it ended, or for `allow_in_chat` on a request that does not offer \
        it.";
    const ERRORS: &'static [ErrorKind] = WORK_ERRORS;
    type Params = ThreadsPermissionAnswerParams;
    type Result = PermissionResult;
}

pub struct ThreadsAllowed;

/// One thing that the owner allowed for the rest of a conversation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Allowed {
    pub id: i64,
    /// The sentence of `in_chat`.
    pub text: String,
    pub at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsAllowedResult {
    /// The oldest first.
    pub allowed: Vec<Allowed>,
}

impl Method for ThreadsAllowed {
    const NAME: &'static str = "threads.allowed";
    const DESCRIPTION: &'static str = "What the owner allowed for the rest of a conversation.";
    const ERRORS: &'static [ErrorKind] = ERRORS;
    type Params = ThreadIdParams;
    type Result = ThreadsAllowedResult;
}

pub struct ThreadsAllowedRemove;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsAllowedRemoveParams {
    pub thread: String,
    pub id: i64,
}

impl Method for ThreadsAllowedRemove {
    const NAME: &'static str = "threads.allowed_remove";
    const DESCRIPTION: &'static str = "Takes back one thing of `threads.allowed`. The agent asks \
        for it again.";
    const ERRORS: &'static [ErrorKind] = ERRORS;
    type Params = ThreadsAllowedRemoveParams;
    type Result = Empty;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FileChange {
    Added,
    Changed,
    Deleted,
    Renamed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ChangedFile {
    /// From the root of the repo.
    pub path: String,
    /// The old path of a renamed file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    pub change: FileChange,
    /// The lines. Null for a binary file.
    pub added: Option<u32>,
    pub removed: Option<u32>,
}

pub struct ThreadsChanges;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsChangesResult {
    /// Null: the conversation has no work copy, so it changed nothing.
    pub work: Option<WorkCopy>,
    /// It names exactly this state of the files. `threads.apply` and `threads.discard` need
    /// it. Empty without a work copy.
    pub version: String,
    pub files: Vec<ChangedFile>,
    /// All files as one unified diff.
    pub diff: String,
    /// True: the diff is longer than what is here. The files are complete.
    pub diff_cut: bool,
    /// The branch of the project folder that `threads.apply` changes. Null: the folder is on no
    /// branch.
    pub into: Option<String>,
    /// Why `threads.apply` cannot work now, as one sentence: do not offer it. With an empty
    /// `version`, somebody deleted the folder and the branch of the copy, and `threads.discard`
    /// with that empty version starts again.
    pub problem: Option<String>,
}

impl Method for ThreadsChanges {
    const NAME: &'static str = "threads.changes";
    const DESCRIPTION: &'static str = "What a conversation changed in its work copy and what is \
        not in the branch of the owner yet. It reads git each time, so call it when somebody \
        looks and at the end of a run.";
    const ERRORS: &'static [ErrorKind] = WORK_ERRORS;
    type Params = ThreadIdParams;
    type Result = ThreadsChangesResult;
}

pub struct ThreadsApply;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsApplyParams {
    pub thread: String,
    /// `version` of the `threads.changes` that the owner saw.
    pub version: String,
    /// `into` of the same answer.
    pub into: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum ThreadsApplyResult {
    /// The branch has the changes now, as a merge commit. The work copy goes on from there.
    Applied { commit: String, branch: String },
    /// Both sides changed the same lines. Nothing changed in the project folder.
    Conflict { files: Vec<String> },
    /// These files have changes in the project folder that are not committed. Nothing changed
    /// there.
    NotCommitted { files: Vec<String> },
}

impl Method for ThreadsApply {
    const NAME: &'static str = "threads.apply";
    const DESCRIPTION: &'static str = "Merges the changes of a conversation into the branch of \
        the project folder. The client asks the owner first, in each mode: no agent can call \
        this. `conflict` when the changes or the branch are not the ones of `version` and \
        `into`, and `busy` during a run.";
    const ERRORS: &'static [ErrorKind] = WORK_ERRORS;
    type Params = ThreadsApplyParams;
    type Result = ThreadsApplyResult;
}

pub struct ThreadsDiscard;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsDiscardParams {
    pub thread: String,
    /// `version` of the `threads.changes` that the owner saw.
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsDiscardResult {
    pub thread: ThreadView,
}

impl Method for ThreadsDiscard {
    const NAME: &'static str = "threads.discard";
    const DESCRIPTION: &'static str = "Deletes the work copy of a conversation with its changes \
        and its branch. Nothing brings them back, so the client asks the owner first. The next \
        message in a mode that works makes a new copy. `conflict` when the changes are not the \
        ones of `version`, and `busy` during a run.";
    const ERRORS: &'static [ErrorKind] = WORK_ERRORS;
    type Params = ThreadsDiscardParams;
    type Result = ThreadsDiscardResult;
}

/// What an archive or a delete did with the work copy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum WorkLeft {
    /// There was none.
    None,
    /// It had no change that the branch of the owner does not have, so it is gone.
    Removed,
    /// It has changes, so the folder and the branch stay. `message` says it to the owner.
    Kept { work: WorkCopy, message: String },
}

pub struct ThreadsPermission;

impl Event for ThreadsPermission {
    const NAME: &'static str = "threads.permission";
    const DESCRIPTION: &'static str = "A permission request is new, or it has an answer or an \
        end now. The item of the conversation changes with it.";
    type Params = PermissionResult;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_mode_is_the_strictest_one() {
        for mode in Mode::ALL {
            assert_eq!(Mode::parse(mode.key()), mode);
            assert_eq!(serde_json::to_value(mode).unwrap(), mode.key());
        }
        assert_eq!(Mode::parse("root"), Mode::Read);
        assert!(Mode::Read < Mode::Ask && Mode::Ask < Mode::AutoEdit);
    }
}
