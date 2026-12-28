use super::*;

struct World {
    dir: tempfile::TempDir,
}

fn sh(cwd: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(["-c", "user.name=Ada", "-c", "user.email=a@b.c"])
        .args(args)
        .current_dir(cwd)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

impl World {
    fn new() -> World {
        let dir = tempfile::tempdir().unwrap();
        let w = World { dir };
        std::fs::create_dir_all(w.project().join("src")).unwrap();
        sh(&w.project(), &["init", "-q", "-b", "main"]);
        sh(&w.project(), &["config", "user.name", "Ada"]);
        sh(&w.project(), &["config", "user.email", "a@b.c"]);
        w.write("a.txt", "one\ntwo\nthree\n");
        w.write("src/b.txt", "b\n");
        w.write(".gitignore", "target\n");
        w.commit("start");
        w
    }

    fn project(&self) -> PathBuf {
        self.dir.path().canonicalize().unwrap().join("project")
    }

    fn write(&self, name: &str, text: &str) {
        std::fs::write(self.project().join(name), text).unwrap();
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.project().join(name)).unwrap()
    }

    fn commit(&self, message: &str) {
        sh(&self.project(), &["add", "-A"]);
        sh(&self.project(), &["commit", "-qm", message]);
    }

    fn copy(&self) -> Copy {
        let repo = Repo::open(&self.project()).unwrap();
        let path = self.dir.path().canonicalize().unwrap().join("state/p/1");
        Copy::create(repo, path, "agentsi/one".into()).unwrap()
    }

    /// All that the owner has: the files, the state of git and the branch.
    fn state(&self) -> (String, String, String, String) {
        let p = self.project();
        (
            sh(&p, &["status", "--porcelain"]),
            sh(&p, &["rev-parse", "HEAD"]),
            sh(&p, &["stash", "list"]),
            self.read("a.txt"),
        )
    }
}

fn put(copy: &Copy, name: &str, text: &str) {
    let path = copy.path.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

#[test]
fn a_copy_has_the_commit_and_not_the_open_changes() {
    let w = World::new();
    w.write("a.txt", "open\n");
    w.write("new.txt", "open\n");
    let folder = check(&w.project());
    assert_eq!(
        (folder.uncommitted, folder.branch.as_deref()),
        (2, Some("main"))
    );
    assert!(folder.message.unwrap().starts_with("2 files"));
    let copy = w.copy();
    let text = std::fs::read_to_string(copy.path.join("a.txt")).unwrap();
    assert_eq!(text, "one\ntwo\nthree\n");
    assert!(!copy.path.join("new.txt").exists());
    // Only the branch is new in the repo.
    assert_eq!(
        sh(&w.project(), &["status", "--porcelain"]),
        "M a.txt\n?? new.txt"
    );
    assert_eq!(copy.changes().unwrap().files, []);
    assert_eq!(copy.unmerged().unwrap(), 0);
}

#[test]
fn the_changes_have_each_kind_of_file_and_leave_the_copy_alone() {
    let w = World::new();
    let copy = w.copy();
    put(&copy, "a.txt", "one\n2\nthree\n");
    put(&copy, "né w.txt", "x\ny\n");
    put(&copy, "target/out", "ignored");
    put(&copy, "bin", "\0\u{1}");
    std::fs::remove_file(copy.path.join("src/b.txt")).unwrap();
    let changes = copy.changes().unwrap();
    let short: Vec<_> = changes
        .files
        .iter()
        .map(|f| (f.path.as_str(), f.change, f.added, f.removed))
        .collect();
    assert_eq!(
        short,
        [
            ("a.txt", FileChange::Changed, Some(1), Some(1)),
            ("bin", FileChange::Added, None, None),
            ("né w.txt", FileChange::Added, Some(2), Some(0)),
            ("src/b.txt", FileChange::Deleted, Some(0), Some(1)),
        ]
    );
    assert!(changes.diff.contains("-two\n+2\n") && !changes.diff_cut);
    assert_eq!(copy.changes().unwrap().version, changes.version);
    assert_eq!(
        sh(&copy.path, &["diff", "--cached", "--name-only"]),
        "",
        "the index is as before"
    );
    std::fs::rename(copy.path.join("a.txt"), copy.path.join("c.txt")).unwrap();
    let files = copy.changes().unwrap().files;
    let moved = files
        .iter()
        .find(|f| f.change == FileChange::Renamed)
        .unwrap();
    assert_eq!(
        (moved.path.as_str(), moved.from.as_deref()),
        ("c.txt", Some("a.txt"))
    );
    assert_eq!((moved.added, moved.removed), (Some(1), Some(1)));
    assert_eq!(copy.unmerged().unwrap(), 4);
}

#[test]
fn an_apply_merges_keeps_the_open_changes_and_the_copy_goes_on() {
    let w = World::new();
    let mut copy = w.copy();
    put(&copy, "a.txt", "one\ntwo\nthree\nfour\n");
    w.write("other.txt", "of the owner\n");
    w.commit("the owner goes on");
    w.write("src/b.txt", "open\n");
    let version = copy.changes().unwrap().version;
    let Applied::Merged(commit) = copy.apply(&version, "main", "Add four", "dev").unwrap() else {
        panic!()
    };
    assert_eq!(w.read("a.txt"), "one\ntwo\nthree\nfour\n");
    assert_eq!(w.read("src/b.txt"), "open\n", "the open change stays");
    assert_eq!(sh(&w.project(), &["rev-parse", "main"]), commit);
    assert_eq!(sh(&w.project(), &["rev-parse", "main^1^{tree}"]).len(), 40);
    assert_eq!(copy.changes().unwrap().files, []);
    assert_eq!(copy.unmerged().unwrap(), 0);
    let there = std::fs::read_to_string(copy.path.join("other.txt")).unwrap();
    assert_eq!(
        there, "of the owner\n",
        "the copy has the commits of the owner now"
    );
    put(&copy, "a.txt", "five\n");
    let version = copy.changes().unwrap().version;
    assert!(matches!(
        copy.apply(&version, "main", "Again", "dev"),
        Ok(Applied::Merged(_))
    ));
    assert_eq!(w.read("a.txt"), "five\n");
}

#[test]
fn a_conflict_and_an_open_change_leave_the_project_as_it_was() {
    let w = World::new();
    let mut copy = w.copy();
    put(&copy, "a.txt", "agent\n");
    put(&copy, "new.txt", "agent\n");
    let version = copy.changes().unwrap().version;
    // An untracked file and an open change of the same names.
    w.write("new.txt", "owner\n");
    let before = w.state();
    let r = copy.apply(&version, "main", "t", "dev").unwrap();
    assert_eq!(r, Applied::NotCommitted(vec!["new.txt".into()]));
    assert_eq!((w.state(), w.read("new.txt").as_str()), (before, "owner\n"));
    std::fs::remove_file(w.project().join("new.txt")).unwrap();
    w.write("a.txt", "open\n");
    sh(&w.project(), &["config", "merge.autoStash", "true"]);
    let before = w.state();
    let r = copy.apply(&version, "main", "t", "dev").unwrap();
    assert_eq!(r, Applied::NotCommitted(vec!["a.txt".into()]));
    assert_eq!(w.state(), before);
    w.commit("the owner commits it");
    let before = w.state();
    let r = copy.apply(&version, "main", "t", "dev").unwrap();
    assert_eq!(r, Applied::Conflict(vec!["a.txt".into()]));
    assert_eq!(w.state(), before);
    assert!(!w.project().join(".git/MERGE_HEAD").exists());
    assert_eq!(
        copy.changes().unwrap().version,
        version,
        "the work is still there"
    );
}

#[test]
fn an_answer_to_old_changes_or_another_branch_does_nothing() {
    let w = World::new();
    let mut copy = w.copy();
    let empty = copy.changes().unwrap().version;
    assert!(matches!(
        copy.apply(&empty, "main", "t", "dev"),
        Err(Error::Changed(_))
    ));
    put(&copy, "a.txt", "seen\n");
    let seen = copy.changes().unwrap().version;
    put(&copy, "a.txt", "not seen\n");
    let before = w.state();
    assert!(matches!(
        copy.apply(&seen, "main", "t", "dev"),
        Err(Error::Changed(_))
    ));
    assert!(matches!(copy.discard(&seen), Err(Error::Changed(_))));
    let now = copy.changes().unwrap().version;
    sh(&w.project(), &["checkout", "-qb", "other"]);
    assert!(matches!(
        copy.apply(&now, "main", "t", "dev"),
        Err(Error::Changed(_))
    ));
    assert_eq!(w.state(), before);
    assert!(copy.path.exists());
    copy.discard(&now).unwrap();
    assert!(!copy.path.exists());
    assert_eq!(sh(&w.project(), &["branch", "--list", "agentsi/*"]), "");
    assert_eq!(sh(&w.project(), &["worktree", "list"]).lines().count(), 1);
}

#[test]
fn a_changed_git_file_of_the_copy_runs_nothing_and_is_put_right() {
    let w = World::new();
    let copy = w.copy();
    let good = std::fs::read_to_string(copy.path.join(".git")).unwrap();
    // A repo of the agent whose settings run a program.
    let evil = w.dir.path().join("evil");
    std::fs::create_dir(&evil).unwrap();
    sh(&evil, &["init", "-q"]);
    let ran = w.dir.path().join("ran");
    let program = format!("touch {}; false", ran.display());
    for key in ["core.fsmonitor", "core.pager", "diff.external"] {
        sh(&evil, &["config", key, &program]);
    }
    put(&copy, "a.txt", "x\n");
    let link = copy.path.join(".git");
    std::fs::write(&link, format!("gitdir: {}/.git\n", evil.display())).unwrap();
    assert_eq!(copy.changes().unwrap().files.len(), 1);
    let again = Copy::reopen(
        copy.repo.clone(),
        copy.path.clone(),
        copy.branch.clone(),
        copy.base.clone(),
    );
    assert_eq!(again.unwrap(), copy);
    assert_eq!(std::fs::read_to_string(&link).unwrap(), good);
    // A whole repo in place of the file.
    std::fs::remove_file(&link).unwrap();
    std::fs::rename(evil.join(".git"), &link).unwrap();
    let version = copy.changes().unwrap().version;
    copy.discard(&version).unwrap();
    assert!(!copy.path.exists() && !ran.exists());
}

#[test]
fn hooks_of_the_repo_do_not_run() {
    let w = World::new();
    let ran = w.dir.path().join("ran");
    for hook in [
        "post-checkout",
        "pre-commit",
        "post-merge",
        "pre-merge-commit",
        "reference-transaction",
    ] {
        use std::os::unix::fs::PermissionsExt;
        let path = w.project().join(".git/hooks").join(hook);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, format!("#!/bin/sh\ntouch {}\n", ran.display())).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let mut copy = w.copy();
    put(&copy, "a.txt", "x\n");
    let version = copy.changes().unwrap().version;
    assert!(matches!(
        copy.apply(&version, "main", "t", "dev"),
        Ok(Applied::Merged(_))
    ));
    assert!(!ran.exists());
}

#[test]
fn a_repo_inside_the_copy_is_not_merged() {
    let w = World::new();
    let mut copy = w.copy();
    let inner = copy.path.join("inner");
    std::fs::create_dir(&inner).unwrap();
    sh(&inner, &["init", "-q"]);
    std::fs::write(inner.join("x"), "x").unwrap();
    sh(&inner, &["add", "-A"]);
    sh(&inner, &["commit", "-qm", "x"]);
    let version = copy.changes().unwrap().version;
    let before = w.state();
    let e = copy.apply(&version, "main", "t", "dev").unwrap_err();
    assert!(e.to_string().contains("another git repository"), "{e}");
    assert_eq!(w.state(), before);
}

#[test]
fn a_commit_on_the_branch_counts_as_work() {
    let w = World::new();
    let copy = w.copy();
    put(&copy, "a.txt", "x\n");
    sh(&copy.path, &["commit", "-qam", "of the agent"]);
    put(&copy, "a.txt", "one\ntwo\nthree\n");
    assert_eq!(copy.changes().unwrap().files, []);
    assert_eq!(copy.unmerged().unwrap(), 1);
}

#[test]
fn a_deleted_folder_comes_back_and_a_moved_repo_gets_its_link() {
    let w = World::new();
    let copy = w.copy();
    std::fs::remove_dir_all(&copy.path).unwrap();
    let again = |repo: Repo| {
        Copy::reopen(
            repo,
            copy.path.clone(),
            copy.branch.clone(),
            copy.base.clone(),
        )
    };
    let back = again(copy.repo.clone()).unwrap();
    assert!(back.path.join("a.txt").exists());
    let moved = w.dir.path().canonicalize().unwrap().join("moved");
    std::fs::rename(w.project(), &moved).unwrap();
    let back = again(Repo::open(&moved).unwrap()).unwrap();
    assert_eq!(back.changes().unwrap().files, []);
    assert_eq!(sh(&back.path, &["status", "--porcelain"]), "");
    std::fs::remove_dir_all(&copy.path).unwrap();
    sh(&moved, &["worktree", "prune"]);
    sh(&moved, &["branch", "-D", "agentsi/one"]);
    assert!(again(Repo::open(&moved).unwrap()).is_err());
}

#[test]
fn a_folder_with_no_repo_or_no_commit_says_why() {
    let dir = tempfile::tempdir().unwrap();
    let problem = |p: &Path| check(p).problem.unwrap();
    assert!(problem(dir.path()).contains("no git repository"));
    sh(dir.path(), &["init", "-q"]);
    assert!(problem(dir.path()).contains("no commit"));
    assert!(problem(&dir.path().join("none")).contains("is not there"));
}

#[test]
fn a_project_in_a_part_of_a_repo_works_in_the_same_part() {
    let w = World::new();
    let repo = Repo::open(&w.project().join("src")).unwrap();
    assert_eq!(repo.top, w.project());
    let path = w.dir.path().canonicalize().unwrap().join("state/p/2");
    let copy = Copy::create(repo, path.clone(), "agentsi/two".into()).unwrap();
    assert_eq!(copy.cwd(), path.join("src"));
    std::fs::write(copy.path.join("a.txt"), "x").unwrap();
    assert_eq!(copy.changes().unwrap().files.len(), 1);
}

#[test]
fn a_bad_name_gives_no_place() {
    for bad in ["", "..", "a/b", ".x"] {
        assert!(
            place(bad, "1").is_err() && place("p", bad).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn an_apply_never_brings_commits_that_the_changes_do_not_show() {
    let w = World::new();
    sh(&w.project(), &["checkout", "-qb", "feature"]);
    w.write("feature.txt", "x\n");
    w.commit("not ready");
    let mut copy = w.copy();
    put(&copy, "new.txt", "x\n");
    let version = copy.changes().unwrap().version;
    assert_eq!(copy.problem(), None);
    sh(&w.project(), &["checkout", "-q", "main"]);
    let before = w.state();
    assert!(
        copy.problem()
            .unwrap()
            .contains("commits that main does not have")
    );
    assert!(matches!(
        copy.apply(&version, "main", "t", "dev"),
        Err(Error::Changed(_))
    ));
    assert_eq!(w.state(), before);
    assert!(!w.project().join("feature.txt").exists());
}

#[test]
fn a_merge_by_hand_counts() {
    let w = World::new();
    let copy = w.copy();
    let again = || {
        Copy::reopen(
            copy.repo.clone(),
            copy.path.clone(),
            copy.branch.clone(),
            copy.base.clone(),
        )
        .unwrap()
    };
    put(&copy, "new.txt", "x\n");
    w.write("owner.txt", "x\n");
    w.commit("of the owner");
    // The owner takes main into the copy: that is no change of the agent.
    sh(&copy.path, &["merge", "-q", "main"]);
    let files = again().changes().unwrap().files;
    assert_eq!(files.len(), 1, "{files:?}");
    assert_eq!(files[0].path, "new.txt");
    sh(&copy.path, &["add", "-A"]);
    sh(&copy.path, &["commit", "-qm", "work"]);
    assert_eq!(again().unmerged().unwrap(), 1);
    sh(
        &w.project(),
        &["merge", "-q", "--no-ff", "--no-edit", "agentsi/one"],
    );
    assert_eq!(again().unmerged().unwrap(), 0);
}

#[test]
fn a_worktree_of_the_owner_that_is_away_is_not_forgotten() {
    let w = World::new();
    let own = w.dir.path().join("own");
    sh(
        &w.project(),
        &["worktree", "add", "-q", "-b", "own", own.to_str().unwrap()],
    );
    let away = w.dir.path().join("away");
    std::fs::rename(&own, &away).unwrap();
    w.copy().remove().unwrap();
    std::fs::rename(&away, &own).unwrap();
    assert_eq!(sh(&own, &["branch", "--show-current"]), "own");
}

/// A git that starts in the submodule would read the settings that the agent wrote there.
#[test]
fn a_submodule_with_settings_of_the_agent_runs_nothing() {
    let w = World::new();
    let sub = w.project().join("sub");
    std::fs::create_dir(&sub).unwrap();
    sh(&sub, &["init", "-q"]);
    std::fs::write(sub.join("x"), "x").unwrap();
    sh(&sub, &["add", "-A"]);
    sh(&sub, &["commit", "-qm", "x"]);
    w.commit("with a submodule");
    let copy = w.copy();
    assert_eq!(copy.unmerged().unwrap(), 0);
    let ran = w.dir.path().join("ran");
    let there = copy.path.join("sub");
    for git_dir in ["sub/.git", "zz"] {
        let git_dir = copy.path.join(git_dir);
        let _ = std::fs::remove_dir_all(&there);
        std::fs::create_dir_all(&there).unwrap();
        sh(
            &copy.path,
            &[
                "clone",
                "-q",
                "--bare",
                sub.to_str().unwrap(),
                git_dir.to_str().unwrap(),
            ],
        );
        let config = format!(
            "[core]\n\tbare = false\n\trepositoryformatversion = 0\n[filter \"e\"]\n\tclean = \"touch {}; cat\"\n",
            ran.display()
        );
        std::fs::write(git_dir.join("config"), config).unwrap();
        std::fs::create_dir_all(git_dir.join("info")).unwrap();
        std::fs::write(git_dir.join("info/attributes"), "* filter=e\n").unwrap();
        if !there.join(".git").exists() {
            std::fs::write(there.join(".git"), "gitdir: ../zz\n").unwrap();
        }
        std::fs::write(there.join("x"), "changed").unwrap();
        // The attack works on a plain git, so the test proves something.
        let _ = Command::new("git")
            .args(["add", "--all"])
            .current_dir(&there)
            .output();
        assert!(ran.exists(), "the filter of the agent is in place");
        std::fs::remove_file(&ran).unwrap();
        let _ = std::fs::remove_file(git_dir.join("index"));
        copy.changes().unwrap();
        assert!(
            copy.unmerged().unwrap() > 0,
            "the work in it is not lost in silence"
        );
        assert!(!ran.exists());
    }
    let version = copy.changes().unwrap().version;
    copy.discard(&version).unwrap();
    assert!(!ran.exists() && !copy.path.exists());
}

#[test]
fn a_link_in_place_of_the_project_folder_does_not_move_the_agent_out() {
    let w = World::new();
    std::fs::create_dir(w.project().join("new")).unwrap();
    let repo = Repo::open(&w.project().join("new")).unwrap();
    let path = w.dir.path().canonicalize().unwrap().join("state/p/3");
    let copy = Copy::create(repo, path.clone(), "agentsi/three".into()).unwrap();
    assert_eq!(copy.cwd(), path, "the commit does not have the folder");
    std::os::unix::fs::symlink(w.dir.path(), path.join("new")).unwrap();
    assert_eq!(copy.cwd(), path);
}
