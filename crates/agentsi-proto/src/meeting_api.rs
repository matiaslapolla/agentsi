//! The methods of meetings (U22): `meeting.start`, `meeting.ask`,
//! `meeting.cancel` and `minutes.check`. They are what `agentsi meet`, `ask` and
//! `check` call. A role runs `claude -p`, so a meeting costs money and takes
//! minutes. `meeting.event` carries each stream-json line of each role, and
//! `meeting.progress` carries the stages of a meeting.

use crate::agents_api::ProviderName;
use crate::marks_api::WaitingVerdict;
use crate::method::{Catalog, Event, Method};
use crate::rpc::ErrorKind;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub fn register(c: &mut Catalog) {
    c.method::<MeetingStart>()
        .method::<MeetingAsk>()
        .method::<MeetingCancel>()
        .method::<MinutesCheck>()
        .method::<MeetingCardGet>()
        .method::<MeetingBrief>()
        .event::<MeetingProgress>();
}

/// The cost of one Claude run. Its `role` is the agent id, `synthesis` or `synthesis-repair`.
pub type MeetingUsage = crate::story_api::StoryUsage;

pub struct MeetingStart;

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct MeetingStartParams {
    pub product: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    pub question: String,
    /// The agent ids that attend. Absent or empty: the roster of the product.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roles: Option<Vec<String>>,
    /// A name for the events of this meeting, which the client picks. Without it, the core makes one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meeting: Option<String>,
    /// The id of stored minutes of this product. The meeting reads their frozen snapshot, with no index.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frozen: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MeetingStartResult {
    pub meeting: String,
    /// The stored minutes, with the shape of `minutes.get` before the rows add to it.
    pub minutes: Value,
    /// In the order in which the runs ended.
    pub usage: Vec<MeetingUsage>,
    pub total_cost_usd: f64,
}

impl Method for MeetingStart {
    const NAME: &'static str = "meeting.start";
    const DESCRIPTION: &'static str = "Runs a meeting: each agent, the synthesis, the check and \
        one repair. Writes the minutes, the meeting log line and the frozen snapshot. The reply \
        comes at the end.";
    const ERRORS: &'static [ErrorKind] = &[
        ErrorKind::NotFound,
        ErrorKind::Conflict,
        ErrorKind::Unavailable,
    ];
    type Params = MeetingStartParams;
    type Result = MeetingStartResult;
}

pub struct MeetingAsk;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MeetingAskParams {
    pub product: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    pub role: String,
    pub question: String,
    /// A name for the events of this call, as in `meeting.start`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meeting: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MeetingAskResult {
    pub answer: String,
    pub usage: MeetingUsage,
    /// Lines for stderr: tools of an overlay that a meeting does not allow.
    #[serde(default)]
    pub warnings: Vec<String>,
}

impl Method for MeetingAsk {
    const NAME: &'static str = "meeting.ask";
    const DESCRIPTION: &'static str =
        "Asks one agent one question in plain text. Writes no minutes.";
    const ERRORS: &'static [ErrorKind] = &[
        ErrorKind::NotFound,
        ErrorKind::Conflict,
        ErrorKind::Unavailable,
    ];
    type Params = MeetingAskParams;
    type Result = MeetingAskResult;
}

pub struct MeetingCancel;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MeetingCancelParams {
    pub meeting: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MeetingCancelResult {
    /// False when no meeting of that name runs.
    pub canceled: bool,
}

impl Method for MeetingCancel {
    const NAME: &'static str = "meeting.cancel";
    const DESCRIPTION: &'static str = "Stops the Claude runs of a meeting. The meeting writes \
        nothing, and its `meeting.start` returns `conflict`.";
    const ERRORS: &'static [ErrorKind] = &[];
    type Params = MeetingCancelParams;
    type Result = MeetingCancelResult;
}

pub struct MinutesCheck;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MinutesCheckParams {
    /// The minutes as JSON, as `agentsi check` reads them from a file.
    pub minutes: Value,
    /// The agent ids whose roles must answer. Absent: the roster of the product.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roles: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MinutesCheckResult {
    pub passed: bool,
    pub failures: Vec<String>,
}

impl Method for MinutesCheck {
    const NAME: &'static str = "minutes.check";
    const DESCRIPTION: &'static str = "The pass or fail check of minutes. Only reads.";
    const ERRORS: &'static [ErrorKind] = &[ErrorKind::NotFound, ErrorKind::Unavailable];
    type Params = MinutesCheckParams;
    type Result = MinutesCheckResult;
}

pub struct MeetingProgress;

/// One stage of a meeting. `stage` is one of these:
///
/// - `start`: the meeting began. `note` holds the question.
/// - `index`, `role`, `synthesis`, `check`, with `phase` `start` or `end`, as the TypeScript `MeetingEvent`.
/// - `warning`: `note` holds a line for the owner.
/// - `done`: the last event. `note` holds the minutes id, or `error` the reason of the end.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct MeetingProgressParams {
    pub meeting: String,
    pub product: String,
    pub stage: String,
    pub phase: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl Event for MeetingProgress {
    const NAME: &'static str = "meeting.progress";
    const DESCRIPTION: &'static str =
        "One stage of a meeting, for the log of the CLI and the meeting screen.";
    type Params = MeetingProgressParams;
}

// ---- A meeting in a conversation -------------------------------------------------------------

/// The most decisions of a card in a conversation. `meeting.card` gives all of them.
pub const CARD_DECISIONS: usize = 3;

/// Where a meeting stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MeetingState {
    /// The agents answer, at the same time.
    Answering,
    /// The answers are there, and the card is written and checked.
    Summing,
    /// The card is there.
    Done,
    /// The owner stopped it. The answers that came stay, and there is no card.
    Stopped,
    /// There is no card. `message` says why.
    Failed,
    /// The core stopped during the meeting. The answers that came stay, and there is no card.
    Interrupted,
}

impl MeetingState {
    pub fn runs(self) -> bool {
        matches!(self, MeetingState::Answering | MeetingState::Summing)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MemberState {
    Working,
    Answered,
    Failed,
    /// The meeting ended before this agent did.
    Stopped,
}

/// One agent of a meeting.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MeetingMember {
    /// The id of the agent.
    pub agent: String,
    pub name: String,
    /// Show its `name` as it is: it carries "Experimental". Null when the agent does not load.
    pub provider: Option<ProviderName>,
    pub model: Option<String>,
    pub state: MemberState,
    /// The `seq` of its `answer`.
    pub answer: Option<i64>,
    /// Why it failed.
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MeetingRun {
    /// The name of the meeting in `meeting.progress`.
    pub meeting: String,
    pub question: String,
    pub state: MeetingState,
    pub agents: Vec<MeetingMember>,
    /// The minutes, from the end of the meeting on.
    pub minutes: Option<String>,
    /// Why there is no card, or what went wrong.
    pub message: Option<String>,
}

/// A source that an agent gives for a claim.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ClaimSource {
    /// `commit`, `issue`, `path`, `url`, `story` or `ticket`.
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(rename = "ref")]
    pub reference: String,
    /// False: AgentSI did not find it. Null: a version before 0.3.0 did not keep the result. A
    /// `url` is checked for its form only.
    pub valid: Option<bool>,
}

/// Something that an agent says must happen, with its sources.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Claim {
    pub title: String,
    pub why: String,
    pub sources: Vec<ClaimSource>,
    /// True: it has no valid source, so the screen marks it.
    pub unsourced: bool,
}

/// What an agent says in a meeting beside its text.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MeetingAnswer {
    /// At most 3.
    #[serde(default)]
    pub claims: Vec<Claim>,
    /// The risks that it sees.
    #[serde(default)]
    pub concerns: Vec<String>,
    /// Null for a provider that gives no cost: see `tokens`.
    pub cost_usd: Option<f64>,
    /// The tokens, only for a provider that gives no cost.
    pub tokens: Option<u64>,
    #[serde(default)]
    pub duration_ms: u64,
}

/// An agent as a card names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CardAgent {
    pub agent: String,
    pub name: String,
}

/// A decision of a card. The status is the one of now, also in an old conversation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CardDecision {
    /// For `decision.decide` and `decision.undo`. Null: the decision was deleted.
    pub id: Option<i64>,
    pub text: String,
    pub why: String,
    /// What an agent does after the approval.
    pub action: Option<String>,
    /// Who proposed it. Null when nothing says it.
    pub by: Option<CardAgent>,
    pub sources: Vec<ClaimSource>,
    /// True: it has no valid source, so the screen marks it.
    pub unsourced: bool,
    /// `pending`, `approved` or `rejected`.
    pub status: String,
    /// Why the owner decided so.
    pub reason: Option<String>,
    pub decided_at: Option<String>,
    /// A verdict that waits for the end of its delay.
    pub waiting: Option<WaitingVerdict>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CardPosition {
    #[serde(flatten)]
    pub by: CardAgent,
    pub view: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CardDisagreement {
    pub topic: String,
    /// Who says what.
    pub positions: Vec<CardPosition>,
}

/// An agent that did not answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CardMissing {
    #[serde(flatten)]
    pub by: CardAgent,
    pub reason: String,
}

/// The result of a meeting.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MeetingCard {
    pub minutes: String,
    pub question: String,
    /// Empty for minutes of a version before 0.3.0.
    pub summary: String,
    /// The most important first. In a conversation at most 3, and `meeting.card` gives all.
    pub decisions: Vec<CardDecision>,
    /// All the decisions of the meeting. More than `decisions` has: the screen says so.
    pub decisions_total: u32,
    pub disagreements: Vec<CardDisagreement>,
    pub missing: Vec<CardMissing>,
    /// What the check of the sources found. Empty when it passed. Show it as a banner.
    pub failures: Vec<String>,
    /// The cost of the answers and of this card.
    pub cost_usd: f64,
    /// The tokens of the providers that give no cost.
    pub tokens: Option<u64>,
}

pub struct MeetingCardGet;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MeetingCardParams {
    /// The id of the minutes.
    pub minutes: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MeetingCardResult {
    /// The card with all its decisions.
    pub card: MeetingCard,
    /// The conversation of the meeting. Null for a meeting outside a conversation.
    pub thread: Option<String>,
    /// The `seq` of its owner message there.
    pub turn: Option<i64>,
}

impl Method for MeetingCardGet {
    const NAME: &'static str = "meeting.card";
    const DESCRIPTION: &'static str = "Gives the card of any minutes with all the decisions, \
        also of a meeting of the CLI or of an old version. It only reads.";
    const ERRORS: &'static [ErrorKind] = &[ErrorKind::NotFound, ErrorKind::Unavailable];
    type Params = MeetingCardParams;
    type Result = MeetingCardResult;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BriefState {
    /// The meeting waits for `meeting.brief`. Nothing runs, and the conversation takes other
    /// messages.
    Open,
    Answered,
    Skipped,
}

/// One question about the project, in plain words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BriefQuestion {
    /// The name of the field in `BriefAnswers`: `what`, `audience` or `goal`.
    pub field: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BriefAsk {
    pub state: BriefState,
    /// Why the core asks.
    pub text: String,
    pub questions: Vec<BriefQuestion>,
}

/// What the owner says about the project. AgentSI makes the brief from these words and asks no
/// model.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BriefAnswers {
    pub what: String,
    pub audience: String,
    /// What must be true in the next three months. It becomes the first objective.
    pub goal: String,
}

pub struct MeetingBrief;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MeetingBriefParams {
    pub thread: String,
    /// The `seq` of the `brief` item.
    pub seq: i64,
    /// Null: the owner skips the brief.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answers: Option<BriefAnswers>,
}

impl Method for MeetingBrief {
    const NAME: &'static str = "meeting.brief";
    const DESCRIPTION: &'static str = "Answers the questions of a `brief` item, or skips them, \
        and starts the meeting that waits for it. The core asks one time for each project. \
        `invalid` when an answer is empty. `conflict` when the item is answered or skipped \
        already. `busy` while the conversation runs.";
    const ERRORS: &'static [ErrorKind] = &[
        ErrorKind::NotFound,
        ErrorKind::Conflict,
        ErrorKind::Busy,
        ErrorKind::Unavailable,
    ];
    type Params = MeetingBriefParams;
    type Result = crate::core_api::Empty;
}
