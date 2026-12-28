//! `agentsi-core hook <event>`: the bridge from a Claude Code hook to the
//! core of its terminal.
//!
//! A hook must never slow or break a Claude session. So the bridge always
//! exits with 0, in 200 ms or less, and prints nothing on a failure. It
//! writes each error as one line to `<data root>/logs/hook.log`. It never
//! starts a core.
//!
//! Outside the app (`AGENTSI_TERMINAL` unset) the bridge does nothing.

use crate::clock::iso_now;
use agentsi_proto::client::Client;
use agentsi_proto::socket::socket_path;
use agentsi_proto::terminal_api::TERMINAL_ENV;
use agentsi_proto::voice_api::{HookEvent, HookEventParams, HookKind};
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// The whole run of the bridge. The limit of the spec is 200 ms.
const BUDGET: Duration = Duration::from_millis(170);
/// The most that the bridge reads from stdin.
const MAX_PAYLOAD: u64 = 8 << 20;

/// The run ends one time: with its result, or at the time limit. The wait for the core has the same
/// limit, so both can come at once, and only the first one writes a line.
static ENDED: AtomicBool = AtomicBool::new(false);

pub fn run(args: &[&str]) -> ExitCode {
    let terminal = std::env::var(TERMINAL_ENV).unwrap_or_default();
    let event = args.first().and_then(|w| HookKind::parse(w));
    if terminal.is_empty() {
        return ExitCode::SUCCESS;
    }
    let start = Instant::now();
    // Stdin or the socket can block. This thread ends the process when the budget is spent.
    let name = args.first().copied().unwrap_or("").to_string();
    let log_name = name.clone();
    let log_terminal = terminal.clone();
    std::thread::spawn(move || {
        std::thread::sleep(BUDGET);
        if ENDED.swap(true, Ordering::SeqCst) {
            return;
        }
        log(&log_terminal, &log_name, "no answer within the time limit");
        std::process::exit(0);
    });
    let result = match event {
        None => Err("unknown hook event".to_string()),
        Some(event) => forward(&terminal, event, start),
    };
    if ENDED.swap(true, Ordering::SeqCst) {
        // The thread writes its line and ends the process.
        loop {
            std::thread::park();
        }
    }
    if let Err(e) = result {
        log(&terminal, &name, &e);
    }
    ExitCode::SUCCESS
}

fn forward(terminal: &str, event: HookKind, start: Instant) -> Result<(), String> {
    let mut input = Vec::new();
    std::io::stdin()
        .lock()
        .take(MAX_PAYLOAD)
        .read_to_end(&mut input)
        .map_err(|e| format!("cannot read stdin: {e}"))?;
    let (payload, bad) = match serde_json::from_slice::<Value>(&input) {
        Ok(v @ Value::Object(_)) => (v, None),
        Ok(_) => (json!({}), Some("stdin is not a JSON object".to_string())),
        Err(e) => (json!({}), Some(format!("bad JSON on stdin: {e}"))),
    };
    if let Some(bad) = bad {
        // The state still reaches the core.
        log(terminal, &format!("{event:?}"), &bad);
    }
    let session = payload
        .get("session_id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let socket = socket_path()?.path;
    let mut client = Client::connect(&socket).map_err(|e| format!("{}: {e}", socket.display()))?;
    let left = BUDGET
        .saturating_sub(start.elapsed())
        .max(Duration::from_millis(1));
    client
        .set_timeout(Some(left))
        .map_err(|e| format!("cannot set the time limit: {e}"))?;
    let result = client
        .call::<HookEvent>(&HookEventParams {
            terminal: terminal.to_string(),
            session,
            event,
            payload,
        })
        .map_err(|e| e.to_string())?;
    // The only output of the bridge. Claude Code gives it to the model as context.
    if event == HookKind::UserPromptSubmit
        && let Some(context) = result.context
    {
        let out = json!({"hookSpecificOutput": {"hookEventName": "UserPromptSubmit", "additionalContext": context}});
        let mut stdout = std::io::stdout().lock();
        let _ = writeln!(stdout, "{out}");
        let _ = stdout.flush();
    }
    Ok(())
}

/// One line in `<data root>/logs/hook.log`. It never fails.
fn log(terminal: &str, event: &str, message: &str) {
    let Ok(root) = agentsi_store::paths::data_root(None) else {
        return;
    };
    let dir = root.join("logs");
    let _ = std::fs::create_dir_all(&dir);
    let line = format!(
        "{} {event} {terminal} {}\n",
        iso_now(),
        message.replace('\n', " ").trim()
    );
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("hook.log"))
    {
        let _ = file.write_all(line.as_bytes());
    }
}
