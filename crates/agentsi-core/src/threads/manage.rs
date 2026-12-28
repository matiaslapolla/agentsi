//! What the owner does with a conversation as a whole, and what a client reads.

use super::items::{Names, entry_of, whole_entry_of};
use super::{
    Inner, changed, compose, gone, known_product, new_id, open_store, resolve, row, rpc_store, run,
    sync, view, work,
};
use crate::activity::Msg;
use crate::state::{Core, lock};
use agentsi_agency::agents::LEAD;
use agentsi_proto::permission_api::WorkLeft;
use agentsi_proto::rpc::{ErrorKind, RpcError};
use agentsi_proto::threads_api::{
    FoundMessage, FoundPart, FoundThread, ITEMS_MAX, ITEMS_PAGE, LIST_MAX, LIST_PAGE, Message,
    TITLE_MAX, ThreadState, ThreadView, ThreadsGetParams, ThreadsGetResult, ThreadsItemResult,
    ThreadsListParams, ThreadsListResult, ThreadsRemoved, ThreadsRemovedParams,
};
use agentsi_store::threads::{self as rows, HIT_END, HIT_START, Thread};
use std::sync::MutexGuard;
use std::time::{Duration, Instant};

/// How long a delete waits for the end of the processes.
const END_WAIT: Duration = Duration::from_secs(10);

pub fn view_of(core: &Core, id: &str) -> Result<ThreadView, RpcError> {
    let state = core.threads.state(id);
    open_store(core)?
        .read(|c| rows::get(c, id)?.map(|r| view(c, &r, state)).transpose())
        .map_err(rpc_store)?
        .ok_or_else(|| gone(id))
}

/// Makes a conversation, or gives the newest one when nothing is in it.
pub fn create(core: &Core, product: &str, agent: Option<&str>) -> Result<ThreadView, RpcError> {
    known_product(core, product)?;
    let store = open_store(core)?;
    let agent = resolve(&store, product, agent.unwrap_or(LEAD))?;
    let (p, fresh, at) = (product.to_string(), new_id()?, crate::clock::iso_now());
    let id = store
        .write(move |tx| {
            if let Some(newest) = rows::newest(tx, &p)?
                && rows::is_blank(tx, &newest)?
                && rows::get(tx, &newest)?.is_some_and(|r| r.agent == agent.id)
            {
                return Ok(newest);
            }
            rows::add(
                tx,
                &rows::New {
                    id: &fresh,
                    product: &p,
                    agent: &agent.id,
                    provider: agent.content.provider.key(),
                    at: &at,
                    parent: None,
                },
            )?;
            Ok(fresh)
        })
        .map_err(rpc_store)?;
    core.threads.forget_newest(product);
    changed(core, &lock(&core.threads.inner), &id);
    view_of(core, &id)
}

pub fn rename(core: &Core, id: &str, title: &str) -> Result<ThreadView, RpcError> {
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    let n = title.chars().count();
    if n == 0 || n > TITLE_MAX {
        return Err(RpcError::invalid_params(format!(
            "A title has 1 to {TITLE_MAX} characters."
        )));
    }
    let store = open_store(core)?;
    row(&store, id)?;
    let thread = id.to_string();
    store
        .write(move |tx| rows::set_title(tx, &thread, &title))
        .map_err(rpc_store)?;
    changed(core, &lock(&core.threads.inner), id);
    view_of(core, id)
}

pub(super) fn runs() -> RpcError {
    RpcError::new(
        ErrorKind::Busy,
        "This conversation runs.",
        "Stop it, then archive it.",
    )
}

/// Takes a conversation out of the archive.
pub fn restore(core: &Core, id: &str) -> Result<ThreadView, RpcError> {
    archive(core, id, false)
}

/// Moves a conversation to the archive, or takes it out.
pub(super) fn archive(core: &Core, id: &str, archived: bool) -> Result<ThreadView, RpcError> {
    let store = open_store(core)?;
    let row = row(&store, id)?;
    if row.archived_at.is_some() != archived {
        let mut inner = lock(&core.threads.inner);
        if archived && inner.slots.get(id).is_some_and(|s| s.is_busy()) {
            return Err(runs());
        }
        inner.end(id);
        let (thread, at) = (id.to_string(), archived.then(crate::clock::iso_now));
        store
            .write(move |tx| rows::set_archived(tx, &thread, at.as_deref()))
            .map_err(rpc_store)?;
        core.threads.forget_newest(&row.product);
        sync(core, &mut inner, id);
        changed(core, &inner, id);
    }
    view_of(core, id)
}

/// Waits until the processes of `ids` are gone, so none of them writes after a delete.
pub(super) fn wait_ended<'g>(
    core: &'g Core,
    mut inner: MutexGuard<'g, Inner>,
    ids: &[String],
) -> Result<MutexGuard<'g, Inner>, RpcError> {
    let deadline = Instant::now() + END_WAIT;
    loop {
        let alive = ids
            .iter()
            .any(|id| inner.slots.get(id).is_some_and(|s| s.actors > 0));
        if !alive {
            return Ok(inner);
        }
        let Some(left) = deadline.checked_duration_since(Instant::now()) else {
            return Err(RpcError::new(
                ErrorKind::Busy,
                "The agent does not stop.",
                "Try again in a moment.",
            ));
        };
        inner = core
            .threads
            .freed
            .wait_timeout(inner, left)
            .unwrap_or_else(|p| p.into_inner())
            .0;
    }
}

/// Stops the run and deletes the conversation with all that it holds. `discard` is the version
/// of the changes of its work copy that the owner agreed to lose. An error deletes nothing.
pub fn delete(core: &Core, id: &str, discard: Option<&str>) -> Result<WorkLeft, RpcError> {
    let store = open_store(core)?;
    let row = row(&store, id)?;
    if discard.is_none() {
        // Before the stop, so a refused delete does not end a run.
        work::can_delete(core, &row)?;
    }
    let ids = [id.to_string()];
    let mut inner = lock(&core.threads.inner);
    inner.waiting.retain(|w| w != id);
    inner.end(id);
    // Before the wait: a message that is prepared now finds this, and starts nothing.
    inner.slot(&row).deleted = true;
    core.threads.freed.notify_all();
    match wait_ended(core, inner, &ids) {
        Ok(_) => {}
        Err(e) => {
            let mut inner = lock(&core.threads.inner);
            if let Some(slot) = inner.slots.get_mut(id) {
                slot.deleted = false;
                if slot.state == ThreadState::Waiting {
                    slot.set(ThreadState::Idle, None);
                }
            }
            return Err(e);
        }
    }
    let thread = id.to_string();
    let deleted = work::drop_copy(core, &row, discard).and_then(|left| {
        store
            .write(move |tx| rows::delete(tx, &thread))
            .map_err(rpc_store)?;
        Ok(left)
    });
    let mut inner = lock(&core.threads.inner);
    let left = match deleted {
        Ok(left) => left,
        Err(e) => {
            let slot = inner.slot(&row);
            slot.deleted = false;
            // It is not in the line for a place any more.
            if slot.state == ThreadState::Waiting {
                slot.set(ThreadState::Idle, None);
            }
            sync(core, &mut inner, id);
            return Err(e);
        }
    };
    core.threads.forget_newest(&row.product);
    if inner.slots.get(id).is_some_and(|s| !s.sending) {
        inner.slots.remove(id);
    }
    core.threads.freed.notify_all();
    core.activity.send(Msg::Asks {
        product: row.product.clone(),
        thread: id.to_string(),
        waits: false,
    });
    core.publish::<ThreadsRemoved>(&ThreadsRemovedParams {
        product: row.product,
        thread: id.to_string(),
    });
    Ok(left)
}

/// Ends the processes of a project, or of all projects, before a delete of its data. When it
/// returns, none of them stores anything any more.
pub fn end_product(core: &Core, product: Option<&str>) -> Result<(), RpcError> {
    let mut inner = lock(&core.threads.inner);
    let ids: Vec<String> = inner
        .slots
        .iter()
        .filter(|(_, s)| product.is_none_or(|p| s.product == p))
        .map(|(id, _)| id.clone())
        .collect();
    inner.waiting.retain(|w| !ids.contains(w));
    for id in &ids {
        inner.end(id);
        if let Some(slot) = inner.slots.get_mut(id) {
            slot.stop_asked = slot.sending;
            // Nobody wakes it any more, also when the delete is refused.
            if slot.state == ThreadState::Waiting {
                slot.set(ThreadState::Idle, None);
            }
        }
        sync(core, &mut inner, id);
    }
    wait_ended(core, inner, &ids).map(drop)
}

/// Something in the prompt of a project changed: its brief, its roster or the agent `agent`.
/// An idle process ends, and a run keeps its process. The next message finds the other prompt and
/// starts a new one.
pub fn refresh(core: &Core, product: Option<&str>, agent: Option<&str>) {
    let mut inner = lock(&core.threads.inner);
    let ids: Vec<String> = inner
        .slots
        .iter()
        .filter(|(_, s)| s.commands.is_some())
        .filter(|(_, s)| product.is_none_or(|p| s.product == p))
        .filter(|(_, s)| agent.is_none_or(|a| s.agent == a))
        .map(|(id, _)| id.clone())
        .collect();
    for id in ids {
        rest_now(core, &mut inner, &id);
    }
}

/// Ends the process of a conversation that does nothing. False when there is none.
pub fn rest(core: &Core, id: &str) -> bool {
    rest_now(core, &mut lock(&core.threads.inner), id)
}

fn rest_now(core: &Core, inner: &mut Inner, id: &str) -> bool {
    let rests = inner
        .slots
        .get(id)
        .is_some_and(|s| s.commands.is_some() && !s.is_busy());
    if rests {
        inner.end(id);
        sync(core, inner, id);
    }
    rests
}

/// Chooses the model and the effort of one conversation.
pub fn configure(
    core: &Core,
    id: &str,
    model: Option<String>,
    effort: Option<String>,
) -> Result<ThreadView, RpcError> {
    let clean = |v: Option<String>| v.map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    let (model, effort) = (clean(model), clean(effort));
    let store = open_store(core)?;
    let row = row(&store, id)?;
    let agent = resolve(&store, &row.product, &row.agent)?;
    compose::check_choice(&agent, model.as_deref(), effort.as_deref())?;
    let provider = agent.content.provider;
    if super::own_choice(&row, provider) != (model.clone(), effort.clone()) {
        let thread = id.to_string();
        store
            .write(move |tx| {
                rows::set_model(
                    tx,
                    &thread,
                    model.as_deref(),
                    effort.as_deref(),
                    provider.key(),
                )
            })
            .map_err(rpc_store)?;
        let mut inner = lock(&core.threads.inner);
        rest_now(core, &mut inner, id);
        changed(core, &inner, id);
    }
    view_of(core, id)
}

// ---- Reads ----------------------------------------------------------------------------------

/// `before` of a page: the time and the number of the last row.
fn cursor(text: &str) -> Result<(&str, i64), RpcError> {
    text.rsplit_once('|')
        .and_then(|(at, n)| Some((at, n.parse().ok()?)))
        .ok_or_else(|| RpcError::invalid_params("`before` is not the `next` of a page."))
}

fn views(core: &Core, found: Vec<Thread>) -> Result<Vec<ThreadView>, RpcError> {
    let states: Vec<_> = found.iter().map(|t| core.threads.state(&t.id)).collect();
    open_store(core)?
        .read(|c| {
            found
                .iter()
                .zip(states)
                .map(|(t, state)| view(c, t, state))
                .collect()
        })
        .map_err(rpc_store)
}

pub fn list(core: &Core, p: &ThreadsListParams) -> Result<ThreadsListResult, RpcError> {
    if let Some(product) = &p.product {
        known_product(core, product)?;
    }
    let limit = p.limit.unwrap_or(LIST_PAGE).clamp(1, LIST_MAX);
    let before = p.before.as_deref().map(cursor).transpose()?;
    let Some(store) = core.store().map_err(rpc_store)? else {
        return Ok(ThreadsListResult {
            threads: Vec::new(),
            next: None,
        });
    };
    let mut found = store
        .read(|c| {
            rows::list(
                c,
                &rows::Filter {
                    product: p.product.as_deref(),
                    agent: p.agent.as_deref(),
                    archived: p.archived,
                    before,
                    limit: limit + 1,
                },
            )
        })
        .map_err(rpc_store)?;
    let more = found.len() > limit as usize;
    found.truncate(limit as usize);
    let next = found
        .last()
        .filter(|_| more)
        .map(|t| format!("{}|{}", t.updated_at, t.n));
    Ok(ThreadsListResult {
        threads: views(core, found)?,
        next,
    })
}

/// A snippet with the marks of the search, as parts.
fn parts(snippet: &str) -> Vec<FoundPart> {
    let mut parts = Vec::new();
    let mut hit = false;
    for text in snippet.split_inclusive([HIT_START, HIT_END]) {
        let plain = text.trim_end_matches([HIT_START, HIT_END]);
        if !plain.is_empty() {
            parts.push(FoundPart {
                text: plain.to_string(),
                hit,
            });
        }
        hit = text.ends_with(HIT_START);
    }
    parts
}

pub fn search(
    core: &Core,
    query: &str,
    product: Option<&str>,
    limit: Option<u32>,
) -> Result<Vec<FoundThread>, RpcError> {
    if let Some(product) = product {
        known_product(core, product)?;
    }
    let limit = limit.unwrap_or(20).clamp(1, 100) as usize;
    let Some(store) = core.store().map_err(rpc_store)? else {
        return Ok(Vec::new());
    };
    let found = store
        .read(|c| rows::search(c, query, product, limit))
        .map_err(rpc_store)?;
    let threads = views(core, found.iter().map(|f| f.thread.clone()).collect())?;
    Ok(found
        .into_iter()
        .zip(threads)
        .map(|(f, thread)| FoundThread {
            thread,
            in_title: f.in_title,
            messages: f
                .hits
                .into_iter()
                .map(|h| FoundMessage {
                    seq: h.seq,
                    owner: h.kind == "owner",
                    at: h.at,
                    parts: parts(&h.snippet),
                })
                .collect(),
        })
        .collect())
}

/// A page of a conversation. The lock keeps the rows and the message that streams on one
/// moment.
pub fn get(core: &Core, p: &ThreadsGetParams) -> Result<ThreadsGetResult, RpcError> {
    let id = p.thread.as_str();
    let limit = p.limit.unwrap_or(ITEMS_PAGE).clamp(1, ITEMS_MAX);
    let store = open_store(core)?;
    let inner = lock(&core.threads.inner);
    let slot = inner.slots.get(id);
    let state = slot.map_or((ThreadState::Idle, None), |s| (s.state, s.message.clone()));
    let live = slot.and_then(|s| s.live.clone());
    store
        .read(|c| {
            let Some(row) = rows::get(c, id)? else {
                return Ok(None);
            };
            let found = rows::items(c, id, p.before, p.after, limit)?;
            let ends = rows::ends(c, id)?;
            let mut names = Names::new(c, &row.product);
            let items: Vec<_> = found.iter().map(|i| entry_of(&mut names, i)).collect();
            // An empty page is at an end of the conversation.
            let (first, last) = match (items.first(), items.last()) {
                (Some(first), Some(last)) => (first.seq, last.seq),
                _ => (
                    p.after.map_or(1, |a| a + 1),
                    p.before.map_or(i64::MAX, |b| b - 1),
                ),
            };
            Ok(Some(ThreadsGetResult {
                more_before: ends.is_some_and(|e| e.0 < first),
                more_after: ends.is_some_and(|e| e.1 > last),
                items,
                live,
                queue: run::queue_of(c, id)?,
                draft: serde_json::from_str::<Message>(&row.draft).unwrap_or_default(),
                thread: view(c, &row, state)?,
            }))
        })
        .map_err(rpc_store)?
        .ok_or_else(|| gone(id))
}

/// One whole item.
pub fn item(core: &Core, id: &str, seq: i64) -> Result<ThreadsItemResult, RpcError> {
    let store = open_store(core)?;
    let row = row(&store, id)?;
    store
        .read(|c| {
            let mut names = Names::new(c, &row.product);
            Ok(
                rows::item(c, id, seq)?.map(|(item, output)| ThreadsItemResult {
                    entry: whole_entry_of(&mut names, &item),
                    output,
                }),
            )
        })
        .map_err(rpc_store)?
        .ok_or_else(|| {
            RpcError::new(
                ErrorKind::NotFound,
                format!("The conversation has no item {seq}."),
                "Read the conversation again.",
            )
        })
}

pub fn set_draft(core: &Core, id: &str, message: &Message) -> Result<(), RpcError> {
    let store = open_store(core)?;
    row(&store, id)?;
    let draft = if message.text.is_empty() && message.attachments.is_empty() {
        "{}".to_string()
    } else {
        serde_json::to_string(message).map_err(|e| RpcError::internal(e.to_string()))?
    };
    let thread = id.to_string();
    store
        .write(move |tx| rows::set_draft(tx, &thread, &draft))
        .map_err(rpc_store)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_snippet_gives_its_found_words() {
        let part = |text: &str, hit| FoundPart {
            text: text.into(),
            hit,
        };
        assert_eq!(
            parts("…the \u{2}retry\u{3} rule"),
            [
                part("…the ", false),
                part("retry", true),
                part(" rule", false)
            ]
        );
        assert_eq!(
            parts("\u{2}a\u{3} \u{2}b\u{3}"),
            [part("a", true), part(" ", false), part("b", true)]
        );
        assert_eq!(parts(""), []);
    }
}
