//! A repo that moved is found by its remote and its first commit, and only the owner relinks
//! it. One test function: it sets `HOME` for the whole process.

use agentsi_agency::registry::{self, Product, Registry};
use agentsi_agency::relink::{candidates, fingerprint, folder, refresh, refusal, relink, taken};
use agentsi_store::Store;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .args(["-c", "user.name=T", "-c", "user.email=t@example.invalid"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .status()
        .unwrap()
        .success();
    assert!(ok, "git {args:?}");
}

fn repo(path: &Path, remote: &str) {
    std::fs::create_dir_all(path.join("app")).unwrap();
    git(path, &["init", "-q", "-b", "main"]);
    std::fs::write(path.join("app/a.txt"), path.display().to_string()).unwrap();
    git(path, &["add", "."]);
    git(path, &["commit", "-q", "-m", "first"]);
    git(path, &["commit", "-q", "--allow-empty", "-m", "second"]);
    git(path, &["remote", "add", "origin", remote]);
}

#[test]
fn a_moved_repo_is_offered_and_never_relinked_alone() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().canonicalize().unwrap().join("home");
    let src = home.join("src");
    // SAFETY: this is the only test of the binary, and no other thread runs yet.
    unsafe { std::env::set_var("HOME", &home) };
    repo(
        &src.join("demo"),
        "https://ghp_secret@example.com/me/demo.git",
    );
    repo(&src.join("other"), "https://example.com/me/other.git");
    std::fs::create_dir_all(home.join("plain")).unwrap();

    let store = Store::open(&dir.path().join("agentsi.db")).unwrap();
    let paths: Vec<PathBuf> = vec![src.join("demo"), src.join("demo/app"), home.join("plain")];
    let product = Product {
        id: "demo".into(),
        name: "Demo".into(),
        paths: paths.iter().map(|p| p.display().to_string()).collect(),
        status: "active".into(),
        roles: vec!["pm".into()],
    };
    let main = product.paths[0].clone();
    store
        .write(move |tx| {
            registry::add(tx, &product)?;
            registry::set_stories(tx, "demo", Some(&json!({"repo": main, "test": "x"})))?;
            tx.execute(
                "insert into index_state values ('demo', ?1, 'abc', 'x')",
                [main],
            )?;
            Ok(())
        })
        .unwrap();
    refresh(&store).unwrap();
    let at = |n: u32| store.read(|c| Ok(folder(c, "demo", n).unwrap())).unwrap();
    assert_eq!(
        at(0).remote.as_deref(),
        Some("https://example.com/me/demo.git"),
        "no token in the database"
    );
    assert_eq!(at(0).root_commit.as_ref().map(String::len), Some(40));
    assert_eq!(at(1).inside.as_deref(), Some("app"));
    assert_eq!(at(1).root_commit, at(0).root_commit);
    assert_eq!((at(2).remote, at(2).root_commit), (None, None));

    // Nothing moved: the folder of a product is no candidate.
    let limit = Duration::from_secs(20);
    let find = |n: u32| {
        let taken = store.read(taken).unwrap();
        candidates(&at(n), &taken, limit)
    };
    assert_eq!(find(0), (vec![], true));

    // The repo moves. A clone by another address and a fork with another name come up too late:
    // the clone matches, the fork does not.
    std::fs::create_dir_all(home.join("work/deep")).unwrap();
    std::fs::rename(src.join("demo"), home.join("work/deep/demo")).unwrap();
    git(&home, &["clone", "-q", "work/deep/demo", "zz-clone"]);
    git(
        &home.join("zz-clone"),
        &["remote", "set-url", "origin", "git@example.com:me/demo.git"],
    );
    git(&home, &["clone", "-q", "work/deep/demo", "fork"]);
    git(&home, &["clone", "-q", "work/deep/demo", ".hidden"]);
    let moved = home.join("work/deep/demo");
    assert_eq!(find(0), (vec![moved.clone(), home.join("zz-clone")], true));
    assert_eq!(find(1).0[0], moved.join("app").clone());
    assert_eq!(find(2), (vec![], true), "no fingerprint, no candidate");
    // A search and a refresh change nothing.
    refresh(&store).unwrap();
    assert_eq!(at(0).path, "src/demo");
    assert_eq!(at(0).root_commit.as_ref().map(String::len), Some(40));

    // Another repo takes the old place: the fingerprint stays the one of the product.
    let known = at(0);
    std::fs::rename(src.join("other"), src.join("demo")).unwrap();
    refresh(&store).unwrap();
    assert_eq!(at(0), known);
    assert!(refusal(&at(0), &fingerprint(&src.join("demo"))).is_some());
    assert!(refusal(&at(0), &fingerprint(&home.join("plain"))).is_some());
    assert!(refusal(&at(0), &fingerprint(&moved)).is_none());
    assert!(refusal(&at(2), &fingerprint(&src.join("demo"))).is_none());

    let (from, to) = (at(0), moved.clone());
    store
        .write(move |tx| relink(tx, "demo", &from, &to, &fingerprint(&to)))
        .unwrap();
    assert_eq!(at(0).path, "work/deep/demo");
    store
        .read(|c| {
            let r = Registry::load(c)?;
            assert_eq!(r.products[0].paths[0], moved.display().to_string());
            assert_eq!(
                r.products[0].paths[1],
                src.join("demo/app").display().to_string()
            );
            assert_eq!(
                registry::stories(c, "demo")?.unwrap()["repo"],
                moved.display().to_string()
            );
            let index: String = c.query_row("select path from index_state", [], |r| r.get(0))?;
            assert_eq!(index, moved.display().to_string());
            Ok(())
        })
        .unwrap();
    // The remote of a repo can change. The product follows it.
    git(
        &moved,
        &["remote", "set-url", "origin", "https://new.example/x"],
    );
    refresh(&store).unwrap();
    assert_eq!(at(0).remote.as_deref(), Some("https://new.example/x"));
}
