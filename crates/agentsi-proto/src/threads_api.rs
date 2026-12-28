//! The `threads` namespace: the conversations of each project. Spec:
//! `docs/specs/redesign-c1-threads.md`.
//!
//! A client keeps itself current with the topic `threads`: `threads.changed` has the whole row
//! of the list, and `threads.item` an item that is new or that changed, by its `seq`. After
//! `core.lagged`, it reads again.

use crate::agents_api::ProviderName;
use crate::core_api::Empty;
use crate::desk_session_api::View;
use crate::meeting_api::{BriefAsk, MeetingAnswer, MeetingCard, MeetingRun};
use crate::method::{Catalog, Event, Method};
use crate::permission_api::{ModeView, Permission, WorkCopy, WorkLeft};
use crate::rpc::ErrorKind;
use crate::ticket_api::TicketState;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub fn register(c: &mut Catalog) {
    c.method::<ThreadsList>()
        .method::<ThreadsSearch>()
        .method::<ThreadsCreate>()
        .method::<ThreadsRename>()
        .method::<ThreadsArchive>()
        .method::<ThreadsRestore>()
        .method::<ThreadsDelete>()
        .method::<ThreadsConfigure>()
        .method::<ThreadsGet>()
        .method::<ThreadsItem>()
        .method::<ThreadsCheck>()
        .method::<ThreadsSend>()
        .method::<ThreadsStop>()
        .method::<ThreadsQueueEdit>()
        .method::<ThreadsQueueOrder>()
        .method::<ThreadsQueueRemove>()
        .method::<ThreadsQueueClear>()
        .method::<ThreadsQueueRun>()
        .method::<ThreadsDraft>()
        .method::<ThreadsSuggest>()
        .method::<ThreadsImageAdd>()
        .method::<ThreadsImage>()
        .event::<ThreadsChanged>()
        .event::<ThreadsRemoved>()
        .event::<ThreadsItemEvent>()
        .event::<ThreadsDelta>()
        .event::<ThreadsQueue>();
}

/// The conversations of a page when the request gives no limit, and the most.
pub const LIST_PAGE: u32 = 100;
pub const LIST_MAX: u32 = 500;
/// The items of a page when the request gives no limit, and the most.
pub const ITEMS_PAGE: u32 = 200;
pub const ITEMS_MAX: u32 = 500;
/// The most characters of a title.
pub const TITLE_MAX: usize = 120;
/// The most characters of one message.
pub const TEXT_MAX: usize = 200_000;
/// The most attachments of one message, and the most images among them.
pub const ATTACHMENTS_MAX: usize = 50;
pub const IMAGES_MAX: usize = 10;
/// The most bytes of one image. Claude refuses a larger one.
pub const IMAGE_BYTES_MAX: usize = 5 * 1024 * 1024;

/// What a conversation does now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ThreadState {
    /// Nothing runs. The next message starts a run.
    Idle,
    /// Too many conversations run. The first message of the queue starts when one ends.
    Waiting,
    /// The program of the agent starts.
    Starting,
    /// The agent works on an answer.
    Working,
    /// The owner stopped the run, and it has not ended yet.
    Stopping,
    /// The provider needs the owner, for example for a login. `message` says what to do. The
    /// next message checks it again.
    Auth,
    /// The last run failed. `message` says why. The next message tries again.
    Failed,
}

impl ThreadState {
    /// True while a message goes to the queue.
    pub fn is_busy(self) -> bool {
        matches!(
            self,
            ThreadState::Waiting
                | ThreadState::Starting
                | ThreadState::Working
                | ThreadState::Stopping
        )
    }
}

/// An agent as a conversation names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadAgent {
    pub id: String,
    /// The name for a person. It is the id when the agent is gone.
    pub name: String,
    /// The provider that runs it now. Show its `name` as it is: it carries "Experimental".
    pub provider: ProviderName,
    /// The model that the next message uses. Null: the default of the provider.
    pub model: Option<String>,
    pub effort: Option<String>,
}

/// One row of the list of conversations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadView {
    pub id: String,
    pub product: String,
    /// The agent in charge.
    pub agent: ThreadAgent,
    /// Null until the first message gives it.
    pub title: Option<String>,
    pub state: ThreadState,
    /// What the state needs, or why it failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// ISO 8601 UTC.
    pub created_at: String,
    /// The time of the last message. ISO 8601 UTC.
    pub updated_at: String,
    /// Set: the conversation is in the archive.
    pub archived_at: Option<String>,
    /// The conversation where the owner named the agent of this one with `@`.
    pub parent: Option<String>,
    /// The messages that wait.
    pub queued: u32,
    /// The model that the owner chose for this conversation. Null: the one of the agent.
    pub model: Option<String>,
    /// The effort that the owner chose for this conversation. Null: the one of the agent.
    pub effort: Option<String>,
    pub mode: ModeView,
    /// The permission requests that wait for the owner. The run waits with them.
    pub permissions: u32,
    /// The work copy, once a message made it.
    pub work: Option<WorkCopy>,
}

/// Something that goes with a message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Attachment {
    /// A file of the project, by its path from the project folder. The agent gets the path and
    /// reads the file.
    File { path: String },
    /// A ticket of the project. The agent gets its present text.
    Ticket { id: String },
    /// A skill. The agent gets its instructions.
    Skill { name: String },
    /// An image that `threads.image_add` stored in this conversation.
    Image { id: String, name: String },
}

/// The text and the attachments of a message, of a draft or of a message in the queue.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Message {
    #[serde(default)]
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
}

impl Message {
    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty() && self.attachments.is_empty()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StepKind {
    Command,
    Read,
    Search,
    Edit,
    Web,
    Tool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StepStatus {
    Running,
    Done,
    Failed,
    /// The owner or a rule said no.
    Denied,
    /// The run ended before the step did.
    Stopped,
}

/// Which way a link goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LinkWay {
    /// The message above opened the other conversation.
    Opened,
    /// This conversation comes from the other one.
    From,
}

/// One item of a conversation. An item of a kind that this version does not know comes as
/// `text`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ThreadItem {
    /// A message of the owner.
    Owner {
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<Attachment>,
    },
    /// One message of an agent, in Markdown.
    Reply {
        text: String,
        /// True: the run ended before the message did, so the text can stop in a word.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        partial: bool,
    },
    /// One step of the work of an agent. The same item comes again when the step ends.
    Step {
        step: StepKind,
        /// One line, such as `Read: docs/a.md`.
        title: String,
        status: StepStatus,
        /// Null while it runs.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ms: Option<u64>,
        /// The files that an edit changes.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<String>,
        /// True: `threads.item` gives the end of the output, or the diff of an edit.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        has_output: bool,
    },
    /// A step of a version before 0.3.0, as one line.
    Tool { line: String },
    /// A view that an agent showed. A page has an empty `html` here, and `threads.item` gives
    /// it.
    View {
        view: View,
        /// The items of a checklist that the owner checked, from 0, in order.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        checked: Vec<u32>,
        /// The characters of the HTML of a page.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        html_len: Option<u64>,
    },
    /// One line about a change of the project. The next message carries it to the agent.
    Note {
        text: String,
        /// True: it says something only for this conversation.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        only_here: bool,
    },
    /// One line for the owner. The agent does not get it.
    Info { text: String },
    /// A link to another conversation.
    Link {
        way: LinkWay,
        thread: String,
        /// The id and the name of the agent of the other conversation.
        agent: String,
        name: String,
        /// The title of the other conversation when the link was made.
        title: String,
    },
    /// A meeting that `@all` started. The same item comes again when an agent answers and at the
    /// end. Each answer comes as `answer`, and the result as `card`.
    Meeting { run: MeetingRun },
    /// The answer of one agent in a meeting. The entry says who, on which provider and model.
    Answer {
        /// The view of the agent, in Markdown.
        text: String,
        #[serde(flatten)]
        answer: MeetingAnswer,
    },
    /// The result of a meeting.
    Card {
        /// The card as plain sentences, for `voice.play` and for a client that does not know
        /// the card.
        text: String,
        card: MeetingCard,
    },
    /// Before the first meeting of a project with no brief: the core asks what the project is.
    /// `meeting.brief` answers or skips, and the meeting starts.
    Brief { ask: BriefAsk },
    /// A question of the agent to the owner. The same item comes again with the answer.
    Permission { permission: Permission },
    /// The end of a run.
    End {
        /// 0 for a provider that gives no cost: see `tokens`.
        cost_usd: f64,
        /// The tokens of the run, only for a provider that gives no cost.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tokens: Option<u64>,
        duration_ms: u64,
        /// True: the owner stopped the run.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        stopped: bool,
        /// Why the run failed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    /// The agent could not run, or its program stopped.
    Error { message: String },
    /// An item that this version cannot show in its own form.
    Text { text: String },
}

impl ThreadItem {
    /// The `kind` of the item, as stored.
    pub fn kind(&self) -> &'static str {
        match self {
            ThreadItem::Owner { .. } => "owner",
            ThreadItem::Reply { .. } => "reply",
            ThreadItem::Step { .. } => "step",
            ThreadItem::Tool { .. } => "tool",
            ThreadItem::View { .. } => "view",
            ThreadItem::Note { .. } => "note",
            ThreadItem::Info { .. } => "info",
            ThreadItem::Link { .. } => "link",
            ThreadItem::Meeting { .. } => "meeting",
            ThreadItem::Answer { .. } => "answer",
            ThreadItem::Card { .. } => "card",
            ThreadItem::Brief { .. } => "brief",
            ThreadItem::Permission { .. } => "permission",
            ThreadItem::End { .. } => "end",
            ThreadItem::Error { .. } => "error",
            ThreadItem::Text { .. } => "text",
        }
    }

    /// The item of a stored body. A body that this version does not know becomes text, so an
    /// old or a newer conversation always shows.
    pub fn read(body: &str) -> ThreadItem {
        serde_json::from_str(body).unwrap_or_else(|_| ThreadItem::Text { text: plain(body) })
    }
}

/// The words of an unknown item: its text when it has one, else its data.
fn plain(body: &str) -> String {
    let Ok(mut value) = serde_json::from_str::<Value>(body) else {
        return body.to_string();
    };
    for key in ["text", "message", "line", "summary", "title"] {
        if let Some(text) = value[key].as_str().filter(|t| !t.trim().is_empty()) {
            return text.to_string();
        }
    }
    if let Some(object) = value.as_object_mut() {
        object.remove("kind");
        if let Some(view) = object.get("view").filter(|v| v.is_object()) {
            value = view.clone();
        }
    }
    serde_json::to_string_pretty(&value).unwrap_or_default()
}

/// Who wrote an item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WrittenBy {
    /// The id of the agent.
    pub agent: String,
    pub name: String,
    /// The provider that answered. Null when a version before 0.3.0 did not store it.
    pub provider: Option<ProviderName>,
    /// The model that answered. Null when the program did not say it.
    pub model: Option<String>,
}

/// One item with its place in the conversation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadEntry {
    /// The number of the item in its conversation. It only grows.
    pub seq: i64,
    /// The `seq` of the owner message that this item belongs to. A message that opened another
    /// conversation can stand between the items of a run.
    pub turn: Option<i64>,
    /// ISO 8601 UTC.
    pub at: String,
    /// The agent, its provider and its model. Null for an item of the owner or of the core.
    pub by: Option<WrittenBy>,
    pub item: ThreadItem,
}

/// A message that waits for the end of a run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct QueuedMessage {
    pub id: i64,
    #[serde(flatten)]
    pub message: Message,
    pub at: String,
}

/// The message of an agent that streams now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LiveText {
    pub by: WrittenBy,
    /// All of the message up to now. A `threads.delta` with an `offset` below its length in
    /// bytes is in it already.
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadIdParams {
    pub thread: String,
}

const THREAD_ERRORS: &[ErrorKind] = &[ErrorKind::NotFound, ErrorKind::Unavailable];
const RUN_ERRORS: &[ErrorKind] = &[
    ErrorKind::NotFound,
    ErrorKind::Conflict,
    ErrorKind::Busy,
    ErrorKind::Unavailable,
];

pub struct ThreadsList;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsListParams {
    /// Null: the conversations of all projects.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product: Option<String>,
    /// Only the conversations with this agent in charge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// True: the archive. False: the others.
    #[serde(default)]
    pub archived: bool,
    /// The `next` of the page before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    /// 100 without it, at most 500.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsListResult {
    /// The newest message first.
    pub threads: Vec<ThreadView>,
    /// For `before` of the next page. Null when this page is the last one.
    #[serde(default)]
    pub next: Option<String>,
}

impl Method for ThreadsList {
    const NAME: &'static str = "threads.list";
    const DESCRIPTION: &'static str = "The conversations of one project or of all, with the \
        newest message first.";
    const ERRORS: &'static [ErrorKind] = THREAD_ERRORS;
    type Params = ThreadsListParams;
    type Result = ThreadsListResult;
}

pub struct ThreadsSearch;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsSearchParams {
    /// Words. Each one must be in the title or in one message, and the last one can be the
    /// start of a word. The case and the accents do not count.
    pub query: String,
    /// Null: all projects.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product: Option<String>,
    /// The most conversations: 20 without it, at most 100.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// A part of a found text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FoundPart {
    pub text: String,
    /// True: one of the words of the search.
    pub hit: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FoundMessage {
    pub seq: i64,
    /// True: the owner wrote it. False: an agent.
    pub owner: bool,
    pub at: String,
    /// The words around the found ones, in order.
    pub parts: Vec<FoundPart>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FoundThread {
    pub thread: ThreadView,
    /// The title has the words.
    pub in_title: bool,
    /// The newest messages with the words, at most 3.
    pub messages: Vec<FoundMessage>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsSearchResult {
    /// The found titles first, then the newest found message.
    pub threads: Vec<FoundThread>,
}

impl Method for ThreadsSearch {
    const NAME: &'static str = "threads.search";
    const DESCRIPTION: &'static str = "Finds words in the titles and the messages of the \
        conversations, also in the archive. To open one at a message, call threads.get with \
        `before` a few items after its seq.";
    const ERRORS: &'static [ErrorKind] = THREAD_ERRORS;
    type Params = ThreadsSearchParams;
    type Result = ThreadsSearchResult;
}

pub struct ThreadsCreate;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsCreateParams {
    pub product: String,
    /// The agent in charge. `pm` when it is missing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadResult {
    pub thread: ThreadView,
}

impl Method for ThreadsCreate {
    const NAME: &'static str = "threads.create";
    const DESCRIPTION: &'static str = "Makes a conversation. When the newest one of the \
        project has the same agent and nothing in it, it gives that one, so empty \
        conversations do not pile up. It starts no program.";
    const ERRORS: &'static [ErrorKind] = THREAD_ERRORS;
    type Params = ThreadsCreateParams;
    type Result = ThreadResult;
}

pub struct ThreadsRename;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsRenameParams {
    pub thread: String,
    /// One line of at most 120 characters.
    pub title: String,
}

impl Method for ThreadsRename {
    const NAME: &'static str = "threads.rename";
    const DESCRIPTION: &'static str = "Gives a conversation another title.";
    const ERRORS: &'static [ErrorKind] = THREAD_ERRORS;
    type Params = ThreadsRenameParams;
    type Result = ThreadResult;
}

pub struct ThreadsArchive;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsArchiveResult {
    pub thread: ThreadView,
    /// What happened with the work copy. Only a copy with nothing to lose goes.
    pub work: WorkLeft,
}

impl Method for ThreadsArchive {
    const NAME: &'static str = "threads.archive";
    const DESCRIPTION: &'static str = "Moves a conversation to the archive. `busy` while it \
        runs. In the archive it can be read and found, and it takes no message. A work copy \
        with changes stays, and the answer says so.";
    const ERRORS: &'static [ErrorKind] = RUN_ERRORS;
    type Params = ThreadIdParams;
    type Result = ThreadsArchiveResult;
}

pub struct ThreadsRestore;

impl Method for ThreadsRestore {
    const NAME: &'static str = "threads.restore";
    const DESCRIPTION: &'static str = "Takes a conversation out of the archive.";
    const ERRORS: &'static [ErrorKind] = THREAD_ERRORS;
    type Params = ThreadIdParams;
    type Result = ThreadResult;
}

pub struct ThreadsDelete;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsDeleteParams {
    pub thread: String,
    /// `version` of the `threads.changes` that the owner saw and agreed to lose. Without it, a
    /// conversation with changes in its work copy stays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discard: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsDeleteResult {
    /// What happened with the work copy. `kept`: AgentSI could not read it, so it stays on the
    /// disk with its branch.
    pub work: WorkLeft,
}

impl Method for ThreadsDelete {
    const NAME: &'static str = "threads.delete";
    const DESCRIPTION: &'static str = "Deletes a conversation with its messages, its queue, its \
        draft and its images, and stops its run. Nothing brings it back. The client asks first. \
        `conflict` when its work copy has changes that `discard` does not name: then nothing is \
        deleted, and the message says how many files it is about.";
    const ERRORS: &'static [ErrorKind] = RUN_ERRORS;
    type Params = ThreadsDeleteParams;
    type Result = ThreadsDeleteResult;
}

pub struct ThreadsConfigure;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsConfigureParams {
    pub thread: String,
    /// A model of the provider of the agent, from `agents.providers`. Null: the one of the
    /// agent.
    #[serde(default)]
    pub model: Option<String>,
    /// Null: the one of the agent.
    #[serde(default)]
    pub effort: Option<String>,
}

impl Method for ThreadsConfigure {
    const NAME: &'static str = "threads.configure";
    const DESCRIPTION: &'static str = "Chooses the model and the effort of one conversation. A \
        run goes on with what it has, and the next message uses the new values.";
    const ERRORS: &'static [ErrorKind] = THREAD_ERRORS;
    type Params = ThreadsConfigureParams;
    type Result = ThreadResult;
}

pub struct ThreadsGet;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsGetParams {
    pub thread: String,
    /// Only the last items with a smaller `seq`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<i64>,
    /// Only the first items with a larger `seq`. Without `before` and `after`: the last items.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<i64>,
    /// 200 without it, at most 500.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsGetResult {
    pub thread: ThreadView,
    /// Oldest first.
    pub items: Vec<ThreadEntry>,
    /// There are items before the first one here.
    pub more_before: bool,
    /// There are items after the last one here.
    pub more_after: bool,
    /// The message that streams now. Its item comes when it is complete.
    pub live: Option<LiveText>,
    /// The messages that wait, the next one first.
    pub queue: Vec<QueuedMessage>,
    /// What the owner typed and did not send.
    pub draft: Message,
}

impl Method for ThreadsGet {
    const NAME: &'static str = "threads.get";
    const DESCRIPTION: &'static str = "Gives a conversation: a page of its items, the message \
        that streams now, the queue and the draft.";
    const ERRORS: &'static [ErrorKind] = THREAD_ERRORS;
    type Params = ThreadsGetParams;
    type Result = ThreadsGetResult;
}

pub struct ThreadsItem;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsItemParams {
    pub thread: String,
    pub seq: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsItemResult {
    /// The whole item: a page has its HTML here.
    pub entry: ThreadEntry,
    /// The end of the output of a step, or the diff of an edit.
    pub output: Option<String>,
}

impl Method for ThreadsItem {
    const NAME: &'static str = "threads.item";
    const DESCRIPTION: &'static str = "Gives one item with the parts that a page of \
        threads.get leaves out.";
    const ERRORS: &'static [ErrorKind] = THREAD_ERRORS;
    type Params = ThreadsItemParams;
    type Result = ThreadsItemResult;
}

pub struct ThreadsCheck;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsCheckParams {
    pub thread: String,
    /// The `seq` of the `view` item of a checklist.
    pub seq: i64,
    /// All the items that are checked now, from 0.
    pub checked: Vec<u32>,
}

impl Method for ThreadsCheck {
    const NAME: &'static str = "threads.check";
    const DESCRIPTION: &'static str = "Stores the checked items of a checklist, and a note that \
        the next message carries to the agent.";
    const ERRORS: &'static [ErrorKind] = THREAD_ERRORS;
    type Params = ThreadsCheckParams;
    type Result = Empty;
}

pub struct ThreadsSend;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsSendParams {
    pub thread: String,
    #[serde(flatten)]
    pub message: Message,
}

/// A conversation that a message opened with `@name`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OpenedThread {
    pub thread: ThreadView,
    /// Set: the agent cannot run now, and the message is the draft of that conversation.
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsSendResult {
    /// The `seq` of the stored message. Null when it went to the queue.
    pub seq: Option<i64>,
    /// The id in the queue. Null when the message was sent.
    pub queued: Option<i64>,
    /// The conversations that the message opened. When there is one, the message went to them
    /// and not to the agent of this conversation.
    pub opened: Vec<OpenedThread>,
}

impl Method for ThreadsSend {
    const NAME: &'static str = "threads.send";
    const DESCRIPTION: &'static str = "Sends a message, and empties the draft. During a run, \
        the message goes to the queue. With `@name` of another agent, by its id or its name, it \
        opens a conversation with that agent. With `@all`, each agent of the project answers in \
        this conversation, and a `card` follows: see the item `meeting`. `invalid` for a file outside the project, a \
        secret file, or an attachment that does not exist. `unavailable` when the provider \
        cannot run: then nothing is stored.";
    const ERRORS: &'static [ErrorKind] = RUN_ERRORS;
    type Params = ThreadsSendParams;
    type Result = ThreadsSendResult;
}

pub struct ThreadsStop;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsStopResult {
    /// False when nothing ran.
    pub stopped: bool,
}

impl Method for ThreadsStop {
    const NAME: &'static str = "threads.stop";
    const DESCRIPTION: &'static str = "Stops the run and keeps the conversation. The text up \
        to now stays, as a `reply` with `partial`. A meeting keeps the answers that came, and it \
        gets no card. The queue stays too, and it waits for the \
        next message or for threads.queue_run. A program that does not stop within 5 s is \
        killed.";
    const ERRORS: &'static [ErrorKind] = THREAD_ERRORS;
    type Params = ThreadIdParams;
    type Result = ThreadsStopResult;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct QueueResult {
    /// The next one first.
    pub queue: Vec<QueuedMessage>,
}

const QUEUE_ERRORS: &[ErrorKind] = &[ErrorKind::NotFound, ErrorKind::Unavailable];

pub struct ThreadsQueueEdit;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsQueueEditParams {
    pub thread: String,
    pub id: i64,
    #[serde(flatten)]
    pub message: Message,
}

impl Method for ThreadsQueueEdit {
    const NAME: &'static str = "threads.queue_edit";
    const DESCRIPTION: &'static str = "Replaces a message that waits. `not_found` when it was \
        sent in the meantime.";
    const ERRORS: &'static [ErrorKind] = QUEUE_ERRORS;
    type Params = ThreadsQueueEditParams;
    type Result = QueueResult;
}

pub struct ThreadsQueueOrder;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsQueueOrderParams {
    pub thread: String,
    /// The messages that come first, in this order. The others follow as they were.
    pub ids: Vec<i64>,
}

impl Method for ThreadsQueueOrder {
    const NAME: &'static str = "threads.queue_order";
    const DESCRIPTION: &'static str = "Changes the order of the queue.";
    const ERRORS: &'static [ErrorKind] = QUEUE_ERRORS;
    type Params = ThreadsQueueOrderParams;
    type Result = QueueResult;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsQueueIdParams {
    pub thread: String,
    pub id: i64,
}

pub struct ThreadsQueueRemove;

impl Method for ThreadsQueueRemove {
    const NAME: &'static str = "threads.queue_remove";
    const DESCRIPTION: &'static str = "Takes one message out of the queue. `not_found` when it \
        was sent in the meantime.";
    const ERRORS: &'static [ErrorKind] = QUEUE_ERRORS;
    type Params = ThreadsQueueIdParams;
    type Result = QueueResult;
}

pub struct ThreadsQueueClear;

impl Method for ThreadsQueueClear {
    const NAME: &'static str = "threads.queue_clear";
    const DESCRIPTION: &'static str = "Empties the queue.";
    const ERRORS: &'static [ErrorKind] = QUEUE_ERRORS;
    type Params = ThreadIdParams;
    type Result = QueueResult;
}

pub struct ThreadsQueueRun;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsQueueRunParams {
    pub thread: String,
    /// The message to send first. Null: the first one of the queue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<i64>,
}

impl Method for ThreadsQueueRun {
    const NAME: &'static str = "threads.queue_run";
    const DESCRIPTION: &'static str = "Sends the queue now. It stops the run first when there \
        is one. After a stop, a failure or a restart of the core, the queue waits until the \
        owner calls this or sends a message.";
    const ERRORS: &'static [ErrorKind] = RUN_ERRORS;
    type Params = ThreadsQueueRunParams;
    type Result = Empty;
}

pub struct ThreadsDraft;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsDraftParams {
    pub thread: String,
    #[serde(flatten)]
    pub message: Message,
}

impl Method for ThreadsDraft {
    const NAME: &'static str = "threads.draft";
    const DESCRIPTION: &'static str = "Keeps what the owner typed and did not send. An empty \
        message deletes the draft. It checks no attachment, and sends no event. Call it a \
        moment after the last key, not at each key.";
    const ERRORS: &'static [ErrorKind] = THREAD_ERRORS;
    type Params = ThreadsDraftParams;
    type Result = Empty;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SuggestKind {
    /// For `@`: the files of the project that git does not ignore, and no secret one.
    File,
    /// For `@`: the tickets, the open ones first.
    Ticket,
    /// For `@`: the agents of the project.
    Agent,
    /// For `/`: the skills of the project and of the owner.
    Skill,
}

pub struct ThreadsSuggest;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsSuggestParams {
    pub product: String,
    pub kind: SuggestKind,
    /// What the owner typed after `@` or `/`. Empty: the first ones.
    #[serde(default)]
    pub query: String,
    /// 20 without it, at most 100.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SkillFrom {
    Project,
    Owner,
}

/// One line of the list of `@` or `/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Suggestion {
    File {
        path: String,
    },
    Ticket {
        id: String,
        title: String,
        state: TicketState,
    },
    /// It goes into the text as `@<id>`. It is no attachment.
    Agent {
        id: String,
        name: String,
        purpose: String,
        provider: ProviderName,
    },
    Skill {
        name: String,
        description: String,
        from: SkillFrom,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsSuggestResult {
    /// Best first.
    pub items: Vec<Suggestion>,
}

impl Method for ThreadsSuggest {
    const NAME: &'static str = "threads.suggest";
    const DESCRIPTION: &'static str = "The list for `@` or `/` in the composer. The core keeps \
        the list of the files in memory, so each key can call it.";
    const ERRORS: &'static [ErrorKind] = THREAD_ERRORS;
    type Params = ThreadsSuggestParams;
    type Result = ThreadsSuggestResult;
}

pub struct ThreadsImageAdd;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsImageAddParams {
    pub thread: String,
    /// The name for the owner, such as `screenshot.png`.
    #[serde(default)]
    pub name: String,
    /// The bytes of a PNG, JPEG, GIF or WebP image in base64. At most 5 MB before base64.
    pub data: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsImageAddResult {
    /// For the draft and for the message.
    pub attachment: Attachment,
}

impl Method for ThreadsImageAdd {
    const NAME: &'static str = "threads.image_add";
    const DESCRIPTION: &'static str = "Stores an image for a message of this conversation. One \
        that no message, no draft and no queue names goes after a day.";
    const ERRORS: &'static [ErrorKind] = THREAD_ERRORS;
    type Params = ThreadsImageAddParams;
    type Result = ThreadsImageAddResult;
}

pub struct ThreadsImage;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsImageParams {
    pub thread: String,
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsImageResult {
    pub name: String,
    /// `image/png`, `image/jpeg`, `image/gif` or `image/webp`.
    pub mime: String,
    /// The bytes in base64.
    pub data: String,
}

impl Method for ThreadsImage {
    const NAME: &'static str = "threads.image";
    const DESCRIPTION: &'static str = "Gives the bytes of an image of a conversation.";
    const ERRORS: &'static [ErrorKind] = THREAD_ERRORS;
    type Params = ThreadsImageParams;
    type Result = ThreadsImageResult;
}

pub struct ThreadsChanged;

impl Event for ThreadsChanged {
    const NAME: &'static str = "threads.changed";
    const DESCRIPTION: &'static str = "A conversation is new, or its row of the list changed: \
        the state, the title, the time, the archive mark, the queue, the model, the mode, the \
        permission requests or the work copy.";
    type Params = ThreadResult;
}

pub struct ThreadsRemoved;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsRemovedParams {
    pub product: String,
    pub thread: String,
}

impl Event for ThreadsRemoved {
    const NAME: &'static str = "threads.removed";
    const DESCRIPTION: &'static str = "The owner deleted a conversation. A clear of a whole \
        project sends `data.changed` with the kind `clear` instead.";
    type Params = ThreadsRemovedParams;
}

pub struct ThreadsItemEvent;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsItemEventParams {
    pub product: String,
    pub thread: String,
    pub entry: ThreadEntry,
}

impl Event for ThreadsItemEvent {
    const NAME: &'static str = "threads.item";
    const DESCRIPTION: &'static str = "An item is new, or it changed: then its `seq` is one \
        that the client has. A `reply` ends the message that streams.";
    type Params = ThreadsItemEventParams;
}

pub struct ThreadsDelta;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsDeltaParams {
    pub product: String,
    pub thread: String,
    /// The id of the agent that writes.
    pub agent: String,
    /// The bytes of the message before this part. 0 starts a new message.
    pub offset: u64,
    pub text: String,
}

impl Event for ThreadsDelta {
    const NAME: &'static str = "threads.delta";
    const DESCRIPTION: &'static str = "The next part of a message of an agent, while it \
        streams.";
    type Params = ThreadsDeltaParams;
}

pub struct ThreadsQueue;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsQueueParams {
    pub product: String,
    pub thread: String,
    /// The next one first.
    pub queue: Vec<QueuedMessage>,
}

impl Event for ThreadsQueue {
    const NAME: &'static str = "threads.queue";
    const DESCRIPTION: &'static str = "The queue of a conversation changed.";
    type Params = ThreadsQueueParams;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desk_session_api::DeskItem;
    use serde_json::json;

    fn read(body: Value) -> ThreadItem {
        ThreadItem::read(&body.to_string())
    }

    #[test]
    fn each_item_of_the_desk_conversation_still_reads() {
        for body in [
            json!({"kind": "owner", "text": "hi"}),
            json!({"kind": "reply", "text": "hello"}),
            json!({"kind": "tool", "line": "Read: a.md"}),
            json!({"kind": "view", "view": {"kind": "decisions", "ids": [1]}}),
            json!({"kind": "view", "view": {"kind": "checklist", "title": "T", "items": ["a"]}, "checked": [0]}),
            json!({"kind": "note", "text": "n"}),
            json!({"kind": "end", "cost_usd": 0.1, "duration_ms": 5}),
            json!({"kind": "end", "cost_usd": 0.0, "tokens": 7, "duration_ms": 5, "error": "e"}),
            json!({"kind": "error", "message": "e"}),
        ] {
            serde_json::from_value::<DeskItem>(body.clone()).unwrap();
            let item = read(body.clone());
            assert_eq!(item.kind(), body["kind"]);
            assert_eq!(serde_json::to_value(&item).unwrap(), body);
        }
    }

    #[test]
    fn an_item_of_an_unknown_kind_becomes_text() {
        for (body, want) in [
            (json!({"kind": "poll", "text": "Which one?"}), "Which one?"),
            (json!({"kind": "step", "title": "No status"}), "No status"),
            (
                json!({"kind": "view", "view": {"kind": "map", "title": "Rome"}}),
                "{\n  \"kind\": \"map\",\n  \"title\": \"Rome\"\n}",
            ),
            (json!({"kind": "poll", "n": 1}), "{\n  \"n\": 1\n}"),
            (json!([1]), "[\n  1\n]"),
        ] {
            assert_eq!(read(body), ThreadItem::Text { text: want.into() });
        }
    }
}
