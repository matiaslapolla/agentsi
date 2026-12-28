//! The `learning` namespace: what an agent learned in a project, as the owner sees and changes
//! it. Spec: `docs/specs/redesign-m1-meetings.md`.
//!
//! Each write sends `data.changed` with the kind `memory`.

use crate::core_api::Empty;
use crate::marks_api::DecisionShare;
use crate::method::{Catalog, Method};
use crate::rpc::ErrorKind;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub fn register(c: &mut Catalog) {
    c.method::<LearningGet>()
        .method::<LearningEdit>()
        .method::<LearningDelete>()
        .method::<LearningSet>();
}

/// The most characters of one item.
pub const ITEM_MAX: usize = 500;

const ERRORS: &[ErrorKind] = &[ErrorKind::NotFound, ErrorKind::Unavailable];
const WRITE_ERRORS: &[ErrorKind] = &[
    ErrorKind::NotFound,
    ErrorKind::Conflict,
    ErrorKind::Unavailable,
];

/// What an item comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LearnedKind {
    /// A meeting: `minutes` opens it.
    Meeting,
    /// A decision of the owner: `decision` has its id.
    Decision,
    /// A reflection that the owner took back, or one that says no more.
    Reflection,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LearnedFrom {
    pub kind: LearnedKind,
    /// The question of the meeting, the text of the decision, or the id of the reflection.
    pub text: String,
    /// The minutes of the meeting, also for a decision of a meeting. Null when they are gone.
    pub minutes: Option<String>,
    /// The conversation of the meeting. Null for a meeting outside a conversation.
    pub thread: Option<String>,
    pub decision: Option<i64>,
    /// What happened there, for example a source that does not exist. Null: the agent noted it
    /// in its answer.
    pub why: Option<String>,
}

/// One thing that an agent learned and still uses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LearnedItem {
    pub id: String,
    pub text: String,
    /// When the agent learned it. ISO 8601 UTC.
    pub at: String,
    /// Never empty.
    pub from: Vec<LearnedFrom>,
    /// The last edit of the owner. Null when there is none.
    pub edited: Option<LearnedChange>,
}

/// An edit or a delete.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LearnedChange {
    pub item: String,
    /// The text before the change.
    pub before: String,
    /// Null for a delete.
    pub after: Option<String>,
    /// `owner`.
    pub author: String,
    pub at: String,
}

pub struct LearningGet;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LearningParams {
    pub product: String,
    /// The id of the agent.
    pub agent: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LearningResult {
    pub product: String,
    pub agent: String,
    /// False: the agent writes no new memory in this project, and no prompt has the items here.
    pub on: bool,
    /// Since when it is off.
    pub off_since: Option<String>,
    /// Newest first.
    pub items: Vec<LearnedItem>,
    /// Each edit and each delete of the owner, newest first.
    pub changes: Vec<LearnedChange>,
    /// How many of its decisions the owner approved.
    pub decisions: DecisionShare,
}

impl Method for LearningGet {
    const NAME: &'static str = "learning.get";
    const DESCRIPTION: &'static str = "Gives what an agent learned in a project: each item with \
        its text, its date and the meeting or the decision that it comes from, the changes of \
        the owner, the switch, and the share of its decisions that the owner approved.";
    const ERRORS: &'static [ErrorKind] = ERRORS;
    type Params = LearningParams;
    type Result = LearningResult;
}

pub struct LearningEdit;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LearningEditParams {
    pub product: String,
    pub agent: String,
    pub item: String,
    /// One line of at most 500 characters.
    pub text: String,
}

impl Method for LearningEdit {
    const NAME: &'static str = "learning.edit";
    const DESCRIPTION: &'static str = "Changes the text of one item, and keeps the old text with \
        the author. The old text does not come back from a later reflection. `conflict` when \
        another item has this text.";
    const ERRORS: &'static [ErrorKind] = WRITE_ERRORS;
    type Params = LearningEditParams;
    type Result = LearningResult;
}

pub struct LearningDelete;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LearningDeleteParams {
    pub product: String,
    pub agent: String,
    pub item: String,
}

impl Method for LearningDelete {
    const NAME: &'static str = "learning.delete";
    const DESCRIPTION: &'static str = "Takes one item away from the agent. The change is kept \
        with the author, and the item does not come back from a later reflection.";
    const ERRORS: &'static [ErrorKind] = WRITE_ERRORS;
    type Params = LearningDeleteParams;
    type Result = LearningResult;
}

pub struct LearningSet;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LearningSetParams {
    pub product: String,
    pub agent: String,
    pub on: bool,
}

impl Method for LearningSet {
    const NAME: &'static str = "learning.set";
    const DESCRIPTION: &'static str = "Turns the learning of an agent on or off in one project. \
        Off: it writes no new memory, and no prompt, no search and no tool of an agent has its \
        stored memory. On again: the stored memory is used again.";
    const ERRORS: &'static [ErrorKind] = ERRORS;
    type Params = LearningSetParams;
    type Result = Empty;
}
