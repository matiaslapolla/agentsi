//! The git watcher: it sends `git.changed {product}` when the git summary of a product
//! changes. It watches each folder of a product that git does not ignore, one by one, and
//! `HEAD`, the index and the refs of its git folders, never `.git/objects`. It reads a summary
//! after a change of the tree, of `HEAD`, of the index or of a ref, at most once every 2 s for
//! each product. It sends the event only when the summary differs, so an idle repo wakes no
//! client. A product whose watches cannot all be added (the inotify limit) is read every
//! 10 s instead. With no subscriber of the `git` topic it reads no summary.
//!
//! For the activity record it also reads the refs of each repo of each product, after a change
//! of `HEAD` or of a ref, at most once every 2 s, and once when it starts to watch the repo.
//! For the other repos of a product it watches the git folders only.
//!
//! It waits for an event. It has a deadline only while a read waits for its gap or a product
//! is polled, so a core at rest does not wake it.
//! Specs: `docs/specs/agentsi-desktop-git-more.md`, `docs/specs/redesign-l1-activity.md`.

use crate::activity;
use crate::state::Core;
use agentsi_agency::files::{ignored, walker};
use agentsi_agency::gitpanel;
use agentsi_agency::registry::{self, Registry};
use agentsi_proto::core_api::Topic;
use agentsi_proto::events::{GitChanged, GitChangedParams};
use agentsi_proto::git_api::GitSummaryInfo;
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, OnceLock, Weak};
use std::time::{Duration, Instant};

/// The shortest time between two summary reads of one product.
pub const GAP: Duration = Duration::from_secs(2);
/// The time between two summary reads of a product the watcher cannot fully watch.
pub const POLL: Duration = Duration::from_secs(10);
enum Msg {
    Fs(Event),
    /// The registry or the database changed, or a client wants to see the repos.
    Reload,
    Stop,
}

/// How the core reaches the watcher. It never blocks.
#[derive(Default)]
pub struct Handle(OnceLock<mpsc::Sender<Msg>>);

impl Handle {
    pub fn reload(&self) {
        self.send(Msg::Reload);
    }

    fn send(&self, msg: Msg) {
        if let Some(tx) = self.0.get() {
            let _ = tx.send(msg);
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.send(Msg::Stop);
    }
}

/// A further repo of a product. The watcher reads its refs only.
struct Extra {
    root: PathBuf,
    git_dirs: Vec<PathBuf>,
}

struct Product {
    id: String,
    root: PathBuf,
    git_dirs: Vec<PathBuf>,
    watched: HashSet<PathBuf>,
    /// The folders of the tree that git ignores, next to a watched folder.
    ignored: HashSet<PathBuf>,
    poll: bool,
    last: Option<GitSummaryInfo>,
    dirty: bool,
    read_at: Instant,
    others: Vec<Extra>,
    /// The repos whose refs changed since the last read for the activity record.
    refs_dirty: BTreeSet<PathBuf>,
    scanned_at: Option<Instant>,
}

/// Starts the watcher on its own thread. It ends with the core.
pub fn start(core: &Arc<Core>) {
    let (send, inbox) = mpsc::channel();
    if core.git_watch.0.set(send.clone()).is_err() {
        return;
    }
    let core = Arc::downgrade(core);
    let spawned = std::thread::Builder::new()
        .name("git-watch".into())
        .spawn(move || run(core, send, inbox));
    if let Err(e) = spawned {
        eprintln!("core: no git watcher: {e}");
    }
}

/// What the watcher watches besides the repos: the registry file, and each path of a product
/// that is no repo that git can read yet. A path that does not exist is watched from its
/// nearest folder that does.
#[derive(Default)]
struct Around {
    registry: Option<PathBuf>,
    waiting: Vec<PathBuf>,
}

impl Around {
    /// True when the event means that the list of the repos can be another one now.
    fn changes_the_list(&self, e: &Event) -> bool {
        if matches!(e.kind, EventKind::Access(_)) {
            return false;
        }
        e.paths.iter().any(|path| {
            // The file, or a folder on the way to it.
            let registry = self.registry.as_ref().is_some_and(|f| f.starts_with(path));
            let repo = self.waiting.iter().any(|root| {
                let git = root.join(".git");
                root.starts_with(path) || *path == git || *path == git.join("HEAD")
            });
            registry || repo
        })
    }
}

/// Watches the nearest folder of `path` that exists.
fn watch_nearest(w: &mut RecommendedWatcher, path: &Path) {
    if let Some(folder) = path.ancestors().find(|a| a.is_dir()) {
        let _ = w.watch(folder, RecursiveMode::NonRecursive);
    }
}

fn run(core: Weak<Core>, send: mpsc::Sender<Msg>, inbox: mpsc::Receiver<Msg>) {
    let watcher = notify::recommended_watcher(move |e: notify::Result<Event>| {
        if let Ok(e) = e {
            let _ = send.send(Msg::Fs(e));
        }
    });
    let mut watcher = match watcher {
        Ok(w) => Some(w),
        Err(e) => {
            eprintln!("core: the git watcher reads each summary every 10 s: {e}");
            None
        }
    };
    let mut products: Vec<Product> = Vec::new();
    let mut around = Around::default();
    let mut reload = true;
    loop {
        if reload {
            reload = false;
            // Once more at most: a repo that git finished while the watches were added.
            if list(watcher.as_mut(), &mut products, &mut around) {
                list(watcher.as_mut(), &mut products, &mut around);
            }
            for p in &mut products {
                p.refs_dirty.insert(p.root.clone());
                p.refs_dirty.extend(p.others.iter().map(|o| o.root.clone()));
            }
        }
        let Some((listening, recording)) = core.upgrade().map(|c| {
            (
                c.has_subscriber(Topic::Git),
                c.has_subscriber(Topic::Activity),
            )
        }) else {
            return;
        };
        let first = match next_read(&products, listening, recording) {
            None => match inbox.recv() {
                Ok(msg) => Some(msg),
                Err(_) => return,
            },
            Some(wait) => match inbox.recv_timeout(wait) {
                Ok(msg) => Some(msg),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            },
        };
        let mut new_dirs = Vec::new();
        for msg in first.into_iter().chain(inbox.try_iter()) {
            match msg {
                Msg::Stop => return,
                Msg::Reload => reload = true,
                Msg::Fs(e) => {
                    reload |= around.changes_the_list(&e);
                    new_dirs.extend(mark(&mut products, &e));
                }
            }
        }
        for (i, dir) in new_dirs {
            let p = &mut products[i];
            if p.watched.contains(&dir) || p.ignored.contains(&dir) {
                continue;
            }
            if matches!(place(p, &dir), Place::Worktrees) {
                add(watcher.as_mut(), p, &dir, RecursiveMode::NonRecursive);
            } else if ignored(&dir) {
                p.ignored.insert(dir);
            } else {
                watch_tree(watcher.as_mut(), p, &dir);
                p.dirty = true;
            }
        }
        let Some(core) = core.upgrade() else {
            return;
        };
        // A polled product has no watch that would tell of its refs.
        if core.has_subscriber(Topic::Activity) {
            for p in products.iter_mut().filter(|p| p.poll) {
                if p.scanned_at.is_none_or(|t| t.elapsed() >= POLL) {
                    p.refs_dirty.insert(p.root.clone());
                }
            }
        }
        for p in products.iter_mut() {
            if !p.refs_dirty.is_empty() && p.scanned_at.is_none_or(|t| t.elapsed() >= GAP) {
                p.scanned_at = Some(Instant::now());
                for repo in std::mem::take(&mut p.refs_dirty) {
                    activity::scan(&core, &p.id, &repo);
                }
            }
        }
        if !core.has_subscriber(Topic::Git) {
            continue;
        }
        for p in products.iter_mut() {
            if p.poll && p.read_at.elapsed() >= POLL {
                p.dirty = true;
            }
        }
        for p in products
            .iter_mut()
            .filter(|p| p.dirty && p.read_at.elapsed() >= GAP)
        {
            p.dirty = false;
            p.read_at = Instant::now();
            // A read that fails keeps the last summary, so it sends nothing.
            let Ok(now) = gitpanel::summary(&p.root) else {
                continue;
            };
            if now != p.last {
                p.last = now;
                core.publish::<GitChanged>(&GitChangedParams {
                    product: p.id.clone(),
                });
            }
        }
    }
}

/// The time until the first read that waits, or `None` when only an event gives work.
fn next_read(products: &[Product], listening: bool, recording: bool) -> Option<Duration> {
    let polled = products.iter().filter(|p| recording && p.poll).map(|p| {
        p.scanned_at
            .map_or(Duration::ZERO, |t| POLL.saturating_sub(t.elapsed()))
    });
    let summaries = products.iter().filter(|_| listening).filter_map(|p| {
        let gap = p.dirty.then(|| GAP.saturating_sub(p.read_at.elapsed()));
        let poll = p.poll.then(|| POLL.saturating_sub(p.read_at.elapsed()));
        gap.into_iter().chain(poll).min()
    });
    let refs = products
        .iter()
        .filter(|p| !p.refs_dirty.is_empty())
        .map(|p| {
            p.scanned_at
                .map_or(Duration::ZERO, |t| GAP.saturating_sub(t.elapsed()))
        });
    summaries.chain(refs).chain(polled).min()
}

/// The id, the first path and the other paths of each product of the registry.
fn wanted() -> Vec<(String, PathBuf, Vec<PathBuf>)> {
    let Ok(root) = agentsi_store::paths::data_root(None) else {
        return Vec::new();
    };
    let Ok(registry) = Registry::load(&root) else {
        return Vec::new();
    };
    let real = |p: String| {
        let p = PathBuf::from(p);
        p.canonicalize().unwrap_or(p)
    };
    registry
        .products
        .into_iter()
        .filter_map(|p| {
            let mut paths = p.paths.into_iter().map(real);
            let first = paths.next()?;
            Some((p.id, first, paths.collect()))
        })
        .collect()
}

/// Reads the registry again, and adds the watches around the repos. True when a repo became
/// readable in the meantime, so the list is old already.
fn list(
    mut watcher: Option<&mut RecommendedWatcher>,
    products: &mut Vec<Product>,
    around: &mut Around,
) -> bool {
    let wanted = wanted();
    let paths: Vec<PathBuf> = wanted
        .iter()
        .flat_map(|(_, root, others)| std::iter::once(root).chain(others))
        .cloned()
        .collect();
    reconcile(watcher.as_deref_mut(), products, wanted);
    let Some(w) = watcher else {
        return false;
    };
    around.registry = agentsi_store::paths::data_root(None).ok().map(|d| {
        let d = d.canonicalize().unwrap_or(d);
        watch_nearest(w, &d);
        d.join(registry::FILE)
    });
    around.waiting = paths
        .into_iter()
        .filter(|path| {
            !products
                .iter()
                .any(|p| p.root == *path || p.others.iter().any(|o| o.root == *path))
        })
        .collect();
    for root in &around.waiting {
        // `git init` makes `.git` before `HEAD`.
        let git = root.join(".git");
        watch_nearest(w, if git.is_dir() { &git } else { root });
    }
    around
        .waiting
        .iter()
        .any(|root| root.join(".git").exists() && gitpanel::git_dirs(root).is_ok())
}

fn reconcile(
    mut watcher: Option<&mut RecommendedWatcher>,
    products: &mut Vec<Product>,
    wanted: Vec<(String, PathBuf, Vec<PathBuf>)>,
) {
    products.retain(|p| {
        let keep = wanted.iter().any(|(id, root, others)| {
            // A further path that is a repo now, or no more, makes the product new.
            let repos = others.iter().filter(|o| o.join(".git").exists());
            *id == p.id && *root == p.root && repos.eq(p.others.iter().map(|o| &o.root))
        });
        if !keep && let Some(w) = watcher.as_deref_mut() {
            for path in &p.watched {
                let _ = w.unwatch(path);
            }
        }
        keep
    });
    for (id, root, others) in wanted {
        if products.iter().any(|p| p.id == id) {
            continue;
        }
        let Ok(git_dirs) = gitpanel::git_dirs(&root) else {
            continue;
        };
        let others = others
            .into_iter()
            .filter(|root| root.join(".git").exists())
            .filter_map(|root| {
                let git_dirs = gitpanel::git_dirs(&root).ok()?;
                Some(Extra { root, git_dirs })
            })
            .collect();
        let mut p = Product {
            last: gitpanel::summary(&root).ok().flatten(),
            id,
            root: root.clone(),
            git_dirs,
            watched: HashSet::new(),
            ignored: HashSet::new(),
            poll: false,
            dirty: false,
            read_at: Instant::now(),
            others,
            refs_dirty: BTreeSet::new(),
            scanned_at: None,
        };
        watch_git(watcher.as_deref_mut(), &mut p);
        watch_tree(watcher.as_deref_mut(), &mut p, &root);
        products.push(p);
    }
}

/// Adds one watch. On a failure the product is polled, and the watches it has stay.
fn add(
    watcher: Option<&mut RecommendedWatcher>,
    p: &mut Product,
    path: &Path,
    mode: RecursiveMode,
) -> bool {
    if p.poll {
        return false;
    }
    if p.watched.contains(path) {
        return true;
    }
    let res = match watcher {
        Some(w) => w.watch(path, mode),
        None => Err(notify::Error::generic("no watcher")),
    };
    match res {
        Ok(()) => {
            p.watched.insert(path.to_path_buf());
            true
        }
        Err(e) => {
            eprintln!(
                "core: the git watcher reads the summary of {} every 10 s: {e}",
                p.root.display()
            );
            p.poll = true;
            false
        }
    }
}

/// Watches `HEAD`, the index, `packed-refs`, the refs and the worktree files of each git folder.
fn watch_git(mut watcher: Option<&mut RecommendedWatcher>, p: &mut Product) {
    let mut dirs = p.git_dirs.clone();
    dirs.extend(p.others.iter().flat_map(|o| o.git_dirs.clone()));
    for dir in dirs {
        add(watcher.as_deref_mut(), p, &dir, RecursiveMode::NonRecursive);
        let refs = dir.join("refs");
        if refs.is_dir() {
            add(watcher.as_deref_mut(), p, &refs, RecursiveMode::Recursive);
        }
        let worktrees = dir.join("worktrees");
        if worktrees.is_dir() {
            add(
                watcher.as_deref_mut(),
                p,
                &worktrees,
                RecursiveMode::NonRecursive,
            );
            for wt in subdirs(&worktrees) {
                add(watcher.as_deref_mut(), p, &wt, RecursiveMode::NonRecursive);
            }
        }
    }
}

/// Watches each folder under `start` that git does not ignore, and notes the ignored ones.
fn watch_tree(mut watcher: Option<&mut RecommendedWatcher>, p: &mut Product, start: &Path) {
    let dirs = tree_dirs(start);
    for d in &dirs {
        for sub in subdirs(d) {
            if !dirs.contains(&sub) && sub.file_name().is_some_and(|n| n != ".git") {
                p.ignored.insert(sub);
            }
        }
    }
    for d in &dirs {
        if !add(watcher.as_deref_mut(), p, d, RecursiveMode::NonRecursive) {
            break;
        }
    }
}

/// `start` and each folder under it that git does not ignore, with no `.git` folder.
fn tree_dirs(start: &Path) -> HashSet<PathBuf> {
    walker(start)
        .filter_entry(|e| e.file_type().is_some_and(|t| t.is_dir()) && e.file_name() != ".git")
        .build()
        .filter_map(Result::ok)
        .map(|e| e.into_path())
        .collect()
}

fn subdirs(dir: &Path) -> Vec<PathBuf> {
    let Ok(read) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    read.filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.path())
        .collect()
}

/// Marks each product whose summary the event can change, and returns the new folders, with
/// the index of their product, that may need a watch.
fn mark(products: &mut [Product], e: &Event) -> Vec<(usize, PathBuf)> {
    let mut new = Vec::new();
    // A read, as by `git status`, changes nothing.
    if matches!(e.kind, EventKind::Access(_)) {
        return new;
    }
    // The queue of inotify overflowed: what changed is unknown.
    if e.need_rescan() {
        for p in products.iter_mut() {
            p.dirty = true;
            p.refs_dirty.insert(p.root.clone());
            p.refs_dirty.extend(p.others.iter().map(|o| o.root.clone()));
        }
        return new;
    }
    for (i, p) in products.iter_mut().enumerate() {
        for path in &e.paths {
            let of_refs: Vec<PathBuf> = std::iter::once((&p.root, &p.git_dirs))
                .chain(p.others.iter().map(|o| (&o.root, &o.git_dirs)))
                .filter(|(_, dirs)| {
                    dirs.iter()
                        .filter_map(|d| path.strip_prefix(d).ok())
                        .any(refs_state)
                })
                .map(|(root, _)| root.clone())
                .collect();
            p.refs_dirty.extend(of_refs);
            match place(p, path) {
                Place::Outside | Place::GitOther => {}
                Place::GitState => p.dirty = true,
                Place::Worktrees => {
                    if path.is_dir() && !p.watched.contains(path) {
                        new.push((i, path.clone()));
                    }
                }
                Place::Tree => {
                    let gone = !path.exists();
                    if path.ancestors().any(|a| p.ignored.contains(a)) {
                        if gone {
                            p.ignored.remove(path);
                        }
                        continue;
                    }
                    if gone {
                        p.watched.remove(path);
                    } else if path.is_dir() && !p.watched.contains(path) {
                        new.push((i, path.clone()));
                        continue;
                    }
                    p.dirty = true;
                }
            }
        }
    }
    new
}

#[derive(Debug, PartialEq)]
enum Place {
    Outside,
    /// A file or folder of the tree.
    Tree,
    /// `HEAD`, the index or a ref in a git folder.
    GitState,
    /// The worktrees folder of a git folder, or a folder in it.
    Worktrees,
    GitOther,
}

fn place(p: &Product, path: &Path) -> Place {
    let in_git: Vec<&Path> = p
        .git_dirs
        .iter()
        .filter_map(|d| path.strip_prefix(d).ok())
        .collect();
    if in_git.is_empty() {
        return if path.starts_with(&p.root) {
            Place::Tree
        } else {
            Place::Outside
        };
    }
    if in_git.iter().any(|rel| git_state(rel)) {
        return Place::GitState;
    }
    let worktrees = in_git.iter().any(|rel| {
        let names: Vec<&str> = rel.iter().filter_map(|c| c.to_str()).collect();
        matches!(names[..], ["worktrees"] | ["worktrees", _])
    });
    if worktrees {
        Place::Worktrees
    } else {
        Place::GitOther
    }
}

/// True for a file of the tree, and for `HEAD`, the index and the refs in a git folder.
#[cfg(test)]
fn touches(p: &Product, path: &Path) -> bool {
    matches!(place(p, path), Place::Tree | Place::GitState)
}

/// `HEAD` or a ref, which can move a commit or a branch. A lock file is not one yet.
fn refs_state(rel: &Path) -> bool {
    let names: Vec<&str> = rel.iter().filter_map(|c| c.to_str()).collect();
    if names.last().is_some_and(|n| n.ends_with(".lock")) {
        return false;
    }
    matches!(
        names[..],
        ["HEAD" | "packed-refs"] | ["refs", ..] | ["worktrees", _, "HEAD"]
    )
}

fn git_state(rel: &Path) -> bool {
    let names: Vec<&str> = rel.iter().filter_map(|c| c.to_str()).collect();
    matches!(
        names[..],
        ["HEAD" | "index" | "packed-refs"] | ["refs", ..] | ["worktrees", _, "HEAD" | "index"]
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn product() -> Product {
        Product {
            id: "a".into(),
            root: "/w/a".into(),
            git_dirs: vec!["/w/a/.git".into()],
            watched: HashSet::new(),
            ignored: HashSet::new(),
            poll: false,
            last: None,
            dirty: false,
            read_at: Instant::now(),
            others: Vec::new(),
            refs_dirty: BTreeSet::new(),
            scanned_at: None,
        }
    }

    #[test]
    fn a_file_of_the_tree_and_the_state_files_of_git_count_and_the_objects_do_not() {
        let p = product();
        for yes in [
            "/w/a/src/main.rs",
            "/w/a/.git/HEAD",
            "/w/a/.git/index",
            "/w/a/.git/packed-refs",
            "/w/a/.git/refs/heads/main",
            "/w/a/.git/refs/remotes/origin/main",
            "/w/a/.git/worktrees/wt/HEAD",
        ] {
            assert!(touches(&p, Path::new(yes)), "{yes}");
        }
        for no in [
            "/w/a/.git/objects/ab/cdef",
            "/w/a/.git/index.lock",
            "/w/a/.git/logs/HEAD",
            "/w/a/.git/FETCH_HEAD",
            "/w/b/x.txt",
        ] {
            assert!(!touches(&p, Path::new(no)), "{no}");
        }
    }

    #[test]
    fn a_read_marks_nothing_and_a_write_marks_its_product_once() {
        let mut ps = [product()];
        let read = Event::new(EventKind::Access(notify::event::AccessKind::Any))
            .add_path("/w/a/x.txt".into());
        mark(&mut ps, &read);
        assert!(!ps[0].dirty);
        assert_eq!(next_read(&ps, true, true), None);
        let write = Event::new(EventKind::Modify(notify::event::ModifyKind::Any))
            .add_path("/w/a/x.txt".into());
        mark(&mut ps, &write);
        assert!(ps[0].dirty);
        // The product was read just now, so the next read waits for most of the gap.
        assert!(next_read(&ps, true, true).unwrap() > GAP / 2);
        assert_eq!(
            next_read(&ps, false, true),
            None,
            "with no client nothing waits"
        );
    }

    fn repo() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let init = std::process::Command::new("git")
            .args(["init", "-q"])
            .current_dir(&root)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .status()
            .unwrap();
        assert!(init.success());
        std::fs::write(root.join(".gitignore"), "target/\n/build\n").unwrap();
        std::fs::write(root.join(".git/info/exclude"), "local/\n").unwrap();
        for d in [
            "src/a",
            "target/debug/deps",
            "build/out",
            "local",
            ".github",
        ] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        std::fs::write(root.join("target/debug/deps/x.o"), "x").unwrap();
        (dir, root)
    }

    #[test]
    fn the_walk_finds_the_folders_git_keeps_and_not_the_ignored_ones_or_git() {
        let (_dir, root) = repo();
        let dirs = tree_dirs(&root);
        for yes in ["", "src", "src/a", ".github"] {
            assert!(dirs.contains(&root.join(yes)), "{yes}");
        }
        for no in [
            "target",
            "target/debug",
            "build",
            "local",
            ".git",
            ".git/objects",
        ] {
            assert!(!dirs.contains(&root.join(no)), "{no}");
        }
        assert!(ignored(&root.join("target")));
        assert!(ignored(&root.join("local")));
        assert!(!ignored(&root.join("src/a")));
    }

    #[test]
    fn the_watcher_watches_no_ignored_folder_and_a_write_in_one_marks_nothing() {
        let (_dir, root) = repo();
        let mut w = notify::recommended_watcher(|_: notify::Result<Event>| {}).unwrap();
        let mut ps = Vec::new();
        reconcile(
            Some(&mut w),
            &mut ps,
            vec![("a".into(), root.clone(), Vec::new())],
        );
        let p = &ps[0];
        assert!(!p.poll);
        assert!(p.watched.contains(&root.join("src/a")));
        assert!(p.watched.contains(&root.join(".git")));
        assert!(p.watched.contains(&root.join(".git/refs")));
        assert!(
            p.watched
                .iter()
                .all(|w| !w.starts_with(root.join("target")))
        );
        assert!(
            p.watched
                .iter()
                .all(|w| !w.starts_with(root.join(".git/objects")))
        );
        assert!(p.ignored.contains(&root.join("target")));

        let write = |path: PathBuf| {
            Event::new(EventKind::Modify(notify::event::ModifyKind::Any)).add_path(path)
        };
        assert!(mark(&mut ps, &write(root.join("target/debug/deps/x.o"))).is_empty());
        assert!(mark(&mut ps, &write(root.join("target"))).is_empty());
        assert!(!ps[0].dirty);

        // A new folder that git keeps needs a watch, and one it ignores is noted.
        std::fs::create_dir_all(root.join("src/b/c")).unwrap();
        let new = mark(&mut ps, &write(root.join("src/b")));
        assert_eq!(new, vec![(0, root.join("src/b"))]);
        assert!(!ignored(&root.join("src/b")));
        watch_tree(Some(&mut w), &mut ps[0], &root.join("src/b"));
        assert!(ps[0].watched.contains(&root.join("src/b/c")));
        mark(&mut ps, &write(root.join("src/b/c/x.rs")));
        assert!(ps[0].dirty);
    }

    #[test]
    fn a_watch_that_cannot_be_added_polls_the_product_and_keeps_its_watches() {
        let (_dir, root) = repo();
        let mut ps = Vec::new();
        reconcile(None, &mut ps, vec![("a".into(), root.clone(), Vec::new())]);
        assert!(ps[0].poll);
        assert!(ps[0].watched.is_empty());

        let mut w = notify::recommended_watcher(|_: notify::Result<Event>| {}).unwrap();
        let mut p = product();
        p.root = root.clone();
        assert!(add(
            Some(&mut w),
            &mut p,
            &root,
            RecursiveMode::NonRecursive
        ));
        assert!(!add(
            Some(&mut w),
            &mut p,
            &root.join("gone"),
            RecursiveMode::NonRecursive
        ));
        assert!(p.poll);
        assert!(p.watched.contains(&root));
    }
}
