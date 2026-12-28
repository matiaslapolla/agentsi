//! One question to Codex, and one session that writes the code of a story. Both are a thread that
//! Codex does not keep.

use super::Codex;
use super::session::CodexSession;
use crate::provider::{
    Access, Answer, CODEX_TURN_TOKENS, CODEX_WORK_TOKENS, Event, Fault, FaultKind, Limit, Outcome,
    ProviderId, Session, Spec, Step, StepKind, StepStatus, TurnEnd, Watch,
};
use crate::story::claude::{Call, SessionCall, SessionResult};
use agentsi_proto::meeting_api::MeetingUsage;
use serde_json::{Map, Value, json};
use std::time::{Duration, Instant};

/// How long a cancel can take to reach a question that runs.
const POLL: Duration = Duration::from_millis(200);

/// Codex stops within this time after its limit in tokens, or AgentSI stops it.
const GRACE: Duration = Duration::from_secs(10);

fn named(text: &str) -> Option<String> {
    Some(text.to_string()).filter(|t| !t.is_empty())
}

/// The whole answer of one turn.
struct Done {
    end: TurnEnd,
    /// The last message.
    text: String,
    model: String,
}

pub fn call(codex: &Codex, call: &Call, watch: &Watch) -> Result<Answer, Fault> {
    // Codex always has its own tools. A call without tools gets an empty folder to read.
    let empty = if call.tools.is_empty() {
        let dir = tempfile::tempdir()
            .map_err(|e| Fault::new(FaultKind::Failed, format!("no temporary folder: {e}")))?;
        Some(dir)
    } else {
        None
    };
    let cwd = empty
        .as_ref()
        .map_or_else(|| call.cwd.clone().into(), |d| d.path().to_path_buf());
    let mut session = codex.start(&Spec {
        cwd,
        model: named(&call.model),
        effort: call.effort.clone(),
        instructions: call.system.clone(),
        resume: None,
        new_id: None,
        keep: false,
        access: Access::Read,
        protected: Vec::new(),
        hidden: Default::default(),
        // The code graph of Claude runs outside the sandbox and knows the other projects.
        mcp: None,
        schema: call.schema.as_ref().map(strict),
        limit: Some(Limit::TurnTokens(
            call.turn_tokens.unwrap_or(CODEX_TURN_TOKENS),
        )),
    })?;
    let stop = || {
        watch
            .cancel
            .is_set()
            .then(|| Fault::new(FaultKind::Failed, "the meeting was canceled"))
    };
    let done = run(&mut session, &call.prompt, call.timeout, &stop, &|event| {
        if let (Some(on_line), Some(line)) = (watch.on_line, line(event)) {
            on_line(&line);
        }
    })?;
    let output = match &call.schema {
        Some(_) => done.end.output.clone().map(without_nulls),
        None => named(done.text.trim()).map(Value::String),
    };
    let output = output.ok_or_else(|| {
        Fault::new(
            FaultKind::Failed,
            "Codex gave no answer in the form that AgentSI asked for.",
        )
    })?;
    Ok(Answer {
        output,
        usage: usage(&done),
    })
}

pub fn work(
    codex: &Codex,
    job: &SessionCall,
    timeout: Duration,
    on_start: &dyn Fn(Option<u32>),
) -> Result<SessionResult, Fault> {
    let mut session = codex.start(&Spec {
        cwd: job.cwd.clone().into(),
        model: named(&job.model),
        effort: job.effort.clone(),
        instructions: job.system.clone(),
        resume: None,
        new_id: None,
        keep: false,
        access: Access::Work,
        protected: job.deny_write.iter().map(Into::into).collect(),
        hidden: Default::default(),
        mcp: None,
        schema: None,
        limit: Some(Limit::TurnTokens(
            job.turn_tokens.unwrap_or(CODEX_WORK_TOKENS),
        )),
    })?;
    // A cancel of the story kills this process, and the turn then ends as a crash.
    on_start(Some(session.pid()));
    let done = run(&mut session, &job.prompt, timeout, &|| None, &|_| {});
    on_start(None);
    let done = done?;
    let usage = usage(&done);
    Ok(SessionResult {
        text: done.text,
        cost_usd: usage.cost_usd,
        duration_ms: usage.duration_ms,
        budget_stop: false,
    })
}

/// Sends one message and reads the turn to its end.
fn run(
    session: &mut CodexSession,
    prompt: &str,
    timeout: Duration,
    stop: &dyn Fn() -> Option<Fault>,
    see: &dyn Fn(&Event),
) -> Result<Done, Fault> {
    let deadline = Instant::now() + timeout;
    let (mut text, mut name) = (String::new(), String::new());
    session.send(prompt)?;
    loop {
        if let Some(fault) = stop() {
            return Err(fault);
        }
        if Instant::now() >= deadline + GRACE {
            return Err(late(timeout));
        }
        if Instant::now() >= deadline {
            session.interrupt()?;
        }
        let Some(event) = session.next(POLL) else {
            continue;
        };
        see(&event);
        match event {
            Event::Started { model, .. } => name = model,
            Event::Text(t) => text = t,
            Event::TurnEnd(end) => {
                return match &end.outcome {
                    Outcome::Done => Ok(Done {
                        end,
                        text,
                        model: name,
                    }),
                    Outcome::Failed(fault) => Err(fault.clone()),
                    Outcome::Interrupted => Err(late(timeout)),
                };
            }
            Event::Closed(fault) => return Err(fault),
            _ => {}
        }
    }
}

fn late(timeout: Duration) -> Fault {
    Fault::new(
        FaultKind::Failed,
        format!("Codex timed out after {}s", timeout.as_secs()),
    )
}

/// Codex gives no cost, so `cost_usd` is 0 and `provider` says why.
fn usage(done: &Done) -> MeetingUsage {
    let u = done.end.usage;
    MeetingUsage {
        role: String::new(),
        model: done.model.clone(),
        input_tokens: u.input,
        output_tokens: u.output,
        cache_read: u.cache_read,
        cache_write: u.cache_write,
        cost_usd: 0.0,
        duration_ms: u.ms,
        provider: ProviderId::Codex,
    }
}

/// An event in the form of a stream-json line, which the meeting screen reads.
fn line(event: &Event) -> Option<String> {
    let block = match event {
        Event::Text(text) => match serde_json::from_str::<Value>(text) {
            Ok(v @ Value::Object(_)) => {
                json!({"type": "tool_use", "name": "StructuredOutput", "input": v})
            }
            _ => json!({"type": "text", "text": text}),
        },
        Event::Step(Step {
            kind,
            title,
            status: StepStatus::Running,
            ..
        }) => {
            let (name, key) = match kind {
                StepKind::Read => ("Read", "file_path"),
                StepKind::Search => ("Grep", "pattern"),
                _ => ("Command", "path"),
            };
            let target = title.split_once(": ").map_or(title.as_str(), |(_, t)| t);
            json!({"type": "tool_use", "name": name, "input": {key: target}})
        }
        _ => return None,
    };
    Some(json!({"type": "assistant", "message": {"content": [block]}}).to_string())
}

/// The schema as OpenAI takes it: each object names all its properties as required and permits
/// no other. A property that was optional can be null.
fn strict(schema: &Value) -> Value {
    let Value::Object(map) = schema else {
        return schema.clone();
    };
    let mut out = Map::new();
    let required: Vec<&str> = map
        .get("required")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    for (key, value) in map {
        let value = match (key.as_str(), value) {
            ("properties", Value::Object(all)) => all
                .iter()
                .map(|(name, v)| {
                    let v = strict(v);
                    let v = if required.contains(&name.as_str()) {
                        v
                    } else {
                        or_null(v)
                    };
                    (name.clone(), v)
                })
                .collect::<Map<_, _>>()
                .into(),
            ("items", v) => strict(v),
            (_, v) => v.clone(),
        };
        out.insert(key.clone(), value);
    }
    if let Some(all) = map.get("properties").and_then(Value::as_object) {
        out.insert("required".into(), all.keys().cloned().collect());
        out.insert("additionalProperties".into(), false.into());
    }
    if let (Some(Value::Array(values)), None) = (map.get("enum"), map.get("type")) {
        let nulls = values.iter().any(Value::is_null);
        let kind = if nulls {
            json!(["string", "null"])
        } else {
            json!("string")
        };
        out.insert("type".into(), kind);
    }
    out.into()
}

fn or_null(mut schema: Value) -> Value {
    if let Some(kind) = schema.get("type").and_then(Value::as_str) {
        schema["type"] = json!([kind, "null"]);
        if let Some(values) = schema.get_mut("enum").and_then(Value::as_array_mut) {
            values.push(Value::Null);
        }
    }
    schema
}

/// The answer without the nulls of its optional parts, as Claude gives it.
fn without_nulls(value: Value) -> Value {
    match value {
        Value::Object(map) => map
            .into_iter()
            .filter(|(_, v)| !v.is_null())
            .map(|(k, v)| (k, without_nulls(v)))
            .collect::<Map<_, _>>()
            .into(),
        Value::Array(items) => items.into_iter().map(without_nulls).collect(),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_schema_gets_the_strict_form_that_openai_takes() {
        let schema = json!({"type": "object", "properties": {
            "text": {"type": "string"},
            "action": {"type": "string"},
            "objective": {"enum": ["o1", null]},
            "list": {"type": "array", "items": {"type": "object",
                "properties": {"a": {"type": "integer"}}}},
        }, "required": ["text", "objective", "list"]});
        assert_eq!(
            strict(&schema),
            json!({"type": "object", "properties": {
                "text": {"type": "string"},
                "action": {"type": ["string", "null"]},
                "objective": {"enum": ["o1", null], "type": ["string", "null"]},
                "list": {"type": "array", "items": {"type": "object",
                    "properties": {"a": {"type": ["integer", "null"]}},
                    "required": ["a"], "additionalProperties": false}},
            }, "required": ["text", "action", "objective", "list"],
               "additionalProperties": false})
        );
        assert_eq!(
            without_nulls(json!({"text": "x", "action": null, "list": [{"a": null}]})),
            json!({"text": "x", "list": [{}]})
        );
    }

    #[test]
    fn an_answer_and_a_step_have_the_lines_that_the_meeting_screen_reads() {
        let lines = |e: &Event| -> Value { serde_json::from_str(&line(e).unwrap()).unwrap() };
        let text = lines(&Event::Text("Hi".into()));
        assert_eq!(text["message"]["content"][0]["text"], "Hi");
        let answer = lines(&Event::Text("{\"answer\":\"Yes\"}".into()));
        let block = &answer["message"]["content"][0];
        assert_eq!(block["name"], "StructuredOutput");
        assert_eq!(block["input"]["answer"], "Yes");
        let step = |status| {
            Event::Step(Step {
                id: "1".into(),
                kind: StepKind::Read,
                title: "Read: docs/a.md".into(),
                status,
                ms: None,
                output: None,
                files: Vec::new(),
            })
        };
        let read = lines(&step(StepStatus::Running));
        assert_eq!(
            read["message"]["content"][0]["input"]["file_path"],
            "docs/a.md"
        );
        assert_eq!(line(&step(StepStatus::Done)), None);
    }
}
