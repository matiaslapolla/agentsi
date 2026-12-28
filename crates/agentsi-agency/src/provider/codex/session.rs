//! One Codex thread: the turns, their steps and the approvals.

use super::inside::Proofs;
use super::rpc::{Incoming, Rpc, failed};
use super::wire::{self, CommandAction, Item, ItemStatus, Tokens, TurnStatus};
use crate::desk::args::MCP_SERVER;
use crate::desk::stream::{is_show_tool, tool_line};
use crate::provider::leftovers::Leftovers;
use crate::provider::steps::{Steps, title};
use crate::provider::{
    Access, Action, Approval, Decision, Event, Fault, FaultKind, FileAsk, FileChange,
    INTERRUPT_GRACE, Image, Outcome, Session, Spec, Step, StepKind, StepStatus, TurnEnd, Usage,
    Waker,
};
use agentsi_proto::base64;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

/// The words of `codexErrorInfo` for a limit of the account.
pub const USAGE_LIMITS: [&str; 5] = [
    "usageLimitExceeded",
    "apiKeySpendLimitExceeded",
    "projectSpendLimitExceeded",
    "organizationSpendLimitExceeded",
    "gatewaySpendLimitExceeded",
];
pub const UNAUTHORIZED: &str = "unauthorized";

pub struct CodexSession {
    rpc: Rpc,
    thread: String,
    access: Access,
    limit: Option<u64>,
    schema: Option<Value>,
    /// The prompt for the first turn after a resume. A resumed thread keeps the prompt that it
    /// started with. Codex adds this text to the thread only when it is not the last one.
    prompt: Option<String>,
    out: VecDeque<Event>,
    turn: Option<Turn>,
    steps: Steps,
    approvals: Vec<Waiting>,
    proofs: Proofs,
    /// What each edit that did not end changes. The request for its approval does not say it.
    edits: HashMap<String, (Vec<FileAsk>, String)>,
    /// The last total of the thread.
    total: Option<Tokens>,
    /// The usage windows of the account: the short one and the long one.
    windows: [Option<wire::RateWindow>; 2],
    /// AgentSI said once that it cannot read a line.
    unreadable: bool,
    closed: bool,
    /// After `rpc`, so the program is gone when it cleans up.
    _leftovers: Option<Leftovers>,
}

struct Turn {
    /// The id of the `turn/start` request.
    request: u64,
    /// Codex gives it a moment after `send`.
    id: Option<String>,
    used: Tokens,
    text: Option<String>,
    started: Instant,
    stop: Option<Stop>,
}

struct Stop {
    /// True: the turn passed its token limit. False: the owner stopped it.
    limit: bool,
    at: Instant,
    sent: bool,
}

/// An approval without an answer.
struct Waiting {
    /// The id for the caller: the text of `request`.
    id: String,
    request: Value,
}

impl CodexSession {
    pub fn new(
        rpc: Rpc,
        spec: &Spec,
        limit: Option<u64>,
        opened: wire::ThreadOpened,
        leftovers: Option<Leftovers>,
    ) -> CodexSession {
        let started = Event::Started {
            session: opened.thread.id.clone(),
            model: opened.model,
        };
        CodexSession {
            rpc,
            thread: opened.thread.id,
            access: spec.access,
            limit,
            schema: spec.schema.clone(),
            prompt: spec.resume.is_some().then(|| {
                format!(
                    "These are your present instructions. They replace the earlier ones.\n\n{}",
                    spec.instructions
                )
            }),
            out: VecDeque::from([started]),
            turn: None,
            steps: Steps::default(),
            approvals: Vec::new(),
            proofs: Proofs::default(),
            edits: HashMap::new(),
            total: None,
            windows: [None, None],
            unreadable: false,
            closed: false,
            _leftovers: leftovers,
        }
    }

    pub fn pid(&self) -> u32 {
        self.rpc.pid()
    }

    fn take(&mut self, incoming: Incoming) {
        match incoming {
            Incoming::Malformed => self.unreadable(),
            Incoming::Closed(fault) => self.close(Outcome::Failed(fault.clone()), fault),
            Incoming::Message(m) => {
                let params = &m["params"];
                match (m["method"].as_str(), m.get("id")) {
                    (Some(method), Some(id)) => self.asked(method, id, params),
                    (Some(method), None) => {
                        // An account message has no thread.
                        let thread = &params["threadId"];
                        let ours = thread.is_null() || *thread == *self.thread;
                        // A command that stops with its turn still reports its end after it. A
                        // token count of an old turn still moves the total.
                        let turn = params["turnId"].as_str();
                        let now = self.turn.as_ref().and_then(|t| t.id.as_deref());
                        let old = turn.is_some() && turn != now;
                        if ours && (!old || method == "thread/tokenUsage/updated") {
                            self.told(method, params);
                        }
                    }
                    (None, _) => self.answered(&m),
                }
            }
        }
    }

    fn unreadable(&mut self) {
        if !self.unreadable {
            self.unreadable = true;
            self.out.push_back(Event::Notice(
                "Codex sent a message that AgentSI cannot read.".into(),
            ));
        }
    }

    fn read<T: DeserializeOwned>(&mut self, params: &Value) -> Option<T> {
        let read = parse(params);
        if read.is_none() {
            self.unreadable();
        }
        read
    }

    /// The answer to a request. Only the one to `turn/start` matters: a late interrupt fails
    /// when its turn ended.
    fn answered(&mut self, m: &Value) {
        let Some(turn) = self.turn.as_mut().filter(|t| m["id"] == t.request) else {
            return;
        };
        if let Some(e) = m.get("error") {
            let fault = failed(e["message"].as_str().unwrap_or_default());
            self.end(Outcome::Failed(fault), None);
        } else if let Some(id) = m["result"]["turn"]["id"].as_str() {
            turn.id = Some(id.to_string());
            self.send_stop();
        }
    }

    fn told(&mut self, method: &str, params: &Value) {
        match method {
            "item/agentMessage/delta" => {
                if let Some(d) = self.read::<wire::TextDelta>(params)
                    && !d.delta.is_empty()
                {
                    self.out.push_back(Event::Delta(d.delta));
                }
            }
            "item/started" | "item/completed" => {
                if let Some(changed) = self.read::<wire::ItemChanged>(params) {
                    self.item(changed.item, method == "item/completed");
                }
            }
            "rawResponseItem/completed" => {
                if let Some(raw) = self.read::<wire::RawItem>(params) {
                    self.proofs.see(&raw.item);
                }
            }
            "thread/tokenUsage/updated" => {
                if let Some(u) = self.read::<wire::TokenUsageUpdated>(params) {
                    self.tokens(&u.turn_id, u.token_usage);
                }
            }
            "turn/completed" => self.turn_completed(params),
            "error" => {
                // The last error comes again in `turn/completed`.
                if let Some(e) = self.read::<wire::ErrorNote>(params)
                    && e.will_retry
                {
                    let text = format!("Codex has a problem and tries again: {}", e.error.message);
                    self.out.push_back(Event::Notice(title(&text)));
                }
            }
            "account/rateLimits/updated" => {
                if let Some(u) = self.read::<wire::RateLimitsUpdated>(params) {
                    let new = [u.rate_limits.primary, u.rate_limits.secondary];
                    for (window, new) in self.windows.iter_mut().zip(new) {
                        // An update can leave out what did not change.
                        *window = new.or(window.take());
                    }
                }
            }
            "serverRequest/resolved" => {
                if let Some(r) = self.read::<wire::RequestResolved>(params) {
                    self.gone(&r.request_id);
                }
            }
            "mcpServer/startupStatus/updated" => {
                if let Some(s) = self.read::<wire::McpStartup>(params)
                    && s.status == "failed"
                {
                    self.out.push_back(Event::Notice(format!(
                        "Codex works without the tools of {}, because they did not start.",
                        s.name
                    )));
                }
            }
            // Codex has about 70 more notifications, and a new version adds some.
            _ => {}
        }
    }

    fn item(&mut self, item: Item, completed: bool) {
        let step = match item {
            Item::AgentMessage { text } => {
                if completed && !text.trim().is_empty() {
                    if let Some(turn) = &mut self.turn {
                        turn.text = Some(text.clone());
                    }
                    self.out.push_back(Event::Text(text));
                }
                return;
            }
            Item::CommandExecution {
                id,
                command,
                command_actions,
                status,
                aggregated_output,
                duration_ms,
            } => {
                let (kind, title) = command_title(&command, &command_actions);
                Step {
                    id,
                    kind,
                    title,
                    status: status.into(),
                    ms: duration_ms.map(|ms| ms.max(0) as u64),
                    output: aggregated_output,
                    files: Vec::new(),
                }
            }
            Item::FileChange {
                id,
                changes,
                status,
            } => {
                let diff = changes.iter().map(patch).collect::<Vec<_>>().join("\n");
                if completed {
                    self.edits.remove(&id);
                } else {
                    // A step keeps only the end of a long diff, and a card shows all of it.
                    let files = changes.iter().map(file_ask).collect();
                    self.edits.insert(id.clone(), (files, diff.clone()));
                }
                Step {
                    id,
                    kind: StepKind::Edit,
                    title: match &changes[..] {
                        [one] => format!("Edit: {}", one.path),
                        many => format!("Edit {} files", many.len()),
                    },
                    status: status.into(),
                    ms: None,
                    output: Some(diff),
                    files: changes.into_iter().map(|c| c.path).collect(),
                }
            }
            Item::McpToolCall {
                id,
                server,
                tool,
                arguments,
                status,
                result,
                error,
                duration_ms,
            } => {
                let name = format!("mcp__{server}__{tool}");
                if server == MCP_SERVER && is_show_tool(&name) {
                    return;
                }
                Step {
                    id,
                    kind: StepKind::Tool,
                    title: tool_line(&name, &arguments),
                    status: status.into(),
                    ms: duration_ms.map(|ms| ms.max(0) as u64),
                    output: error.map(|e| e.message).or_else(|| {
                        let texts = result?.content;
                        let texts: Vec<&str> =
                            texts.iter().filter_map(|c| c["text"].as_str()).collect();
                        Some(texts.join("\n"))
                    }),
                    files: Vec::new(),
                }
            }
            Item::WebSearch { id, query } => {
                simple(id, StepKind::Web, format!("Search: {query}"), completed)
            }
            Item::ImageView { id, path } => {
                simple(id, StepKind::Read, format!("Read: {path}"), completed)
            }
            Item::Other => return,
        };
        let event = self.steps.put(step);
        self.out.push_back(event);
    }

    /// Codex counts the whole thread, so a turn is the sum of the differences. After a resume it
    /// first repeats the count of an old turn.
    fn tokens(&mut self, turn_id: &str, usage: wire::TokenUsage) {
        let new = match self.total {
            Some(before) => minus(usage.total, before),
            None => usage.last,
        };
        self.total = Some(usage.total);
        let Some(turn) = self
            .turn
            .as_mut()
            .filter(|t| t.id.as_deref() == Some(turn_id))
        else {
            return;
        };
        turn.used = plus(turn.used, new);
        if let Some(limit) = self.limit
            && turn.used.total_tokens.max(0) as u64 >= limit
            && turn.stop.is_none()
        {
            turn.stop = Some(Stop::now(true));
            self.send_stop();
        }
    }

    /// Asks Codex to stop the turn, once its id is known.
    fn send_stop(&mut self) {
        if let Some(turn) = &mut self.turn
            && let (Some(id), Some(stop)) = (&turn.id, &mut turn.stop)
            && !stop.sent
        {
            stop.sent = true;
            // A failed write means that the process stopped. `next` reports it.
            let _ = self.rpc.request(
                "turn/interrupt",
                json!({"threadId": self.thread, "turnId": id}),
            );
        }
    }

    fn turn_completed(&mut self, params: &Value) {
        let Some(turn) = &self.turn else {
            return;
        };
        let Some(done) = parse::<wire::TurnChanged>(params) else {
            let text = "AgentSI cannot read how the turn of Codex ended.";
            self.end(Outcome::Failed(Fault::new(FaultKind::Protocol, text)), None);
            return;
        };
        let done = done.turn;
        if turn.id.as_ref().is_some_and(|id| *id != done.id) {
            return;
        }
        let outcome = match done.status {
            TurnStatus::Completed => Outcome::Done,
            TurnStatus::Interrupted => self.stopped(),
            TurnStatus::Failed | TurnStatus::InProgress => {
                Outcome::Failed(self.fault(done.error.as_ref()))
            }
        };
        self.end(outcome, done.duration_ms);
    }

    fn stopped(&self) -> Outcome {
        let limit = self
            .turn
            .as_ref()
            .and_then(|t| t.stop.as_ref())
            .is_some_and(|s| s.limit);
        if limit {
            Outcome::Failed(Fault::new(
                FaultKind::SpendLimit,
                format!(
                    "The run stopped at its limit of {} tokens.",
                    self.limit.unwrap_or_default()
                ),
            ))
        } else {
            Outcome::Interrupted
        }
    }

    fn fault(&self, error: Option<&wire::TurnError>) -> Fault {
        let Some(error) = error else {
            return failed("");
        };
        let info = error.codex_error_info.as_ref();
        let word = info.and_then(Value::as_str).unwrap_or_default();
        let status = info
            .and_then(Value::as_object)
            .and_then(|o| o.values().next())
            .map_or(&Value::Null, |v| &v["httpStatusCode"]);
        if USAGE_LIMITS.contains(&word) {
            return Fault {
                kind: FaultKind::UsageLimit,
                message: "The usage limit of the OpenAI account is reached.".into(),
                resets_at: self
                    .windows
                    .iter()
                    .flatten()
                    .max_by_key(|w| (w.used_percent, w.resets_at))
                    .and_then(|w| w.resets_at),
            };
        }
        if word == UNAUTHORIZED || *status == 401 {
            return signed_out();
        }
        failed(&error.message)
    }

    fn end(&mut self, outcome: Outcome, ms: Option<i64>) {
        let Some(turn) = self.turn.take() else {
            return;
        };
        let stopped = self.steps.stop();
        if !stopped.is_empty() && !self.closed {
            // An interrupt ends the turn, but its commands go on. A failed write means that the
            // process stopped, and `next` reports it.
            let _ = self.rpc.request(
                "thread/backgroundTerminals/clean",
                json!({"threadId": self.thread}),
            );
        }
        self.out.extend(stopped);
        for w in std::mem::take(&mut self.approvals) {
            self.out.push_back(Event::ApprovalGone { id: w.id });
        }
        let used = |n: i64| n.max(0) as u64;
        let u = turn.used;
        let output = self
            .schema
            .as_ref()
            .and_then(|_| serde_json::from_str(turn.text.as_deref()?).ok());
        self.out.push_back(Event::TurnEnd(TurnEnd {
            outcome,
            usage: Usage {
                input: used(u.input_tokens - u.cached_input_tokens - u.cache_write_input_tokens),
                cache_read: used(u.cached_input_tokens),
                cache_write: used(u.cache_write_input_tokens),
                output: used(u.output_tokens),
                cost_usd: None,
                ms: ms.map_or_else(|| turn.started.elapsed().as_millis() as u64, used),
            },
            output,
        }));
    }

    fn close(&mut self, outcome: Outcome, fault: Fault) {
        self.closed = true;
        self.end(outcome, None);
        self.out.push_back(Event::Closed(fault));
    }

    fn gone(&mut self, request: &Value) {
        let before = self.approvals.len();
        self.approvals.retain(|w| w.request != *request);
        if self.approvals.len() < before {
            let id = request.to_string();
            self.out.push_back(Event::ApprovalGone { id });
        }
    }

    /// A request of Codex. Each one gets an answer, or its turn would wait forever.
    fn asked(&mut self, method: &str, id: &Value, params: &Value) {
        if params["threadId"] != *self.thread || self.turn.is_none() {
            let _ = self.rpc.refuse(id);
            return;
        }
        if method == "item/permissions/requestApproval" {
            // More rights for the rest of the turn: no card can show what they permit.
            let _ = self
                .rpc
                .reply(id, json!({"permissions": {}, "scope": "turn"}));
            return;
        }
        let Some(approval) = self.card(method, id, params) else {
            let _ = self.rpc.refuse(id);
            return;
        };
        if self.access != Access::Ask {
            let _ = self.rpc.reply(id, verdict(false));
            return;
        }
        self.approvals.push(Waiting {
            id: approval.id.clone(),
            request: id.clone(),
        });
        self.out.push_back(Event::Approval(approval));
    }

    fn card(&mut self, method: &str, id: &Value, params: &Value) -> Option<Approval> {
        let id = id.to_string();
        match method {
            "item/commandExecution/requestApproval" => {
                let a = self.read::<wire::CommandApproval>(params)?;
                let refused = |why: &str| Action::Refused { why: why.into() };
                let action = if a.kind.as_deref().is_some_and(|k| k != "command") {
                    refused("AgentSI cannot show what goes into a program that runs.")
                } else if a.network_approval_context.is_some() || a.additional_permissions.is_some()
                {
                    refused("AgentSI gives a command no more rights.")
                } else {
                    let command = inner_command(&a.command.unwrap_or_default());
                    Action::Command {
                        inside: a.approval_id.is_none() && self.proofs.inside(&a.item_id, &command),
                        command,
                        cwd: a.cwd.map(Into::into),
                    }
                };
                Some(Approval {
                    id,
                    step: Some(a.item_id),
                    action,
                    reason: a.reason,
                })
            }
            "item/fileChange/requestApproval" => {
                let a = self.read::<wire::FileApproval>(params)?;
                // Without the files, `permit` says no.
                let (files, diff) = self.edits.get(&a.item_id).cloned().unwrap_or_default();
                Some(Approval {
                    id,
                    step: Some(a.item_id),
                    action: Action::Files { files, diff },
                    reason: a.reason,
                })
            }
            _ => None,
        }
    }
}

impl Session for CodexSession {
    fn send_with(&mut self, text: &str, images: &[Image]) -> Result<(), Fault> {
        if self.closed {
            return Err(Fault::new(FaultKind::Crashed, "Codex stopped."));
        }
        if self.turn.is_some() {
            return Err(Fault::new(FaultKind::Busy, "Codex still works."));
        }
        let mut input = vec![json!({"type": "text", "text": text})];
        input.extend(images.iter().map(|i| {
            let data = base64::encode(&i.bytes);
            json!({"type": "image", "url": format!("data:{};base64,{data}", i.mime)})
        }));
        let mut params = json!({"threadId": self.thread, "input": input});
        if let Some(schema) = &self.schema {
            params["outputSchema"] = schema.clone();
        }
        if let Some(prompt) = &self.prompt {
            params["additionalContext"] =
                json!({"agent_instructions": {"kind": "application", "value": prompt}});
        }
        let request = self.rpc.request("turn/start", params)?;
        self.prompt = None;
        self.turn = Some(Turn {
            request,
            id: None,
            used: Tokens::default(),
            text: None,
            started: Instant::now(),
            stop: None,
        });
        Ok(())
    }

    fn next(&mut self, wait: Duration) -> Option<Event> {
        let deadline = Instant::now() + wait;
        loop {
            if let Some(event) = self.out.pop_front() {
                return Some(event);
            }
            if self.closed {
                return None;
            }
            let stop = self.turn.as_ref().and_then(|t| t.stop.as_ref());
            let kill_at = stop.map(|s| s.at + INTERRUPT_GRACE);
            let now = Instant::now();
            if kill_at.is_some_and(|at| at <= now) {
                self.rpc.kill();
                let text = "Codex did not stop, so AgentSI stopped it.";
                self.close(self.stopped(), Fault::new(FaultKind::Crashed, text));
                continue;
            }
            let until = kill_at.map_or(deadline, |at| at.min(deadline));
            match self.rpc.next(until.saturating_duration_since(now)) {
                Some(incoming) => self.take(incoming),
                // The grace ended, not the wait.
                None if Instant::now() >= until && until < deadline => {}
                None => return None,
            }
        }
    }

    fn answer(&mut self, id: &str, decision: Decision) -> Result<(), Fault> {
        let at = self
            .approvals
            .iter()
            .position(|w| w.id == id)
            .ok_or_else(|| Fault::new(FaultKind::Failed, "This question is closed."))?;
        let waiting = self.approvals.remove(at);
        self.rpc
            .reply(&waiting.request, verdict(decision == Decision::Allow))
    }

    fn interrupt(&mut self) -> Result<(), Fault> {
        if let Some(turn) = &mut self.turn
            && turn.stop.is_none()
        {
            turn.stop = Some(Stop::now(false));
            self.send_stop();
        }
        Ok(())
    }

    fn waker(&self) -> Waker {
        self.rpc.waker()
    }
}

impl Stop {
    fn now(limit: bool) -> Stop {
        Stop {
            limit,
            at: Instant::now(),
            sent: false,
        }
    }
}

impl From<ItemStatus> for StepStatus {
    fn from(s: ItemStatus) -> StepStatus {
        match s {
            ItemStatus::InProgress => StepStatus::Running,
            ItemStatus::Completed => StepStatus::Done,
            ItemStatus::Failed => StepStatus::Failed,
            ItemStatus::Declined => StepStatus::Denied,
        }
    }
}

fn parse<T: DeserializeOwned>(params: &Value) -> Option<T> {
    serde_json::from_value(params.clone()).ok()
}

pub fn signed_out() -> Fault {
    Fault::new(FaultKind::SignedOut, "Codex is not signed in.")
}

fn simple(id: String, kind: StepKind, title: String, completed: bool) -> Step {
    Step {
        id,
        kind,
        title,
        status: if completed {
            StepStatus::Done
        } else {
            StepStatus::Running
        },
        ms: None,
        output: None,
        files: Vec::new(),
    }
}

/// The body of the answer to an approval. It is always for this one action: Codex would keep a
/// wider one in the settings of the owner.
fn verdict(allow: bool) -> Value {
    json!({"decision": if allow { "accept" } else { "decline" }})
}

fn file_ask(c: &wire::FileChange) -> FileAsk {
    FileAsk {
        path: c.path.clone().into(),
        change: match &c.kind {
            wire::PatchKind::Add {} => FileChange::Add,
            wire::PatchKind::Delete {} => FileChange::Delete,
            wire::PatchKind::Update { move_path: None } => FileChange::Edit,
            wire::PatchKind::Update {
                move_path: Some(to),
            } => FileChange::Move(to.into()),
        },
    }
}

/// One file as a part of a diff. Codex gives the text of a new and of a deleted file as it is.
fn patch(c: &wire::FileChange) -> String {
    let lines = |sign: char| -> String { c.diff.lines().map(|l| format!("{sign}{l}\n")).collect() };
    let path = &c.path;
    match &c.kind {
        wire::PatchKind::Add {} => format!("--- /dev/null\n+++ {path}\n{}", lines('+')),
        wire::PatchKind::Delete {} => format!("--- {path}\n+++ /dev/null\n{}", lines('-')),
        wire::PatchKind::Update { move_path } => {
            let to = move_path.as_ref().unwrap_or(path);
            format!("--- {path}\n+++ {to}\n{}", c.diff)
        }
    }
}

/// The kind and the line of a command. Codex says when a command only reads or searches.
fn command_title(command: &str, actions: &[CommandAction]) -> (StepKind, String) {
    let reads: Option<Vec<&str>> = actions
        .iter()
        .map(|a| match a {
            CommandAction::Read { path } => Some(path.as_str()),
            _ => None,
        })
        .collect();
    if let Some(paths) = reads.filter(|p| !p.is_empty()) {
        return (StepKind::Read, format!("Read: {}", paths.join(", ")));
    }
    let looks = |a: &CommandAction| {
        matches!(
            a,
            CommandAction::Read { .. }
                | CommandAction::ListFiles { .. }
                | CommandAction::Search { .. }
        )
    };
    let kind = if !actions.is_empty() && actions.iter().all(looks) {
        StepKind::Search
    } else {
        StepKind::Command
    };
    let title = match actions {
        [
            CommandAction::ListFiles { command }
            | CommandAction::Search { command }
            | CommandAction::Unknown { command },
        ] => command.clone(),
        _ => inner_command(command),
    };
    (kind, title)
}

/// Codex runs `/bin/bash -lc '<command>'`. The owner reads only the command. One word has no
/// quotes. A model can name the shell too, so one that is not a known shell of the system stays
/// in the text: it is the program that really runs.
fn inner_command(command: &str) -> String {
    let own = std::env::var("SHELL").unwrap_or_default();
    let inner = [" -lc ", " -c "].iter().find_map(|flag| {
        let (shell, rest) = command.split_once(flag)?;
        if !is_system_shell(shell, &own) {
            return None;
        }
        let plain = |c: char| c.is_ascii_alphanumeric() || "-_./".contains(c);
        if !rest.is_empty() && rest.chars().all(plain) {
            return Some(rest.to_string());
        }
        let quoted = rest.strip_prefix('\'')?.strip_suffix('\'')?;
        Some(quoted.replace("'\\''", "'").replace("'\"'\"'", "'"))
    });
    inner.unwrap_or_else(|| command.to_string())
}

/// `own` is the login shell of the owner.
fn is_system_shell(shell: &str, own: &str) -> bool {
    const FOLDERS: [&str; 5] = [
        "/bin",
        "/usr/bin",
        "/usr/local/bin",
        "/opt/homebrew/bin",
        "/run/current-system/sw/bin",
    ];
    const NAMES: [&str; 6] = ["bash", "sh", "zsh", "dash", "ksh", "fish"];
    let known = shell
        .rsplit_once('/')
        .is_some_and(|(folder, name)| FOLDERS.contains(&folder) && NAMES.contains(&name));
    known || (own.starts_with('/') && shell == own)
}

fn plus(a: Tokens, b: Tokens) -> Tokens {
    each(a, b, i64::saturating_add)
}

fn minus(a: Tokens, b: Tokens) -> Tokens {
    each(a, b, |a, b| a.saturating_sub(b).max(0))
}

fn each(a: Tokens, b: Tokens, f: impl Fn(i64, i64) -> i64) -> Tokens {
    Tokens {
        total_tokens: f(a.total_tokens, b.total_tokens),
        input_tokens: f(a.input_tokens, b.input_tokens),
        cached_input_tokens: f(a.cached_input_tokens, b.cached_input_tokens),
        cache_write_input_tokens: f(a.cache_write_input_tokens, b.cache_write_input_tokens),
        output_tokens: f(a.output_tokens, b.output_tokens),
    }
}
