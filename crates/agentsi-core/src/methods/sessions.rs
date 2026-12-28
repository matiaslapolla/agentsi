//! `sessions.*`: the sessions of Claude Code and Codex of the owner, and `work.check`. The logic
//! is in `agentsi-agency`.

use super::{Ctx, Router};
use crate::state::Core;
use crate::threads::{known_product, open_store, registry, rpc_store, unknown_product};
use agentsi_agency::local_sessions::{self, Before, Places, Session};
use agentsi_agency::story::config::story_config;
use agentsi_agency::story::store::read_with;
use agentsi_agency::worktrees;
use agentsi_proto::RpcError;
use agentsi_proto::agents_api::ProviderId;
use agentsi_proto::path;
use agentsi_proto::rpc::ErrorKind;
use agentsi_proto::sessions_api::{
    LocalSession, SESSIONS_MAX, SESSIONS_PAGE, SessionsList, SessionsListParams,
    SessionsListResult, SessionsResume, SessionsResumeParams,
};
use agentsi_proto::terminal_api::{CreateParams, TerminalInfo};
use agentsi_proto::work_api::{Folder, WorkCheck, WorkCheckParams};
use agentsi_store::threads as rows;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub fn register(r: Router) -> Router {
    r.add(SessionsList, |ctx, p| work(ctx, move |c| list(c, &p)))
        .add(SessionsResume, |ctx, p| work(ctx, move |c| resume(c, &p)))
        .add(WorkCheck, |ctx, p| work(ctx, move |c| check(c, &p)))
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

fn folders(core: &Core, product: &str) -> Result<Vec<PathBuf>, RpcError> {
    let registry = registry(core)?;
    let product = registry
        .product(product)
        .map_err(|_| unknown_product(product))?;
    Ok(product.paths.iter().map(PathBuf::from).collect())
}

fn view(s: Session) -> LocalSession {
    LocalSession {
        id: s.id,
        provider: s.provider.into(),
        title: s.title,
        at: agentsi_agency::clock::iso(s.at),
        folder: s.folder.map(|f| f.to_string_lossy().into_owned()),
        branch: s.branch,
        problem: s.problem,
    }
}

fn list(core: &Core, p: &SessionsListParams) -> Result<SessionsListResult, RpcError> {
    let folders = folders(core, &p.product)?;
    let own = open_store(core)?
        .read(rows::provider_sessions)
        .map_err(rpc_store)?;
    let before: Option<Before> = match &p.before {
        None => None,
        Some(text) => Some(
            text.split_once('|')
                .and_then(|(at, id)| Some((at.parse().ok()?, id.to_string())))
                .ok_or_else(|| RpcError::invalid_params("`before` is not the `next` of a page."))?,
        ),
    };
    let limit = p.limit.unwrap_or(SESSIONS_PAGE).clamp(1, SESSIONS_MAX);
    let page = local_sessions::list(
        &Places::of_owner(),
        &folders,
        &own,
        before.as_ref(),
        limit as usize,
    );
    Ok(SessionsListResult {
        sessions: page.sessions.into_iter().map(view).collect(),
        next: page.next.map(|(at, id)| format!("{at}|{id}")),
        problems: page.problems,
    })
}

fn resume(core: &Arc<Core>, p: &SessionsResumeParams) -> Result<TerminalInfo, RpcError> {
    let folders = folders(core, &p.product)?;
    let gone = |text: String| RpcError::new(ErrorKind::Unavailable, text, "");
    // It also checks the id, which goes to a program as an argument.
    let found = local_sessions::find(&Places::of_owner(), &folders, p.provider, &p.id).ok_or_else(
        || {
            RpcError::new(
                ErrorKind::NotFound,
                "This session is not there any more.",
                "Read sessions.list again.",
            )
        },
    )?;
    if let Some(problem) = found.problem {
        return Err(gone(problem));
    }
    let folder = found
        .folder
        .ok_or_else(|| gone("The session does not say its folder.".into()))?;
    let program = match p.provider {
        ProviderId::Claude => path::claude().map_err(|_| "Claude Code is not installed."),
        ProviderId::Codex => path::codex().map_err(|_| "Codex is not installed."),
    }
    .map_err(|e| gone(e.into()))?;
    let mut argv = vec![program.to_string_lossy().into_owned()];
    argv.extend(local_sessions::resume_args(p.provider, &p.id, p.same));
    core.terminals.create(
        core,
        CreateParams {
            cwd: folder.to_string_lossy().into_owned(),
            argv,
            env: Default::default(),
            product: Some(p.product.clone()),
            cols: p.cols,
            rows: p.rows,
            scrollback_bytes: None,
        },
    )
}

fn check(core: &Core, p: &WorkCheckParams) -> Result<Folder, RpcError> {
    known_product(core, &p.product)?;
    let registry = registry(core)?;
    let product = registry
        .product(&p.product)
        .map_err(|_| unknown_product(&p.product))?;
    let stories = if p.stories {
        let store = open_store(core)?;
        let config = read_with(&store, |c| story_config(c, product));
        Some(
            config
                .map_err(|e| RpcError::new(ErrorKind::Unavailable, e.to_string(), ""))?
                .repo,
        )
    } else {
        None
    };
    Ok(match stories.as_ref().or(product.paths.first()) {
        Some(folder) => worktrees::check(Path::new(folder)),
        None => Folder {
            problem: Some("This project has no folder.".into()),
            ..Folder::default()
        },
    })
}
