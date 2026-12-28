//! The flow of a meeting and of one question. The rules copy `runMeeting` and
//! `askRole` of `packages/core/src/meeting.ts`.

use super::check::{SourceContext, check, marked_source, source_context};
use super::claude::{Cancel, total_input_tokens};
use super::log::{AgentAnswerLog, build_log_entry, js_number, sha256};
use super::minutes::{
    MinutesMeta, Missing, build_minutes, empty_answer, new_minutes_id, to_role_answer,
};
use super::prompts::{
    Repair, RoleContext, SynthesisContext, compact_snapshot, role_call, synthesis_call,
};
use super::{Error, Result};
use crate::agents::{self, LEAD};
use crate::knowledge::repos::repo_targets;
use crate::knowledge::{code_graph, index_product};
use crate::prompt_inputs::memory_for_prompt;
use crate::provider::{Answer, Fault, FaultKind, Providers, Watch};
use crate::registry::{Product, Registry};
use crate::story::claude::Call;
use crate::{clock, snapshot};
use agentsi_proto::meeting_api::{MeetingProgressParams, MeetingUsage};
use agentsi_proto::roles_api::RoleDef;
use agentsi_store::meeting::{self as write, MinutesHead, UsageWrite};
use agentsi_store::{Store, learning, read};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;

/// Where the events of a meeting go. The calls come from several threads.
pub trait Sink: Sync {
    fn progress(&self, event: MeetingProgressParams);
    /// One stream-json line of one role.
    fn line(&self, role: &str, line: &str);
    /// One agent ended. It comes at once, before the others end.
    fn answered(&self, _answer: &Answered) {}
}

/// What one agent of a meeting said, or why it said nothing.
pub struct Answered<'a> {
    pub agent: &'a str,
    /// The answer, with `valid` in each source, and its usage.
    pub result: std::result::Result<(&'a Value, &'a MeetingUsage), &'a Fault>,
}

/// The conversation of a meeting. There, an agent that cannot run does not stop the others.
#[derive(Debug, Clone)]
pub struct InThread {
    pub thread: String,
    /// The `seq` of the owner message.
    pub turn: i64,
}

/// What a meeting runs on.
pub struct Env<'a> {
    pub store: &'a Store,
    pub root: &'a Path,
    pub registry: &'a Registry,
    pub sink: &'a dyn Sink,
    pub cancel: &'a Cancel,
    /// The programs to run. A test has a fake one.
    pub providers: &'a Providers,
}

pub struct MeetingOptions {
    /// The name of the meeting in its events.
    pub meeting: String,
    pub product: String,
    pub scope: Option<String>,
    pub question: String,
    /// What goes with the question, for the agents only. Empty: nothing.
    pub context: String,
    /// The agents that attend. Empty: the roster.
    pub roles: Vec<String>,
    /// The id of stored minutes: the meeting reads their frozen snapshot and does not index.
    pub frozen: Option<String>,
    pub thread: Option<InThread>,
}

pub struct MeetingOutcome {
    pub minutes: Value,
    /// In the order in which the runs ended.
    pub usage: Vec<MeetingUsage>,
    pub total_cost_usd: f64,
    /// Set: the call for the synthesis failed, so the minutes have the answers only.
    pub summary_error: Option<String>,
}

pub struct AskOutcome {
    pub answer: String,
    pub usage: MeetingUsage,
}

const CANCELED: &str = "The meeting was canceled. Nothing was saved.";

/// `productCwd`: the first repo of the product, else its first folder.
pub(crate) fn product_cwd(product: &Product, scope: Option<&str>) -> Result<PathBuf> {
    // No target has a scope today, so a scope finds no repo.
    let target = repo_targets(product)
        .into_iter()
        .find(|_| scope.is_none())
        .map(|t| t.path);
    target
        .or_else(|| {
            product
                .paths
                .iter()
                .find(|p| Path::new(p).exists())
                .cloned()
        })
        .map(PathBuf::from)
        .ok_or_else(|| Error::Invalid(format!("No existing path for product \"{}\"", product.id)))
}

fn reading<T>(store: &Store, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
    let mut out = None;
    store.read(|c| {
        out = Some(f(c));
        Ok(())
    })?;
    out.expect("the read ran")
}

fn seconds(started: Instant) -> f64 {
    started.elapsed().as_secs_f64()
}

fn usage_of(role: &str, r: &Answer) -> MeetingUsage {
    MeetingUsage {
        role: role.into(),
        ..r.usage.clone()
    }
}

/// One agent with its memory text.
struct Agent {
    def: RoleDef,
    memory: String,
    learns: bool,
}

/// The definition and the memory of one agent.
fn prepare(c: &Connection, product: &str, id: &str) -> Result<Agent> {
    Ok(Agent {
        def: agents::load(c, product, id)?,
        memory: memory_for_prompt(c, product, id)?,
        learns: !learning::is_off(c, product, id)?,
    })
}

/// The agents that can answer, those that cannot with the reason, and the agent that writes the
/// synthesis. Outside a conversation, an agent that cannot answer fails the meeting before any
/// call is paid.
type Team = (Vec<Agent>, Vec<(String, Fault)>, RoleDef);

fn team(env: &Env, product: &str, ids: &[String], lenient: bool) -> Result<Team> {
    let mut agents = Vec::new();
    let mut unable = Vec::new();
    for id in ids {
        let found = reading(env.store, |c| prepare(c, product, id)).and_then(|agent| {
            env.providers.check([&agent.def]).map_err(Error::Failed)?;
            Ok(agent)
        });
        match found {
            Ok(agent) => agents.push(agent),
            Err(e) if lenient => {
                // The kind says that the program is missing, when it is.
                let missing = reading(env.store, |c| Ok(agents::load(c, product, id)?))
                    .ok()
                    .and_then(|def| env.providers.get(def.provider).installed().err());
                unable.push((
                    id.clone(),
                    missing.unwrap_or_else(|| Fault::new(FaultKind::Unsupported, e.to_string())),
                ));
            }
            Err(e) => return Err(e),
        }
    }
    let lead = reading(env.store, |c| Ok(agents::load(c, product, LEAD)?)).and_then(|lead| {
        env.providers.check([&lead]).map_err(Error::Failed)?;
        Ok(lead)
    });
    let lead = match (lead, agents.first()) {
        (Ok(lead), _) => lead,
        // Another agent writes the card when the pm cannot.
        (Err(_), Some(first)) if lenient => first.def.clone(),
        (Err(e), _) => return Err(e),
    };
    Ok((agents, unable, lead))
}

/// Emits the events of one meeting.
struct Emit<'a> {
    meeting: &'a str,
    product: &'a str,
    sink: &'a dyn Sink,
}

impl Emit<'_> {
    fn event(&self, stage: &str, phase: &str) -> MeetingProgressParams {
        MeetingProgressParams {
            meeting: self.meeting.into(),
            product: self.product.into(),
            stage: stage.into(),
            phase: phase.into(),
            ..MeetingProgressParams::default()
        }
    }

    fn send(&self, stage: &str, phase: &str) {
        self.sink.progress(self.event(stage, phase));
    }

    fn warn(&self, text: &str) {
        self.sink.progress(MeetingProgressParams {
            note: Some(text.into()),
            ..self.event("warning", "end")
        });
    }

    fn call_end(
        &self,
        stage: &str,
        role: &str,
        started: Instant,
        result: &std::result::Result<&Answer, &Fault>,
    ) {
        let mut event = MeetingProgressParams {
            role: Some(role.into()),
            seconds: Some(seconds(started)),
            ..self.event(stage, "end")
        };
        match result {
            Ok(r) => {
                event.cost_usd = Some(r.usage.cost_usd);
                event.input_tokens = Some(total_input_tokens(&r.usage));
            }
            Err(e) => event.error = Some(e.message.clone()),
        }
        self.sink.progress(event);
    }

    fn run(&self, env: &Env, role: &str, call: &Call) -> std::result::Result<Answer, Fault> {
        let watch = Watch {
            on_line: Some(&|line| self.sink.line(role, line)),
            cancel: env.cancel,
        };
        env.providers.call(call, &watch)
    }
}

/// The index, the code graph and the snapshot, or the frozen snapshot.
fn context_of(
    env: &Env,
    emit: &Emit,
    product: &Product,
    scope: Option<&str>,
    frozen: Option<&str>,
) -> Result<(String, Vec<String>)> {
    let mut code_graph_projects = Vec::new();
    let snap = match frozen {
        Some(id) => reading(env.store, |c| {
            read::snapshot(c, &product.id, id)?.ok_or_else(|| {
                Error::Agency(crate::Error::NotFound(format!(
                    "Minutes \"{id}\" have no frozen snapshot in {}",
                    product.id
                )))
            })
        })?,
        None => {
            emit.send("index", "start");
            index_product(env.store, product, false)?;
            for path in product.paths.iter().filter(|p| Path::new(p).exists()) {
                let project = code_graph::reindex(Path::new(path), &mut |line| emit.warn(line));
                code_graph_projects.extend(project);
            }
            let snap = reading(env.store, |c| {
                snapshot::snapshot(c, product, scope).map_err(Error::Agency)
            })?;
            emit.send("index", "end");
            snap
        }
    };
    Ok((snap, code_graph_projects))
}

fn usage_json(rows: &[MeetingUsage]) -> String {
    let list: Vec<Value> = rows
        .iter()
        .map(|u| {
            json!({
                "role": u.role,
                "model": u.model,
                "input_tokens": u.input_tokens,
                "output_tokens": u.output_tokens,
                "cache_read": u.cache_read,
                "cache_write": u.cache_write,
                "cost_usd": js_number(u.cost_usd),
                "duration_ms": u.duration_ms,
            })
        })
        .collect();
    Value::Array(list).to_string()
}

/// The check result of minutes in place: `{...result, first_failures, repaired}`.
fn verify(
    env: &Env,
    emit: &Emit,
    m: &mut Value,
    roles: &[String],
    product: &Product,
    brief: Option<&Value>,
) -> Result<()> {
    emit.send("check", "start");
    let result = reading(env.store, |c| Ok(check(c, m, product, Some(roles), brief)))?;
    let first = m["check"]["first_failures"].clone();
    let repaired = m["check"]["repaired"].clone();
    m["check"] = json!({
        "passed": result.passed,
        "failures": result.failures,
        "first_failures": first,
        "repaired": repaired,
    });
    m["status"] = json!(if result.passed { "valid" } else { "invalid" });
    let note = if result.passed {
        "passed".to_string()
    } else {
        format!(
            "{} failures: {}",
            result.failures.len(),
            result.failures.join(" | ")
        )
    };
    env.sink.progress(MeetingProgressParams {
        note: Some(note),
        ..emit.event("check", "end")
    });
    Ok(())
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|list| {
            list.iter()
                .filter_map(Value::as_str)
                .map(String::from)
                .collect()
        })
        .unwrap_or_default()
}

fn meeting_inner(env: &Env, o: &MeetingOptions, emit: &Emit) -> Result<MeetingOutcome> {
    let product = env.registry.product(&o.product)?.clone();
    let owner = env.registry.owner.clone();
    let scope = o.scope.as_deref();
    let archived = reading(env.store, |c| {
        Ok(read::archived(c, &product.id)?
            .iter()
            .any(|r| r.kind == "product"))
    })?;
    if archived {
        return Err(Error::Conflict(format!(
            "Product {0} is archived. Run agentsi restore --product {0} to bring it back.",
            product.id
        )));
    }
    let role_names = if o.roles.is_empty() {
        product.roles.clone()
    } else {
        o.roles.clone()
    };
    let lenient = o.thread.is_some();
    let (agents, unable, pm) = team(env, &product.id, &role_names, lenient)?;
    let mut missing: Vec<Missing> = Vec::new();
    for (id, fault) in &unable {
        env.sink.answered(&Answered {
            agent: id,
            result: Err(fault),
        });
        missing.push(Missing {
            agent: id.clone(),
            reason: fault.message.clone(),
        });
    }
    if agents.is_empty() {
        return Err(Error::Failed(nobody(&missing)));
    }
    let cwd = product_cwd(&product, scope)?;
    let brief = reading(env.store, |c| Ok(read::brief(c, &product.id)?))?;
    let (snap, code_graph_projects) = context_of(env, emit, &product, scope, o.frozen.as_deref())?;

    let usage: Mutex<Vec<MeetingUsage>> = Mutex::new(Vec::new());
    let asked = if o.context.is_empty() {
        o.question.clone()
    } else {
        format!("{}\n\n{}", o.question, o.context)
    };
    let calls: Vec<Call> = agents
        .iter()
        .map(|a| {
            let ctx = RoleContext {
                question: &asked,
                snapshot: &snap,
                memory: &a.memory,
                scope,
                cwd: &cwd,
                brief: brief.as_ref(),
                owner: &owner,
                code_graph: &code_graph_projects,
                learns: a.learns,
            };
            role_call(&a.def, &ctx, true)
        })
        .collect();
    for a in &agents {
        env.sink.progress(MeetingProgressParams {
            role: Some(a.def.id.clone()),
            ..emit.event("role", "start")
        });
    }
    // The resolvers ask git and gh. Each answer is checked on the thread of its agent, so no
    // answer waits for another one.
    let sources = reading(env.store, |c| Ok(source_context(c, &product)))?;
    let answers: Vec<(Value, AgentAnswerLog)> = std::thread::scope(|scope| {
        let handles: Vec<_> = agents
            .iter()
            .zip(&calls)
            .map(|(agent, call)| {
                let (usage, sources) = (&usage, &sources);
                scope.spawn(move || {
                    let id = &agent.def.id;
                    let started = Instant::now();
                    let mut log = AgentAnswerLog {
                        id: id.clone(),
                        prompt: agent.def.body.clone(),
                        memory: agent.memory.clone(),
                        model: agent.def.model.clone(),
                        error: None,
                        duration_ms: 0,
                        unresolved_sources: Vec::new(),
                    };
                    let result = emit.run(env, id, call);
                    let answer = match &result {
                        Ok(r) => {
                            let own = usage_of(id, r);
                            usage
                                .lock()
                                .unwrap_or_else(|p| p.into_inner())
                                .push(own.clone());
                            log.model = r.usage.model.clone();
                            let answer = to_role_answer(&r.output, &r.usage.model);
                            let checked = checked_answer(&answer, sources, &mut log);
                            env.sink.answered(&Answered {
                                agent: id,
                                result: Ok((&checked, &own)),
                            });
                            answer
                        }
                        Err(e) => {
                            log.error = Some(e.message.clone());
                            if !env.cancel.is_set() {
                                env.sink.answered(&Answered {
                                    agent: id,
                                    result: Err(e),
                                });
                            }
                            empty_answer(&agent.def.model, &e.message)
                        }
                    };
                    emit.call_end("role", id, started, &result.as_ref());
                    log.duration_ms = started.elapsed().as_millis() as u64;
                    (answer, log)
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().expect("a role thread does not panic"))
            .collect()
    });
    if env.cancel.is_set() {
        return Err(Error::Conflict(CANCELED.into()));
    }
    let mut ordered: Vec<(String, Value)> = Vec::new();
    let mut logs: Vec<AgentAnswerLog> = Vec::new();
    for (answer, log) in answers {
        ordered.push((log.id.clone(), answer));
        logs.push(log);
    }

    let mut answered = role_names.clone();
    if lenient {
        for log in &logs {
            if let Some(error) = &log.error {
                missing.push(Missing {
                    agent: log.id.clone(),
                    reason: error.clone(),
                });
            }
        }
        ordered.retain(|(id, _)| !missing.iter().any(|m| m.agent == *id));
        answered.retain(|id| !missing.iter().any(|m| m.agent == *id));
        if ordered.is_empty() {
            return Err(Error::Failed(nobody(&missing)));
        }
    }

    let compact = compact_snapshot(&snap);
    let synthesis_ctx = SynthesisContext {
        question: &o.question,
        answers: &ordered,
        compact: &compact,
        cwd: &cwd,
        brief: brief.as_ref(),
        owner: &owner,
    };
    // The agent in charge writes the card. In a conversation, an agent that answered takes its
    // place when it did not answer, or when its call for the card fails.
    let mut writers = vec![&pm];
    if lenient {
        writers.retain(|w| !missing.iter().any(|m| m.agent == w.id));
        let others = agents.iter().map(|a| &a.def);
        writers.extend(others.filter(|d| d.id != pm.id && answered.contains(&d.id)));
        writers.truncate(2);
    }
    let synth = |role: &str,
                 writer: &RoleDef,
                 repair: Option<&Repair>|
     -> std::result::Result<Value, String> {
        let started = Instant::now();
        env.sink.progress(MeetingProgressParams {
            role: Some(role.into()),
            note: repair.map(|_| "repair".to_string()),
            ..emit.event("synthesis", "start")
        });
        let result = emit.run(env, role, &synthesis_call(writer, &synthesis_ctx, repair));
        emit.call_end("synthesis", role, started, &result.as_ref());
        let r = result.map_err(|fault| fault.message)?;
        usage
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push(usage_of(role, &r));
        Ok(r.output)
    };

    let now = clock::now_ms();
    let meta = MinutesMeta {
        id: new_minutes_id(&o.question, now),
        product: product.id.clone(),
        scope: o.scope.clone(),
        question: o.question.clone(),
        created_at: clock::iso(now),
    };

    let mut writer = &pm;
    let (mut synthesis, mut summary_error) = (None, None);
    for next in writers {
        writer = next;
        match synth("synthesis", writer, None) {
            Ok(output) => {
                (synthesis, summary_error) = (Some(output), None);
                break;
            }
            Err(error) => summary_error = Some(error),
        }
        if env.cancel.is_set() {
            break;
        }
    }
    if env.cancel.is_set() {
        return Err(Error::Conflict(CANCELED.into()));
    }
    let mut minutes = build_minutes(&meta, &ordered, &missing, synthesis.as_ref(), false, &[]);
    verify(env, emit, &mut minutes, &answered, &product, brief.as_ref())?;
    minutes["check"]["first_failures"] = minutes["check"]["failures"].clone();
    let passed = minutes["check"]["passed"] == json!(true);
    if let Some(previous) = synthesis.take().filter(|_| !passed) {
        let failures = strings(&minutes["check"]["failures"]);
        let repair = Repair {
            previous: &previous,
            failures: &failures,
        };
        let repaired = synth("synthesis-repair", writer, Some(&repair)).ok();
        if env.cancel.is_set() {
            return Err(Error::Conflict(CANCELED.into()));
        }
        match repaired {
            Some(output) => {
                minutes = build_minutes(&meta, &ordered, &missing, Some(&output), true, &failures);
                verify(env, emit, &mut minutes, &answered, &product, brief.as_ref())?;
            }
            None => minutes["check"]["repaired"] = json!(true),
        }
    }

    // The check can take long, and a canceled meeting writes nothing.
    if env.cancel.is_set() {
        return Err(Error::Conflict(CANCELED.into()));
    }
    for d in minutes["decisions"].as_array_mut().into_iter().flatten() {
        for s in d["sources"].as_array_mut().into_iter().flatten() {
            *s = marked_source(s, &sources);
        }
    }
    let usage = usage.into_inner().unwrap_or_else(|p| p.into_inner());
    let brief_hash = brief.as_ref().map(|b| sha256(&b.to_string()));
    let minutes = store_meeting(
        env.store,
        minutes,
        &usage,
        logs,
        &ordered,
        snap,
        brief_hash,
        o.thread.clone(),
    )?;

    if o.frozen.is_none()
        && let Err(e) = index_product(env.store, &product, false)
    {
        emit.warn(&format!("the index was not updated: {e}"));
    }
    let total_cost_usd = usage.iter().fold(0.0, |n, u| n + u.cost_usd);
    Ok(MeetingOutcome {
        minutes,
        usage,
        total_cost_usd,
        summary_error,
    })
}

/// Why a meeting has no answer at all: each reason one time.
fn nobody(missing: &[Missing]) -> String {
    let mut reasons: Vec<&str> = Vec::new();
    for m in missing {
        if !reasons.contains(&m.reason.as_str()) {
            reasons.push(&m.reason);
        }
    }
    format!("No agent answered. {}", reasons.join(" "))
}

/// The answer with `valid` in each source. The log gets the ones that do not resolve.
fn checked_answer(answer: &Value, sources: &SourceContext, log: &mut AgentAnswerLog) -> Value {
    let mut out = answer.clone();
    for p in out["priorities"].as_array_mut().into_iter().flatten() {
        for s in p["sources"].as_array_mut().into_iter().flatten() {
            let marked = marked_source(s, sources);
            if marked["valid"] != json!(true) {
                log.unresolved_sources.push(s.clone());
            }
            *s = marked;
        }
    }
    out
}

/// Claims the id, then writes the memory, the minutes, the log line and the
/// snapshot in one transaction. Returns the minutes with their final id.
#[allow(clippy::too_many_arguments)]
fn store_meeting(
    store: &Store,
    mut minutes: Value,
    usage: &[MeetingUsage],
    logs: Vec<AgentAnswerLog>,
    answers: &[(String, Value)],
    snap: String,
    brief_hash: Option<String>,
    thread: Option<InThread>,
) -> Result<Value> {
    let rows = usage.to_vec();
    let notes: Vec<(String, Vec<String>)> = answers
        .iter()
        .map(|(role, a)| (role.clone(), strings(&a["memory_notes"])))
        .collect();
    Ok(store.write(move |tx| {
        let text = |key: &str| minutes[key].as_str().unwrap_or_default().to_string();
        let (base, product, question, status, created_at) = (
            text("id"),
            text("product"),
            text("question"),
            text("status"),
            text("created_at"),
        );
        let scope = minutes["scope"].as_str().map(String::from);
        let id = write::reserve_minutes_id(
            tx,
            &MinutesHead {
                id: &base,
                product: &product,
                scope: scope.as_deref(),
                question: &question,
                status: &status,
                created_at: &created_at,
            },
        )?;
        minutes["id"] = json!(id);
        let entry = build_log_entry(&minutes, &rows, &logs, &snap, brief_hash.as_deref());
        for (role, role_notes) in &notes {
            write::append_facts(tx, &product, role, role_notes, &id, &created_at)?;
        }
        let writes: Vec<UsageWrite> = rows
            .iter()
            .map(|u| UsageWrite {
                role: &u.role,
                model: &u.model,
                input_tokens: u.input_tokens,
                output_tokens: u.output_tokens,
                cache_read: u.cache_read,
                cache_write: u.cache_write,
                // Codex says no cost.
                cost_usd: u.provider.is_claude().then_some(u.cost_usd),
                duration_ms: u.duration_ms,
            })
            .collect();
        write::store_minutes(tx, &minutes, &writes, &usage_json(&rows))?;
        write::write_meeting_log(tx, &product, &id, &entry, &snap)?;
        if let Some(at) = &thread {
            write::link_thread(tx, &id, &at.thread, at.turn)?;
        }
        Ok(minutes)
    })?)
}

/// `runMeeting`. The events go to `env.sink`. The last one is `done`.
pub fn run_meeting(env: &Env, o: &MeetingOptions) -> Result<MeetingOutcome> {
    let emit = Emit {
        meeting: &o.meeting,
        product: &o.product,
        sink: env.sink,
    };
    env.sink.progress(MeetingProgressParams {
        note: Some(o.question.clone()),
        ..emit.event("start", "start")
    });
    let result = meeting_inner(env, o, &emit);
    let mut done = emit.event("done", "end");
    match &result {
        Ok(outcome) => {
            done.note = outcome.minutes["id"].as_str().map(String::from);
            done.cost_usd = Some(outcome.total_cost_usd);
        }
        Err(e) => done.error = Some(e.to_string()),
    }
    env.sink.progress(done);
    result
}

/// `askRole`: one agent answers in plain text. It writes no minutes.
pub fn ask_role(
    env: &Env,
    product_id: &str,
    scope: Option<&str>,
    role: &str,
    question: &str,
) -> Result<AskOutcome> {
    let product = env.registry.product(product_id)?.clone();
    let (def, memory) = reading(env.store, |c| {
        let def = agents::load(c, &product.id, role)?;
        let memory = memory_for_prompt(c, &product.id, &def.id)?;
        Ok((def, memory))
    })?;
    ask(env, &product, scope, &def, &memory, question)
}

/// One question to `def`, which can be an agent that nobody saved. It only reads.
pub fn ask(
    env: &Env,
    product: &Product,
    scope: Option<&str>,
    def: &RoleDef,
    memory: &str,
    question: &str,
) -> Result<AskOutcome> {
    env.providers.check([def]).map_err(Error::Failed)?;
    let emit = Emit {
        meeting: "",
        product: &product.id,
        sink: env.sink,
    };
    let cwd = product_cwd(product, scope)?;
    index_product(env.store, product, false)?;
    let (snap, brief) = reading(env.store, |c| {
        Ok((
            snapshot::snapshot(c, product, scope).map_err(Error::Agency)?,
            read::brief(c, &product.id)?,
        ))
    })?;
    let owner = env.registry.owner.clone();
    let ctx = RoleContext {
        question,
        snapshot: &snap,
        memory,
        scope,
        cwd: &cwd,
        brief: brief.as_ref(),
        owner: &owner,
        code_graph: &[],
        learns: false,
    };
    let r = emit
        .run(env, &def.id, &role_call(def, &ctx, false))
        .map_err(|e| {
            if env.cancel.is_set() {
                Error::Conflict(CANCELED.into())
            } else {
                Error::Failed(e.message)
            }
        })?;
    let answer = match &r.output {
        Value::String(s) => s.trim().to_string(),
        other => other.to_string(),
    };
    Ok(AskOutcome {
        answer,
        usage: usage_of(&def.id, &r),
    })
}

#[cfg(test)]
mod tests;
