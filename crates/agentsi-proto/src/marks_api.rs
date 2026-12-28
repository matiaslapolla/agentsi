//! The verdicts of the owner: `decision.*`, and the archive: `archive.*`. Spec:
//! `docs/specs/redesign-m1-meetings.md`.
//!
//! Each write runs in one transaction of the store and sends `data.changed`
//! for each product that it changed.

use crate::method::{Catalog, Method};
use crate::rpc::ErrorKind;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub fn register(c: &mut Catalog) {
    c.method::<DecisionPending>()
        .method::<DecisionDecide>()
        .method::<DecisionUndo>()
        .method::<DecisionShares>()
        .method::<DecisionAdd>()
        .method::<DecisionArchived>()
        .method::<DecisionGet>()
        .method::<ArchiveArchive>()
        .method::<ArchiveRestore>();
}

/// A decision that waits for the owner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PendingDecisionItem {
    pub id: i64,
    pub minutes_id: Option<String>,
    pub text: String,
    pub why: Option<String>,
    pub action: Option<String>,
    /// The id of the agent that proposed it. Null when nothing says it.
    pub agent: Option<String>,
}

pub struct DecisionPending;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DecisionPendingParams {
    pub product: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DecisionPendingResult {
    /// The decisions of the oldest minutes first. The decisions of no minutes come last.
    pub decisions: Vec<PendingDecisionItem>,
}

impl Method for DecisionPending {
    const NAME: &'static str = "decision.pending";
    const DESCRIPTION: &'static str = "Lists the decisions of a project that wait for the owner \
        and that are not archived. One whose verdict waits for its delay is not here. It only \
        reads.";
    const ERRORS: &'static [ErrorKind] = &[ErrorKind::NotFound, ErrorKind::Unavailable];
    type Params = DecisionPendingParams;
    type Result = DecisionPendingResult;
}

/// What the owner decides about a decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Approved,
    Rejected,
}

impl Verdict {
    pub fn as_str(self) -> &'static str {
        match self {
            Verdict::Approved => "approved",
            Verdict::Rejected => "rejected",
        }
    }
}

/// The state of a decision after `decision.decide`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Approved,
    Rejected,
    /// The target of a reflection changed since the proposal.
    Stale,
}

pub struct DecisionDecide;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DecideParams {
    pub decision: i64,
    pub status: Verdict,
    /// Why, in the words of the owner.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Milliseconds before the verdict applies, at most 60,000. `decision.undo` takes it back
    /// in that time as if nothing was. The core keeps the time, so the verdict also applies
    /// when the client closes or the core restarts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delay_ms: Option<u32>,
}

/// The longest delay of a verdict.
pub const DELAY_MAX_MS: u32 = 60_000;
/// The most characters of a reason.
pub const REASON_MAX: usize = 1_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DecideResult {
    pub product: String,
    pub minutes_id: Option<String>,
    pub status: Outcome,
    /// What to run once the decision is approved.
    pub action: Option<String>,
    /// Why a reflection decision can never be applied. The decision is rejected, and
    /// a client reports this text as an error.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<String>,
    /// Set: the verdict waits until this time. Nothing changed yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub applies_at: Option<String>,
}

impl Method for DecisionDecide {
    const NAME: &'static str = "decision.decide";
    const DESCRIPTION: &'static str = "Approves or rejects a decision. The `decisions` row and \
        the decision inside the minutes JSON change in one transaction. An archived decision is \
        refused. A reflection decision settles its reflection. Another verdict on a decided one \
        replaces it. Sends `data.changed`, and again when a delay ends.";
    const ERRORS: &'static [ErrorKind] = &[
        ErrorKind::NotFound,
        ErrorKind::Conflict,
        ErrorKind::Unavailable,
    ];
    type Params = DecideParams;
    type Result = DecideResult;
}

pub struct DecisionUndo;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DecisionUndoParams {
    pub decision: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DecisionUndoResult {
    /// The decision, which waits again.
    pub decision: DecisionInfo,
}

impl Method for DecisionUndo {
    const NAME: &'static str = "decision.undo";
    const DESCRIPTION: &'static str = "Takes a verdict back, in its delay or later, so the \
        decision waits again. For a prompt change that a reflection proposed, the agent gets its \
        text of before as a new version. `conflict` when nothing was decided, or when the agent \
        changed since. Sends `data.changed`.";
    const ERRORS: &'static [ErrorKind] = &[
        ErrorKind::NotFound,
        ErrorKind::Conflict,
        ErrorKind::Unavailable,
    ];
    type Params = DecisionUndoParams;
    type Result = DecisionUndoResult;
}

/// How many of the decisions of an agent the owner approved.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DecisionShare {
    /// The id of the agent that proposed them.
    pub agent: String,
    pub approved: u64,
    pub rejected: u64,
    /// They wait for the owner, and the share does not count them.
    pub pending: u64,
    /// `approved` of `approved` and `rejected`, from 0 to 1. Null before the first verdict.
    pub share: Option<f64>,
}

pub struct DecisionShares;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DecisionSharesParams {
    pub product: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DecisionSharesResult {
    /// Each agent that proposed a decision, by its id.
    pub agents: Vec<DecisionShare>,
}

impl Method for DecisionShares {
    const NAME: &'static str = "decision.shares";
    const DESCRIPTION: &'static str = "The share of the decisions of each agent that the owner \
        approved in a project, with the counts. A decision with no agent counts for nobody.";
    const ERRORS: &'static [ErrorKind] = &[ErrorKind::NotFound, ErrorKind::Unavailable];
    type Params = DecisionSharesParams;
    type Result = DecisionSharesResult;
}

pub struct DecisionAdd;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DecisionAddParams {
    pub product: String,
    pub text: String,
    pub why: String,
    /// What to run once the decision is approved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    /// The id of the agent that proposes it. Without it, nobody gets the count.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DecisionAddResult {
    pub id: i64,
}

impl Method for DecisionAdd {
    const NAME: &'static str = "decision.add";
    const DESCRIPTION: &'static str = "Records a pending decision outside any meeting \
        (`kind` product). Sends `data.changed`.";
    const ERRORS: &'static [ErrorKind] = &[ErrorKind::NotFound, ErrorKind::Unavailable];
    type Params = DecisionAddParams;
    type Result = DecisionAddResult;
}

pub struct DecisionArchived;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DecisionArchivedParams {
    pub product: String,
}

/// A decision that the archive record holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ArchivedDecision {
    pub id: i64,
    /// `minutes`, `reflection` or `product`.
    pub kind: String,
    pub minutes_id: Option<String>,
    pub text: Option<String>,
    pub why: Option<String>,
    /// What to run once the decision is approved.
    pub action: Option<String>,
    /// `pending`, `approved`, `rejected` or `stale`.
    pub status: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DecisionArchivedResult {
    /// Newest id first.
    pub decisions: Vec<ArchivedDecision>,
}

impl Method for DecisionArchived {
    const NAME: &'static str = "decision.archived";
    const DESCRIPTION: &'static str = "Lists the decisions of a product that are archived, \
        newest id first. `archive.restore` brings one back. It only reads.";
    const ERRORS: &'static [ErrorKind] = &[ErrorKind::NotFound, ErrorKind::Unavailable];
    type Params = DecisionArchivedParams;
    type Result = DecisionArchivedResult;
}

pub struct DecisionGet;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DecisionGetParams {
    pub product: String,
    pub ids: Vec<i64>,
}

/// One stored decision, as a view of the desk conversation reads it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DecisionInfo {
    pub id: i64,
    /// `minutes`, `reflection` or `product`.
    pub kind: String,
    pub minutes_id: Option<String>,
    pub text: String,
    pub why: Option<String>,
    /// What to run once the decision is approved.
    pub action: Option<String>,
    /// `pending`, `approved`, `rejected` or `stale`.
    pub status: Option<String>,
    /// True when the archive record holds the decision.
    pub archived: bool,
    /// The id of the agent that proposed it. Null when nothing says it.
    #[serde(default)]
    pub agent: Option<String>,
    /// Why the owner approved or rejected it.
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub decided_at: Option<String>,
    /// A verdict that waits for the end of its delay.
    #[serde(default)]
    pub waiting: Option<WaitingVerdict>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WaitingVerdict {
    pub status: Verdict,
    pub reason: Option<String>,
    /// When it applies. ISO 8601 UTC.
    pub at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DecisionGetResult {
    /// In the order of `ids`. An id that the product does not have is left out.
    pub decisions: Vec<DecisionInfo>,
}

impl Method for DecisionGet {
    const NAME: &'static str = "decision.get";
    const DESCRIPTION: &'static str = "Gives the decisions of a product with these ids, \
        archived or not, with their status. A view of the desk conversation reads it. It only \
        reads.";
    const ERRORS: &'static [ErrorKind] = &[ErrorKind::NotFound, ErrorKind::Unavailable];
    type Params = DecisionGetParams;
    type Result = DecisionGetResult;
}

/// The kind of record that an archive record names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ArchiveKind {
    Minutes,
    Decision,
    Story,
    Product,
}

impl ArchiveKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ArchiveKind::Minutes => "minutes",
            ArchiveKind::Decision => "decision",
            ArchiveKind::Story => "story",
            ArchiveKind::Product => "product",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ArchiveParams {
    pub product: String,
    pub kind: ArchiveKind,
    /// The minutes id, the decision number or the story id. Left out for the whole product.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ArchiveResult {
    pub product: String,
    pub kind: ArchiveKind,
    pub id: Option<String>,
}

pub struct ArchiveArchive;

impl Method for ArchiveArchive {
    const NAME: &'static str = "archive.archive";
    const DESCRIPTION: &'static str = "Hides a minutes, a pending decision, a story or a whole \
        product from the lists and the counts. It writes one `archive_records` row and deletes \
        nothing. An archived record is a conflict. Sends `data.changed`.";
    const ERRORS: &'static [ErrorKind] = &[
        ErrorKind::NotFound,
        ErrorKind::Invalid,
        ErrorKind::Conflict,
        ErrorKind::Unavailable,
    ];
    type Params = ArchiveParams;
    type Result = ArchiveResult;
}

pub struct ArchiveRestore;

impl Method for ArchiveRestore {
    const NAME: &'static str = "archive.restore";
    const DESCRIPTION: &'static str = "Brings an archived minutes, decision, story or product \
        back to the lists. A record that is not archived is a conflict. Sends `data.changed`.";
    const ERRORS: &'static [ErrorKind] = &[
        ErrorKind::NotFound,
        ErrorKind::Invalid,
        ErrorKind::Conflict,
        ErrorKind::Unavailable,
    ];
    type Params = ArchiveParams;
    type Result = ArchiveResult;
}
