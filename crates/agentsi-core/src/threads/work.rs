//! The mode of a conversation, its work copy, and what happens with the changes in it. Spec:
//! `docs/specs/redesign-c2-permissions.md`.

use super::items::{self, Put};
use super::run::{claim_queue, go, next_waiting};
use super::{ask, changed, manage, open_store, registry, resolve, row, rpc_store, sync};
use crate::state::{Core, lock};
use agentsi_agency::agents::Agent;
use agentsi_agency::permit;
use agentsi_agency::provider::Access;
use agentsi_agency::sandbox::{self, Mask};
use agentsi_agency::story::record::slug;
use agentsi_agency::worktrees::{self, Applied, Copy, Repo};
use agentsi_proto::permission_api::{
    Mode, ThreadsApplyParams, ThreadsApplyResult, ThreadsChangesResult, ThreadsModeResult,
    WorkCopy, WorkLeft,
};
use agentsi_proto::rpc::{ErrorKind, RpcError};
use agentsi_proto::threads_api::{ThreadItem, ThreadView};
use agentsi_store::permissions::{self, Work};
use agentsi_store::threads::{self as rows, Thread};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Where the agent of a conversation works, and what it may do there.
#[derive(Debug, Clone)]
pub(super) struct Place {
    pub cwd: PathBuf,
    pub mode: Mode,
    /// The root of the work copy, in a mode that works.
    pub copy: Option<PathBuf>,
    /// What a command can only read, and what it cannot read.
    pub protected: Vec<PathBuf>,
    pub hidden: Mask,
}

impl Place {
    pub fn access(&self) -> Access {
        if self.mode.works() {
            Access::Ask
        } else {
            Access::Read
        }
    }
}

fn conflict(text: impl Into<String>, hint: &str) -> RpcError {
    RpcError::new(ErrorKind::Conflict, text, hint)
}

fn failed(e: worktrees::Error) -> RpcError {
    match e {
        worktrees::Error::Changed(m) => conflict(m, "Read threads.changes again."),
        worktrees::Error::Failed(m) => RpcError::new(ErrorKind::Unavailable, m, ""),
    }
}

/// The mode that counts for a conversation: the stricter one of the owner and of the agent.
fn mode_of(row: &Thread, agent: &Agent) -> Mode {
    let c = &agent.content;
    permit::mode_view(Mode::parse(&row.mode), c.access, &c.name).now
}

/// The mode at this moment. The strictest one when nobody can tell.
pub(super) fn mode_now(core: &Core, id: &str) -> Mode {
    let read = || {
        let store = open_store(core)?;
        let row = row(&store, id)?;
        let agent = resolve(&store, &row.product, &row.agent)?;
        Ok::<_, RpcError>(mode_of(&row, &agent))
    };
    read().unwrap_or_default()
}

fn folder_of(core: &Core, product: &str) -> Result<PathBuf, RpcError> {
    registry(core)?
        .product(product)
        .ok()
        .and_then(|p| p.paths.first().map(PathBuf::from))
        .ok_or_else(|| {
            RpcError::new(
                ErrorKind::Unavailable,
                "This project has no folder.",
                "Add a folder to the project.",
            )
        })
}

fn stored(core: &Core, id: &str) -> Result<Option<Work>, RpcError> {
    open_store(core)?
        .read(|c| permissions::work(c, id))
        .map_err(rpc_store)
}

fn keep(core: &Core, id: &str, work: Option<Work>) -> Result<(), RpcError> {
    let (thread, at) = (id.to_string(), crate::clock::iso_now());
    open_store(core)?
        .write(move |tx| permissions::set_work(tx, &thread, work.as_ref(), &at))
        .map_err(rpc_store)
}

pub(super) fn shown(work: &Work) -> WorkCopy {
    WorkCopy {
        path: work.path.clone(),
        branch: work.branch.clone(),
        not_in_copy: work.not_in_copy,
    }
}

fn open(folder: &Path, work: &Work) -> worktrees::Result<Copy> {
    Copy::reopen(
        Repo::open(folder)?,
        PathBuf::from(&work.path),
        work.branch.clone(),
        work.base.clone(),
    )
}

/// The place for the next message. In a mode that works, it makes the work copy when there is
/// none. A conversation with changes in its copy also reads there, so the agent sees its work.
pub(super) fn place(
    core: &Core,
    row: &Thread,
    agent: &Agent,
    folder: &Path,
    socket: &str,
) -> Result<Place, RpcError> {
    let mode = mode_of(row, agent);
    let work = stored(core, &row.id)?;
    let reads = |cwd: PathBuf| Place {
        cwd,
        mode: Mode::Read,
        copy: None,
        protected: Vec::new(),
        hidden: Mask::default(),
    };
    if !mode.works() {
        // Without a change of its own, the agent reads the present files of the owner.
        let copy = work
            .and_then(|w| open(folder, &w).ok())
            .filter(|c| c.unmerged().is_ok_and(|n| n > 0));
        return Ok(reads(copy.map_or_else(|| folder.into(), |c| c.cwd())));
    }
    let copy = match work {
        Some(work) => open(folder, &work).map_err(failed)?,
        None => make(core, row, folder)?,
    };
    let cwd = copy.cwd();
    let root = agentsi_store::paths::data_root(None).map_err(rpc_store)?;
    Ok(Place {
        cwd,
        mode,
        protected: vec![copy.repo.common.clone(), copy.path.join(".git")],
        hidden: sandbox::conversation_mask(
            &copy.repo.top,
            &sandbox::home(),
            &root,
            Path::new(socket),
        ),
        copy: Some(copy.path),
    })
}

fn make(core: &Core, row: &Thread, folder: &Path) -> Result<Copy, RpcError> {
    let repo = Repo::open(folder).map_err(failed)?;
    let not_in_copy = repo.uncommitted().map_err(failed)?;
    let from = repo.branch();
    let short: String = row.id.chars().filter(|c| *c != '-').take(12).collect();
    let title = slug(row.title.as_deref().unwrap_or_default());
    let title: String = title.chars().take(40).collect();
    let name = [title.trim_matches('-'), &short]
        .into_iter()
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let path = worktrees::place(&row.product, &short).map_err(failed)?;
    let copy = Copy::create(repo, path, format!("agentsi/{name}")).map_err(failed)?;
    let work = Work {
        path: copy.path.to_string_lossy().into_owned(),
        branch: copy.branch.clone(),
        base: copy.base.clone(),
        not_in_copy,
    };
    if let Err(e) = keep(core, &row.id, Some(work)) {
        // It is new and has no change, so nothing gets lost.
        let _ = copy.remove();
        return Err(e);
    }
    let text = format!(
        "The agent works in a copy of {}, on the branch {}. Your folder does not change until \
         you apply the changes.{}",
        from.as_deref().unwrap_or("the present commit"),
        copy.branch,
        worktrees::left_out(not_in_copy).map_or(String::new(), |t| format!(" {t}"))
    );
    let mut inner = lock(&core.threads.inner);
    let deleted = inner.slot(row).deleted;
    let added = items::add(
        core,
        &mut inner,
        &row.id,
        &ThreadItem::Info { text },
        Put::default(),
    );
    if deleted || added.is_err() {
        // The owner deleted the conversation in the meantime.
        let _ = copy.remove();
        keep(core, &row.id, None)?;
    }
    added?;
    changed(core, &inner, &row.id);
    Ok(copy)
}

/// Chooses the mode. A stricter one counts at once.
pub fn set_mode(core: &Core, id: &str, mode: Mode) -> Result<ThreadsModeResult, RpcError> {
    let store = open_store(core)?;
    let row = row(&store, id)?;
    let agent = resolve(&store, &row.product, &row.agent)?;
    let content = &agent.content;
    let view = permit::mode_view(mode, content.access, &content.name);
    if !view.can.contains(&mode) {
        return Err(conflict(
            view.why.unwrap_or_default(),
            "Choose a mode of `mode.can`.",
        ));
    }
    let folder = if mode.works() {
        let folder = worktrees::check(&folder_of(core, &row.product)?);
        if let Some(problem) = folder.problem {
            return Err(RpcError::new(ErrorKind::Unavailable, problem, ""));
        }
        Some(folder)
    } else {
        None
    };
    let thread = id.to_string();
    store
        .write(move |tx| rows::set_mode(tx, &thread, mode.key()))
        .map_err(rpc_store)?;
    let mut inner = lock(&core.threads.inner);
    if !mode.works() {
        ask::deny_all(core, &mut inner, id);
    }
    changed(core, &inner, id);
    drop(inner);
    Ok(ThreadsModeResult {
        thread: manage::view_of(core, id)?,
        folder,
    })
}

/// Keeps the messages of a conversation out while its files change. They wait in the queue.
struct Hold<'a> {
    core: &'a Arc<Core>,
    id: String,
    /// The queue before. A message that came in the meantime goes on by itself.
    queued: u32,
}

impl<'a> Hold<'a> {
    fn take(core: &'a Arc<Core>, row: &Thread) -> Result<Hold<'a>, RpcError> {
        let mut inner = lock(&core.threads.inner);
        let slot = inner.slot(row);
        if slot.is_busy() || slot.deleted {
            return Err(RpcError::new(
                ErrorKind::Busy,
                "This conversation runs.",
                "Wait for its end, or stop it.",
            ));
        }
        slot.sending = true;
        Ok(Hold {
            core,
            id: row.id.clone(),
            queued: row.queued,
        })
    }

    /// Ends the program of the conversation, so nothing writes into the copy.
    fn end_program(&self) -> Result<(), RpcError> {
        let mut inner = lock(&self.core.threads.inner);
        inner.end(&self.id);
        sync(self.core, &mut inner, &self.id);
        manage::wait_ended(self.core, inner, std::slice::from_ref(&self.id)).map(drop)
    }
}

impl Drop for Hold<'_> {
    fn drop(&mut self) {
        let more = open_store(self.core)
            .and_then(|s| row(&s, &self.id))
            .is_ok_and(|r| r.queued > self.queued && r.archived_at.is_none());
        let goes_on = {
            let mut inner = lock(&self.core.threads.inner);
            if let Some(slot) = inner.slots.get_mut(&self.id) {
                slot.sending = false;
            }
            let goes_on = more && claim_queue(self.core, &mut inner, &self.id);
            sync(self.core, &mut inner, &self.id);
            goes_on
        };
        if goes_on {
            go(self.core, &self.id);
        } else {
            // Its process can be at rest again, and it was no place for the line until now.
            next_waiting(self.core);
        }
    }
}

pub fn changes(core: &Core, id: &str) -> Result<ThreadsChangesResult, RpcError> {
    let row = row(&*open_store(core)?, id)?;
    let Some(work) = stored(core, id)? else {
        return Ok(ThreadsChangesResult {
            work: None,
            version: String::new(),
            files: Vec::new(),
            diff: String::new(),
            diff_cut: false,
            into: None,
            problem: None,
        });
    };
    let copy = match open(&folder_of(core, &row.product)?, &work) {
        Ok(copy) => copy,
        Err(e) if !Path::new(&work.path).exists() => {
            return Ok(ThreadsChangesResult {
                work: Some(shown(&work)),
                version: String::new(),
                files: Vec::new(),
                diff: String::new(),
                diff_cut: false,
                into: None,
                problem: Some(e.to_string()),
            });
        }
        Err(e) => return Err(failed(e)),
    };
    let found = copy.changes().map_err(failed)?;
    Ok(ThreadsChangesResult {
        work: Some(shown(&work)),
        version: found.version,
        files: found.files,
        diff: found.diff,
        diff_cut: found.diff_cut,
        into: copy.repo.branch(),
        problem: copy.problem(),
    })
}

fn no_copy() -> RpcError {
    conflict(
        "This conversation has no changes.",
        "Read threads.changes again.",
    )
}

/// Two merges into one folder at the same time could each see the state of the other.
static MERGES: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub fn apply(core: &Arc<Core>, p: &ThreadsApplyParams) -> Result<ThreadsApplyResult, RpcError> {
    let id = p.thread.as_str();
    let row = row(&*open_store(core)?, id)?;
    let hold = Hold::take(core, &row)?;
    hold.end_program()?;
    let mut work = stored(core, id)?.ok_or_else(no_copy)?;
    let folder = folder_of(core, &row.product)?;
    let title = row.title.as_deref().unwrap_or("Work of an agent");
    let done = {
        let _one = lock(&MERGES);
        let mut copy = open(&folder, &work).map_err(failed)?;
        let done = copy
            .apply(&p.version, &p.into, title, &row.agent)
            .map_err(failed)?;
        work.base = copy.base;
        done
    };
    Ok(match done {
        Applied::Merged(commit) => {
            work.not_in_copy = 0;
            let branch = p.into.clone();
            keep(core, id, Some(work))?;
            items::note_here(
                core,
                id,
                &format!("The owner merged your changes into {branch}. Your copy has them too."),
            );
            changed(core, &lock(&core.threads.inner), id);
            ThreadsApplyResult::Applied { commit, branch }
        }
        Applied::Conflict(files) => ThreadsApplyResult::Conflict { files },
        Applied::NotCommitted(files) => ThreadsApplyResult::NotCommitted { files },
    })
}

pub fn discard(core: &Arc<Core>, id: &str, version: &str) -> Result<ThreadView, RpcError> {
    let row = row(&*open_store(core)?, id)?;
    let hold = Hold::take(core, &row)?;
    let work = stored(core, id)?.ok_or_else(no_copy)?;
    hold.end_program()?;
    let folder = folder_of(core, &row.product)?;
    if !Path::new(&work.path).exists() && version.is_empty() {
        // Somebody deleted the folder and the branch, so there is nothing to look at.
        if open(&folder, &work).is_ok() {
            return Err(conflict(
                "The work copy is there again.",
                "Read threads.changes again.",
            ));
        }
    } else {
        let copy = open(&folder, &work).map_err(failed)?;
        copy.discard(version).map_err(failed)?;
    }
    keep(core, id, None)?;
    items::note_here(
        core,
        id,
        "The owner discarded your changes and your copy. The project is as before.",
    );
    changed(core, &lock(&core.threads.inner), id);
    drop(hold);
    manage::view_of(core, id)
}

/// Moves a conversation to the archive. A work copy with nothing to lose goes.
pub fn archive(core: &Arc<Core>, id: &str) -> Result<(ThreadView, WorkLeft), RpcError> {
    let row = row(&*open_store(core)?, id)?;
    let left = match stored(core, id)? {
        None => WorkLeft::None,
        Some(work) => {
            let hold = Hold::take(core, &row).map_err(|_| manage::runs())?;
            hold.end_program()?;
            tidy(
                core,
                &row,
                &work,
                "It stays, and you can restore the conversation.",
            )
        }
    };
    if left == WorkLeft::Removed {
        keep(core, id, None)?;
    }
    Ok((manage::archive(core, id, true)?, left))
}

/// Removes a work copy that has nothing to lose, and keeps any other one.
fn tidy(core: &Core, row: &Thread, work: &Work, then: &str) -> WorkLeft {
    let kept = |why: String| WorkLeft::Kept {
        work: shown(work),
        message: format!("{why} {then}"),
    };
    let copy = folder_of(core, &row.product)
        .map_err(|e| e.message)
        .and_then(|f| open(&f, work).map_err(|e| e.to_string()));
    let looked = copy.and_then(|c| Ok((c.unmerged().map_err(|e| e.to_string())?, c)));
    match looked {
        Ok((0, copy)) => match copy.remove() {
            Ok(()) => WorkLeft::Removed,
            Err(e) => kept(e.to_string()),
        },
        Ok((n, _)) => kept(lost(n)),
        Err(why) => kept(format!("AgentSI cannot look at the work copy: {why}")),
    }
}

fn lost(n: u32) -> String {
    match n {
        1 => "The work copy has changes in 1 file that are not in your branch.".into(),
        n => format!("The work copy has changes in {n} files that are not in your branch."),
    }
}

/// Deletes the work copy before its conversation goes. `agreed` is the version of the changes
/// that the owner agreed to lose. The error means that nothing is deleted.
pub(super) fn drop_copy(
    core: &Core,
    row: &Thread,
    agreed: Option<&str>,
) -> Result<WorkLeft, RpcError> {
    let Some(work) = stored(core, &row.id)? else {
        return Ok(WorkLeft::None);
    };
    let folder = folder_of(core, &row.product);
    let copy = folder.and_then(|f| open(&f, &work).map_err(failed));
    if let (Ok(copy), Some(version)) = (&copy, agreed) {
        copy.discard(version).map_err(failed)?;
        return Ok(WorkLeft::Removed);
    }
    if let Ok(copy) = &copy {
        may_go(copy)?;
    }
    Ok(tidy(
        core,
        row,
        &work,
        "It stays on the disk with its branch.",
    ))
}

/// A copy that nobody can look at stays on the disk, so it does not stop a delete.
fn may_go(copy: &Copy) -> Result<(), RpcError> {
    match copy.unmerged() {
        Ok(0) | Err(_) => Ok(()),
        Ok(n) => Err(conflict(
            lost(n),
            "Apply them, or delete the conversation with `discard`.",
        )),
    }
}

/// The first look of a delete, before it stops the run.
pub(super) fn can_delete(core: &Core, row: &Thread) -> Result<(), RpcError> {
    let Some(work) = stored(core, &row.id)? else {
        return Ok(());
    };
    match folder_of(core, &row.product).and_then(|f| open(&f, &work).map_err(failed)) {
        Ok(copy) => may_go(&copy),
        Err(_) => Ok(()),
    }
}
