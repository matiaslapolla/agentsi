//! The `activity` namespace: the record of a project, the lines of the sidebar, the open of a
//! project and the GitHub switch. Spec: `docs/specs/redesign-l1-activity.md`.

use super::{Ctx, Router};
use crate::activity::{self, github};
use crate::state::Core;
use agentsi_agency::activity::entry;
use agentsi_agency::registry::Registry;
use agentsi_proto::RpcError;
use agentsi_proto::activity_api::{
    ActivityEntry, ActivityLines, ActivityLinesResult, ActivityList, ActivityListParams,
    ActivityListResult, ActivityOpen, ActivityOpenParams, ActivityOpenResult, ActivitySettings,
    ActivitySettingsParams, ActivitySettingsResult, GithubState, PAGE, PAGE_MAX,
};
use agentsi_proto::core_api::Empty;
use agentsi_proto::rpc::ErrorKind;
use agentsi_store::Store;
use agentsi_store::activity as store;
use std::sync::Arc;

pub fn register(r: Router) -> Router {
    r.add(ActivityList, list)
        .add(ActivityLines, lines)
        .add(ActivityOpen, open)
        .add(ActivitySettings, settings)
}

fn unavailable(m: impl ToString) -> RpcError {
    RpcError::new(
        ErrorKind::Unavailable,
        m.to_string(),
        "Set AGENTSI_HOME to the data root. It holds agentsi.config.json and agentsi.db.",
    )
}

fn registry() -> Result<Registry, RpcError> {
    let root = agentsi_store::paths::data_root(None).map_err(unavailable)?;
    Registry::load(&root).map_err(unavailable)
}

fn check_product(registry: &Registry, id: &str) -> Result<(), RpcError> {
    registry.product(id).map(|_| ()).map_err(|_| {
        RpcError::new(
            ErrorKind::NotFound,
            format!("Unknown product \"{id}\"."),
            "Use product.list for the products.",
        )
    })
}

/// The store, made when the database file does not exist yet. The watcher then reads each
/// repo, which is its first read.
fn database(core: &Core) -> Result<Arc<Store>, RpcError> {
    if let Some(db) = core.store().map_err(unavailable)? {
        return Ok(db);
    }
    let db = core.store_or_create().map_err(unavailable)?;
    core.git_watch.reload();
    Ok(db)
}

async fn run<T: Send + 'static>(
    ctx: Ctx,
    f: impl FnOnce(&Core) -> Result<T, RpcError> + Send + 'static,
) -> Result<T, RpcError> {
    crate::blocking::spawn(move || f(&ctx.core))
        .await
        .map_err(|e| RpcError::internal(e.to_string()))?
}

/// The place of an entry in the order of the record: its time and its id.
fn cursor(e: &ActivityEntry) -> String {
    format!("{} {}", e.at, e.id)
}

async fn list(ctx: Ctx, p: ActivityListParams) -> Result<ActivityListResult, RpcError> {
    run(ctx, move |core| {
        check_product(&registry()?, &p.product)?;
        let before = match &p.before {
            None => None,
            Some(text) => Some(
                text.split_once(' ')
                    .and_then(|(at, id)| Some((at.to_string(), id.parse::<i64>().ok()?)))
                    .ok_or_else(|| RpcError::invalid_params("before is not the next of a page."))?,
            ),
        };
        let limit = p.limit.unwrap_or(PAGE).clamp(1, PAGE_MAX);
        let db = database(core)?;
        let (rows, agents) = db
            .read(|c| {
                let kinds: Vec<&str> = p.types.iter().map(|t| t.as_str()).collect();
                let rows = store::page(
                    c,
                    &p.product,
                    &kinds,
                    p.agent.as_deref(),
                    before.as_ref().map(|(at, id)| (at.as_str(), *id)),
                    // One more, to know whether a page follows.
                    limit + 1,
                )?;
                Ok((rows, store::agents(c, &p.product)?))
            })
            .map_err(unavailable)?;
        let more = rows.len() > limit as usize;
        let entries: Vec<ActivityEntry> = rows
            .into_iter()
            .take(limit as usize)
            .filter_map(entry)
            .collect();
        let next = entries.last().filter(|_| more).map(cursor);
        Ok(ActivityListResult {
            entries,
            next,
            agents,
        })
    })
    .await
}

async fn lines(ctx: Ctx, _: Empty) -> Result<ActivityLinesResult, RpcError> {
    run(ctx, |core| {
        let registry = registry()?;
        database(core)?;
        Ok(ActivityLinesResult {
            lines: registry
                .products
                .iter()
                .map(|p| activity::shown_line(core, &p.id))
                .collect(),
        })
    })
    .await
}

async fn open(ctx: Ctx, p: ActivityOpenParams) -> Result<ActivityOpenResult, RpcError> {
    run(ctx, move |core| {
        check_product(&registry()?, &p.product)?;
        let db = database(core)?;
        if !activity::github_on(&db).map_err(unavailable)? {
            return Ok(ActivityOpenResult {
                github: GithubState::Off,
            });
        }
        let github = activity::github_state(core, &p.product);
        core.activity.github.send(github::Msg::Open(p.product));
        Ok(ActivityOpenResult { github })
    })
    .await
}

async fn settings(ctx: Ctx, p: ActivitySettingsParams) -> Result<ActivitySettingsResult, RpcError> {
    run(ctx, move |core| {
        let db = database(core)?;
        if let Some(on) = p.github {
            db.write(move |tx| store::set_state(tx, "", "github", if on { "on" } else { "off" }))
                .map_err(unavailable)?;
            core.activity.github.send(github::Msg::Switch(on));
        }
        Ok(ActivitySettingsResult {
            github: activity::github_on(&db).map_err(unavailable)?,
        })
    })
    .await
}
