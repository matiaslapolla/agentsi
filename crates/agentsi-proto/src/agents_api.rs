//! The agents: `agents.*`. An agent has a name, a purpose, a provider, a model, a prompt, a
//! memory, permissions and a voice. It works for one project, or for all of them. Spec:
//! `docs/specs/redesign-a1-agents.md`.
//!
//! `product` names the project. In the reference of an agent, no `product` means the agent for
//! all projects. An agent of a project hides the one for all with the same id in that project.
//!
//! Each write sends `data.changed` with the kind `roles`, the name that the clients of before
//! 0.3.0 follow. `product` is empty for an agent for all projects.

use crate::method::{Catalog, Method};
use crate::rpc::ErrorKind;
use crate::story_api::StoryUsage;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub fn register(c: &mut Catalog) {
    c.method::<AgentsList>()
        .method::<AgentsGet>()
        .method::<AgentsTemplates>()
        .method::<AgentsProviders>()
        .method::<AgentsCreate>()
        .method::<AgentsUpdate>()
        .method::<AgentsDuplicate>()
        .method::<AgentsArchive>()
        .method::<AgentsRestore>()
        .method::<AgentsEnable>()
        .method::<AgentsVersions>()
        .method::<AgentsRevert>()
        .method::<AgentsDraft>()
        .method::<AgentsTry>();
}

/// The program that runs an agent.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ProviderId {
    #[default]
    Claude,
    Codex,
}

/// The models of Claude Code: the id that `claude --model` takes, and its label. An alias
/// follows the newest model of its family.
pub const CLAUDE_MODELS: [(&str, &str); 4] = [
    ("fable", "Fable"),
    ("opus", "Opus"),
    ("sonnet", "Sonnet"),
    ("haiku", "Haiku"),
];

/// The levels of `claude --effort`, from the lowest one.
pub const CLAUDE_EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

impl ProviderId {
    pub const ALL: [ProviderId; 2] = [ProviderId::Claude, ProviderId::Codex];

    pub fn key(self) -> &'static str {
        match self {
            ProviderId::Claude => "claude",
            ProviderId::Codex => "codex",
        }
    }

    pub fn parse(word: &str) -> Option<ProviderId> {
        Self::ALL.into_iter().find(|p| p.key() == word)
    }

    /// The name for a person. An experimental provider says so in it.
    pub fn label(self) -> &'static str {
        match self {
            ProviderId::Claude => "Claude",
            ProviderId::Codex => "OpenAI Codex (Experimental)",
        }
    }

    pub fn experimental(self) -> bool {
        self == ProviderId::Codex
    }

    pub fn is_claude(&self) -> bool {
        *self == ProviderId::Claude
    }
}

/// A provider with the words that a screen shows. Show `name` as it is: it carries the label
/// "Experimental".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProviderName {
    pub id: ProviderId,
    pub name: String,
    pub experimental: bool,
}

impl From<ProviderId> for ProviderName {
    fn from(id: ProviderId) -> ProviderName {
        ProviderName {
            id,
            name: id.label().into(),
            experimental: id.experimental(),
        }
    }
}

/// What an agent may do. Every agent reads the project.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    /// It never changes a file.
    #[default]
    Read,
    /// It can also write the code of an approved story, in the worktree of that story.
    Work,
}

impl Access {
    pub fn key(self) -> &'static str {
        match self {
            Access::Read => "read",
            Access::Work => "work",
        }
    }

    pub fn parse(word: &str) -> Option<Access> {
        [Access::Read, Access::Work]
            .into_iter()
            .find(|a| a.key() == word)
    }

    pub fn is_work(&self) -> bool {
        *self == Access::Work
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Weekday {
    Mon,
    Tue,
    Wed,
    Thu,
    Fri,
    Sat,
    Sun,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum CiResult {
    Failed,
    Passed,
    Any,
}

/// When an agent can start by itself, once the owner turns the trigger on: see `triggers.*`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Trigger {
    Schedule {
        /// Empty: every day.
        #[serde(default)]
        days: Vec<Weekday>,
        /// The local time, such as `09:00`.
        at: String,
    },
    Commit {
        /// None: the main branch.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        branch: Option<String>,
    },
    Ci {
        result: CiResult,
    },
    Ticket {},
}

/// The voices of an agent. A voice belongs to the id of the agent, so agents with one id in two
/// projects share it. It is the same value as the settings `voices.roles` and the voice of the
/// agent in ElevenLabs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentVoice {
    /// The local voice, such as `kokoro:af_heart`. Null: the default voice.
    #[serde(default)]
    pub local: Option<String>,
    /// The id of the ElevenLabs voice. Null: the default voice.
    #[serde(default)]
    pub elevenlabs: Option<String>,
}

/// What the owner edits: the content of one version.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentContent {
    /// The name that a person reads, such as `Release watcher`.
    pub name: String,
    /// What the agent is for, in one line.
    #[serde(default)]
    pub purpose: String,
    #[serde(default)]
    pub provider: ProviderId,
    /// Null: the default model of the provider.
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
    #[serde(default)]
    pub access: Access,
    /// The built-in tools: `Read`, `Grep`, `Glob` and `WebSearch`. Null: the three that read.
    /// An empty list: no tool. Codex has its own tools and no web search.
    #[serde(default)]
    pub tools: Option<Vec<String>>,
    /// The most tokens of one answer, input included. Codex only, because it has no limit in
    /// dollars. Null: the default limit.
    #[serde(default)]
    pub turn_tokens: Option<u64>,
    #[serde(default)]
    pub triggers: Vec<Trigger>,
    /// The whole system prompt of the agent.
    pub prompt: String,
}

/// Names one agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentRef {
    /// The project of the agent. Null: the agent for all projects.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product: Option<String>,
    pub id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProviderStateKind {
    /// Nobody asked the program yet. `agents.providers` asks it.
    Unknown,
    Ready,
    /// The program is not installed.
    Missing,
    SignedOut,
    /// The program is too old.
    Outdated,
    /// The usage limit of the account is reached.
    UsageLimit,
    Failed,
}

/// Whether the provider can run now. AgentSI never takes the other provider by itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProviderState {
    pub kind: ProviderStateKind,
    /// One sentence for the owner: what is wrong and what to do. Null when it is ready.
    pub message: Option<String>,
    /// The version of the program, when it is ready.
    pub version: Option<String>,
    /// When a usage limit ends, in Unix seconds, if the provider said so.
    pub resets_at: Option<i64>,
}

/// Who wrote a version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Author {
    Owner,
    /// The upgrade to version 0.3.0 made it from a role.
    Migration,
    /// AgentSI made it from a template.
    Template,
    /// The owner saved a draft of AgentSI.
    Draft,
    /// The owner approved a change that a reflection proposed.
    Reflection,
}

impl Author {
    pub const ALL: [Author; 5] = [
        Author::Owner,
        Author::Migration,
        Author::Template,
        Author::Draft,
        Author::Reflection,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Author::Owner => "owner",
            Author::Migration => "migration",
            Author::Template => "template",
            Author::Draft => "draft",
            Author::Reflection => "reflection",
        }
    }
}

/// One agent without its prompt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentView {
    /// Null: the agent works for all projects.
    pub product: Option<String>,
    pub id: String,
    pub name: String,
    pub purpose: String,
    /// The template that it comes from, such as `qa`.
    pub template: Option<String>,
    pub provider: ProviderName,
    pub state: ProviderState,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub access: Access,
    pub tools: Option<Vec<String>>,
    pub turn_tokens: Option<u64>,
    pub triggers: Vec<Trigger>,
    pub voice: AgentVoice,
    /// The projects where the agent is on: it takes part in the meetings there.
    pub on_in: Vec<String>,
    /// The items that the agent remembers, in each project that has some.
    pub memory: Vec<MemoryCount>,
    pub version: u32,
    pub updated_at: String,
    pub updated_by: Author,
    /// Set: the agent is archived. It runs nowhere, and its versions and memory stay.
    pub archived_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MemoryCount {
    pub product: String,
    pub items: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentFull {
    #[serde(flatten)]
    pub agent: AgentView,
    pub prompt: String,
}

pub struct AgentsList;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentsListParams {
    /// The agents that this project can use: its own, then the ones for all projects that none
    /// of its own hides. Null: every agent of every project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product: Option<String>,
    /// Also the archived ones.
    #[serde(default)]
    pub archived: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentsListResult {
    /// With a `product`: the ones that are on first, in the order of the meetings.
    pub agents: Vec<AgentView>,
}

const READS: &[ErrorKind] = &[ErrorKind::NotFound, ErrorKind::Unavailable];
const WRITES: &[ErrorKind] = &[
    ErrorKind::NotFound,
    ErrorKind::Invalid,
    ErrorKind::Conflict,
    ErrorKind::Unavailable,
];

impl Method for AgentsList {
    const NAME: &'static str = "agents.list";
    const DESCRIPTION: &'static str = "The agents of a project, or all of them, with the state of \
        the provider of each one. A state that nobody asked for yet is `unknown`: \
        `agents.providers` asks the programs, which takes seconds. It never writes.";
    const ERRORS: &'static [ErrorKind] = READS;
    type Params = AgentsListParams;
    type Result = AgentsListResult;
}

pub struct AgentsGet;

impl Method for AgentsGet {
    const NAME: &'static str = "agents.get";
    const DESCRIPTION: &'static str = "One agent with its prompt. It never writes.";
    const ERRORS: &'static [ErrorKind] = READS;
    type Params = AgentRef;
    type Result = AgentFull;
}

pub struct AgentsTemplates;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Template {
    pub id: String,
    pub content: AgentContent,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentsTemplatesResult {
    pub templates: Vec<Template>,
}

impl Method for AgentsTemplates {
    const NAME: &'static str = "agents.templates";
    const DESCRIPTION: &'static str = "The agents that the owner can start from: pm, social, dev, \
        qa and scout. `agents.create` takes the content of one, with the changes of the owner.";
    const ERRORS: &'static [ErrorKind] = &[];
    type Params = crate::core_api::Empty;
    type Result = AgentsTemplatesResult;
}

pub struct AgentsProviders;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentsProvidersParams {
    /// Asks the programs again, also when the last state is known.
    #[serde(default)]
    pub recheck: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ModelView {
    pub id: String,
    pub name: String,
    pub description: String,
    pub efforts: Vec<String>,
    /// The provider takes this one when the agent names none.
    pub default: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProviderView {
    #[serde(flatten)]
    pub provider: ProviderName,
    pub state: ProviderState,
    /// Empty when the program cannot say.
    pub models: Vec<ModelView>,
    /// The limit in tokens of an agent that sets none. Null for a provider with a limit in
    /// dollars.
    pub turn_tokens: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentsProvidersResult {
    pub providers: Vec<ProviderView>,
}

impl Method for AgentsProviders {
    const NAME: &'static str = "agents.providers";
    const DESCRIPTION: &'static str = "The providers with their state and their models. The first \
        call and `recheck` start each program, so they take seconds. OpenAI Codex is \
        experimental, and its name says so.";
    const ERRORS: &'static [ErrorKind] = &[];
    type Params = AgentsProvidersParams;
    type Result = AgentsProvidersResult;
}

pub struct AgentsCreate;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentsCreateParams {
    /// Null: for all projects.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product: Option<String>,
    /// Lowercase words joined by single hyphens, with `.` before a specialty. Null: AgentSI makes
    /// one from the name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub content: AgentContent,
    /// The template that the content started from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<String>,
    /// True: the content started as an answer of `agents.draft`.
    #[serde(default)]
    pub drafted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<AgentVoice>,
    /// The projects where the agent is on. An agent of one project can be on only there.
    #[serde(default)]
    pub on_in: Vec<String>,
}

impl Method for AgentsCreate {
    const NAME: &'static str = "agents.create";
    const DESCRIPTION: &'static str = "Saves a new agent as version 1. An id that the place has \
        already, also archived, is `conflict`.";
    const ERRORS: &'static [ErrorKind] = WRITES;
    type Params = AgentsCreateParams;
    type Result = AgentFull;
}

pub struct AgentsUpdate;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentsUpdateParams {
    #[serde(flatten)]
    pub agent: AgentRef,
    /// The version that the owner edited. Another present version is `conflict`, so no save
    /// hides the change of someone else.
    pub base_version: u32,
    pub content: AgentContent,
    /// Null: the voice stays. A voice is not a part of a version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<AgentVoice>,
}

impl Method for AgentsUpdate {
    const NAME: &'static str = "agents.update";
    const DESCRIPTION: &'static str = "Saves the content as a new version. The same content as \
        the present version makes none. The next message of the front desk uses it.";
    const ERRORS: &'static [ErrorKind] = WRITES;
    type Params = AgentsUpdateParams;
    type Result = AgentFull;
}

pub struct AgentsDuplicate;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentsDuplicateParams {
    #[serde(flatten)]
    pub agent: AgentRef,
    /// The place of the copy. Null: for all projects.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_product: Option<String>,
    /// Null: the same id when it is free there, else the id with `-copy`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_id: Option<String>,
    /// Null: the same name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl Method for AgentsDuplicate {
    const NAME: &'static str = "agents.duplicate";
    const DESCRIPTION: &'static str = "Copies the present content of an agent to a new one, with \
        version 1 and the same voice. The copy has no memory of its own and is off. A copy with \
        the same id in a project takes the place of the agent for all there, with its memory.";
    const ERRORS: &'static [ErrorKind] = WRITES;
    type Params = AgentsDuplicateParams;
    type Result = AgentFull;
}

pub struct AgentsArchive;

impl Method for AgentsArchive {
    const NAME: &'static str = "agents.archive";
    const DESCRIPTION: &'static str = "Archives an agent. It runs nowhere, and nothing of it is \
        deleted. The last agent that is on in a project, and the `pm` that a project uses, are \
        `invalid`.";
    const ERRORS: &'static [ErrorKind] = WRITES;
    type Params = AgentRef;
    type Result = AgentFull;
}

pub struct AgentsRestore;

impl Method for AgentsRestore {
    const NAME: &'static str = "agents.restore";
    const DESCRIPTION: &'static str = "Brings an archived agent back. It is on where it was on.";
    const ERRORS: &'static [ErrorKind] = WRITES;
    type Params = AgentRef;
    type Result = AgentFull;
}

pub struct AgentsEnable;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentsEnableParams {
    pub product: String,
    /// The agent of the project with this id, else the one for all. A template that is no agent
    /// yet becomes one for all.
    pub id: String,
    pub on: bool,
}

impl Method for AgentsEnable {
    const NAME: &'static str = "agents.enable";
    const DESCRIPTION: &'static str = "Turns an agent on or off in a project. The agents that are \
        on take part in the meetings and own stories.";
    const ERRORS: &'static [ErrorKind] = WRITES;
    type Params = AgentsEnableParams;
    type Result = AgentsListResult;
}

pub struct AgentsVersions;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentVersion {
    pub version: u32,
    pub at: String,
    pub author: Author,
    /// One line, such as `Back to version 2`.
    pub note: Option<String>,
    pub content: AgentContent,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentsVersionsResult {
    /// The newest first.
    pub versions: Vec<AgentVersion>,
}

impl Method for AgentsVersions {
    const NAME: &'static str = "agents.versions";
    const DESCRIPTION: &'static str = "Each saved version of an agent with its time, its author \
        and its text.";
    const ERRORS: &'static [ErrorKind] = READS;
    type Params = AgentRef;
    type Result = AgentsVersionsResult;
}

pub struct AgentsRevert;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentsRevertParams {
    #[serde(flatten)]
    pub agent: AgentRef,
    /// The version whose content comes back.
    pub version: u32,
}

impl Method for AgentsRevert {
    const NAME: &'static str = "agents.revert";
    const DESCRIPTION: &'static str = "Saves the content of an earlier version as a new version. \
        No version is deleted.";
    const ERRORS: &'static [ErrorKind] = WRITES;
    type Params = AgentsRevertParams;
    type Result = AgentFull;
}

pub struct AgentsDraft;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentsDraftParams {
    /// The project whose facts the draft reads.
    pub product: String,
    /// What the owner wants, in one sentence.
    pub sentence: String,
    /// The provider that writes the draft, and that the draft names.
    #[serde(default)]
    pub provider: ProviderId,
}

/// What one paid run used.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RunCost {
    pub usage: StoryUsage,
    /// Null: the provider gives no cost. The tokens are in `usage`.
    pub cost_usd: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AgentsDraftResult {
    /// A free id for the agent.
    pub id: String,
    pub content: AgentContent,
    pub provider: ProviderName,
    pub cost: RunCost,
}

impl Method for AgentsDraft {
    const NAME: &'static str = "agents.draft";
    const DESCRIPTION: &'static str = "Writes the name, the purpose, the prompt and possible \
        triggers of an agent from one sentence and the facts of the project. It is one paid call \
        with no tools. It saves nothing: `agents.create` does.";
    const ERRORS: &'static [ErrorKind] = &[
        ErrorKind::NotFound,
        ErrorKind::Invalid,
        ErrorKind::Unavailable,
    ];
    type Params = AgentsDraftParams;
    type Result = AgentsDraftResult;
}

pub struct AgentsTry;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentsTryParams {
    pub product: String,
    /// The content to try, saved or not.
    pub content: AgentContent,
    /// The id of a saved agent: the run then reads its memory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub question: String,
    /// A name for `meeting.cancel` and for the events, as in `meeting.ask`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meeting: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AgentsTryResult {
    pub answer: String,
    pub provider: ProviderName,
    pub cost: RunCost,
}

impl Method for AgentsTry {
    const NAME: &'static str = "agents.try";
    const DESCRIPTION: &'static str = "Asks the given content one question about a project, read \
        only, and gives the answer and its cost. It saves nothing, also when the content says \
        that the agent can work.";
    const ERRORS: &'static [ErrorKind] = &[
        ErrorKind::NotFound,
        ErrorKind::Invalid,
        ErrorKind::Conflict,
        ErrorKind::Unavailable,
    ];
    type Params = AgentsTryParams;
    type Result = AgentsTryResult;
}
