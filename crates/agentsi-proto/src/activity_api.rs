//! The `activity` namespace: the record of what happened in each project, the one line of
//! the sidebar, and the GitHub checks. Spec: `docs/specs/redesign-l1-activity.md`.

use crate::core_api::Empty;
use crate::method::{Catalog, Event, Method};
use crate::rpc::ErrorKind;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub fn register(c: &mut Catalog) {
    c.method::<ActivityList>()
        .method::<ActivityLines>()
        .method::<ActivityOpen>()
        .method::<ActivitySettings>()
        .event::<ActivityEntryEvent>()
        .event::<ActivityLineEvent>()
        .event::<ActivityGithubEvent>();
}

/// The entries of a page when the request gives no limit.
pub const PAGE: u32 = 50;
/// The most entries of a page.
pub const PAGE_MAX: u32 = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ActivityType {
    Commit,
    Branch,
    Agent,
    Ticket,
    Story,
    Meeting,
    /// A decision that an agent proposed, or a verdict of the owner.
    Decision,
    /// The checks of one commit on GitHub.
    Ci,
    /// A pull request on GitHub.
    Pr,
}

impl ActivityType {
    pub const ALL: [ActivityType; 9] = [
        ActivityType::Commit,
        ActivityType::Branch,
        ActivityType::Agent,
        ActivityType::Ticket,
        ActivityType::Story,
        ActivityType::Meeting,
        ActivityType::Decision,
        ActivityType::Ci,
        ActivityType::Pr,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            ActivityType::Commit => "commit",
            ActivityType::Branch => "branch",
            ActivityType::Agent => "agent",
            ActivityType::Ticket => "ticket",
            ActivityType::Story => "story",
            ActivityType::Meeting => "meeting",
            ActivityType::Decision => "decision",
            ActivityType::Ci => "ci",
            ActivityType::Pr => "pr",
        }
    }

    pub fn parse(text: &str) -> Option<ActivityType> {
        ActivityType::ALL.into_iter().find(|t| t.as_str() == text)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ActorKind {
    Agent,
    Person,
}

impl ActorKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ActorKind::Agent => "agent",
            ActorKind::Person => "person",
        }
    }
}

/// Who did it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Actor {
    pub kind: ActorKind,
    pub name: String,
}

/// What an entry opens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ActivityRef {
    /// A commit, for `git.show`.
    Commit {
        repo: String,
        sha: String,
    },
    Branch {
        repo: String,
        name: String,
    },
    Terminal {
        id: String,
    },
    /// A conversation of the project. An entry of before 0.3.0 has no `thread`.
    Chat {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thread: Option<String>,
    },
    Ticket {
        id: String,
    },
    Story {
        id: String,
    },
    Meeting {
        minutes: String,
        /// The conversation of the meeting.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thread: Option<String>,
    },
    Decision {
        id: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        minutes: Option<String>,
        /// The conversation of its meeting.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thread: Option<String>,
    },
    /// A run of a trigger or of a try, for `triggers.runs`.
    Run {
        id: i64,
    },
    /// A page on GitHub.
    Url {
        url: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ActivityEntry {
    /// An entry that changes keeps its id, so a client replaces it.
    pub id: i64,
    pub product: String,
    /// ISO 8601 UTC with 3 fraction digits.
    pub at: String,
    #[serde(rename = "type")]
    pub kind: ActivityType,
    /// The agent or the person, when the core knows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    /// One short line.
    pub text: String,
    /// `agent`: `blocked`, `done` or `error`. `ci`: `pending`, `passed` or `failed`. `pr`:
    /// `open`, `draft`, `merged` or `closed`. `branch`: `created`, `deleted` or `switched`.
    /// `ticket`: the state of the ticket. `story`: `proposed`, `changes_requested`,
    /// `approved`, `running`, `ready`, `failed`, `implemented` or `discarded`. `meeting`:
    /// `valid` or `invalid`. `decision`: `pending`, `approved`, `rejected` or `stale`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    pub open: ActivityRef,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ActivityListParams {
    pub product: String,
    /// Only these types. Empty: each type.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub types: Vec<ActivityType>,
    /// Only the entries of this agent, by a name from `agents`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// The `next` of the page before. Without it, the newest entries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    /// The entries of the page: 50 without it, at most 200.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ActivityListResult {
    /// Newest first.
    pub entries: Vec<ActivityEntry>,
    /// For `before` of the next page. Null when this page is the last one.
    #[serde(default)]
    pub next: Option<String>,
    /// The agents of the record of this project, for the filter.
    pub agents: Vec<String>,
}

pub struct ActivityList;

impl Method for ActivityList {
    const NAME: &'static str = "activity.list";
    const DESCRIPTION: &'static str = "One page of the activity record of a project, newest \
        first, with filters by type and by agent. The record keeps the newest 2000 entries of \
        each project.";
    const ERRORS: &'static [ErrorKind] = &[ErrorKind::NotFound, ErrorKind::Unavailable];
    type Params = ActivityListParams;
    type Result = ActivityListResult;
}

/// The one fact that the line of a project shows, by rank.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ActivityFact {
    NeedsYou,
    Failed,
    Working,
    Commit,
    /// Nothing to say. `text` is empty.
    None,
}

/// The state of the checks of a commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CiState {
    Pending,
    Passed,
    Failed,
}

impl CiState {
    pub fn as_str(self) -> &'static str {
        match self {
            CiState::Pending => "pending",
            CiState::Passed => "passed",
            CiState::Failed => "failed",
        }
    }

    pub fn parse(text: &str) -> Option<CiState> {
        [CiState::Pending, CiState::Passed, CiState::Failed]
            .into_iter()
            .find(|s| s.as_str() == text)
    }
}

/// The line of a project in the sidebar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ActivityLine {
    pub product: String,
    pub fact: ActivityFact,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open: Option<ActivityRef>,
    /// The checks of the head commit, when GitHub has any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ci: Option<CiState>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ActivityLinesResult {
    /// One line for each project of the registry, in its order.
    pub lines: Vec<ActivityLine>,
}

pub struct ActivityLines;

impl Method for ActivityLines {
    const NAME: &'static str = "activity.lines";
    const DESCRIPTION: &'static str = "The line of each project, as the last `activity.line` \
        event gave it.";
    const ERRORS: &'static [ErrorKind] = &[ErrorKind::Unavailable];
    type Params = Empty;
    type Result = ActivityLinesResult;
}

/// Whether the core can read the checks and the pull requests of a project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GithubState {
    /// The owner turned the GitHub switch off.
    Off,
    /// The core did not ask yet.
    Unchecked,
    Ok,
    /// The `gh` program is not installed.
    NoGh,
    /// `gh` is not signed in.
    NoLogin,
    /// No repo of the project has a GitHub remote.
    NoRemote,
    /// GitHub did not answer.
    Offline,
    /// `gh` failed for another reason.
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ActivityOpenParams {
    pub product: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ActivityOpenResult {
    /// The state from before this call. A change comes as `activity.github`.
    pub github: GithubState,
}

pub struct ActivityOpen;

impl Method for ActivityOpen {
    const NAME: &'static str = "activity.open";
    const DESCRIPTION: &'static str = "The owner opened a project. The core reads its checks \
        and pull requests from GitHub in the background and replies at once. Call it once for \
        each time that a project opens, on a connection with the `activity` topic.";
    const ERRORS: &'static [ErrorKind] = &[ErrorKind::NotFound, ErrorKind::Unavailable];
    type Params = ActivityOpenParams;
    type Result = ActivityOpenResult;
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ActivitySettingsParams {
    /// Turns the GitHub checks on or off. Without it, the call only reads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub github: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ActivitySettingsResult {
    /// False: the core starts no `gh` program.
    pub github: bool,
}

pub struct ActivitySettings;

impl Method for ActivitySettings {
    const NAME: &'static str = "activity.settings";
    const DESCRIPTION: &'static str = "Reads or sets the stored switch for the GitHub checks. \
        It is on until the owner turns it off.";
    const ERRORS: &'static [ErrorKind] = &[ErrorKind::Unavailable];
    type Params = ActivitySettingsParams;
    type Result = ActivitySettingsResult;
}

pub struct ActivityEntryEvent;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ActivityEntryParams {
    pub entry: ActivityEntry,
}

impl Event for ActivityEntryEvent {
    const NAME: &'static str = "activity.entry";
    const DESCRIPTION: &'static str = "The record of a project has a new entry, or an entry of \
        the same id changed.";
    type Params = ActivityEntryParams;
}

pub struct ActivityLineEvent;

impl Event for ActivityLineEvent {
    const NAME: &'static str = "activity.line";
    const DESCRIPTION: &'static str = "The line of a project changed. The core sends at most \
        one for a project in 15 s.";
    type Params = ActivityLine;
}

pub struct ActivityGithubEvent;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ActivityGithubParams {
    pub product: String,
    pub state: GithubState,
}

impl Event for ActivityGithubEvent {
    const NAME: &'static str = "activity.github";
    const DESCRIPTION: &'static str = "The GitHub state of a project changed. A failure comes \
        once, not at each try.";
    type Params = ActivityGithubParams;
}
