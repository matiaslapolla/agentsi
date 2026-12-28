//! `learning.*`: what an agent learned in a project, and the changes of the owner. The logic is
//! in `agentsi_agency::reflect`.

use super::{Ctx, Router};
use crate::state::Core;
use crate::threads::{known_product, open_store, registry, rpc_store};
use agentsi_agency::knowledge::index_product;
use agentsi_agency::reflect::{self, learned, memory};
use agentsi_agency::{agents, clock};
use agentsi_proto::RpcError;
use agentsi_proto::core_api::Empty;
use agentsi_proto::events::{DataChanged, DataChangedParams};
use agentsi_proto::learning_api::{
    LearningDelete, LearningEdit, LearningGet, LearningResult, LearningSet,
};
use agentsi_proto::rpc::ErrorKind;
use agentsi_store::{learning, read};
use rusqlite::Transaction;
use std::sync::Arc;

pub fn register(r: Router) -> Router {
    r.add(LearningGet, |ctx, p| {
        work(ctx, move |core| get(core, &p.product, &p.agent))
    })
    .add(LearningEdit, |ctx, p| {
        work(ctx, move |core| {
            let (product, agent) = (p.product.clone(), p.agent.clone());
            write(core, &p.product, &p.agent, move |tx| {
                let at = clock::iso(clock::now_ms());
                memory::edit_item(tx, &product, &agent, &p.item, &p.text, &at)
            })?;
            get(core, &p.product, &p.agent)
        })
    })
    .add(LearningDelete, |ctx, p| {
        work(ctx, move |core| {
            let (product, agent) = (p.product.clone(), p.agent.clone());
            write(core, &p.product, &p.agent, move |tx| {
                let at = clock::iso(clock::now_ms());
                memory::retire_item(tx, &product, &agent, &p.item, DELETED, &at).map(drop)
            })?;
            get(core, &p.product, &p.agent)
        })
    })
    .add(LearningSet, |ctx, p| {
        work(ctx, move |core| {
            let (product, agent) = (p.product.clone(), p.agent.clone());
            write(core, &p.product, &p.agent, move |tx| {
                let at = clock::iso(clock::now_ms());
                Ok(learning::set(tx, &product, &agent, p.on, &at)?)
            })?;
            Ok(Empty {})
        })
    })
}

/// Why the item is not used any more, for the present Memory screen.
const DELETED: &str = "Deleted by the owner";

async fn work<T: Send + 'static>(
    ctx: Ctx,
    f: impl FnOnce(&Arc<Core>) -> Result<T, RpcError> + Send + 'static,
) -> Result<T, RpcError> {
    crate::blocking::spawn(move || f(&ctx.core))
        .await
        .map_err(|e| RpcError::internal(e.to_string()))?
}

/// The project, and an agent that exists there or that left its memory there.
fn known(core: &Core, product: &str, agent: &str) -> Result<(), RpcError> {
    known_product(core, product)?;
    let found = open_store(core)?
        .read(|c| {
            Ok(agents::find(c, product, agent)?.is_some()
                || agents::find(c, agents::ALL, agent)?.is_some()
                || read::memory_agents(c, product)?.iter().any(|a| a == agent))
        })
        .map_err(rpc_store)?;
    if found {
        return Ok(());
    }
    Err(RpcError::new(
        ErrorKind::NotFound,
        format!("There is no agent \"{agent}\" in this project."),
        "Use agents.list for the agents of the project.",
    ))
}

fn get(core: &Core, product: &str, agent: &str) -> Result<LearningResult, RpcError> {
    known(core, product, agent)?;
    open_store(core)?
        .read(|c| learned::get(c, product, agent))
        .map_err(rpc_store)
}

/// Runs one write, and lets the search follow it before the answer: an agent must not find what
/// the owner just took away.
fn write(
    core: &Core,
    product: &str,
    agent: &str,
    f: impl FnOnce(&Transaction) -> reflect::Result<()> + Send + 'static,
) -> Result<(), RpcError> {
    known(core, product, agent)?;
    let store = open_store(core)?;
    store.try_write(f).map_err(rpc_store)?.map_err(rpc)?;
    let registry = registry(core)?;
    if let Ok(product) = registry.product(product)
        && let Err(e) = index_product(&store, product, false)
    {
        eprintln!("core: the index of {} was not updated: {e}", product.id);
    }
    core.publish::<DataChanged>(&DataChangedParams {
        product: product.to_string(),
        kind: "memory".into(),
    });
    Ok(())
}

fn rpc(e: reflect::Error) -> RpcError {
    use reflect::Error as E;
    let again = "Read what the agent learned again.";
    match e {
        E::NotFound(m) => RpcError::new(ErrorKind::NotFound, m, again),
        E::Conflict(m) => RpcError::new(ErrorKind::Conflict, m, again),
        E::Invalid(m) => RpcError::invalid_params(m),
        E::Agency(_) | E::Failed(_) => RpcError::internal(e.to_string()),
    }
}
