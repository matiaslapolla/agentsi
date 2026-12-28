//! The complete bwrap argument list of a story command, for one worktree and one mask.
//! The TypeScript sandbox of version 0.2.0 gave the same list, except `--unshare-pid`
//! (owner decision, 2026-11-07). A change of this list changes what a story can reach.

use agentsi_agency::sandbox::{bwrap_args, node_modules_dirs, story_mask};
use std::path::Path;

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

#[test]
fn a_story_command_gets_exactly_these_bwrap_arguments() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let home = base.join("home");
    let root = base.join("data");
    let repo = base.join("repo");
    for d in [".ssh", ".aws", ".config/git", ".claude"] {
        std::fs::create_dir_all(home.join(d)).unwrap();
    }
    std::fs::create_dir_all(&root).unwrap();
    write(&repo.join(".env"), "A=1");
    write(&repo.join("app/.env.local"), "B=2");
    write(&repo.join("node_modules/x/index.js"), "");
    write(&repo.join("node_modules/x/.env"), "skipped");
    write(&repo.join("secrets/real.env"), "C=3");
    std::os::unix::fs::symlink(repo.join("secrets/real.env"), repo.join(".env.link")).unwrap();
    let wt = repo.join(".worktrees/S001-x");
    write(&wt.join("lib/node_modules/y/i.js"), "");
    write(&wt.join(".env"), "worktree env stays visible");

    let args = bwrap_args(
        &wt.to_string_lossy(),
        "run 'a b'",
        &node_modules_dirs(&wt),
        &story_mask(&repo, &home, &root),
    );
    let base = base.to_string_lossy();
    let args: Vec<String> = args.iter().map(|a| a.replace(&*base, "<B>")).collect();
    let want = "\
--ro-bind / /
--dev /dev
--proc /proc
--tmpfs /tmp
--tmpfs /run
--tmpfs <B>/home/.ssh
--tmpfs <B>/home/.aws
--tmpfs <B>/home/.config
--tmpfs <B>/home/.claude
--tmpfs <B>/data
--ro-bind /dev/null <B>/repo/.env
--ro-bind /dev/null <B>/repo/secrets/real.env
--ro-bind /dev/null <B>/repo/app/.env.local
--ro-bind <B>/home/.config/git <B>/home/.config/git
--bind <B>/repo/.worktrees/S001-x <B>/repo/.worktrees/S001-x
--ro-bind <B>/repo/.worktrees/S001-x/lib/node_modules <B>/repo/.worktrees/S001-x/lib/node_modules
--remount-ro <B>/home/.ssh
--remount-ro <B>/home/.aws
--remount-ro <B>/home/.config
--remount-ro <B>/home/.claude
--remount-ro <B>/data
--unshare-net
--unshare-pid
--die-with-parent
--new-session
--chdir <B>/repo/.worktrees/S001-x
-- sh -c";
    let (command, options) = args.split_last().unwrap();
    assert_eq!(command, "run 'a b'");
    assert_eq!(options, want.split_whitespace().collect::<Vec<_>>());
}
