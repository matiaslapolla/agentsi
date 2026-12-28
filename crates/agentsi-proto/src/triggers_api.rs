//! The triggers of the agents: `triggers.*`. A trigger starts an agent by itself, read only.
//! The triggers of an agent are a part of its content (`agents.update`). This namespace turns
//! them on for one project, sets the limits, starts a try run and gives the results.
//! Spec: `docs/specs/redesign-t1-triggers.md`.
//!
//! `product` names the project where the agent runs. `agent` is its id there, resolved as
//! `agents.*` resolves it.
//!
//! A change of the switches, of a trigger or of a limit sends `data.changed` with the kind
//! `triggers`. A change of a run sends `triggers.run`.

use crate::agents_api::{ProviderName, Trigger};
use crate::method::{Catalog, Event, Method};
use crate::rpc::ErrorKind;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub fn register(c: &mut Catalog) {
    c.method::<TriggersList>()
        .method::<TriggersSet>()
        .method::<TriggersSwitch>()
        .method::<TriggersLimitsSet>()
        .method::<TriggersTry>()
        .method::<TriggersStop>()
        .method::<TriggersRuns>()
        .method::<TriggersNeedsYou>()
        .method::<TriggersMark>()
        .event::<TriggersRunEvent>();
}

/// The starts a day of an agent that sets none.
pub const STARTS_A_DAY: u32 = 6;
/// The cost limit of one run of Claude, when the agent sets none.
pub const RUN_USD: f64 = 0.5;
/// The time limit of one run, when the agent sets none.
pub const RUN_MINUTES: u32 = 10;
/// The most runs of one answer of `triggers.runs`.
pub const RUNS_MAX: u32 = 200;

/// The limits of the triggered runs of one agent. A try counts as a start.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TriggerLimits {
    /// The most starts in one local day, over all projects of the agent.
    pub starts_a_day: u32,
    /// The most dollars of one run. Claude only.
    pub usd: f64,
    /// The most tokens of one run, input included. Codex only.
    pub tokens: u64,
    /// The most minutes of one run.
    pub minutes: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AgentStateKind {
    /// No trigger is on.
    Off,
    /// A trigger is on and the agent waits for it.
    Waiting,
    Running,
    /// An event came, and the run starts in a moment, with the events that follow it.
    Starting,
    /// The starts of today are used up.
    DailyLimit,
    /// The usage limit of the provider account is reached.
    UsageLimit,
    /// The switch for all triggers is off.
    Paused,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentTriggerState {
    pub kind: AgentStateKind,
    /// One sentence for the owner.
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TriggerView {
    /// As the content of the agent has it. `triggers.set` takes it back.
    pub trigger: Trigger,
    /// The condition in plain words, such as `Each weekday at 09:00`.
    pub text: String,
    pub on: bool,
    /// Schedule and on only: the next start, ISO 8601 UTC.
    pub next_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AgentTriggers {
    pub product: String,
    pub agent: String,
    pub name: String,
    pub provider: ProviderName,
    pub triggers: Vec<TriggerView>,
    pub limits: TriggerLimits,
    pub starts_today: u32,
    pub state: AgentTriggerState,
    /// Why the last event or schedule that started no run did so, with its date, such as a
    /// limit or an old event. It stays until a trigger of the agent is turned on or off.
    pub note: Option<String>,
    pub last_run: Option<TriggerRun>,
}

/// Why a run started.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Reason {
    Schedule {
        text: String,
    },
    Commit {
        text: String,
    },
    Ci {
        text: String,
    },
    Ticket {
        text: String,
    },
    /// The owner asked for a try.
    Try {
        text: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    Running,
    /// The agent has something to say: `answer`.
    Done,
    /// The agent answered `NOTHING`. It makes no alert and is not in Needs you.
    Nothing,
    Failed,
    /// The run reached its limit of cost or tokens.
    CostLimit,
    /// The run reached its time limit.
    TimeLimit,
    /// The owner stopped it.
    Stopped,
}

/// What the owner did with a result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Mark {
    Seen,
    Approved,
    Rejected,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TriggerRun {
    pub id: i64,
    pub product: String,
    pub agent: String,
    pub name: String,
    pub provider: ProviderName,
    /// Each event of the run. Several events in a short time make one run.
    pub reasons: Vec<Reason>,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub state: RunState,
    pub answer: Option<String>,
    /// Why the run failed or stopped.
    pub message: Option<String>,
    /// Null: the provider gives no cost, or the run runs.
    pub cost_usd: Option<f64>,
    pub tokens: u64,
    pub duration_ms: u64,
    pub mark: Option<Mark>,
}

pub struct TriggersList;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TriggersListParams {
    /// Null: every project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TriggersListResult {
    /// The switch for all triggers.
    pub enabled: bool,
    /// Each agent of each project that has a trigger.
    pub agents: Vec<AgentTriggers>,
}

const READS: &[ErrorKind] = &[ErrorKind::NotFound, ErrorKind::Unavailable];
const WRITES: &[ErrorKind] = &[
    ErrorKind::NotFound,
    ErrorKind::Invalid,
    ErrorKind::Conflict,
    ErrorKind::Unavailable,
];

impl Method for TriggersList {
    const NAME: &'static str = "triggers.list";
    const DESCRIPTION: &'static str = "The triggers of the agents, with what is on, the limits, \
        the starts of today, the state and the last run.";
    const ERRORS: &'static [ErrorKind] = READS;
    type Params = TriggersListParams;
    type Result = TriggersListResult;
}

pub struct TriggersSet;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TriggersSetParams {
    pub product: String,
    pub agent: String,
    /// One trigger of the agent. Null: all of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger: Option<Trigger>,
    pub on: bool,
}

impl Method for TriggersSet {
    const NAME: &'static str = "triggers.set";
    const DESCRIPTION: &'static str = "Turns a trigger of an agent on or off in a project. Each \
        trigger is off until this turns it on, and an edited trigger is a new one. Only what \
        happens after this counts.";
    const ERRORS: &'static [ErrorKind] = WRITES;
    type Params = TriggersSetParams;
    type Result = TriggersListResult;
}

pub struct TriggersSwitch;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TriggersSwitchParams {
    /// Null: only read the switch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TriggersSwitchResult {
    pub on: bool,
}

impl Method for TriggersSwitch {
    const NAME: &'static str = "triggers.switch";
    const DESCRIPTION: &'static str = "Reads or sets the switch for all triggers. Off: no trigger \
        starts a run, and what waits is dropped. A try still runs.";
    const ERRORS: &'static [ErrorKind] = READS;
    type Params = TriggersSwitchParams;
    type Result = TriggersSwitchResult;
}

pub struct TriggersLimitsSet;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TriggersLimitsParams {
    pub product: String,
    pub agent: String,
    /// Null: stays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub starts_a_day: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usd: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minutes: Option<u32>,
}

impl Method for TriggersLimitsSet {
    const NAME: &'static str = "triggers.limits";
    const DESCRIPTION: &'static str = "Sets the limits of the runs of an agent. They hold in each \
        project of the agent, for the triggers and for a try.";
    const ERRORS: &'static [ErrorKind] = WRITES;
    type Params = TriggersLimitsParams;
    type Result = TriggerLimits;
}

pub struct TriggersTry;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TriggersTryParams {
    pub product: String,
    pub agent: String,
}

impl Method for TriggersTry {
    const NAME: &'static str = "triggers.try";
    const DESCRIPTION: &'static str = "Runs the saved agent once now, as a trigger would, with the \
        same limits, and gives the run when it ended. It counts as a start of today. It is one \
        paid run.";
    const ERRORS: &'static [ErrorKind] = WRITES;
    type Params = TriggersTryParams;
    type Result = TriggerRun;
}

pub struct TriggersStop;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TriggersRunRef {
    pub id: i64,
}

impl Method for TriggersStop {
    const NAME: &'static str = "triggers.stop";
    const DESCRIPTION: &'static str = "Stops a run that runs.";
    const ERRORS: &'static [ErrorKind] = WRITES;
    type Params = TriggersRunRef;
    type Result = TriggerRun;
}

pub struct TriggersRuns;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TriggersRunsParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// Null: 20.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TriggersRunsResult {
    /// The newest first.
    pub runs: Vec<TriggerRun>,
}

impl Method for TriggersRuns {
    const NAME: &'static str = "triggers.runs";
    const DESCRIPTION: &'static str = "The last runs, also the ones that answered `NOTHING`.";
    const ERRORS: &'static [ErrorKind] = READS;
    type Params = TriggersRunsParams;
    type Result = TriggersRunsResult;
}

pub struct TriggersNeedsYou;

impl Method for TriggersNeedsYou {
    const NAME: &'static str = "triggers.needs_you";
    const DESCRIPTION: &'static str = "The results that wait for the owner, newest first: the \
        runs with an answer, a failure or a limit, and no mark. A run leaves with `triggers.mark`.";
    const ERRORS: &'static [ErrorKind] = READS;
    type Params = TriggersListParams;
    type Result = TriggersRunsResult;
}

pub struct TriggersMark;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TriggersMarkParams {
    pub id: i64,
    pub mark: Mark,
}

impl Method for TriggersMark {
    const NAME: &'static str = "triggers.mark";
    const DESCRIPTION: &'static str = "Marks a result as seen, approved or rejected. Approved and \
        rejected are for a run with an answer. The mark changes nothing in the project.";
    const ERRORS: &'static [ErrorKind] = WRITES;
    type Params = TriggersMarkParams;
    type Result = TriggerRun;
}

/// A run started, ended or got a mark.
pub struct TriggersRunEvent;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TriggersRunParams {
    pub run: TriggerRun,
}

impl Event for TriggersRunEvent {
    const NAME: &'static str = "triggers.run";
    const DESCRIPTION: &'static str = "A triggered or tried run started, ended or got a mark. A \
        run in the state `nothing` needs no alert.";
    type Params = TriggersRunParams;
}
