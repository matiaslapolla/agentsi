//! Claude Code behind the provider interface. A conversation is one long-lived `claude -p` with
//! stream-json on both sides. One question and a story session are a `claude -p` that ends.

use super::leftovers::{self, Leftovers};
use super::steps::{Steps, title};
use super::{
    Access, Action, Answer, Approval, Decision, Event, Fault, FaultKind, FileAsk, FileChange,
    Health, INTERRUPT_GRACE, Image, Limit, Model, Outcome, Provider, Session, Spec, Step, StepKind,
    StepStatus, TurnEnd, Usage, Waker, Watch, dotted, version,
};
use crate::desk::args::{READ_TOOLS, user_line};
use crate::desk::auth::{AUTH_TIMEOUT, AuthState, check};
use crate::desk::process::{DeskProcess, ProcEvent, first_line};
use crate::desk::stream::{is_auth_error, is_show_tool, saved_total, tool_line};
use crate::desk::{new_session_id, session_lost};
use crate::meeting::claude::claude;
use crate::reflect::diff::unified_diff;
use crate::story::claude::{
    Call, SessionCall, SessionResult, error_text, run_call, run_session, sandbox_settings,
};
use agentsi_proto::agents_api::{CLAUDE_EFFORTS, CLAUDE_MODELS};
use agentsi_proto::doctor::{CLAUDE_FRESH_PROMPT, claude_version, run_tool};
use agentsi_proto::path;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The first version with `--system-prompt-snapshot`. An older one still runs, but a resumed
/// conversation keeps its first prompt.
const OLDEST: (u32, u32, u32) = (2, 1, 257);

/// The first version whose resumed `claude -p` counts on from the saved total.
const RESTORES_TOTAL: [u32; 3] = [2, 1, 277];

/// The tool that gives the answer of a schema. It is not work of the agent.
const ANSWER_TOOL: &str = "StructuredOutput";

/// The owner's installed `claude`.
#[derive(Default)]
pub struct Claude {
    program: Option<PathBuf>,
}

impl Claude {
    /// The program `AGENTSI_CLAUDE_BIN`, else the one on the `PATH`.
    pub fn installed() -> Claude {
        Claude::default()
    }

    /// Another program that speaks the same protocol.
    pub fn at(program: PathBuf) -> Claude {
        Claude {
            program: Some(program),
        }
    }

    /// The program for a run that ends. The error says where AgentSI looked.
    fn path(&self) -> Result<PathBuf, Fault> {
        match &self.program {
            Some(p) => Ok(p.clone()),
            None => path::claude().map_err(|e| Fault::new(FaultKind::Missing, e)),
        }
    }

    fn program(&self) -> Result<String, Fault> {
        let program = match &self.program {
            Some(p) => Ok(p.clone()),
            None => path::claude(),
        };
        program
            .map(|p| p.to_string_lossy().into_owned())
            .map_err(|_| Fault::new(FaultKind::Missing, "Claude Code is not installed."))
    }
}

impl Provider for Claude {
    fn label(&self) -> &'static str {
        "Claude"
    }

    fn health(&self) -> Health {
        let program = match self.program() {
            Ok(p) => p,
            Err(fault) => return Health::Fault(fault),
        };
        let auth = check(&program, AUTH_TIMEOUT);
        match auth.state {
            AuthState::Ready => installed_version(&program),
            AuthState::Missing => Health::Fault(Fault::new(
                FaultKind::Missing,
                "Claude Code is not installed.",
            )),
            AuthState::SignedOut | AuthState::NotRead => Health::Fault(signed_out()),
            AuthState::Unknown => Health::Fault(Fault::new(
                FaultKind::Failed,
                auth.message.unwrap_or_default(),
            )),
        }
    }

    /// Claude Code has no command that lists its models, so these are the names it accepts.
    fn models(&self) -> Result<Vec<Model>, Fault> {
        Ok(CLAUDE_MODELS
            .iter()
            .map(|(id, name)| Model {
                id: id.to_string(),
                name: name.to_string(),
                description: String::new(),
                efforts: CLAUDE_EFFORTS.map(String::from).to_vec(),
                default: false,
            })
            .collect())
    }

    fn open(&self, spec: &Spec) -> Result<Box<dyn Session>, Fault> {
        match spec.access {
            Access::Read => {}
            Access::Ask => sandbox_is_there()?,
            Access::Work => {
                return Err(Fault::new(
                    FaultKind::Unsupported,
                    "Claude cannot work in a conversation without questions.",
                ));
            }
        }
        if matches!(spec.limit, Some(Limit::TurnTokens(_))) {
            return Err(Fault::new(
                FaultKind::Unsupported,
                "Claude has no limit in tokens. Set a limit in dollars.",
            ));
        }
        let session = match (&spec.resume, &spec.new_id) {
            (Some(id), _) | (None, Some(id)) => id.clone(),
            (None, None) => {
                new_session_id().map_err(|e| Fault::new(FaultKind::Failed, e.to_string()))?
            }
        };
        let program = self.program()?;
        let version = run_tool(&program, &["--version"]).and_then(|v| claude_version(&v));
        // Before the start, because the process can write its own total.
        let total_usd = if spec.resume.is_some() && version >= Some(RESTORES_TOTAL) {
            saved_total(&config_folder(), &session)
        } else {
            0.0
        };
        let args = args(spec, &session, version);
        let asks = spec.access == Access::Ask;
        // The sandbox also protects the names next to the git data of the project.
        let project = spec
            .protected
            .iter()
            .find_map(|p| p.parent().filter(|_| p.ends_with(".git")));
        let leftovers = asks.then(|| {
            let dirs: Vec<&Path> = std::iter::once(spec.cwd.as_path()).chain(project).collect();
            Leftovers::watch(&dirs, &leftovers::CLAUDE)
        });
        let env: Vec<(String, String)> = if asks {
            // Each command starts in the folder, and none goes on after its answer: a card then
            // says all that a command does.
            [
                "CLAUDE_BASH_MAINTAIN_PROJECT_WORKING_DIR",
                "CLAUDE_CODE_DISABLE_BACKGROUND_TASKS",
            ]
            .map(|name| (name.to_string(), "1".to_string()))
            .to_vec()
        } else {
            Vec::new()
        };
        let process = DeskProcess::start(&program, &args, &spec.cwd, &env).map_err(|e| {
            let kind = match e.kind() {
                std::io::ErrorKind::NotFound => FaultKind::Missing,
                _ => FaultKind::Failed,
            };
            Fault::new(kind, format!("Claude does not start: {e}"))
        })?;
        Ok(Box::new(ClaudeSession {
            process,
            reader: Reader {
                limit: spec.limit,
                total_usd,
                cwd: spec.cwd.clone(),
                ..Reader::default()
            },
            stop: None,
            closed: false,
            _leftovers: leftovers,
        }))
    }

    fn installed(&self) -> Result<(), Fault> {
        match &self.program {
            Some(_) => Ok(()),
            None => path::claude()
                .map(drop)
                .map_err(|e| Fault::new(FaultKind::Missing, e)),
        }
    }

    fn call(&self, call: &Call, watch: &Watch) -> Result<Answer, Fault> {
        let program = self.path()?;
        let answer = match watch.on_line {
            Some(on_line) => claude(&program, call, on_line, watch.cancel),
            None => run_call(&program, call, "").map(|(output, usage)| Answer { output, usage }),
        };
        answer.map_err(fault_of)
    }

    fn work(
        &self,
        job: &SessionCall,
        timeout: Duration,
        on_start: &dyn Fn(Option<u32>),
    ) -> Result<SessionResult, Fault> {
        run_session(&self.path()?, job, timeout, on_start).map_err(fault_of)
    }
}

/// The failure of a run that ended, with its text as it is.
fn fault_of(text: String) -> Fault {
    let kind = if is_auth_error(&text) {
        FaultKind::SignedOut
    } else {
        FaultKind::Failed
    };
    Fault::new(kind, text)
}

/// The configuration folder of Claude Code, as its process finds it.
fn config_folder() -> PathBuf {
    let var = |name| std::env::var_os(name).filter(|v| !v.is_empty());
    var("CLAUDE_CONFIG_DIR").map_or_else(
        || PathBuf::from(var("HOME").unwrap_or_default()).join(".claude"),
        PathBuf::from,
    )
}

fn installed_version(program: &str) -> Health {
    let args = ["--version".to_string()];
    let line = DeskProcess::start(program, &args, Path::new("/"), &[])
        .ok()
        .and_then(|mut p| p.next(AUTH_TIMEOUT));
    let found = match &line {
        Some(ProcEvent::Line(l)) => version(l),
        _ => None,
    };
    match found {
        None => Health::Fault(Fault::new(
            FaultKind::Failed,
            "AgentSI cannot read the version of Claude Code.",
        )),
        Some(v) if v < OLDEST => Health::Fault(Fault::new(
            FaultKind::Outdated,
            format!(
                "Claude Code {} is too old. AgentSI needs {} or later.",
                dotted(v),
                dotted(OLDEST)
            ),
        )),
        Some(v) => Health::Ready { version: dotted(v) },
    }
}

fn signed_out() -> Fault {
    Fault::new(FaultKind::SignedOut, "Claude is not signed in.")
}

/// Claude Code starts its sandbox with these programs on Linux. Without them it would stop with
/// an error that names its own settings.
fn sandbox_is_there() -> Result<(), Fault> {
    if !cfg!(target_os = "linux") || (crate::sandbox::works() && path::which("socat").is_some()) {
        return Ok(());
    }
    Err(Fault::new(
        FaultKind::Unsafe,
        "The modes Ask and Auto-edit need a sandbox for the commands of Claude, and this computer \
         has none. Install the packages bubblewrap and socat, then send the message again.",
    ))
}

/// The tools of a session that changes files. Each use that is not a plain read asks.
const WORK_TOOLS: [&str; 6] = ["Read", "Grep", "Glob", "Edit", "Write", "Bash"];

/// The arguments of one session. `--restricted` keeps the file tools inside the project folder.
/// It never takes `--bare`, because bare mode does not read the login of the owner.
pub(crate) fn args(spec: &Spec, session: &str, version: Option<[u32; 3]>) -> Vec<String> {
    let mut args: Vec<String> = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        "--strict-mcp-config",
        "--restricted",
        "--disable-slash-commands",
        "--system-prompt",
        &spec.instructions,
    ]
    .map(String::from)
    .to_vec();
    if spec.access == Access::Read {
        args.extend(
            [
                "--permission-mode",
                "dontAsk",
                "--permission-prompts",
                "none",
            ]
            .map(String::from),
        );
        args.push(format!("--tools={}", READ_TOOLS.join(",")));
    } else {
        // The questions come on stdout and the answers go to stdin, so no tool that the model
        // sees can answer them, and none waits with a time limit.
        args.extend(
            [
                "--permission-mode",
                "default",
                "--permission-prompt-tool",
                "stdio",
                "--settings",
            ]
            .map(String::from),
        );
        let deny: Vec<String> = spec
            .protected
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        args.push(sandbox_settings(&deny, &spec.hidden, true).to_string());
        args.push(format!("--tools={}", WORK_TOOLS.join(",")));
    }
    let mut allowed: Vec<String> = READ_TOOLS.map(String::from).to_vec();
    if let Some(mcp) = &spec.mcp {
        let env: serde_json::Map<String, Value> = mcp
            .env
            .iter()
            .map(|(k, v)| (k.clone(), v.clone().into()))
            .collect();
        let config = json!({"mcpServers": {&mcp.name: {
            "type": "stdio", "command": mcp.command, "args": mcp.args, "env": env,
        }}});
        args.extend(["--mcp-config".into(), config.to_string()]);
        allowed.extend(mcp.tools.iter().map(|t| format!("mcp__{}__{t}", mcp.name)));
    }
    args.extend(["--allowedTools".into(), allowed.join(",")]);
    if !spec.keep {
        args.push("--no-session-persistence".into());
    }
    // A resumed session takes the present prompt, not the recorded one. An older Claude Code
    // refuses the flag.
    if version >= Some(CLAUDE_FRESH_PROMPT) {
        args.extend(["--system-prompt-snapshot".into(), "off".into()]);
    }
    if let Some(model) = &spec.model {
        args.extend(["--model".into(), model.clone()]);
    }
    if let Some(effort) = &spec.effort {
        args.extend(["--effort".into(), effort.clone()]);
    }
    if let Some(schema) = &spec.schema {
        args.extend(["--json-schema".into(), schema.to_string()]);
    }
    if let Some(Limit::Usd(usd)) = spec.limit {
        args.extend(["--max-budget-usd".into(), usd.to_string()]);
    }
    let flag = if spec.resume.is_some() {
        "--resume"
    } else {
        "--session-id"
    };
    args.extend([flag.into(), session.to_string()]);
    args
}

struct ClaudeSession {
    process: DeskProcess,
    reader: Reader,
    /// When the owner stopped the turn that runs.
    stop: Option<Instant>,
    closed: bool,
    /// After `process`, so the program is gone when it cleans up.
    _leftovers: Option<Leftovers>,
}

impl ClaudeSession {
    fn reply(&mut self, id: &str, answer: Value) -> Result<(), Fault> {
        let line = json!({"type": "control_response", "response":
            {"subtype": "success", "request_id": id, "response": answer}});
        self.process
            .send(&format!("{line}\n"))
            .map_err(|_| Fault::new(FaultKind::Crashed, "Claude stopped."))
    }

    fn close(&mut self, outcome: Outcome, fault: Fault) {
        self.closed = true;
        self.reader.end(outcome, Usage::default(), None);
        self.reader.out.push_back(Event::Closed(fault));
    }
}

impl Session for ClaudeSession {
    fn send_with(&mut self, text: &str, images: &[Image]) -> Result<(), Fault> {
        if self.closed {
            return Err(Fault::new(FaultKind::Crashed, "Claude stopped."));
        }
        if self.reader.turn.is_some() {
            return Err(Fault::new(FaultKind::Busy, "Claude still works."));
        }
        self.process
            .send(&user_line(text, images))
            .map_err(|_| Fault::new(FaultKind::Crashed, "Claude stopped."))?;
        self.reader.turn = Some(Instant::now());
        self.stop = None;
        Ok(())
    }

    fn next(&mut self, wait: Duration) -> Option<Event> {
        let deadline = Instant::now() + wait;
        loop {
            if let Some(event) = self.reader.out.pop_front() {
                return Some(event);
            }
            if self.closed {
                return None;
            }
            let running = self.reader.turn.is_some();
            let kill_at = self.stop.filter(|_| running).map(|s| s + INTERRUPT_GRACE);
            let now = Instant::now();
            if kill_at.is_some_and(|at| at <= now) {
                self.process.kill();
                let text = "Claude did not stop, so AgentSI stopped it.";
                self.close(Outcome::Interrupted, Fault::new(FaultKind::Crashed, text));
                continue;
            }
            let until = kill_at.map_or(deadline, |at| at.min(deadline));
            match self.process.next(until.saturating_duration_since(now)) {
                Some(ProcEvent::Line(line)) => self.reader.line(&line),
                Some(ProcEvent::Closed { stderr }) => {
                    let fault = closed(&stderr);
                    self.close(Outcome::Failed(fault.clone()), fault);
                }
                // The grace ended, not the wait.
                None if Instant::now() >= until && until < deadline => {}
                None => return None,
            }
        }
    }

    fn answer(&mut self, id: &str, decision: Decision) -> Result<(), Fault> {
        let at = self.reader.asks.iter().position(|a| a.0 == id);
        let Some(at) = at.filter(|_| !self.closed) else {
            return Err(Fault::new(FaultKind::Failed, "This question is closed."));
        };
        let (id, input) = self.reader.asks.remove(at);
        let answer = match decision {
            // The input that the owner saw, and no rule for a later use.
            Decision::Allow => json!({"behavior": "allow", "updatedInput": input}),
            Decision::Deny(why) => json!({"behavior": "deny", "message": why}),
        };
        self.reply(&id, answer)
    }

    fn interrupt(&mut self) -> Result<(), Fault> {
        if self.reader.turn.is_none() || self.stop.is_some() {
            return Ok(());
        }
        self.stop = Some(Instant::now());
        let line = json!({"type": "control_request", "request_id": "interrupt",
            "request": {"subtype": "interrupt"}});
        self.process
            .send(&format!("{line}\n"))
            .map_err(|_| Fault::new(FaultKind::Crashed, "Claude stopped."))
    }

    fn waker(&self) -> Waker {
        self.process.waker()
    }
}

fn closed(stderr: &str) -> Fault {
    if session_lost(stderr) {
        return Fault::new(
            FaultKind::SessionLost,
            "Claude does not have this conversation any more.",
        );
    }
    let why = first_line(stderr).map_or(String::new(), |l| format!(" It said: {l}"));
    Fault::new(FaultKind::Crashed, format!("Claude stopped.{why}"))
}

/// Turns the lines of `--output-format stream-json` into events.
#[derive(Default)]
struct Reader {
    out: VecDeque<Event>,
    steps: Steps,
    /// When the turn that runs started.
    turn: Option<Instant>,
    limit: Option<Limit>,
    started: bool,
    /// The last running total of the session.
    total_usd: f64,
    /// When the usage window that stopped the turn starts again.
    resets_at: Option<i64>,
    unreadable: bool,
    /// The folder of the session.
    cwd: PathBuf,
    /// The questions without an answer, each with its input.
    asks: Vec<(String, Value)>,
}

impl Reader {
    fn line(&mut self, line: &str) {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            if !self.unreadable {
                self.unreadable = true;
                self.out.push_back(Event::Notice(
                    "Claude sent a message that AgentSI cannot read.".into(),
                ));
            }
            return;
        };
        match v["type"].as_str() {
            Some("system") if v["subtype"] == "init" && !self.started => {
                self.started = true;
                let text = |k: &str| v[k].as_str().unwrap_or_default().to_string();
                self.out.push_back(Event::Started {
                    session: text("session_id"),
                    model: text("model"),
                });
            }
            Some("stream_event") => {
                let delta = &v["event"]["delta"];
                if delta["type"] == "text_delta"
                    && let Some(text) = delta["text"].as_str().filter(|t| !t.is_empty())
                {
                    self.out.push_back(Event::Delta(text.to_string()));
                }
            }
            // An error of the API comes as a message of the agent too. The result says it.
            Some("assistant") if v.get("error").is_none_or(Value::is_null) => {
                for block in blocks(&v) {
                    self.said(block);
                }
            }
            Some("user") => {
                for block in blocks(&v) {
                    self.tool_ended(block, &v["tool_result_meta"]);
                }
            }
            Some("rate_limit_event") => {
                let info = &v["rate_limit_info"];
                if info["status"] == "rejected" {
                    self.resets_at = info["resetsAt"].as_i64();
                }
            }
            Some("control_request") if v["request"]["subtype"] == "can_use_tool" => self.asked(&v),
            Some("control_cancel_request") => {
                let id = v["request_id"].as_str().unwrap_or_default().to_string();
                if let Some(at) = self.asks.iter().position(|a| a.0 == id) {
                    self.asks.remove(at);
                    self.out.push_back(Event::ApprovalGone { id });
                }
            }
            Some("result") => self.result(&v),
            _ => {}
        }
    }

    fn asked(&mut self, v: &Value) {
        let request = &v["request"];
        let id = v["request_id"].as_str().unwrap_or_default().to_string();
        let input = request["input"].clone();
        let text = |v: &Value| {
            v.as_str()
                .map(String::from)
                .filter(|t| !t.trim().is_empty())
        };
        let action = action(
            &self.cwd,
            request["tool_name"].as_str().unwrap_or_default(),
            &input,
        );
        self.asks.push((id.clone(), input.clone()));
        self.out.push_back(Event::Approval(Approval {
            id,
            step: text(&request["tool_use_id"]),
            action,
            reason: text(&input["description"]),
        }));
    }

    fn said(&mut self, block: &Value) {
        match block["type"].as_str() {
            Some("text") => {
                let text = block["text"].as_str().unwrap_or_default();
                if !text.trim().is_empty() {
                    self.out.push_back(Event::Text(text.to_string()));
                }
            }
            Some("tool_use") => {
                let name = block["name"].as_str().unwrap_or("Tool");
                if is_show_tool(name) || name == ANSWER_TOOL {
                    return;
                }
                let input = |key: &str| block["input"][key].as_str().map(String::from);
                let kind = kind(name);
                let event = self.steps.put(Step {
                    id: block["id"].as_str().unwrap_or_default().to_string(),
                    kind,
                    title: match input("command").filter(|_| kind == StepKind::Command) {
                        Some(command) => title(&command),
                        None => tool_line(name, &block["input"]),
                    },
                    status: StepStatus::Running,
                    ms: None,
                    output: None,
                    files: input("file_path")
                        .filter(|_| kind == StepKind::Edit)
                        .into_iter()
                        .collect(),
                });
                self.out.push_back(event);
            }
            _ => {}
        }
    }

    fn tool_ended(&mut self, block: &Value, meta: &Value) {
        let id = block["tool_use_id"].as_str().unwrap_or_default();
        let Some(step) = self.steps.get(id) else {
            return;
        };
        let denied = meta.as_array().is_some_and(|m| {
            m.iter()
                .any(|m| m["id"] == id && m["permission_decision"]["decision"] == "reject")
        });
        let output = match &block["content"] {
            Value::String(text) => text.clone(),
            parts => parts
                .as_array()
                .map_or(&[][..], Vec::as_slice)
                .iter()
                .filter_map(|p| p["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n"),
        };
        let step = Step {
            status: if denied {
                StepStatus::Denied
            } else if block["is_error"] == true {
                StepStatus::Failed
            } else {
                StepStatus::Done
            },
            output: Some(output),
            ..step.clone()
        };
        let event = self.steps.put(step);
        self.out.push_back(event);
    }

    fn result(&mut self, v: &Value) {
        let usage = self.usage(v);
        let outcome = if v["is_error"] != true {
            Outcome::Done
        } else if v["terminal_reason"]
            .as_str()
            .is_some_and(|r| r.starts_with("aborted"))
        {
            Outcome::Interrupted
        } else {
            Outcome::Failed(self.fault(v))
        };
        let output = v.get("structured_output").filter(|o| !o.is_null()).cloned();
        self.end(outcome, usage, output);
    }

    fn fault(&self, v: &Value) -> Fault {
        let text = error_text(v);
        if v["subtype"] == "error_max_budget_usd" {
            let limit = match self.limit {
                Some(Limit::Usd(usd)) => format!("The run stopped at its limit of {usd} USD."),
                _ => "The run stopped at its limit.".into(),
            };
            return Fault::new(FaultKind::SpendLimit, limit);
        }
        if v["api_error_status"] == 429 {
            return Fault {
                kind: FaultKind::UsageLimit,
                message: "The usage limit of the Claude account is reached.".into(),
                resets_at: self.resets_at,
            };
        }
        if v["api_error_status"] == 401 || is_auth_error(&text) {
            return signed_out();
        }
        if session_lost(&text) {
            return closed(&text);
        }
        Fault::new(FaultKind::Failed, format!("Claude failed: {text}"))
    }

    /// The use of this turn. `total_cost_usd` is a running total that a resumed session goes
    /// on with, and `usage` is empty after an interrupt. New versions also say what they used
    /// since the last result.
    fn usage(&mut self, v: &Value) -> Usage {
        let cost = v["total_cost_usd"].as_f64().map(|t| self.turn_cost(t));
        let ms = v["duration_ms"].as_f64().unwrap_or_default().max(0.0) as u64;
        if let Some(models) = v["model_usage_since_last_result"].as_object() {
            let sum = |key: &str| models.values().filter_map(|m| m[key].as_f64()).sum::<f64>();
            return Usage {
                input: sum("inputTokens") as u64,
                cache_read: sum("cacheReadInputTokens") as u64,
                cache_write: sum("cacheCreationInputTokens") as u64,
                output: sum("outputTokens") as u64,
                cost_usd: Some(sum("costUSD")),
                ms,
            };
        }
        let count = |key: &str| v["usage"][key].as_u64().unwrap_or_default();
        Usage {
            input: count("input_tokens"),
            cache_read: count("cache_read_input_tokens"),
            cache_write: count("cache_creation_input_tokens"),
            output: count("output_tokens"),
            cost_usd: cost,
            ms,
        }
    }

    /// The cost since the last total. A failed turn can give a zero total, which says nothing.
    /// Any other total below the last one means that the count started again at zero.
    fn turn_cost(&mut self, total: f64) -> f64 {
        if total <= 0.0 {
            return 0.0;
        }
        let last = std::mem::replace(&mut self.total_usd, total);
        if total < last { total } else { total - last }
    }

    fn end(&mut self, outcome: Outcome, mut usage: Usage, output: Option<Value>) {
        let Some(started) = self.turn.take() else {
            return;
        };
        if usage.ms == 0 {
            usage.ms = started.elapsed().as_millis() as u64;
        }
        self.out.extend(self.steps.stop());
        let gone = std::mem::take(&mut self.asks).into_iter();
        self.out
            .extend(gone.map(|(id, _)| Event::ApprovalGone { id }));
        self.out.push_back(Event::TurnEnd(TurnEnd {
            outcome,
            usage,
            output,
        }));
    }
}

/// What a use of a tool does. A tool or an input that AgentSI does not know gets a no.
fn action(cwd: &Path, tool: &str, input: &Value) -> Action {
    let refused = |why: String| Action::Refused { why };
    let text = |key: &str| input[key].as_str();
    // An input with a name that no card shows could do more than the card says.
    let known: &[&str] = match tool {
        "Bash" => &[
            "command",
            "description",
            "timeout",
            "dangerouslyDisableSandbox",
        ],
        "Write" => &["file_path", "content"],
        "Edit" => &["file_path", "old_string", "new_string", "replace_all"],
        _ => return refused(format!("AgentSI does not permit the tool {tool} here.")),
    };
    let unknown = input
        .as_object()
        .and_then(|o| o.keys().find(|k| !known.contains(&k.as_str())));
    if let Some(name) = unknown {
        return refused(format!("AgentSI does not permit `{name}` for {tool}."));
    }
    if tool == "Bash" {
        return Action::Command {
            command: text("command").unwrap_or_default().to_string(),
            cwd: None,
            inside: matches!(
                input["dangerouslyDisableSandbox"],
                Value::Null | Value::Bool(false)
            ),
        };
    }
    let Some(path) = text("file_path").map(PathBuf::from) else {
        return refused("The edit names no file.".into());
    };
    let whole = cwd.join(&path);
    // A pipe or a device would never end.
    let is_file = std::fs::metadata(&whole).map(|m| m.is_file());
    if is_file.as_ref().is_ok_and(|f| !f) {
        return refused("Only a normal file can change.".into());
    }
    let before = match std::fs::read(&whole) {
        Ok(bytes) => Some(String::from_utf8_lossy(&bytes).into_owned()),
        Err(_) => None,
    };
    let old = before.clone().unwrap_or_default();
    let after = match (text("content"), text("old_string"), text("new_string")) {
        (Some(content), ..) => content.to_string(),
        (None, Some(""), Some(to)) => format!("{to}{old}"),
        (None, Some(from), Some(to)) if input["replace_all"] == true => old.replace(from, to),
        (None, Some(from), Some(to)) => old.replacen(from, to, 1),
        _ => return refused("AgentSI cannot read this edit.".into()),
    };
    let label = path.strip_prefix(cwd).unwrap_or(&path).to_string_lossy();
    let trim = |t: &str| t.strip_suffix('\n').unwrap_or(t).to_string();
    let diff = unified_diff(&trim(&old), &trim(&after), &label).unwrap_or_default();
    let missing = text("old_string").filter(|from| !old.contains(from));
    let diff = if let Some(from) = missing {
        // Claude Code also accepts a text that is almost the same, such as one with other quotes
        // or line ends. The owner then sees what the agent asked for, and never an empty card.
        let asked = unified_diff(
            &trim(from),
            &trim(text("new_string").unwrap_or_default()),
            &label,
        )
        .unwrap_or_default();
        format!("{label}: AgentSI did not find exactly this old text in the file.\n{asked}")
    } else if diff.is_empty() && old != after {
        format!("{label}: only the end of the last line changes.")
    } else {
        diff
    };
    Action::Files {
        diff,
        files: vec![FileAsk {
            change: if before.is_some() {
                FileChange::Edit
            } else {
                FileChange::Add
            },
            path,
        }],
    }
}

fn blocks(v: &Value) -> &[Value] {
    v["message"]["content"]
        .as_array()
        .map_or(&[], Vec::as_slice)
}

fn kind(tool: &str) -> StepKind {
    match tool {
        "Read" => StepKind::Read,
        "Grep" | "Glob" => StepKind::Search,
        "Bash" => StepKind::Command,
        "Edit" | "Write" => StepKind::Edit,
        _ => StepKind::Tool,
    }
}

#[cfg(test)]
mod real;

#[cfg(test)]
mod tests {
    //! The lines come from Claude Code 2.1.358 with a local model server. `session.jsonl` has
    //! four turns: two reads of which one is denied, an interrupt, one more, and one after a
    //! resume in a new process. `failures.jsonl` has five sessions of one turn.

    use super::*;
    use crate::provider::McpServer;
    use std::os::unix::fs::PermissionsExt;

    const SESSION: &str = include_str!("../../tests/fixtures/claude/session.jsonl");
    const FAILURES: &str = include_str!("../../tests/fixtures/claude/failures.jsonl");
    const WAIT: Duration = Duration::from_secs(10);

    /// The lines of each turn, with its result.
    fn turns(text: &str) -> Vec<Vec<&str>> {
        text.lines()
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .split_inclusive(|l| l.contains(r#""type":"result""#))
            .map(<[_]>::to_vec)
            .collect()
    }

    fn read(reader: &mut Reader, lines: &[&str]) -> Vec<Event> {
        reader.turn = Some(Instant::now());
        for line in lines {
            reader.line(line);
        }
        reader.out.drain(..).collect()
    }

    fn end(events: &[Event]) -> &TurnEnd {
        match events.last() {
            Some(Event::TurnEnd(end)) => end,
            other => panic!("{other:?}"),
        }
    }

    fn spec() -> Spec {
        Spec {
            cwd: std::env::temp_dir(),
            model: Some("haiku".into()),
            effort: None,
            instructions: "You are Release Watcher.".into(),
            resume: None,
            new_id: None,
            keep: true,
            access: Access::Read,
            protected: Vec::new(),
            hidden: Default::default(),
            mcp: Some(McpServer {
                name: "agentsi".into(),
                command: "/opt/agentsi".into(),
                args: vec!["mcp".into()],
                env: vec![("AGENTSI_DESK_SESSION".into(), "s1".into())],
                tools: vec!["search".into()],
            }),
            schema: None,
            limit: Some(Limit::Usd(0.5)),
        }
    }

    #[test]
    fn the_recorded_session_gives_steps_text_and_the_cost_of_each_turn() {
        let turns = turns(SESSION);
        assert_eq!(turns.len(), 4);
        let mut reader = Reader::default();
        let first = read(&mut reader, &turns[0]);
        assert!(matches!(&first[0], Event::Started { session, model }
            if session == "1b4e28ba-2fa1-41d2-883f-0016d3cca427" && model == "claude-haiku-5-5"));
        let steps: Vec<_> = first
            .iter()
            .filter_map(|e| match e {
                Event::Step(s) => Some((s.title.as_str(), s.status, s.ms.is_some())),
                _ => None,
            })
            .collect();
        assert_eq!(
            steps,
            [
                ("Read: /work/app/a.txt", StepStatus::Running, false),
                ("Read: /work/app/a.txt", StepStatus::Done, true),
                ("Read: /work/secret.txt", StepStatus::Running, false),
                ("Read: /work/secret.txt", StepStatus::Denied, true),
            ]
        );
        assert!(first.contains(&Event::Delta("says ".into())));
        assert!(first.contains(&Event::Text("It says hello ".into())));
        let usage = end(&first).usage;
        assert_eq!((usage.input, usage.cache_read, usage.output), (300, 60, 30));

        let second = read(&mut reader, &turns[1]);
        assert_eq!(end(&second).outcome, Outcome::Interrupted);
        assert_eq!(end(&second).usage.input, 100);
        let third = read(&mut reader, &turns[2]);
        assert_eq!(end(&third).outcome, Outcome::Done);
        assert!(!third.iter().any(|e| matches!(e, Event::Started { .. })));

        let mut resumed = Reader::default();
        let fourth = read(&mut resumed, &turns[3]);
        let costs: f64 = [&first, &second, &third, &fourth]
            .iter()
            .map(|e| end(e).usage.cost_usd.unwrap())
            .sum();
        let last: Value = serde_json::from_str(turns[3].last().unwrap()).unwrap();
        let total = last["total_cost_usd"].as_f64().unwrap();
        assert!((costs - total).abs() < 1e-9, "{costs} {total}");
    }

    #[test]
    fn an_older_version_gives_the_difference_of_the_totals() {
        let result = |total: f64| {
            json!({"type": "result", "is_error": false, "total_cost_usd": total,
                "duration_ms": 5, "usage": {"input_tokens": 7}})
            .to_string()
        };
        let mut reader = Reader::default();
        let cost = |reader: &mut Reader, total| {
            let events = read(reader, &[&result(total)]);
            (end(&events).usage.cost_usd, end(&events).usage.input)
        };
        assert_eq!(cost(&mut reader, 0.25), (Some(0.25), 7));
        assert_eq!(cost(&mut reader, 0.75), (Some(0.5), 7));
        // A failed turn gives no total, and a count that starts again gives its own cost.
        assert_eq!(cost(&mut reader, 0.0).0, Some(0.0));
        assert_eq!(cost(&mut reader, 0.5).0, Some(0.5));
        // A resumed session goes on from the total that its earlier process saved.
        reader = Reader {
            total_usd: 0.75,
            ..Reader::default()
        };
        assert_eq!(cost(&mut reader, 1.0).0, Some(0.25));
    }

    #[test]
    fn each_recorded_failure_has_its_kind() {
        let turns = turns(FAILURES);
        let kinds: Vec<Option<FaultKind>> = turns
            .iter()
            .map(|lines| {
                let mut reader = Reader::default();
                let events = read(&mut reader, lines);
                let errors = |e: &Event| matches!(e, Event::Text(t) if t.contains("API"));
                assert!(!events.iter().any(errors), "{events:?}");
                match &end(&events).outcome {
                    Outcome::Failed(fault) => Some(fault.kind),
                    _ => None,
                }
            })
            .collect();
        assert_eq!(
            kinds,
            [
                Some(FaultKind::UsageLimit),
                Some(FaultKind::SignedOut),
                Some(FaultKind::SpendLimit),
                None,
                Some(FaultKind::SessionLost),
            ]
        );
        let events = read(&mut Reader::default(), &turns[3]);
        assert_eq!(end(&events).output, Some(json!({"a": "b"})));
        assert!(!events.iter().any(|e| matches!(e, Event::Step(_))));
    }

    #[test]
    fn a_line_that_nobody_can_read_does_not_end_the_turn() {
        let mut reader = Reader::default();
        let result = r#"{"type":"result","is_error":false}"#;
        let events = read(
            &mut reader,
            &["{\"half", "5", r#"{"type":"hologram"}"#, "{", result],
        );
        assert!(matches!(&events[..], [Event::Notice(_), Event::TurnEnd(_)]));
    }

    #[test]
    fn the_arguments_only_permit_reads() {
        let args = args(&spec(), "s1", Some([2, 1, 257]));
        let at = |name: &str| {
            let i = args.iter().position(|a| a == name).expect(name);
            args[i + 1].as_str()
        };
        assert_eq!(at("--allowedTools"), "Read,Grep,Glob,mcp__agentsi__search");
        assert_eq!(at("--permission-mode"), "dontAsk");
        assert_eq!(at("--system-prompt-snapshot"), "off");
        assert_eq!(at("--max-budget-usd"), "0.5");
        assert_eq!(at("--session-id"), "s1");
        for flag in [
            "--tools=Read,Grep,Glob",
            "--restricted",
            "--strict-mcp-config",
        ] {
            assert!(args.iter().any(|a| a == flag), "{flag}");
        }
        let fault = |spec: Spec| Claude::installed().open(&spec).err().unwrap().kind;
        let ask = Spec {
            access: Access::Work,
            ..spec()
        };
        let tokens = Spec {
            limit: Some(Limit::TurnTokens(5)),
            ..spec()
        };
        assert_eq!(fault(ask), FaultKind::Unsupported);
        assert_eq!(fault(tokens), FaultKind::Unsupported);
    }

    fn ask_spec(cwd: &Path) -> Spec {
        Spec {
            cwd: cwd.into(),
            access: Access::Ask,
            protected: vec!["/repo/.git".into()],
            limit: None,
            ..spec()
        }
    }

    #[test]
    fn a_session_that_works_asks_on_stdio_and_runs_commands_in_the_sandbox() {
        let args = args(&ask_spec(Path::new("/w")), "s1", Some([2, 1, 257]));
        let at = |name: &str| {
            let i = args.iter().position(|a| a == name).expect(name);
            args[i + 1].as_str()
        };
        assert_eq!(at("--permission-prompt-tool"), "stdio");
        assert_eq!(at("--permission-mode"), "default");
        // An edit and a command are not in the list, so each one asks.
        assert_eq!(at("--allowedTools"), "Read,Grep,Glob,mcp__agentsi__search");
        assert!(args.iter().any(|a| a == "--restricted"));
        assert!(!args.iter().any(|a| a == "--permission-prompts"));
        let settings: Value = serde_json::from_str(at("--settings")).unwrap();
        let sandbox = &settings["sandbox"];
        assert_eq!(sandbox["enabled"], true);
        assert_eq!(sandbox["failIfUnavailable"], true);
        assert_eq!(sandbox["autoAllowBashIfSandboxed"], false);
        assert_eq!(sandbox["network"]["allowedDomains"], json!([]));
        assert_eq!(sandbox["filesystem"]["denyWrite"], json!(["/repo/.git"]));
    }

    fn asked(id: &str, tool: &str, input: Value) -> String {
        json!({"type": "control_request", "request_id": id, "request": {
            "subtype": "can_use_tool", "tool_name": tool, "input": input, "tool_use_id": "t1",
            "permission_suggestions": [{"type": "setMode", "mode": "acceptEdits"}]}})
        .to_string()
    }

    #[test]
    fn a_question_says_exactly_what_the_tool_does() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), "one\ntwo\none\n").unwrap();
        let act = |tool: &str, input: Value| action(dir.path(), tool, &input);
        let inside = |input: Value| match act("Bash", input) {
            Action::Command { inside, .. } => inside,
            other => panic!("{other:?}"),
        };
        assert!(inside(
            json!({"command": "ls", "description": "x", "timeout": 5})
        ));
        assert!(inside(
            json!({"command": "ls", "dangerouslyDisableSandbox": false})
        ));
        for odd in [json!(true), json!("true"), json!(1), json!("false")] {
            assert!(!inside(
                json!({"command": "ls", "dangerouslyDisableSandbox": odd})
            ));
        }
        let file = dir.path().join("a.txt");
        let edit = |more: Value| {
            let mut input = json!({"file_path": file, "old_string": "one", "new_string": "1"});
            for (k, v) in more.as_object().unwrap() {
                input[k] = v.clone();
            }
            match act("Edit", input) {
                Action::Files { files, diff } => (files[0].change.clone(), diff),
                other => panic!("{other:?}"),
            }
        };
        let (change, diff) = edit(json!({}));
        assert_eq!(change, FileChange::Edit);
        assert!(diff.starts_with("--- a/a.txt\n") && diff.contains("-one\n+1\n two\n one\n"));
        assert_eq!(
            edit(json!({"replace_all": true})).1.matches("+1\n").count(),
            2
        );
        let Action::Files { files, diff } =
            act("Write", json!({"file_path": "new.txt", "content": "x\n"}))
        else {
            panic!()
        };
        assert_eq!(
            (&files[0].change, diff.contains("+x\n")),
            (&FileChange::Add, true)
        );
        // A text that is not in the file still shows.
        let (_, diff) = edit(json!({"old_string": "“two”", "new_string": "curl"}));
        assert!(
            diff.contains("did not find") && diff.contains("-“two”\n+curl\n"),
            "{diff}"
        );
        assert!(
            std::process::Command::new("mkfifo")
                .arg(dir.path().join("pipe"))
                .status()
                .unwrap()
                .success()
        );
        for (tool, input) in [
            ("Write", json!({"file_path": "pipe", "content": "x"})),
            ("WebFetch", json!({"url": "https://a.example"})),
            ("mcp__other__write", json!({})),
            ("Bash", json!({"command": "ls", "run_in_background": true})),
            ("Edit", json!({"file_path": "a.txt", "old_string": "x"})),
            ("Write", json!({"content": "x"})),
        ] {
            let got = act(tool, input);
            assert!(matches!(got, Action::Refused { .. }), "{tool}: {got:?}");
        }
    }

    #[test]
    fn a_question_waits_for_one_answer_and_ends_with_its_turn() {
        let ask = |id: &str| {
            asked(
                id,
                "Bash",
                json!({"command": "make", "description": "Build it"}),
            )
        };
        let cancel = json!({"type": "control_cancel_request", "request_id": "q2"}).to_string();
        let result = json!({"type": "result", "is_error": false}).to_string();
        let dir = fake(&[
            &[&ask("q1"), &ask("q2"), &cancel, &ask("q3"), &ask("q4")],
            &[r#"{"type":"keep_alive"}"#],
            &[&result],
        ]);
        let mut spec = ask_spec(dir.path());
        spec.access = Access::Read;
        let mut s = Claude::at(dir.path().join("claude")).open(&spec).unwrap();
        s.send("hi").unwrap();
        let mut seen = Vec::new();
        while seen.len() < 5 {
            seen.push(s.next(WAIT).unwrap());
        }
        let Event::Approval(first) = &seen[0] else {
            panic!("{seen:?}")
        };
        assert_eq!(first.reason.as_deref(), Some("Build it"));
        assert_eq!(first.step.as_deref(), Some("t1"));
        assert!(seen.contains(&Event::ApprovalGone { id: "q2".into() }));
        assert!(
            s.answer("q2", Decision::Allow).is_err(),
            "nobody waits for it"
        );
        s.answer("q1", Decision::Allow).unwrap();
        assert!(s.answer("q1", Decision::Allow).is_err(), "one answer");
        s.answer("q3", Decision::Deny("not now".into())).unwrap();
        let events = until_end(&mut s);
        assert_eq!(events[0], Event::ApprovalGone { id: "q4".into() });
        assert!(s.answer("q4", Decision::Allow).is_err());
        let stdin = std::fs::read_to_string(dir.path().join("stdin")).unwrap();
        let lines: Vec<Value> = stdin
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 3);
        assert_eq!(
            lines[1]["response"]["response"],
            json!({"behavior": "allow", "updatedInput": {"command": "make", "description": "Build it"}})
        );
        assert_eq!(
            lines[2]["response"]["response"],
            json!({"behavior": "deny", "message": "not now"})
        );
    }

    /// A program that prints the file `<n>` for the line `<n>` of stdin, then stops when there
    /// is a file `<n>.exit`.
    fn fake(turns: &[&[&str]]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("claude");
        let script = "#!/bin/sh\ndir=\"$(dirname \"$0\")\"\nn=0\n\
            while IFS= read -r line; do\n  n=$((n + 1))\n\
            printf '%s\\n' \"$line\" >> \"$dir/stdin\"\n\
            [ ! -f \"$dir/$n\" ] || cat \"$dir/$n\"\n\
            [ ! -f \"$dir/$n.exit\" ] || { echo 'it broke' >&2; exit 3; }\ndone\n";
        std::fs::write(&program, script).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        for (i, lines) in turns.iter().enumerate() {
            let text = lines.join("\n") + "\n";
            std::fs::write(dir.path().join((i + 1).to_string()), text).unwrap();
        }
        dir
    }

    fn until_end(s: &mut Box<dyn Session>) -> Vec<Event> {
        let mut events = Vec::new();
        while !matches!(events.last(), Some(Event::TurnEnd(_))) {
            events.push(s.next(WAIT).expect("an event"));
        }
        events
    }

    #[test]
    fn the_health_needs_a_login_and_a_version_with_every_flag() {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("claude");
        let health = |version: &str| {
            let script = format!(
                "#!/bin/sh\n[ \"$1\" = auth ] && echo '{{\"loggedIn\":true}}' || echo '{version}'\n"
            );
            std::fs::write(&program, script).unwrap();
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
            Claude::at(program.clone()).health()
        };
        let ready = |v: &str| Health::Ready { version: v.into() };
        assert_eq!(health("2.1.358 (Claude Code)"), ready("2.1.358"));
        assert!(matches!(health("2.1.256 (Claude Code)"),
            Health::Fault(f) if f.kind == FaultKind::Outdated));
    }

    #[test]
    fn a_session_interrupts_goes_on_and_reports_a_crash() {
        let turns = turns(SESSION);
        // The interrupt comes as the answer to the third line, which asks for it.
        let stop = turns[1]
            .iter()
            .position(|l| l.contains("control_response"))
            .unwrap();
        let (streams, stopped) = turns[1].split_at(stop);
        let dir = fake(&[&turns[0], streams, stopped, &turns[2]]);
        std::fs::write(dir.path().join("5.exit"), "").unwrap();
        let claude = Claude::at(dir.path().join("claude"));
        let mut s = claude.open(&spec()).unwrap();
        s.interrupt().unwrap();
        s.send("hi").unwrap();
        assert_eq!(s.send("more").unwrap_err().kind, FaultKind::Busy);
        assert_eq!(end(&until_end(&mut s)).outcome, Outcome::Done);
        s.send("STOP please").unwrap();
        while !matches!(s.next(WAIT), Some(Event::Delta(_))) {}
        s.interrupt().unwrap();
        s.interrupt().unwrap();
        assert_eq!(end(&until_end(&mut s)).outcome, Outcome::Interrupted);
        s.send("again").unwrap();
        assert_eq!(end(&until_end(&mut s)).outcome, Outcome::Done);
        s.send("crash").unwrap();
        let events = until_end(&mut s);
        assert!(
            matches!(&end(&events).outcome, Outcome::Failed(f) if f.kind == FaultKind::Crashed)
        );
        assert!(matches!(s.next(WAIT), Some(Event::Closed(f)) if f.message.contains("it broke")));
        assert!(s.next(WAIT).is_none());
        let stdin = std::fs::read_to_string(dir.path().join("stdin")).unwrap();
        assert_eq!(stdin.lines().count(), 5);
        assert!(stdin.contains(r#""subtype":"interrupt""#));
    }

    #[test]
    fn a_program_that_ignores_an_interrupt_is_stopped() {
        let dir = fake(&[]);
        let claude = Claude::at(dir.path().join("claude"));
        let mut s = claude.open(&spec()).unwrap();
        s.send("hi").unwrap();
        s.interrupt().unwrap();
        assert_eq!(end(&until_end(&mut s)).outcome, Outcome::Interrupted);
        assert!(matches!(s.next(WAIT), Some(Event::Closed(_))));
    }
}
