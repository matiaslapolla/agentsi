//! `threads.*`: the conversations. The logic is in `crate::threads`.

use super::{Ctx, Router};
use crate::state::Core;
use crate::threads::{self, Source, compose};
use agentsi_proto::RpcError;
use agentsi_proto::core_api::Empty;
use agentsi_proto::permission_api::*;
use agentsi_proto::threads_api::*;
use std::sync::Arc;

pub fn register(r: Router) -> Router {
    r.add(ThreadsList, |ctx, p| {
        work(ctx, move |c| threads::list(c, &p))
    })
    .add(ThreadsSearch, |ctx, p| {
        work(ctx, move |c| {
            threads::search(c, &p.query, p.product.as_deref(), p.limit)
                .map(|threads| ThreadsSearchResult { threads })
        })
    })
    .add(ThreadsCreate, |ctx, p| {
        thread(ctx, move |c| {
            threads::create(c, &p.product, p.agent.as_deref())
        })
    })
    .add(ThreadsRename, |ctx, p| {
        thread(ctx, move |c| threads::rename(c, &p.thread, &p.title))
    })
    .add(ThreadsArchive, |ctx, p| {
        work(ctx, move |c| {
            threads::archive(c, &p.thread)
                .map(|(thread, work)| ThreadsArchiveResult { thread, work })
        })
    })
    .add(ThreadsRestore, |ctx, p| {
        thread(ctx, move |c| threads::restore(c, &p.thread))
    })
    .add(ThreadsDelete, |ctx, p| {
        work(ctx, move |c| {
            threads::delete(c, &p.thread, p.discard.as_deref())
                .map(|work| ThreadsDeleteResult { work })
        })
    })
    .add(ThreadsMode, |ctx, p| {
        work(ctx, move |c| threads::set_mode(c, &p.thread, p.mode))
    })
    .add(ThreadsPermissions, |ctx, p| {
        work(ctx, move |c| {
            threads::permissions(c, &p).map(|permissions| ThreadsPermissionsResult { permissions })
        })
    })
    .add(ThreadsPermissionAnswer, |ctx, p| {
        work(ctx, move |c| {
            threads::answer(c, &p.id, p.answer).map(|permission| PermissionResult { permission })
        })
    })
    .add(ThreadsAllowed, |ctx, p| {
        work(ctx, move |c| {
            threads::allowed(c, &p.thread).map(|allowed| ThreadsAllowedResult { allowed })
        })
    })
    .add(ThreadsAllowedRemove, |ctx, p| {
        work(ctx, move |c| threads::disallow(c, &p.thread, p.id))
    })
    .add(ThreadsChanges, |ctx, p| {
        work(ctx, move |c| threads::changes(c, &p.thread))
    })
    .add(ThreadsApply, |ctx, p| {
        work(ctx, move |c| threads::apply(c, &p))
    })
    .add(ThreadsDiscard, |ctx, p| {
        work(ctx, move |c| {
            threads::discard(c, &p.thread, &p.version).map(|thread| ThreadsDiscardResult { thread })
        })
    })
    .add(ThreadsConfigure, |ctx, p| {
        thread(ctx, move |c| {
            threads::configure(c, &p.thread, p.model, p.effort)
        })
    })
    .add(ThreadsGet, |ctx, p| work(ctx, move |c| threads::get(c, &p)))
    .add(ThreadsItem, |ctx, p| {
        work(ctx, move |c| threads::item(c, &p.thread, p.seq))
    })
    .add(ThreadsCheck, |ctx, p| {
        empty(ctx, move |c| {
            threads::store_checked(c, &p.thread, p.seq, p.checked)
        })
    })
    .add(ThreadsSend, |ctx, p| {
        work(ctx, move |c| {
            threads::send(c, &p.thread, p.message, Source::Composer)
        })
    })
    .add(ThreadsStop, |ctx, p| {
        work(ctx, move |c| {
            threads::view_of(c, &p.thread)?;
            Ok(ThreadsStopResult {
                stopped: threads::stop(c, &p.thread),
            })
        })
    })
    .add(ThreadsQueueEdit, |ctx, p| {
        queue(ctx, move |c| {
            threads::edit_queue(c, &p.thread, p.id, p.message)
        })
    })
    .add(ThreadsQueueOrder, |ctx, p| {
        queue(ctx, move |c| threads::order_queue(c, &p.thread, p.ids))
    })
    .add(ThreadsQueueRemove, |ctx, p| {
        queue(ctx, move |c| threads::remove_queued(c, &p.thread, p.id))
    })
    .add(ThreadsQueueClear, |ctx, p| {
        queue(ctx, move |c| threads::clear_queue(c, &p.thread))
    })
    .add(ThreadsQueueRun, |ctx, p| {
        empty(ctx, move |c| threads::queue_run(c, &p.thread, p.id))
    })
    .add(ThreadsDraft, |ctx, p| {
        empty(ctx, move |c| threads::set_draft(c, &p.thread, &p.message))
    })
    .add(ThreadsSuggest, |ctx, p| {
        work(ctx, move |c| {
            compose::suggest(c, &p).map(|items| ThreadsSuggestResult { items })
        })
    })
    .add(ThreadsImageAdd, |ctx, p| {
        work(ctx, move |c| {
            compose::add_image(c, &p.thread, &p.name, &p.data)
                .map(|attachment| ThreadsImageAddResult { attachment })
        })
    })
    .add(ThreadsImage, |ctx, p| {
        work(ctx, move |c| compose::image(c, &p.thread, &p.id))
    })
}

/// Runs `f` off the event loop.
async fn work<T: Send + 'static>(
    ctx: Ctx,
    f: impl FnOnce(&Arc<Core>) -> Result<T, RpcError> + Send + 'static,
) -> Result<T, RpcError> {
    crate::blocking::spawn(move || f(&ctx.core))
        .await
        .map_err(|e| RpcError::internal(e.to_string()))?
}

async fn thread(
    ctx: Ctx,
    f: impl FnOnce(&Arc<Core>) -> Result<ThreadView, RpcError> + Send + 'static,
) -> Result<ThreadResult, RpcError> {
    work(ctx, f).await.map(|thread| ThreadResult { thread })
}

async fn queue(
    ctx: Ctx,
    f: impl FnOnce(&Arc<Core>) -> Result<Vec<QueuedMessage>, RpcError> + Send + 'static,
) -> Result<QueueResult, RpcError> {
    work(ctx, f).await.map(|queue| QueueResult { queue })
}

async fn empty(
    ctx: Ctx,
    f: impl FnOnce(&Arc<Core>) -> Result<(), RpcError> + Send + 'static,
) -> Result<Empty, RpcError> {
    work(ctx, f).await.map(|()| Empty {})
}
