//! The messages of `codex app-server` that AgentSI reads, with only the fields that it uses.
//! A test compares these types with the schema of the program.

use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Initialized {
    /// `agentsi/0.180.0 (...)`: the version of the program follows the name of the client.
    pub user_agent: String,
    pub codex_home: String,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct AccountRead {
    pub account: Option<Value>,
    pub requires_openai_auth: bool,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Diagnostics {
    pub process: DiagnosticsProcess,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct DiagnosticsProcess {
    pub id: u32,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct ModelList {
    pub data: Vec<ModelInfo>,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct ModelInfo {
    pub model: String,
    pub display_name: String,
    pub description: String,
    pub hidden: bool,
    pub is_default: bool,
    pub supported_reasoning_efforts: Vec<EffortInfo>,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct EffortInfo {
    pub reasoning_effort: String,
}

/// The answer to `thread/start` and `thread/resume`.
#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct ThreadOpened {
    pub thread: Thread,
    pub model: String,
    pub approval_policy: Value,
    pub approvals_reviewer: String,
    pub sandbox: Value,
    pub active_permission_profile: Option<ActiveProfile>,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Thread {
    pub id: String,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct ActiveProfile {
    pub id: String,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct McpStatusList {
    pub data: Vec<McpStatus>,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct McpStatus {
    pub name: String,
    /// `None` when the program does not know. That does not count as disabled.
    pub runtime_status: Option<String>,
}

/// The answer to `turn/start`, and the notifications `turn/started` and `turn/completed`.
#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct TurnChanged {
    pub turn: Turn,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Turn {
    pub id: String,
    pub status: TurnStatus,
    pub error: Option<TurnError>,
    pub duration_ms: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum TurnStatus {
    Completed,
    Interrupted,
    Failed,
    InProgress,
}

#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct TurnError {
    pub message: String,
    /// A word such as `usageLimitExceeded`, or an object such as
    /// `{"httpConnectionFailed": {"httpStatusCode": 401}}`.
    pub codex_error_info: Option<Value>,
}

/// The notification `error`.
#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct ErrorNote {
    pub error: TurnError,
    pub will_retry: bool,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct TextDelta {
    pub delta: String,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct TokenUsageUpdated {
    pub turn_id: String,
    pub token_usage: TokenUsage,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct TokenUsage {
    /// The whole thread, since its first turn.
    pub total: Tokens,
    /// The last model call.
    pub last: Tokens,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Tokens {
    pub total_tokens: i64,
    /// It includes the cached tokens.
    pub input_tokens: i64,
    pub cached_input_tokens: i64,
    #[serde(default)]
    pub cache_write_input_tokens: i64,
    pub output_tokens: i64,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct RateLimitsUpdated {
    pub rate_limits: RateLimits,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct RateLimits {
    pub primary: Option<RateWindow>,
    pub secondary: Option<RateWindow>,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct RateWindow {
    pub used_percent: i64,
    pub resets_at: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct RequestResolved {
    pub request_id: Value,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct McpStartup {
    pub name: String,
    pub status: String,
}

/// `rawResponseItem/completed`: one item of the model, as OpenAI gives it.
#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct RawItem {
    pub item: Value,
}

/// `item/started` and `item/completed`.
#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct ItemChanged {
    pub item: Item,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Item {
    AgentMessage {
        text: String,
    },
    CommandExecution {
        id: String,
        command: String,
        command_actions: Vec<CommandAction>,
        status: ItemStatus,
        aggregated_output: Option<String>,
        duration_ms: Option<i64>,
    },
    FileChange {
        id: String,
        changes: Vec<FileChange>,
        status: ItemStatus,
    },
    McpToolCall {
        id: String,
        server: String,
        tool: String,
        arguments: Value,
        status: ItemStatus,
        result: Option<McpResult>,
        error: Option<McpError>,
        duration_ms: Option<i64>,
    },
    WebSearch {
        id: String,
        query: String,
    },
    ImageView {
        id: String,
        path: String,
    },
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum ItemStatus {
    InProgress,
    Completed,
    Failed,
    Declined,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum CommandAction {
    Read {
        path: String,
    },
    ListFiles {
        command: String,
    },
    Search {
        command: String,
    },
    Unknown {
        command: String,
    },
    #[serde(other)]
    Other,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct FileChange {
    pub path: String,
    pub diff: String,
    pub kind: PatchKind,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum PatchKind {
    Add {},
    Delete {},
    Update { move_path: Option<String> },
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct McpResult {
    pub content: Vec<Value>,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct McpError {
    pub message: String,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct CommandApproval {
    pub item_id: String,
    /// `command`, or for example `writeStdin`: text for a program that runs. Missing: a command.
    pub kind: Option<String>,
    /// Set for a second try, which runs outside the sandbox.
    pub approval_id: Option<String>,
    pub cwd: Option<String>,
    pub command: Option<String>,
    pub reason: Option<String>,
    pub network_approval_context: Option<Value>,
    pub additional_permissions: Option<Value>,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct FileApproval {
    pub item_id: String,
    pub reason: Option<String>,
}

/// The parts of `config/read` that AgentSI needs. The program gives more.
#[derive(Debug, Deserialize)]
pub struct ConfigRead {
    pub config: UserConfig,
}

#[derive(Debug, Deserialize)]
pub struct UserConfig {
    pub mcp_servers: Option<BTreeMap<String, Value>>,
    pub permissions: Option<BTreeMap<String, Value>>,
}
