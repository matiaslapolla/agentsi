//! JSON lines to and from `codex app-server`: requests, answers and the rest.

use crate::desk::process::{DeskProcess, ProcEvent, Waker, first_line};
use crate::provider::{Fault, FaultKind};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::path::Path;
use std::time::{Duration, Instant};

/// The limit of one request before the first turn.
const CALL_TIMEOUT: Duration = Duration::from_secs(30);

pub enum Incoming {
    Message(Value),
    /// A line that is not a JSON object.
    Malformed,
    Closed(Fault),
}

pub struct Rpc {
    process: DeskProcess,
    last_id: u64,
    /// What came while `call` waited for its answer.
    early: VecDeque<Incoming>,
}

impl Rpc {
    pub fn start(program: &Path, cwd: &Path, env: &[(String, String)]) -> Result<Rpc, Fault> {
        // Without its log, the stderr of a crash starts with the reason.
        let mut env = env.to_vec();
        env.push(("RUST_LOG".into(), "off".into()));
        let args = ["app-server".to_string()];
        let process = DeskProcess::start(&program.to_string_lossy(), &args, cwd, &env)
            .map_err(|e| Fault::new(FaultKind::Failed, format!("Codex does not start: {e}")))?;
        Ok(Rpc {
            process,
            last_id: 0,
            early: VecDeque::new(),
        })
    }

    pub fn waker(&self) -> Waker {
        self.process.waker()
    }

    pub fn pid(&self) -> u32 {
        self.process.pid()
    }

    pub fn kill(&mut self) {
        self.process.kill();
    }

    fn write(&mut self, message: &Value) -> Result<(), Fault> {
        self.process
            .send(&format!("{message}\n"))
            .map_err(|_| Fault::new(FaultKind::Crashed, "Codex stopped."))
    }

    pub fn notify(&mut self, method: &str) -> Result<(), Fault> {
        self.write(&json!({"method": method}))
    }

    /// Sends a request and gives its id. The answer comes through `next`.
    pub fn request(&mut self, method: &str, params: Value) -> Result<u64, Fault> {
        self.last_id += 1;
        self.write(&json!({"id": self.last_id, "method": method, "params": params}))?;
        Ok(self.last_id)
    }

    pub fn reply(&mut self, id: &Value, result: Value) -> Result<(), Fault> {
        self.write(&json!({"id": id, "result": result}))
    }

    /// Refuses a request of the program. Without an answer its turn would wait forever.
    pub fn refuse(&mut self, id: &Value) -> Result<(), Fault> {
        self.write(&json!({"id": id, "error":
            {"code": -32601, "message": "AgentSI does not support this request"}}))
    }

    /// Sends a request and waits for its answer.
    pub fn call<T: DeserializeOwned>(&mut self, method: &str, params: Value) -> Result<T, Fault> {
        let id = self.request(method, params)?;
        let deadline = Instant::now() + CALL_TIMEOUT;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(Fault::new(
                    FaultKind::Failed,
                    format!("Codex did not answer `{method}`."),
                ));
            }
            match self.read(left) {
                Some(Incoming::Message(m)) if m.get("method").is_none() && m["id"] == id => {
                    if let Some(e) = m.get("error") {
                        let text = e["message"].as_str().unwrap_or_default();
                        return Err(failed(text));
                    }
                    return serde_json::from_value(m["result"].clone()).map_err(|e| {
                        Fault::new(
                            FaultKind::Protocol,
                            format!("AgentSI cannot read the answer of Codex to `{method}`: {e}"),
                        )
                    });
                }
                Some(Incoming::Closed(fault)) => return Err(fault),
                Some(other) => self.early.push_back(other),
                None => {}
            }
        }
    }

    pub fn next(&mut self, wait: Duration) -> Option<Incoming> {
        self.early.pop_front().or_else(|| self.read(wait))
    }

    fn read(&mut self, wait: Duration) -> Option<Incoming> {
        Some(match self.process.next(wait)? {
            ProcEvent::Line(line) => match serde_json::from_str::<Value>(&line) {
                Ok(v) if v.is_object() => Incoming::Message(v),
                _ => Incoming::Malformed,
            },
            ProcEvent::Closed { stderr } => {
                let why = first_line(&stderr).map_or(String::new(), |l| format!(" It said: {l}"));
                Incoming::Closed(Fault::new(
                    FaultKind::Crashed,
                    format!("Codex stopped.{why}"),
                ))
            }
        })
    }
}

/// An error of Codex that AgentSI has no words for.
pub fn failed(text: &str) -> Fault {
    let line = first_line(text).unwrap_or_else(|| "no reason given".into());
    Fault::new(FaultKind::Failed, format!("Codex failed: {line}"))
}
