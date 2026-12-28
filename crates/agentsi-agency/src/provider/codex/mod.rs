//! Codex through `codex app-server`, JSON lines over stdio. OpenAI calls this interface
//! experimental, so AgentSI checks at each start that its safety settings are on, and reads
//! only the fields in `wire`.

mod config;
mod inside;
mod once;
mod rpc;
mod session;
#[cfg(test)]
mod tests;
mod wire;

use super::leftovers::{self, Leftovers};
use super::{
    Access, Answer, Fault, FaultKind, Health, Limit, Model, Provider, ProviderId, Session, Spec,
    Watch, dotted, version,
};
use crate::story::claude::{Call, SessionCall, SessionResult};
use agentsi_proto::path;
use config::{Facts, PROFILE, approval_policy, thread_params};
use rpc::Rpc;
use serde_json::json;
use session::CodexSession;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The oldest version that AgentSI was tested with.
const OLDEST: (u32, u32, u32) = (0, 180, 0);

/// The longest prompt of a resumed session, in bytes. Codex cuts the middle of a longer one.
const RESUMED_PROMPT_MAX: usize = 38_000;

/// The owner's installed `codex`. AgentSI never reads its login; it asks the program.
#[derive(Default)]
pub struct Codex {
    program: Option<PathBuf>,
    env: Vec<(String, String)>,
}

struct Connected {
    rpc: Rpc,
    version: String,
    codex_home: String,
}

impl Codex {
    /// The program `AGENTSI_CODEX_BIN`, else the one on the `PATH`.
    pub fn installed() -> Codex {
        Codex::default()
    }

    /// Another program that speaks the same protocol, with more variables for it.
    pub fn at(program: PathBuf, env: Vec<(String, String)>) -> Codex {
        Codex {
            program: Some(program),
            env,
        }
    }

    fn connect(&self, cwd: &Path) -> Result<Connected, Fault> {
        let program = match &self.program {
            Some(p) => p.clone(),
            None => path::codex().map_err(|_| missing())?,
        };
        let mut rpc = Rpc::start(&program, cwd, &self.env)?;
        let hello: wire::Initialized = rpc.call(
            "initialize",
            json!({
                "clientInfo": {"name": "agentsi", "title": "AgentSI",
                    "version": env!("CARGO_PKG_VERSION")},
                // The permission profile of a thread is an experimental field.
                "capabilities": {"experimentalApi": true},
            }),
        )?;
        rpc.notify("initialized")?;
        let user_agent = hello.user_agent.split_once('/');
        let version = user_agent.and_then(|(_, v)| version(v)).ok_or_else(|| {
            Fault::new(
                FaultKind::Protocol,
                "AgentSI cannot read the version of Codex.",
            )
        })?;
        if version < OLDEST {
            return Err(Fault::new(
                FaultKind::Outdated,
                format!(
                    "Codex {} is too old. AgentSI needs {} or later.",
                    dotted(version),
                    dotted(OLDEST)
                ),
            ));
        }
        Ok(Connected {
            rpc,
            version: dotted(version),
            codex_home: hello.codex_home,
        })
    }

    /// Connects, and fails when no account is signed in.
    fn sign_in(&self, cwd: &Path) -> Result<Connected, Fault> {
        let mut codex = self.connect(cwd)?;
        let account: wire::AccountRead = codex.rpc.call("account/read", json!({}))?;
        if account.account.is_none() && account.requires_openai_auth {
            return Err(session::signed_out());
        }
        Ok(codex)
    }
}

impl Provider for Codex {
    fn label(&self) -> &'static str {
        ProviderId::Codex.label()
    }

    fn health(&self) -> Health {
        match self.sign_in(Path::new("/")) {
            Ok(codex) => Health::Ready {
                version: codex.version,
            },
            Err(fault) => Health::Fault(fault),
        }
    }

    fn models(&self) -> Result<Vec<Model>, Fault> {
        let mut rpc = self.connect(Path::new("/"))?.rpc;
        let mut models = Vec::new();
        let mut cursor = None;
        loop {
            let page: wire::ModelList = rpc.call("model/list", json!({"cursor": cursor}))?;
            models.extend(page.data.into_iter().filter(|m| !m.hidden).map(|m| {
                Model {
                    id: m.model,
                    name: m.display_name,
                    description: m.description,
                    efforts: m
                        .supported_reasoning_efforts
                        .into_iter()
                        .map(|e| e.reasoning_effort)
                        .collect(),
                    default: m.is_default,
                }
            }));
            cursor = page.next_cursor;
            if cursor.is_none() {
                return Ok(models);
            }
        }
    }

    fn open(&self, spec: &Spec) -> Result<Box<dyn Session>, Fault> {
        Ok(Box::new(self.start(spec)?))
    }

    fn installed(&self) -> Result<(), Fault> {
        match &self.program {
            Some(_) => Ok(()),
            None => path::codex().map(drop).map_err(|_| missing()),
        }
    }

    fn call(&self, call: &Call, watch: &Watch) -> Result<Answer, Fault> {
        once::call(self, call, watch)
    }

    fn work(
        &self,
        job: &SessionCall,
        timeout: Duration,
        on_start: &dyn Fn(Option<u32>),
    ) -> Result<SessionResult, Fault> {
        once::work(self, job, timeout, on_start)
    }
}

fn missing() -> Fault {
    Fault::new(FaultKind::Missing, "Codex is not installed.")
}

impl Codex {
    /// Starts or resumes a thread, and checks its safety settings.
    fn start(&self, spec: &Spec) -> Result<CodexSession, Fault> {
        let limit = match spec.limit {
            None => None,
            Some(Limit::TurnTokens(n)) => Some(n),
            Some(Limit::Usd(_)) => {
                return Err(Fault::new(
                    FaultKind::Unsupported,
                    "Codex has no limit in dollars. Set a limit in tokens.",
                ));
            }
        };
        if spec.resume.is_some() && spec.instructions.len() > RESUMED_PROMPT_MAX {
            return Err(Fault::new(
                FaultKind::Unsupported,
                "The prompt of this agent is too long to continue its conversation with Codex.",
            ));
        }
        let cwd = std::fs::canonicalize(&spec.cwd)
            .ok()
            .filter(|d| d.is_dir())
            .ok_or_else(|| Fault::new(FaultKind::Failed, "The project folder is not there."))?;
        let leftovers =
            (spec.access != Access::Read).then(|| Leftovers::watch(&[&cwd], &leftovers::CODEX));
        let mut codex = self.sign_in(&cwd)?;
        let rpc = &mut codex.rpc;
        let facts = facts(rpc, spec, &cwd, codex.codex_home)?;
        let mut params = thread_params(spec, &cwd, &facts);
        let method = match &spec.resume {
            None => "thread/start",
            Some(id) => {
                params.insert("threadId".into(), id.clone().into());
                params.insert("excludeTurns".into(), true.into());
                "thread/resume"
            }
        };
        let opened: wire::ThreadOpened = rpc.call(method, params.into()).map_err(|fault| {
            if spec.resume.is_some() && fault.message.contains("no rollout found") {
                Fault::new(
                    FaultKind::SessionLost,
                    "Codex does not have this conversation any more.",
                )
            } else {
                fault
            }
        })?;
        check_thread(spec, &opened)?;
        check_mcp(rpc, spec, &opened.thread.id)?;
        Ok(CodexSession::new(codex.rpc, spec, limit, opened, leftovers))
    }
}

fn facts(rpc: &mut Rpc, spec: &Spec, cwd: &Path, codex_home: String) -> Result<Facts, Fault> {
    let read: wire::ConfigRead = rpc.call("config/read", json!({"cwd": cwd}))?;
    if read
        .config
        .permissions
        .is_some_and(|p| p.contains_key(PROFILE))
    {
        return Err(unsafe_settings(
            "the Codex settings already define its name",
        ));
    }
    let servers = read.config.mcp_servers.unwrap_or_default();
    // Codex merges both definitions, and refuses one with an address and a command.
    if let Some(mcp) = &spec.mcp
        && servers.get(&mcp.name).is_some_and(|s| !s["url"].is_null())
    {
        return Err(Fault::new(
            FaultKind::Unsupported,
            format!(
                "The Codex settings already have a web server with the name {}.",
                mcp.name
            ),
        ));
    }
    let process: wire::Diagnostics = rpc.call("server/diagnostics", json!({}))?;
    let runtime = runtime(process.process.id);
    let denied = denied(Path::new(&codex_home), runtime.as_deref());
    if denied.is_empty() {
        return Err(unsafe_settings("the Codex folder cannot be read"));
    }
    Ok(Facts {
        denied,
        runtime,
        mcp_servers: servers.into_keys().collect(),
    })
}

/// The Codex home. The installer of OpenAI puts the program inside it, and a denied folder
/// hides a program in it. Then the list has everything next to the program.
fn denied(home: &Path, runtime: Option<&Path>) -> Vec<PathBuf> {
    let real = std::fs::canonicalize(home).unwrap_or_else(|_| home.into());
    let Some(inside) = runtime.and_then(|r| r.strip_prefix(&real).ok()) else {
        return vec![home.into()];
    };
    let program = inside.components().next().map(|c| c.as_os_str().to_owned());
    std::fs::read_dir(&real)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| Some(e.file_name()) != program)
        .filter(|e| {
            // SQLite removes these files while Codex runs.
            let name = e.file_name().to_string_lossy().into_owned();
            !name.ends_with("-wal") && !name.ends_with("-shm") && name != "tmp"
        })
        .map(|e| e.path())
        .collect()
}

/// On Linux, the sandbox starts the Codex program again inside itself, so the profile must let
/// it read that program. An npm package also holds the `rg` that Codex puts on the `PATH`.
fn runtime(pid: u32) -> Option<PathBuf> {
    let exe = std::fs::read_link(format!("/proc/{pid}/exe")).ok()?;
    let package = exe.parent().and_then(Path::parent);
    match package {
        Some(dir) if dir.join("codex-package.json").is_file() => Some(dir.to_path_buf()),
        _ => Some(exe),
    }
}

fn unsafe_settings(why: &str) -> Fault {
    Fault::new(
        FaultKind::Unsafe,
        format!("AgentSI did not start Codex, because it cannot limit what Codex reads: {why}."),
    )
}

/// The thread must have the settings that AgentSI asked for. A managed configuration or a new
/// version of Codex can change them.
fn check_thread(spec: &Spec, opened: &wire::ThreadOpened) -> Result<(), Fault> {
    let profile = opened.active_permission_profile.as_ref();
    if profile.is_none_or(|p| p.id != PROFILE) {
        return Err(unsafe_settings("the permission profile is not active"));
    }
    if opened.approval_policy != approval_policy(spec.access) || opened.approvals_reviewer != "user"
    {
        return Err(unsafe_settings("the approval policy is another one"));
    }
    let sandbox = &opened.sandbox;
    if sandbox["type"] == "dangerFullAccess" || sandbox["networkAccess"] != false {
        return Err(unsafe_settings("the sandbox is open"));
    }
    Ok(())
}

/// Only the server of the spec may run.
fn check_mcp(rpc: &mut Rpc, spec: &Spec, thread: &str) -> Result<(), Fault> {
    let own = spec.mcp.as_ref().map(|m| m.name.as_str());
    let mut cursor = None;
    loop {
        let page: wire::McpStatusList = rpc.call(
            "mcpServerStatus/list",
            json!({"threadId": thread, "cursor": cursor}),
        )?;
        for server in page.data {
            let disabled = server.runtime_status.as_deref() == Some("disabled");
            if !disabled && own != Some(server.name.as_str()) {
                return Err(Fault::new(
                    FaultKind::Unsafe,
                    format!(
                        "AgentSI did not start Codex, because the MCP server {} stays on.",
                        server.name
                    ),
                ));
            }
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            return Ok(());
        }
    }
}
