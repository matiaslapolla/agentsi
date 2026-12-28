//! The work copies: git worktrees outside the project, one for each conversation that changes
//! files and one for each story. Only the branch is in the repo of the owner. Spec:
//! `docs/specs/redesign-c2-permissions.md`.
//!
//! An agent can write every file of its copy, also the file `.git` that names the git data. So
//! AgentSI never reads that file: it finds the git data from the repo of the owner, and passes
//! it to git. Hooks and the file monitor stay off, because a program of a repo must not run
//! only because AgentSI looks at a copy.

use crate::git_env;
use agentsi_proto::permission_api::{ChangedFile, FileChange};
use agentsi_proto::work_api::Folder;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The longest diff of an answer, in bytes.
const DIFF_MAX: usize = 1_000_000;

/// `$XDG_STATE_HOME/agentsi`.
pub fn state_dir() -> Option<PathBuf> {
    agentsi_store::paths::state_dir()
}

/// `$XDG_STATE_HOME/agentsi/worktrees`.
pub fn root() -> Option<PathBuf> {
    state_dir().map(|d| d.join("worktrees"))
}

/// The place of the copy `id` of a project.
pub fn place(product: &str, id: &str) -> Result<PathBuf, Error> {
    let plain = |s: &str| !s.is_empty() && !s.starts_with('.') && !s.contains(['/', '\0']);
    if !plain(product) || !plain(id) {
        return Err(failed(format!("\"{product}\" cannot name a folder.")));
    }
    root()
        .map(|r| r.join(product).join(id))
        .ok_or_else(|| failed("There is no home folder."))
}

/// Makes the folder of a work copy that is not there yet. Only the owner can read it.
pub fn make_parent(path: &Path) -> Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    let Some(parent) = path.parent() else {
        return Ok(());
    };
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(parent)
        .map_err(|e| failed(format!("AgentSI cannot make {}: {e}", parent.display())))
}

/// The project of a folder inside a work copy.
pub fn product_of(cwd: &Path) -> Option<String> {
    let rel = cwd.strip_prefix(root()?).ok()?.to_path_buf();
    let mut parts = rel.components();
    let product = parts.next()?.as_os_str().to_str()?.to_string();
    parts.next().map(|_| product)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The state is another one than the owner saw. The text says which.
    Changed(String),
    Failed(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Changed(m) | Error::Failed(m) => f.write_str(m),
        }
    }
}

fn failed(text: impl Into<String>) -> Error {
    Error::Failed(text.into())
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

struct Out {
    code: Option<i32>,
    stdout: Vec<u8>,
    stderr: String,
}

impl Out {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.stdout).trim_end().to_string()
    }

    /// The parts of an output with `-z`.
    fn parts(&self) -> Vec<String> {
        let mut parts: Vec<String> = self
            .stdout
            .split(|b| *b == 0)
            .map(|p| String::from_utf8_lossy(p).into_owned())
            .collect();
        if parts.last().is_some_and(String::is_empty) {
            parts.pop();
        }
        parts
    }

    fn ok(self, what: &str) -> Result<Out> {
        if self.code == Some(0) {
            return Ok(self);
        }
        let why = self
            .stderr
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or("git gave no reason")
            .to_string();
        Err(failed(format!("{what}: {why}")))
    }
}

/// What a git call of this module never does: run a hook or a monitor, open a pager or an
/// editor, or touch a submodule.
const SAFE: [&str; 18] = [
    // The names in a diff are the same for each owner.
    "-c",
    "diff.noprefix=false",
    "-c",
    "diff.mnemonicPrefix=false",
    "-c",
    "core.quotePath=false",
    "-c",
    "core.hooksPath=/dev/null",
    "-c",
    "core.fsmonitor=false",
    "-c",
    "submodule.recurse=false",
    "-c",
    "merge.autoStash=false",
    "-c",
    "commit.gpgSign=false",
    "-c",
    "gc.auto=0",
];

fn git_in(cwd: &Path, project: &Path, env: &[(&str, &Path)], args: &[&str]) -> Out {
    let out = Command::new("git")
        .args(SAFE)
        .args(args)
        .current_dir(cwd)
        // The names and the settings that the owner gave to the project.
        .envs(git_env::env_for_cwd(project))
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C")
        .envs(env.iter().copied())
        .stdin(std::process::Stdio::null())
        .output();
    match out {
        Ok(out) => Out {
            code: out.status.code(),
            stdout: out.stdout,
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        },
        Err(e) => Out {
            code: None,
            stdout: Vec::new(),
            stderr: e.to_string(),
        },
    }
}

/// The line of a commit of an apply that names the agent whose work it is.
pub const AGENT_TRAILER: &str = "AgentSI-Agent";

/// The repo of a project folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repo {
    /// The folder of the project. It can be a part of the repo.
    pub folder: PathBuf,
    /// The root of the files.
    pub top: PathBuf,
    /// `.git`, or the one of the main worktree.
    pub common: PathBuf,
    /// The project folder from the root. Empty for the root.
    pub inside: PathBuf,
}

impl Repo {
    pub fn open(folder: &Path) -> Result<Repo> {
        if !folder.is_dir() {
            return Err(failed(format!(
                "The folder {} is not there.",
                folder.display()
            )));
        }
        let out = git_in(
            folder,
            folder,
            &[],
            &[
                "rev-parse",
                "--path-format=absolute",
                "--show-toplevel",
                "--git-common-dir",
                "--show-prefix",
            ],
        );
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        let mut lines = text.lines();
        let (Some(0), Some(top), Some(common)) = (out.code, lines.next(), lines.next()) else {
            return Err(failed(
                "This project has no git repository, so an agent cannot work on a copy of it.",
            ));
        };
        let repo = Repo {
            folder: folder.into(),
            top: top.into(),
            common: common.into(),
            inside: lines.next().unwrap_or_default().into(),
        };
        if repo.commit("HEAD").is_none() {
            return Err(failed(
                "This project has no commit yet, so an agent cannot work on a copy of it.",
            ));
        }
        Ok(repo)
    }

    fn git(&self, args: &[&str]) -> Out {
        git_in(&self.top, &self.folder, &[], args)
    }

    fn commit(&self, name: &str) -> Option<String> {
        let out = self.git(&[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{name}^{{commit}}"),
        ]);
        (out.code == Some(0)).then(|| out.text())
    }

    fn is_ancestor(&self, old: &str, new: &str) -> bool {
        self.git(&["merge-base", "--is-ancestor", old, new]).code == Some(0)
    }

    /// The branch of the project folder. `None` when it is on a commit and not on a branch.
    pub fn branch(&self) -> Option<String> {
        let out = self.git(&["symbolic-ref", "--short", "--quiet", "HEAD"]);
        (out.code == Some(0)).then(|| out.text())
    }

    /// The files of the project folder with changes that are not committed.
    pub fn uncommitted(&self) -> Result<u32> {
        let out = self
            .git(&[
                "status",
                "--porcelain",
                "-z",
                "--no-renames",
                "--ignore-submodules=dirty",
            ])
            .ok("AgentSI cannot read the state of the project folder")?;
        Ok(out.parts().len() as u32)
    }
}

/// What a work copy of the folder would not have.
pub fn check(folder: &Path) -> Folder {
    let repo = match Repo::open(folder) {
        Ok(repo) => repo,
        Err(e) => {
            return Folder {
                problem: Some(e.to_string()),
                ..Folder::default()
            };
        }
    };
    let uncommitted = repo.uncommitted();
    let n = *uncommitted.as_ref().unwrap_or(&0);
    Folder {
        problem: uncommitted.err().map(|e| e.to_string()),
        branch: repo.branch(),
        uncommitted: n,
        message: left_out(n),
        missing_lockfiles: crate::lockfiles::missing(&repo.top),
    }
}

/// The sentence for `n` changes that a copy does not have.
pub fn left_out(n: u32) -> Option<String> {
    match n {
        0 => None,
        1 => Some(
            "1 file in the project folder has changes that are not committed. They are not in the \
             work copy."
                .into(),
        ),
        n => Some(format!(
            "{n} files in the project folder have changes that are not committed. They are not in \
             the work copy."
        )),
    }
}

/// One work copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Copy {
    pub repo: Repo,
    pub path: PathBuf,
    pub branch: String,
    /// The commit where the changes of the agent start.
    pub base: String,
}

/// What the owner gets from a merge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Applied {
    /// The merge commit. The copy goes on from there.
    Merged(String),
    Conflict(Vec<String>),
    NotCommitted(Vec<String>),
}

/// The changes of a copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Changes {
    /// The id of the tree of git with all the files.
    pub version: String,
    pub files: Vec<ChangedFile>,
    pub diff: String,
    pub diff_cut: bool,
}

impl Copy {
    /// Makes the folder and the branch from the present commit of the project folder.
    pub fn create(repo: Repo, path: PathBuf, branch: String) -> Result<Copy> {
        let base = repo
            .commit("HEAD")
            .ok_or_else(|| failed("The project has no commit."))?;
        let copy = Copy {
            repo,
            path,
            branch,
            base,
        };
        let base = copy.base.clone();
        copy.add(&["-b", &copy.branch], &base)?;
        Ok(copy)
    }

    fn add(&self, branch: &[&str], start: &str) -> Result<()> {
        make_parent(&self.path)?;
        let path = self.path.to_string_lossy();
        let mut args = vec!["worktree", "add", "--quiet", "--no-track"];
        args.extend(branch);
        args.extend([path.as_ref(), start]);
        self.repo
            .git(&args)
            .ok("AgentSI cannot make the work copy")
            .map(drop)
    }

    /// The copy as it was stored. A folder that somebody deleted comes back from its branch, and
    /// a repo that moved gets its link again.
    pub fn reopen(repo: Repo, path: PathBuf, branch: String, base: String) -> Result<Copy> {
        let copy = Copy {
            repo,
            path,
            branch,
            base,
        };
        if !copy.path.is_dir() {
            if copy.head().is_none() {
                return Err(failed(format!(
                    "The work copy {} and its branch {} are gone. Discard the changes to start \
                     again.",
                    copy.path.display(),
                    copy.branch
                )));
            }
            let path = copy.path.to_string_lossy();
            copy.repo
                .git(&["worktree", "add", "--force", "--quiet", &path, &copy.branch])
                .ok("AgentSI cannot make the work copy again")?;
        }
        copy.link()?;
        Ok(copy.with_present_base())
    }

    /// The owner can merge the branch in a terminal, or merge new commits into the copy. What
    /// both sides have then is no change of the agent any more.
    fn with_present_base(mut self) -> Copy {
        let both = self
            .repo
            .git(&["merge-base", "HEAD", &format!("refs/heads/{}", self.branch)]);
        let both = both.text();
        if !both.is_empty() && self.repo.is_ancestor(&self.base, &both) {
            self.base = both;
        }
        self
    }

    /// Why the changes cannot go into the project folder now. A merge would also bring the
    /// commits before the start of the copy, and the owner does not see those in the changes.
    pub fn problem(&self) -> Option<String> {
        let Some(branch) = self.repo.branch() else {
            return Some("The project folder is on no branch. Switch it to a branch first.".into());
        };
        (!self.repo.is_ancestor(&self.base, "HEAD")).then(|| {
            format!(
                "The work copy starts from commits that {branch} does not have. Switch the \
                 project folder to the branch where the work began."
            )
        })
    }

    /// Where an agent works: the project folder in the copy, or the whole copy when this commit
    /// does not have it. An agent can put a link there, and the sandbox can write in the folder
    /// where a program starts, so a folder that leads out of the copy does not count.
    pub fn cwd(&self) -> PathBuf {
        let real = std::fs::canonicalize(self.path.join(&self.repo.inside)).ok();
        let root = std::fs::canonicalize(&self.path).ok();
        match (real, root) {
            (Some(real), Some(root)) if real.is_dir() && real.starts_with(&root) => real,
            _ => self.path.clone(),
        }
    }

    /// The submodules in an index of the copy.
    fn submodules(&self, index: Option<&Path>) -> Result<Vec<String>> {
        let all = self
            .git(index, &["ls-files", "--stage", "-z"])?
            .ok("AgentSI cannot read the work copy")?;
        Ok(all
            .parts()
            .iter()
            .filter(|p| p.starts_with("160000 "))
            .filter_map(|p| p.split_once('\t').map(|(_, path)| path.to_string()))
            .collect())
    }

    /// The git data of the copy, from the side of the repo.
    fn git_dir(&self) -> Result<PathBuf> {
        let link = self.path.join(".git");
        let wanted = std::fs::canonicalize(&self.path).map(|p| p.join(".git"));
        std::fs::read_dir(self.repo.common.join("worktrees"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .find(|d| {
                std::fs::read_to_string(d.join("gitdir")).is_ok_and(|t| {
                    let there = PathBuf::from(t.trim_end());
                    there == link || wanted.as_ref().is_ok_and(|w| *w == there)
                })
            })
            .ok_or_else(|| {
                failed(format!(
                    "The repository does not know the work copy {} any more.",
                    self.path.display()
                ))
            })
    }

    /// Writes the file `.git` of the copy again when it does not say what AgentSI made it say.
    fn link(&self) -> Result<PathBuf> {
        let git_dir = self.git_dir()?;
        let file = self.path.join(".git");
        let want = format!("gitdir: {}\n", git_dir.display());
        let is_file = file.symlink_metadata().is_ok_and(|m| m.is_file());
        if is_file && std::fs::read_to_string(&file).is_ok_and(|t| t == want) {
            return Ok(git_dir);
        }
        let old = file.symlink_metadata();
        let gone = match old {
            Ok(m) if m.is_dir() => std::fs::remove_dir_all(&file),
            Ok(_) => std::fs::remove_file(&file),
            Err(_) => Ok(()),
        };
        gone.and_then(|()| std::fs::write(&file, want))
            .map_err(|e| failed(format!("AgentSI cannot repair {}: {e}", file.display())))?;
        Ok(git_dir)
    }

    /// Git on the files of the copy, with the git data that the repo names.
    fn git(&self, index: Option<&Path>, args: &[&str]) -> Result<Out> {
        let git_dir = self.git_dir()?;
        let mut env = vec![
            ("GIT_DIR", git_dir.as_path()),
            ("GIT_WORK_TREE", self.path.as_path()),
        ];
        env.extend(index.map(|i| ("GIT_INDEX_FILE", i)));
        Ok(git_in(&self.path, &self.repo.folder, &env, args))
    }

    fn head(&self) -> Option<String> {
        self.repo.commit(&format!("refs/heads/{}", self.branch))
    }

    /// The files of the copy as a tree of git, with the new ones and without the ignored ones.
    /// It changes neither the copy nor its index.
    fn snapshot(&self) -> Result<String> {
        let dir = tempfile::tempdir().map_err(|e| failed(format!("no temporary folder: {e}")))?;
        let index = dir.path().join("index");
        // The present index has the times of the files, so git reads only the changed ones.
        if std::fs::copy(self.git_dir()?.join("index"), &index).is_err() {
            self.git(Some(&index), &["read-tree", &self.base])?
                .ok("AgentSI cannot read the work copy")?;
        }
        // For a submodule, git would start another git in its folder. That one reads settings
        // that the agent can write, and a filter there is a program.
        let submodules: Vec<String> = self
            .submodules(Some(&index))?
            .iter()
            .map(|p| format!(":(top,exclude,literal){p}"))
            .collect();
        let mut add = vec!["add", "--all", "--", "."];
        add.extend(submodules.iter().map(String::as_str));
        self.git(Some(&index), &add)?
            .ok("AgentSI cannot read the changes of the work copy")?;
        self.git(Some(&index), &["write-tree"])?
            .ok("AgentSI cannot read the changes of the work copy")
            .map(|o| o.text())
    }

    fn tree_of(&self, commit: &str) -> Result<String> {
        self.repo
            .git(&[
                "rev-parse",
                "--verify",
                "--quiet",
                &format!("{commit}^{{tree}}"),
            ])
            .ok("AgentSI cannot read the start of the work copy")
            .map(|o| o.text())
    }

    fn files(&self, tree: &str) -> Result<Vec<ChangedFile>> {
        let read = |kind: &str| {
            self.repo
                .git(&["diff-tree", "-r", "-M", "-z", kind, &self.base, tree])
                .ok("AgentSI cannot compare the work copy")
        };
        let names = read("--name-status")?.parts();
        let mut names = names.into_iter();
        let mut files = Vec::new();
        while let (Some(status), Some(path)) = (names.next(), names.next()) {
            let (path, from, change) = match status.chars().next() {
                Some('A') => (path, None, FileChange::Added),
                Some('D') => (path, None, FileChange::Deleted),
                Some('R') => (
                    names.next().unwrap_or_default(),
                    Some(path),
                    FileChange::Renamed,
                ),
                _ => (path, None, FileChange::Changed),
            };
            files.push(ChangedFile {
                path,
                from,
                change,
                added: None,
                removed: None,
            });
        }
        // The same files in the same order: `added TAB removed TAB path`, and for a renamed one
        // an empty path with both names after it.
        let counts = read("--numstat")?.parts();
        let mut counts = counts.into_iter();
        for file in &mut files {
            let Some(line) = counts.next() else { break };
            let mut parts = line.splitn(3, '\t');
            file.added = parts.next().and_then(|n| n.parse().ok());
            file.removed = parts.next().and_then(|n| n.parse().ok());
            if parts.next() == Some("") {
                counts.next();
                counts.next();
            }
        }
        Ok(files)
    }

    pub fn changes(&self) -> Result<Changes> {
        let version = self.snapshot()?;
        let files = self.files(&version)?;
        let diff = self
            .repo
            .git(&[
                "diff",
                "--no-color",
                "--no-ext-diff",
                "--no-textconv",
                "-M",
                &self.base,
                &version,
            ])
            .ok("AgentSI cannot compare the work copy")?;
        let cut = diff.stdout.len() > DIFF_MAX;
        let bytes = &diff.stdout[..diff.stdout.len().min(DIFF_MAX)];
        Ok(Changes {
            version,
            files,
            diff: String::from_utf8_lossy(bytes).into_owned(),
            diff_cut: cut,
        })
    }

    /// The number of files that only the copy has. 0: nothing gets lost with it.
    pub fn unmerged(&self) -> Result<u32> {
        let tree = self.snapshot()?;
        let n = self.files(&tree)?.len() as u32;
        // A commit on the branch can hold work that the files do not have any more.
        let committed = self
            .head()
            .is_some_and(|h| !self.repo.is_ancestor(&h, &self.base));
        // A submodule is an empty folder in a copy. Anything in it is work that git does not see.
        let hidden = self
            .submodules(None)?
            .iter()
            .any(|p| std::fs::read_dir(self.path.join(p)).is_ok_and(|mut d| d.next().is_some()));
        Ok(n.max(u32::from(committed || hidden)))
    }

    /// Merges the changes into the branch `into` of the project folder. The merge is made
    /// apart from the folder, so a conflict never reaches it.
    pub fn apply(
        &mut self,
        version: &str,
        into: &str,
        title: &str,
        agent: &str,
    ) -> Result<Applied> {
        let repo = &self.repo;
        if repo.branch().as_deref() != Some(into) {
            return Err(Error::Changed(format!(
                "The project folder is not on the branch {into} any more."
            )));
        }
        if let Some(problem) = self.problem() {
            return Err(Error::Changed(problem));
        }
        let tree = self.unchanged(version)?;
        if tree == self.tree_of(&self.base)? {
            return Err(Error::Changed("There is nothing to apply.".into()));
        }
        let raw = repo
            .git(&["diff-tree", "-r", "-z", "--raw", &self.base, &tree])
            .ok("AgentSI cannot compare the work copy")?;
        if raw
            .parts()
            .iter()
            .any(|p| p.starts_with(':') && p.contains("160000"))
        {
            return Err(failed(
                "The work copy has another git repository in it, and AgentSI does not merge that.",
            ));
        }
        // The commit triggers of this agent do not count these commits.
        let signed = |subject: &str| format!("{subject}\n\n{AGENT_TRAILER}: {agent}");
        let make = |tree: &str, parents: &[&str], message: &str| {
            let mut args = vec!["commit-tree", tree, "-m", message];
            args.extend(parents.iter().flat_map(|p| ["-p", p]));
            repo.git(&args)
                .ok("AgentSI cannot make the commit")
                .map(|o| o.text())
        };
        let head = self.head();
        let parent = head
            .as_deref()
            .filter(|h| repo.is_ancestor(&self.base, h))
            .unwrap_or(&self.base);
        let work = if self.tree_of(parent)? == tree && parent != self.base {
            parent.to_string()
        } else {
            make(&tree, &[parent], &signed(title))?
        };
        self.move_branch(&work)?;
        // The index of the copy says what its files are now.
        self.git(None, &["read-tree", &work])?
            .ok("AgentSI cannot update the work copy")?;
        let ours = repo
            .commit("HEAD")
            .ok_or_else(|| failed("The project has no commit."))?;
        let merged = repo.git(&[
            "merge-tree",
            "--write-tree",
            "--name-only",
            "--no-messages",
            "-z",
            &ours,
            &work,
        ]);
        let mut parts = merged.parts().into_iter();
        let merged_tree = parts.next().unwrap_or_default();
        match merged.code {
            Some(0) => {}
            Some(1) => {
                let mut files: Vec<String> = parts.take_while(|p| !p.is_empty()).collect();
                files.dedup();
                return Ok(Applied::Conflict(files));
            }
            _ => {
                merged.ok("AgentSI cannot merge. It needs git 2.38 or later")?;
            }
        }
        let message = signed(&format!("Merge {}: {title}", self.branch));
        let commit = make(&merged_tree, &[&ours, &work], &message)?;
        let forward = repo.git(&[
            "merge",
            "--ff-only",
            "--quiet",
            "--no-verify-signatures",
            &commit,
        ]);
        if forward.code != Some(0) {
            let files = overwritten(&forward.stderr);
            if files.is_empty() {
                forward.ok("Git did not change the project folder")?;
            }
            return Ok(Applied::NotCommitted(files));
        }
        self.git(None, &["read-tree", "-m", "-u", &work, &commit])?
            .ok("The changes are in your branch, but AgentSI cannot update the work copy")?;
        self.move_branch(&commit)?;
        self.base.clone_from(&commit);
        Ok(Applied::Merged(commit))
    }

    fn unchanged(&self, version: &str) -> Result<String> {
        let tree = self.snapshot()?;
        if tree == version {
            Ok(tree)
        } else {
            Err(Error::Changed(
                "The files of the work copy changed in the meantime. Look at the changes again."
                    .into(),
            ))
        }
    }

    fn move_branch(&self, to: &str) -> Result<()> {
        self.repo
            .git(&["update-ref", &format!("refs/heads/{}", self.branch), to])
            .ok("AgentSI cannot move the branch of the work copy")
            .map(drop)
    }

    /// Deletes the copy and its branch, when the changes are still the ones of `version`.
    pub fn discard(&self, version: &str) -> Result<()> {
        self.unchanged(version)?;
        self.remove()
    }

    /// Deletes the copy and its branch. The caller knows that nothing gets lost, or the owner
    /// said yes.
    pub fn remove(&self) -> Result<()> {
        let there = self.path.is_dir();
        if there {
            self.link()?;
        }
        // No `worktree prune`: it would also forget a worktree of the owner on a disk that is
        // not connected now.
        let path = self.path.to_string_lossy();
        let removed = self
            .repo
            .git(&["worktree", "remove", "--force", &path])
            .ok("AgentSI cannot delete the work copy");
        if there {
            removed?;
        }
        if self.head().is_some() {
            self.repo
                .git(&["update-ref", "-d", &format!("refs/heads/{}", self.branch)])
                .ok("AgentSI cannot delete the branch of the work copy")?;
        }
        Ok(())
    }
}

/// The files that git names when a merge would write over changes of the owner.
fn overwritten(stderr: &str) -> Vec<String> {
    let mut files: Vec<String> = stderr
        .lines()
        .filter_map(|l| l.strip_prefix('\t'))
        .map(|l| l.trim().to_string())
        .collect();
    files.sort();
    files.dedup();
    files
}

#[cfg(test)]
mod tests;
