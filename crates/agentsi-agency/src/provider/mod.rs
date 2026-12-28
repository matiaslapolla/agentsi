//! One interface for the agent programs that AgentSI starts. A provider gives sessions, a
//! session gives events, and a caller never sees the wire format of one program.
//! Spec: `docs/specs/redesign-b4-provider.md`.

pub mod claude;
pub mod codex;
mod leftovers;
mod steps;

pub use crate::desk::process::Waker;
pub use agentsi_proto::agents_api::ProviderId;

use crate::meeting::Cancel;
use crate::sandbox::Mask;
use crate::story::claude::{Call, SessionCall, SessionResult};
use agentsi_proto::meeting_api::MeetingUsage;
use agentsi_proto::roles_api::RoleDef;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// How long an interrupted turn may take to end before the session stops its process.
pub const INTERRUPT_GRACE: Duration = Duration::from_secs(5);

/// The limit of one answer of Codex, when the agent sets none. The count has the cached input of
/// each model call again, so an answer that reads ten files uses about half of it.
pub const CODEX_TURN_TOKENS: u64 = 400_000;
/// The limit of one session that writes the code of a story.
pub const CODEX_WORK_TOKENS: u64 = 4_000_000;
/// What the owner can choose as the limit.
pub const CODEX_TURN_TOKENS_MIN: u64 = 20_000;
pub const CODEX_TURN_TOKENS_MAX: u64 = 10_000_000;

/// The programs that this machine has, one for each [`ProviderId`]. An agent names its provider,
/// and nothing here ever takes the other one.
#[derive(Default)]
pub struct Providers {
    pub claude: claude::Claude,
    pub codex: codex::Codex,
    /// Learns how each run ended: `None` as the fault means that it went well.
    pub seen: Option<Arc<Seen>>,
}

pub type Seen = dyn Fn(ProviderId, Option<&Fault>) + Send + Sync;

impl Providers {
    pub fn get(&self, id: ProviderId) -> &dyn Provider {
        match id {
            ProviderId::Claude => &self.claude,
            ProviderId::Codex => &self.codex,
        }
    }

    /// One question to the provider that the call names.
    pub fn call(&self, call: &Call, watch: &Watch) -> Result<Answer, Fault> {
        self.told(call.provider, self.get(call.provider).call(call, watch))
    }

    /// One session that writes the code of a story: see [`Provider::work`].
    pub fn work(
        &self,
        job: &SessionCall,
        timeout: Duration,
        on_start: &dyn Fn(Option<u32>),
    ) -> Result<SessionResult, Fault> {
        let done = self.get(job.provider).work(job, timeout, on_start);
        self.told(job.provider, done)
    }

    fn told<T>(&self, id: ProviderId, done: Result<T, Fault>) -> Result<T, Fault> {
        if let Some(seen) = &self.seen {
            seen(id, done.as_ref().err());
        }
        done
    }

    /// Fails when the program of an agent is not on this machine, so a run with more than one
    /// call pays for none of them. An agent never runs on another provider than its own.
    pub fn check<'a>(&self, defs: impl IntoIterator<Item = &'a RoleDef>) -> Result<(), String> {
        for def in defs {
            if let Err(fault) = self.get(def.provider).installed() {
                if let Some(seen) = &self.seen {
                    seen(def.provider, Some(&fault));
                }
                return Err(if def.provider.is_claude() {
                    fault.message
                } else {
                    format!("The agent {} cannot run. {fault}", def.id)
                });
            }
        }
        Ok(())
    }
}

/// What the caller of [`Provider::call`] sees and stops.
pub struct Watch<'a> {
    /// Gets each stream-json line of Claude Code. Another provider gives its text and its steps
    /// in the same form.
    pub on_line: Option<&'a (dyn Fn(&str) + Sync)>,
    pub cancel: &'a Cancel,
}

/// The answer to one question.
#[derive(Debug)]
pub struct Answer {
    /// The value that follows the schema of the call, or the plain text when it has none.
    pub output: Value,
    /// The role is empty until the caller fills it.
    pub usage: MeetingUsage,
}

/// A program that runs agents.
pub trait Provider: Send + Sync {
    /// The name for a screen. It carries the label of an experimental provider.
    fn label(&self) -> &'static str;
    /// The state of the installed program. It starts the program, so it takes up to seconds.
    fn health(&self) -> Health;
    /// The models that a screen offers.
    fn models(&self) -> Result<Vec<Model>, Fault>;
    /// Starts or resumes a session. The process gets SIGKILL when the thread that calls `open`
    /// ends, so that thread must live as long as the session.
    fn open(&self, spec: &Spec) -> Result<Box<dyn Session>, Fault>;
    /// Fails when the program is not on this machine. It starts nothing.
    fn installed(&self) -> Result<(), Fault>;
    /// Asks one question, read only, and keeps no conversation. It blocks until the answer.
    fn call(&self, call: &Call, watch: &Watch) -> Result<Answer, Fault>;
    /// Runs one session that writes the code of a story in its worktree, with no network and no
    /// question to the owner. `on_start` gets the pid of its process group.
    fn work(
        &self,
        job: &SessionCall,
        timeout: Duration,
        on_start: &dyn Fn(Option<u32>),
    ) -> Result<SessionResult, Fault>;
}

/// One conversation with an agent. To drop it stops its process; the stored session stays, and
/// `Spec::resume` continues it.
pub trait Session: Send {
    /// Starts a turn. It is [`FaultKind::Busy`] while a turn runs: the caller owns the queue.
    fn send(&mut self, text: &str) -> Result<(), Fault> {
        self.send_with(text, &[])
    }
    /// [`Session::send`] with images.
    fn send_with(&mut self, text: &str, images: &[Image]) -> Result<(), Fault>;
    /// The next event, or `None` when none came within `wait` or a [`Waker`] fired.
    fn next(&mut self, wait: Duration) -> Option<Event>;
    /// Answers the approval `id` of an [`Event::Approval`], one time.
    fn answer(&mut self, id: &str, decision: Decision) -> Result<(), Fault>;
    /// Stops the turn that runs and keeps the session. The turn still ends with
    /// [`Event::TurnEnd`]. A program that does not stop within [`INTERRUPT_GRACE`] is killed:
    /// then [`Event::Closed`] follows, and the caller resumes the session.
    fn interrupt(&mut self) -> Result<(), Fault>;
    /// Ends a wait in `next` from another thread, so that a session at rest needs no poll.
    fn waker(&self) -> Waker;
}

/// An image that goes with a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    /// `image/png`, `image/jpeg`, `image/gif` or `image/webp`.
    pub mime: String,
    pub bytes: Vec<u8>,
}

/// What a session may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// It reads the project folder and never asks.
    Read,
    /// It works in the folder, a copy of the project, and asks for each action that is not a
    /// plain read. `crate::permit` answers, or the owner. The commands run in a sandbox that
    /// writes only in the folder and has no network.
    Ask,
    /// It changes files of the project folder and never asks: what the sandbox stops fails.
    /// For a story, whose folder is a worktree of its own.
    Work,
}

/// One start of a session.
#[derive(Debug, Clone)]
pub struct Spec {
    /// The project folder.
    pub cwd: PathBuf,
    /// `None` takes the default of the provider.
    pub model: Option<String>,
    pub effort: Option<String>,
    /// The prompt of the agent.
    pub instructions: String,
    /// The id of an earlier `Event::Started`.
    pub resume: Option<String>,
    /// The id of a new session, for a provider that lets the caller choose it. Claude does.
    pub new_id: Option<String>,
    /// False: the provider keeps no history of the session, and nothing can resume it.
    pub keep: bool,
    pub access: Access,
    /// Paths that a session that writes may only read.
    pub protected: Vec<PathBuf>,
    /// What a command of a session on Claude cannot read. Codex reads only the folder and the
    /// programs of the system.
    pub hidden: Mask,
    /// The only MCP server of the session.
    pub mcp: Option<McpServer>,
    /// The JSON schema of the answer of each turn.
    pub schema: Option<Value>,
    pub limit: Option<Limit>,
}

/// The most that a session may spend. A provider refuses a limit that it cannot apply.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Limit {
    /// The tokens of one turn, input and output, cached input included. Codex only. The count
    /// comes after each model call, so the last call can pass the limit.
    TurnTokens(u64),
    /// The dollars of the session since `open`. Claude only.
    Usd(f64),
}

/// `agentsi mcp` as a stdio server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpServer {
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    /// The tools that the session may call, without an approval. It sees no other tool.
    pub tools: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Model {
    pub id: String,
    pub name: String,
    pub description: String,
    pub efforts: Vec<String>,
    /// True: a spec without a model gets this one. Claude does not say which one that is.
    pub default: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Health {
    Ready {
        version: String,
    },
    /// The provider cannot run now. The kind says why.
    Fault(Fault),
}

/// Why something failed, in words for the owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fault {
    pub kind: FaultKind,
    pub message: String,
    /// When a usage limit ends, in Unix seconds, if the provider said so.
    pub resets_at: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FaultKind {
    /// The program is not installed.
    Missing,
    /// The program is too old.
    Outdated,
    SignedOut,
    /// The usage limit of the account is reached.
    UsageLimit,
    /// The run reached its own `Limit`.
    SpendLimit,
    /// The stored session does not exist any more.
    SessionLost,
    /// The program does not apply the safety settings.
    Unsafe,
    /// A turn runs already.
    Busy,
    /// The provider cannot do this.
    Unsupported,
    /// The program wrote something that AgentSI cannot read.
    Protocol,
    /// The process stopped.
    Crashed,
    Failed,
}

impl Fault {
    pub fn new(kind: FaultKind, message: impl Into<String>) -> Fault {
        Fault {
            kind,
            message: message.into(),
            resets_at: None,
        }
    }
}

/// The version at the start of a text such as `0.180.0 (Ubuntu)`. A pre-release counts as its
/// release.
fn version(text: &str) -> Option<(u32, u32, u32)> {
    let text = text.trim().split([' ', '-', '+']).next()?;
    let mut parts = text.split('.').map(|p| p.parse().ok());
    Some((parts.next()??, parts.next()??, parts.next()??))
}

fn dotted((a, b, c): (u32, u32, u32)) -> String {
    format!("{a}.{b}.{c}")
}

impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Fault {}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// The session exists. `session` is what `Spec::resume` takes.
    Started {
        session: String,
        model: String,
    },
    /// The next part of a message that streams. The full message follows as `Text`.
    Delta(String),
    /// A complete message of the agent.
    Text(String),
    /// A step started or ended. The same id comes again with the new state.
    Step(Step),
    /// The agent waits for `Session::answer`.
    Approval(Approval),
    /// An approval ended without an answer, for example because the turn stopped.
    ApprovalGone {
        id: String,
    },
    /// Something that the owner may want to see and that does not end the turn.
    Notice(String),
    TurnEnd(TurnEnd),
    /// The process stopped. No event follows.
    Closed(Fault),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepKind {
    Command,
    Read,
    Search,
    Edit,
    Web,
    Tool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepStatus {
    Running,
    Done,
    Failed,
    /// The owner or a rule said no.
    Denied,
    /// The turn ended before the step did.
    Stopped,
}

/// One line of the work of an agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub id: String,
    pub kind: StepKind,
    /// One line, such as `Read: docs/a.md`.
    pub title: String,
    pub status: StepStatus,
    /// How long the step took. `None` while it runs.
    pub ms: Option<u64>,
    /// The end of the output, or the diff of an edit.
    pub output: Option<String>,
    /// The files that an edit changes.
    pub files: Vec<String>,
}

/// An action that waits for an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Approval {
    pub id: String,
    /// The step that waits.
    pub step: Option<String>,
    pub action: Action,
    /// Why the agent asks, in its words.
    pub reason: Option<String>,
}

/// What the agent wants to do, exactly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Command {
        command: String,
        /// `None`: the folder of the session.
        cwd: Option<PathBuf>,
        /// True only with a proof that the command runs in the sandbox. False: it can run
        /// outside, with the rights of the owner.
        inside: bool,
    },
    Files {
        files: Vec<FileAsk>,
        diff: String,
    },
    /// Something that AgentSI never permits.
    Refused {
        why: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileAsk {
    /// Absolute, or from the folder of the session.
    pub path: PathBuf,
    pub change: FileChange,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileChange {
    Add,
    Edit,
    Delete,
    Move(PathBuf),
}

/// The answer to one action. A provider keeps no answer: AgentSI remembers what the owner
/// allowed for a conversation, because no program keeps it as its text says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Allow,
    /// The reason goes to an agent that can read it.
    Deny(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct TurnEnd {
    pub outcome: Outcome,
    pub usage: Usage,
    /// The answer that follows `Spec::schema`.
    pub output: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Done,
    /// `Session::interrupt` stopped the turn.
    Interrupted,
    Failed(Fault),
}

/// What one turn used. Never a running total.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Usage {
    /// The input tokens that no cache served.
    pub input: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    /// The output tokens, reasoning included.
    pub output: u64,
    /// `None` when the provider does not say.
    pub cost_usd: Option<f64>,
    pub ms: u64,
}
