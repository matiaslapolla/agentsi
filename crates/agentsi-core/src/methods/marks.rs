//! `decision.*` and `archive.*`: the writes of the owner. The
//! logic is in `agentsi-agency`. Each handler runs one transaction on the
//! writer thread of the store, off the event loop, and sends `data.changed`
//! for each product that it changed once the transaction committed.

use super::{Ctx, Router};
use crate::state::Core;
use agentsi_agency::agents;
use agentsi_agency::archive as archive_records;
use agentsi_agency::marks::{self, Error as MarksError, decide, pending};
use agentsi_agency::registry::Registry;
use agentsi_agency::{Error as AgencyError, clock};
use agentsi_proto::RpcError;
use agentsi_proto::events::{DataChanged, DataChangedParams};
use agentsi_proto::marks_api::{
    ArchiveArchive, ArchiveKind, ArchiveParams, ArchiveRestore, ArchiveResult, ArchivedDecision,
    DELAY_MAX_MS, DecideParams, DecideResult, DecisionAdd, DecisionAddParams, DecisionAddResult,
    DecisionArchived, DecisionArchivedParams, DecisionArchivedResult, DecisionDecide, DecisionGet,
    DecisionGetParams, DecisionGetResult, DecisionPending, DecisionPendingParams,
    DecisionPendingResult, DecisionShares, DecisionSharesParams, DecisionSharesResult,
    DecisionUndo, DecisionUndoParams, DecisionUndoResult, Outcome, REASON_MAX,
};
use agentsi_proto::rpc::ErrorKind;
use agentsi_store::Store;
use rusqlite::Transaction;
use std::sync::Arc;
use std::time::Duration;

pub fn register(r: Router) -> Router {
    r.add(DecisionPending, decision_pending)
        .add(DecisionDecide, decision_decide)
        .add(DecisionUndo, decision_undo)
        .add(DecisionShares, decision_shares)
        .add(DecisionAdd, decision_add)
        .add(DecisionArchived, decision_archived)
        .add(DecisionGet, decision_get)
        .add(ArchiveArchive, archive_archive)
        .add(ArchiveRestore, archive_restore)
}

fn rpc(e: MarksError) -> RpcError {
    match e {
        MarksError::NotFound(m) => RpcError::new(
            ErrorKind::NotFound,
            m,
            "Use decision.pending or minutes.list for the ids that exist.",
        ),
        MarksError::Invalid(m) => RpcError::new(ErrorKind::Invalid, m, "Fix the id and try again."),
        MarksError::Conflict(m) => RpcError::new(
            ErrorKind::Conflict,
            m,
            "Read the decision again, then decide what to do.",
        ),
        MarksError::Unavailable(m) => {
            RpcError::new(ErrorKind::Unavailable, m, crate::state::NO_DATA_HINT)
        }
    }
}

fn agency(e: AgencyError) -> RpcError {
    match e {
        AgencyError::NotFound(m) => rpc(MarksError::NotFound(m)),
        AgencyError::Unavailable(m) => rpc(MarksError::Unavailable(m)),
    }
}

fn join(e: tokio::task::JoinError) -> RpcError {
    RpcError::internal(e.to_string())
}

fn registry(core: &crate::state::Core) -> Result<Registry, RpcError> {
    core.registry().map_err(agency)
}

fn open_store(core: &crate::state::Core) -> Result<Arc<Store>, RpcError> {
    core.store_or_create().map_err(|e| rpc(e.into()))
}

/// The product must be in the registry of the data root.
async fn known_product(ctx: &Ctx, id: String) -> Result<(), RpcError> {
    let core = ctx.core.clone();
    crate::blocking::spawn(move || registry(&core)?.product(&id).map(|_| ()).map_err(agency))
        .await
        .map_err(join)?
}

/// Runs `f` in one transaction on the writer thread. A failure rolls it back.
async fn write<T: Send + 'static>(
    ctx: &Ctx,
    f: impl FnOnce(&Transaction) -> marks::Result<T> + Send + 'static,
) -> Result<T, RpcError> {
    let core = ctx.core.clone();
    crate::blocking::spawn(move || {
        let store = open_store(&core)?;
        store.try_write(f).map_err(|e| rpc(e.into()))?.map_err(rpc)
    })
    .await
    .map_err(join)?
}

fn changed(ctx: &Ctx, product: &str, kind: &str) {
    ctx.core.publish::<DataChanged>(&DataChangedParams {
        product: product.to_string(),
        kind: kind.to_string(),
    });
}

/// Stores a desk note for the product. It waits for the store, so the next owner message
/// carries the note, and it never fails the write of the owner.
async fn desk_note(ctx: &Ctx, product: &str, text: String) {
    let (core, product) = (ctx.core.clone(), product.to_string());
    let _ = crate::blocking::spawn(move || crate::threads::note(&core, &product, &text)).await;
}

async fn decision_pending(
    ctx: Ctx,
    p: DecisionPendingParams,
) -> Result<DecisionPendingResult, RpcError> {
    known_product(&ctx, p.product.clone()).await?;
    crate::blocking::spawn(move || {
        open_store(&ctx.core)?
            .read(|c| Ok(pending::pending(c, &p.product)))
            .map_err(|e| rpc(e.into()))?
            .map(|decisions| DecisionPendingResult { decisions })
            .map_err(rpc)
    })
    .await
    .map_err(join)?
}

async fn decision_shares(
    ctx: Ctx,
    p: DecisionSharesParams,
) -> Result<DecisionSharesResult, RpcError> {
    known_product(&ctx, p.product.clone()).await?;
    crate::blocking::spawn(move || {
        open_store(&ctx.core)?
            .read(|c| Ok(decide::shares(c, &p.product)?))
            .map(|agents| DecisionSharesResult { agents })
            .map_err(|e| rpc(e.into()))
    })
    .await
    .map_err(join)?
}

async fn decision_decide(ctx: Ctx, p: DecideParams) -> Result<DecideResult, RpcError> {
    let core = ctx.core.clone();
    let products: Vec<String> = crate::blocking::spawn(move || registry(&core))
        .await
        .map_err(join)?
        .map(|r| r.products.into_iter().map(|x| x.id).collect())
        .unwrap_or_default();
    let id = p.decision;
    let verdict = p.status;
    let reason = p.reason;
    if reason
        .as_ref()
        .is_some_and(|r| r.chars().count() > REASON_MAX)
    {
        return Err(RpcError::invalid_params(format!(
            "A reason has at most {REASON_MAX} characters."
        )));
    }
    let delay = p.delay_ms.filter(|ms| *ms > 0);
    if delay.is_some_and(|ms| ms > DELAY_MAX_MS) {
        return Err(RpcError::invalid_params(format!(
            "A delay has at most {DELAY_MAX_MS} ms."
        )));
    }
    let done = write(&ctx, move |tx| {
        if archive_records::archived_decision_product(tx, &products, id)?.is_some() {
            return Err(MarksError::Conflict(format!(
                "Decision {id} is archived. Run agentsi restore {id} first, then decide."
            )));
        }
        let now = clock::now_ms();
        match delay {
            Some(ms) => decide::delay(tx, id, verdict, reason.as_deref(), now + i64::from(ms)),
            None => decide::decide(tx, id, verdict, reason.as_deref(), now),
        }
    })
    .await?;
    if let Some(due_at) = &done.applies_at {
        apply_later(&ctx.core, id, due_at.clone());
        let (core, done) = (ctx.core.clone(), done.clone());
        let told = crate::blocking::spawn(move || {
            tell(&core, &done.product, done.minutes_id.as_deref(), false);
        });
        told.await.map_err(join)?;
    } else {
        let (core, done) = (ctx.core.clone(), done.clone());
        crate::blocking::spawn(move || decided(&core, id, &done))
            .await
            .map_err(join)?;
    }
    Ok(done)
}

/// Tells the clients that a decision changed. `agent`: an agent has another version too.
fn tell(core: &Core, product: &str, minutes: Option<&str>, agent: bool) {
    let mut kinds = vec!["decision"];
    if minutes.is_some() {
        kinds.push("minutes");
    }
    if agent {
        kinds.push("roles");
    }
    for kind in kinds {
        core.publish::<DataChanged>(&DataChangedParams {
            product: product.to_string(),
            kind: kind.to_string(),
        });
    }
    if let Some(minutes) = minutes {
        crate::threads::card_changed(core, minutes);
    }
}

/// A verdict applied: the clients and the conversations hear of it.
fn decided(core: &Core, id: i64, done: &DecideResult) {
    // An approved proposal of a reflection made a version of an agent.
    let agent = done.minutes_id.is_none() && done.status == Outcome::Approved;
    tell(core, &done.product, done.minutes_id.as_deref(), agent);
    let note = match done.status {
        Outcome::Approved => format!("The owner approved decision {id}."),
        Outcome::Rejected => format!("The owner rejected decision {id}."),
        Outcome::Stale => {
            format!("The owner approved decision {id}, but its target changed: it is stale.")
        }
    };
    crate::threads::note(core, &done.product, &note);
}

/// Applies a verdict at `due_at`. The time is in the store, so a core that stops before it
/// applies the verdict at its next start: see [`resume_delays`].
fn apply_later(core: &Arc<Core>, id: i64, due_at: String) {
    let core = Arc::downgrade(core);
    tokio::spawn(async move {
        let due = clock::parse_iso_ms(&due_at).unwrap_or_default();
        let wait = u64::try_from(due - clock::now_ms()).unwrap_or(0);
        tokio::time::sleep(Duration::from_millis(wait)).await;
        for wait in RETRIES {
            let (Some(core), due_at) = (core.upgrade(), due_at.clone()) else {
                return;
            };
            let applied =
                crate::blocking::spawn(move || apply_now(&core, id, &due_at, wait.is_none())).await;
            let Ok(Err(e)) = applied else {
                return;
            };
            eprintln!(
                "core: the verdict on decision {id} was not applied: {}",
                e.0
            );
            let (true, Some(wait)) = (e.1, wait) else {
                return;
            };
            tokio::time::sleep(wait).await;
        }
    });
}

/// The waits after a verdict that the store did not take. After the last try, the decision
/// waits for the owner again.
const RETRIES: [Option<Duration>; 4] = [
    Some(Duration::from_secs(1)),
    Some(Duration::from_secs(5)),
    Some(Duration::from_secs(30)),
    None,
];

/// Applies a verdict whose time is there. The error says why not, and if another try can help.
fn apply_now(core: &Core, id: i64, due_at: &str, last: bool) -> Result<(), (String, bool)> {
    let again = |e: agentsi_store::Error| (e.to_string(), true);
    let store = core.store_or_create().map_err(again)?;
    let due = due_at.to_string();
    let done = store
        .try_write(move |tx| decide::apply_delayed(tx, id, &due, clock::now_ms()))
        .unwrap_or_else(|e| Err(e.into()));
    match done {
        Ok(Some(done)) => decided(core, id, &done),
        Ok(None) => {}
        Err(MarksError::Unavailable(why)) if !last => return Err((why, true)),
        Err(e) => {
            // Its target changed during the delay. The decision waits for the owner again.
            let due = due_at.to_string();
            let back = store
                .try_write(move |tx| decide::drop_delayed(tx, id, &due))
                .map_err(again)?
                .map_err(|e| (e.to_string(), true))?;
            if let Some(d) = back {
                tell(core, &d.product, d.minutes_id.as_deref(), false);
            }
            return Err((e.to_string(), false));
        }
    }
    Ok(())
}

/// Takes up the verdicts that waited when the core stopped. Call it from the event loop.
pub async fn resume_delays(core: Arc<Core>) {
    let shared = core.clone();
    let found = crate::blocking::spawn(move || {
        let store = shared.store().ok().flatten()?;
        store.read(|c| Ok(decide::delayed(c))).ok()?.ok()
    });
    for (id, due_at) in found.await.ok().flatten().unwrap_or_default() {
        apply_later(&core, id, due_at);
    }
}

async fn decision_undo(ctx: Ctx, p: DecisionUndoParams) -> Result<DecisionUndoResult, RpcError> {
    let id = p.decision;
    let (decision, waited, product) = write(&ctx, move |tx| {
        let waited = decide::undo(tx, id, clock::now_ms())?;
        let product = tx.query_row("select product from decisions where id = ?1", [id], |r| {
            r.get::<_, String>(0)
        })?;
        Ok((decide::get(tx, id)?, waited, product))
    })
    .await?;
    let (core, minutes) = (ctx.core.clone(), decision.minutes_id.clone());
    let agent = decision.kind == "reflection" && !waited;
    crate::blocking::spawn(move || {
        tell(&core, &product, minutes.as_deref(), agent);
        // Nobody heard of a verdict that still waited.
        if !waited {
            let note = format!("The owner took the verdict on decision {id} back. It waits again.");
            crate::threads::note(&core, &product, &note);
        }
    })
    .await
    .map_err(join)?;
    Ok(DecisionUndoResult { decision })
}

async fn decision_add(ctx: Ctx, p: DecisionAddParams) -> Result<DecisionAddResult, RpcError> {
    let (text, why) = (p.text.trim().to_string(), p.why.trim().to_string());
    if text.is_empty() || why.is_empty() {
        return Err(rpc(MarksError::Invalid(
            "A decision needs a text and a why.".into(),
        )));
    }
    let action = p.action.map(|a| a.trim().to_string());
    known_product(&ctx, p.product.clone()).await?;
    let product = p.product;
    let agent = p
        .agent
        .map(|a| a.trim().to_string())
        .filter(|a| !a.is_empty());
    let note_text = text.clone();
    let id = {
        let product = product.clone();
        write(&ctx, move |tx| {
            if let Some(agent) = &agent
                && let Err(e) = agents::resolve(tx, &product, agent)
            {
                return Err(MarksError::Invalid(e.to_string()));
            }
            decide::add(
                tx,
                &product,
                &text,
                &why,
                action.as_deref(),
                agent.as_deref(),
            )
        })
        .await?
    };
    changed(&ctx, &product, "decision");
    desk_note(
        &ctx,
        &product,
        format!("The owner added the pending decision {id}: {note_text}"),
    )
    .await;
    Ok(DecisionAddResult { id })
}

async fn decision_archived(
    ctx: Ctx,
    p: DecisionArchivedParams,
) -> Result<DecisionArchivedResult, RpcError> {
    crate::blocking::spawn(move || {
        registry(&ctx.core)?.product(&p.product).map_err(agency)?;
        let store = open_store(&ctx.core)?;
        let rows = store
            .read(|c| agentsi_store::read::archived_decisions(c, &p.product))
            .map_err(|e| rpc(e.into()))?;
        Ok(DecisionArchivedResult {
            decisions: rows
                .into_iter()
                .map(|d| ArchivedDecision {
                    id: d.id,
                    kind: d.kind,
                    minutes_id: d.minutes_id,
                    text: d.text,
                    why: d.why,
                    action: d.action,
                    status: d.status,
                })
                .collect(),
        })
    })
    .await
    .map_err(join)?
}

async fn decision_get(ctx: Ctx, p: DecisionGetParams) -> Result<DecisionGetResult, RpcError> {
    crate::blocking::spawn(move || {
        registry(&ctx.core)?.product(&p.product).map_err(agency)?;
        let store = open_store(&ctx.core)?;
        let (product, ids) = (p.product.clone(), p.ids.clone());
        let (rows, records) = store
            .read(move |c| {
                Ok((
                    agentsi_store::read::decisions_by_id(c, &product, &ids)?,
                    agentsi_store::read::archived(c, &product)?,
                ))
            })
            .map_err(|e| rpc(e.into()))?;
        let archived: Vec<String> = records
            .into_iter()
            .filter(|r| r.kind == "decision")
            .map(|r| r.reference)
            .collect();
        let found: Vec<agentsi_store::read::Decision> = p
            .ids
            .iter()
            .filter_map(|id| rows.iter().find(|d| d.id == *id).cloned())
            .collect();
        let decisions = store
            .read(move |c| {
                Ok(found
                    .into_iter()
                    .map(|d| {
                        let hidden = archived.contains(&d.id.to_string());
                        decide::info(c, d, hidden)
                    })
                    .collect::<marks::Result<Vec<_>>>())
            })
            .map_err(|e| rpc(e.into()))?
            .map_err(rpc)?;
        Ok(DecisionGetResult { decisions })
    })
    .await
    .map_err(join)?
}

async fn archive_change(
    ctx: Ctx,
    p: ArchiveParams,
    archive: bool,
) -> Result<ArchiveResult, RpcError> {
    known_product(&ctx, p.product.clone()).await?;
    let (kind, id) = (p.kind, p.id.clone());
    let product = p.product.clone();
    write(&ctx, move |tx| {
        archive_records::change(tx, &product, kind, id.as_deref(), archive)
    })
    .await?;
    changed(&ctx, &p.product, kind.as_str());
    if let (ArchiveKind::Decision, Some(Ok(id))) = (kind, p.id.as_ref().map(|id| id.parse())) {
        // A verdict that waited is gone, and the card in its conversation shows that.
        let core = ctx.core.clone();
        crate::blocking::spawn(move || {
            let found = open_store(&core)?
                .read(|c| agentsi_store::read::decision_by_id(c, id))
                .map_err(|e| rpc(e.into()))?;
            if let Some(minutes) = found.and_then(|d| d.minutes_id) {
                crate::threads::card_changed(&core, &minutes);
            }
            Ok::<_, RpcError>(())
        })
        .await
        .map_err(join)??;
    }
    let verb = if archive { "archived" } else { "restored" };
    let what = match &p.id {
        Some(id) => format!("{} {id}", kind.as_str()),
        None => format!("the {}", kind.as_str()),
    };
    desk_note(&ctx, &p.product, format!("The owner {verb} {what}.")).await;
    Ok(ArchiveResult {
        product: p.product,
        kind: p.kind,
        id: p.id,
    })
}

async fn archive_archive(ctx: Ctx, p: ArchiveParams) -> Result<ArchiveResult, RpcError> {
    archive_change(ctx, p, true).await
}

async fn archive_restore(ctx: Ctx, p: ArchiveParams) -> Result<ArchiveResult, RpcError> {
    archive_change(ctx, p, false).await
}
