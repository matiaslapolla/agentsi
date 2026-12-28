//! Dictate and Talk, `hook.event` and `focus.report`: the hooks of the Claude session in a
//! terminal, and the focused pane of the app.

use super::{Ctx, Router};
use crate::clock::iso_now;
use crate::speech::Voicing;
use crate::state::Core;
use crate::terminal::Term;
use agentsi_proto::RpcError;
use agentsi_proto::core_api::Empty;
use agentsi_proto::events::ProgramState;
use agentsi_proto::voice_api::{
    Converse, ConverseParams, ConverseResult, Dictate, DictateParams, FocusReport,
    FocusReportParams, HookEvent, HookEventParams, HookEventResult, HookKind, ModelsKeep,
    ModelsKeepParams, ModelsKeepResult, Transcript, TranscriptParams, TranscriptResult,
    Transcripts, TranscriptsParams, TranscriptsResult,
};
use agentsi_voice::keep;
use agentsi_voice::{RULES, spoken_sentences, transcript_entry, transcript_head};
use serde_json::Value;
use std::sync::Arc;

pub fn register(r: Router) -> Router {
    r.add(Dictate, dictate)
        .add(Converse, converse)
        .add(Transcript, transcript)
        .add(Transcripts, transcripts)
        .add(ModelsKeep, models_keep)
        .add(HookEvent, hook)
        .add(FocusReport, focus)
}

/// The app reports its focused pane. A change moves the dictation target.
async fn focus(ctx: Ctx, p: FocusReportParams) -> Result<Empty, RpcError> {
    if let Some(id) = &p.terminal {
        ctx.core.terminals.get(id)?;
    }
    ctx.core.set_focus(p.terminal);
    Ok(Empty {})
}

/// Runs `f` off the event loop with the store.
async fn with_store<T: Send + 'static>(
    core: &Arc<Core>,
    f: impl FnOnce(&agentsi_store::Store) -> agentsi_store::Result<T> + Send + 'static,
) -> Result<T, RpcError> {
    let core = core.clone();
    crate::blocking::spawn(move || f(&*core.store_or_create()?))
        .await
        .map_err(|e| RpcError::internal(e.to_string()))?
        .map_err(|e| crate::settings::unavailable(e.to_string()))
}

async fn dictate(ctx: Ctx, p: DictateParams) -> Result<Empty, RpcError> {
    crate::dictate::command(&ctx.core, p.action, p.at_us)?;
    Ok(Empty {})
}

async fn converse(ctx: Ctx, p: ConverseParams) -> Result<ConverseResult, RpcError> {
    crate::converse::command(&ctx.core, p.action, p.terminal)
}

async fn transcript(ctx: Ctx, p: TranscriptParams) -> Result<TranscriptResult, RpcError> {
    let core = ctx.core.clone();
    crate::blocking::spawn(move || crate::dictate::transcript(&core, &p.text))
        .await
        .map_err(|e| RpcError::internal(e.to_string()))?
}

async fn transcripts(ctx: Ctx, p: TranscriptsParams) -> Result<TranscriptsResult, RpcError> {
    with_store(&ctx.core, move |store| {
        store.read(|c| {
            let mut stmt = c.prepare(
                "select session from voice_transcripts order by updated_at desc, session",
            )?;
            let sessions = stmt.query_map([], |r| r.get(0))?;
            let mut text = c.prepare("select body from voice_transcripts where session = ?1")?;
            Ok(TranscriptsResult {
                sessions: sessions.collect::<rusqlite::Result<_>>()?,
                text: text
                    .query_map([p.session], |r| r.get(0))?
                    .next()
                    .transpose()?,
            })
        })
    })
    .await
}

/// Reads or stores the keep time of the voice models. A change goes to the pill.
async fn models_keep(ctx: Ctx, p: ModelsKeepParams) -> Result<ModelsKeepResult, RpcError> {
    let core = ctx.core.clone();
    crate::blocking::spawn(move || {
        if let Some(keep) = p.keep {
            let change = (keep::KEY.to_string(), Some(keep.key().into()));
            crate::settings::set(&core, vec![change])?;
        }
        Ok(ModelsKeepResult {
            keep: keep::keep_of(&crate::settings::all(&core)?),
        })
    })
    .await
    .map_err(|e| RpcError::internal(e.to_string()))?
}

/// The state that a hook event gives, or `None` when it leaves the state as it is.
fn state_of(
    event: HookKind,
    payload: &Value,
) -> Option<(ProgramState, Option<String>, Option<String>)> {
    let text = |key: &str| {
        payload
            .get(key)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(String::from)
    };
    match event {
        HookKind::SessionStart => Some((ProgramState::Idle, None, None)),
        HookKind::UserPromptSubmit => Some((ProgramState::Working, None, None)),
        HookKind::Stop => Some((ProgramState::Done, None, None)),
        // `Term::hook_resume` handles it: only a blocked state moves.
        HookKind::PostToolUse => None,
        // A subagent works inside the turn of the program. Its state is not the program's.
        HookKind::SubagentStart | HookKind::SubagentStop | HookKind::PreToolUse => None,
        HookKind::PermissionRequest => Some((
            ProgramState::Blocked,
            Some("permission".into()),
            text("tool_name"),
        )),
        HookKind::Notification => {
            let kind = text("notification_type").unwrap_or_default();
            match kind.as_str() {
                "idle_prompt" => None,
                k if k.contains("permission") => Some((
                    ProgramState::Blocked,
                    Some("permission".into()),
                    text("message"),
                )),
                k if k.contains("elicitation") => Some((
                    ProgramState::Blocked,
                    Some("question".into()),
                    text("message"),
                )),
                // `auth_success`, a missing type or a new type: no sign that Claude waits for the owner.
                _ => None,
            }
        }
    }
}

async fn hook(ctx: Ctx, p: HookEventParams) -> Result<HookEventResult, RpcError> {
    let term = ctx.core.terminals.get(&p.terminal)?;
    term.agent_hook(p.event, &p.payload);
    let tool = p.payload.get("tool_name").and_then(Value::as_str);
    if p.event == HookKind::PostToolUse {
        term.hook_resume(tool);
    } else if let Some((state, kind, msg)) = state_of(p.event, &p.payload) {
        let wait = (p.event == HookKind::PermissionRequest).then(|| tool.map(String::from));
        term.hook_state(state, kind, msg, wait.flatten());
    }
    // The prompt is kept with Talk off too, so a start in mid-turn does not pair a stale prompt.
    if p.event == HookKind::UserPromptSubmit {
        term.set_prompt(str_field(&p.payload, "prompt").to_string());
    }
    if crate::converse::target(&ctx.core).as_deref() != Some(p.terminal.as_str()) {
        if p.event == HookKind::Stop {
            term.take_prompt();
        }
        return Ok(HookEventResult::default());
    }
    talk_turn(&ctx.core, &term, &p).await
}

/// The voice part of a hook of the terminal that Talk is on.
async fn talk_turn(
    core: &Arc<Core>,
    term: &Term,
    p: &HookEventParams,
) -> Result<HookEventResult, RpcError> {
    let mut result = HookEventResult::default();
    match p.event {
        HookKind::UserPromptSubmit => {
            core.speech.stop_terminal(core, &p.terminal);
            result.context = Some(RULES.to_string());
        }
        HookKind::Stop => {
            let reply = str_field(&p.payload, "last_assistant_message")
                .trim()
                .to_string();
            if reply.is_empty() {
                crate::converse::silent_reply(core, &p.terminal);
                return Ok(result);
            }
            let sentences = spoken_sentences(&reply);
            let prompt = term.take_prompt();
            let session = if p.session.is_empty() {
                p.terminal.clone()
            } else {
                p.session.clone()
            };
            let to_save = sentences.clone();
            let own = core.clone();
            let (saved, voicing) = crate::blocking::spawn(move || {
                let saved = own.store_or_create().and_then(|store| {
                    save_transcript(&store, &session, prompt.trim(), &reply, &to_save)
                });
                (saved, Voicing::read(&own))
            })
            .await
            .map_err(|e| RpcError::internal(e.to_string()))?;
            if let Err(e) = saved {
                eprintln!("core: transcript of {}: {e}", p.terminal);
            }
            // Another Stop hook can force a reply. It must not cut off the reply that the owner hears.
            let forced = p
                .payload
                .get("stop_hook_active")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if !sentences.is_empty() && !forced {
                core.speech.reply(core, &p.terminal, sentences, &voicing);
            } else if !forced {
                // Talk waits for the end of the speech. With none, it listens now.
                crate::converse::silent_reply(core, &p.terminal);
            }
        }
        _ => {}
    }
    Ok(result)
}

fn str_field<'a>(payload: &'a Value, key: &str) -> &'a str {
    payload.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// Adds one turn to the transcript of the session.
fn save_transcript(
    store: &agentsi_store::Store,
    session: &str,
    prompt: &str,
    reply: &str,
    sentences: &[String],
) -> agentsi_store::Result<()> {
    let name: String = session
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '_' | '.' | '-') {
                c
            } else {
                '_'
            }
        })
        .take(100)
        .collect();
    let head = transcript_head(&name);
    let entry = transcript_entry(&iso_now(), prompt, reply, sentences);
    store.write(move |tx| {
        tx.execute(
            "insert into voice_transcripts (session, body, updated_at)
             values (?1, ?2 || ?3, unixepoch())
             on conflict (session) do update set body = body || ?3, updated_at = unixepoch()",
            [name, head, entry],
        )?;
        Ok(())
    })
}
