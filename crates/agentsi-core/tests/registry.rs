//! `registry.*` on a real core: bad paths are refused, a failed write changes nothing, a
//! concurrent `roles.apply` loses no edit, the old file never changes, and a folder that moved
//! is offered and relinked only by a call.

mod common;

use common::framed::Framed;
use common::{CoreProc, TempDir, cell};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;

fn brief(roles: &Value) -> String {
    json!({"version": 1, "product": {"what": "w", "audience": "a", "stage": "idea"},
           "objectives": [{"id": "o1", "text": "t", "signal": "s", "due": "2030-01-01"}],
           "north_stars": [], "roles": roles})
    .to_string()
}

fn kind(reply: &Value) -> &str {
    reply["error"]["data"]["kind"].as_str().unwrap_or("none")
}

fn registry(work: &Path) -> String {
    format!(
        "{{\n  \"owner\": {{ \"name\": \"Ada\", \"language\": \"English\", \"tz\": \"UTC\" }},\n  \"products\": [\n    {{ \"id\": \"alpha\", \"name\": \"Alpha\", \"paths\": [\"{}\"], \"status\": \"active\", \"roles\": [\"pm\"], \"custom\": true }}\n  ],\n  \"extra\": {{ \"keep\": 1 }}\n}}\n",
        work.display()
    )
}

struct Env {
    dir: TempDir,
    root: PathBuf,
    work: PathBuf,
}

fn env() -> Env {
    let dir = TempDir::new();
    let root = dir.0.join("root");
    let work = dir.0.join("alpha");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(root.join("agentsi.config.json"), registry(&work)).unwrap();
    let conn = agentsi_store::db::open_writer(&root.join("agentsi.db")).unwrap();
    conn.execute(
        "insert into products (id, name, status) values ('alpha', 'Alpha', 'active')",
        [],
    )
    .unwrap();
    drop(conn);
    Env { dir, root, work }
}

fn start(e: &Env) -> CoreProc {
    CoreProc::start_with(&e.dir, &[("AGENTSI_HOME", e.root.as_path())])
}

fn file(e: &Env) -> String {
    std::fs::read_to_string(e.root.join("agentsi.config.json")).unwrap()
}

#[test]
fn registry_get_gives_the_owner_and_the_products() {
    let e = env();
    let core = start(&e);
    let mut c = Framed::connect(&core.socket.path);
    let r = c.ok("registry.get", json!({}));
    assert_eq!(r["owner"], json!({"name": "Ada", "language": "English"}));
    assert_eq!(
        r["products"],
        json!([{"id": "alpha", "name": "Alpha", "paths": [e.work.display().to_string()], "status": "active",
                "folders": [{"path": e.work.display().to_string(), "state": "found"}]}])
    );
}

#[test]
fn registry_update_keeps_each_unknown_key_and_writes_the_products_row() {
    let e = env();
    let core = start(&e);
    let mut c = Framed::connect(&core.socket.path);
    c.ok("core.subscribe", json!({"topics": ["data"]}));
    let second = e.dir.0.join("alpha-api");
    std::fs::create_dir_all(&second).unwrap();
    let paths = [e.work.display().to_string(), second.display().to_string()];
    let r = c.ok(
        "registry.update",
        json!({"owner": {"name": "Bea"}, "product": {"id": "alpha", "name": "Alpha 2", "paths": paths}}),
    );
    assert_eq!(r["owner"], json!({"name": "Bea", "language": "English"}));
    assert_eq!(r["products"][0]["name"], "Alpha 2");
    assert_eq!(r["products"][0]["paths"], json!(paths));
    let event = c.next_event("data.changed");
    assert_eq!(
        (event["product"].as_str(), event["kind"].as_str()),
        (Some("alpha"), Some("product"))
    );

    assert_eq!(file(&e), registry(&e.work), "the old file stays");
    assert_eq!(
        cell(&e.root, "select value from settings where key = 'owner.tz'"),
        "\"UTC\""
    );
    assert_eq!(
        cell(
            &e.root,
            "select value from settings where key = 'registry.extra'"
        ),
        r#"{"keep":1}"#
    );
    assert_eq!(
        cell(&e.root, "select extra || roster from products"),
        r#"{"custom":true}["pm"]"#
    );

    let listed = c.ok("product.list", json!({}));
    assert_eq!(listed["products"][0]["name"], "Alpha 2");
}

#[test]
fn registry_update_refuses_a_missing_path_an_empty_list_and_an_unknown_product() {
    let e = env();
    let core = start(&e);
    let mut c = Framed::connect(&core.socket.path);
    let before = c.ok("registry.get", json!({}));
    let cases = [
        (
            json!({"product": {"id": "alpha", "paths": ["/no/such/folder"]}}),
            "invalid",
        ),
        (
            json!({"product": {"id": "alpha", "paths": ["relative"]}}),
            "invalid",
        ),
        (json!({"product": {"id": "alpha", "paths": []}}), "invalid"),
        (json!({"product": {"id": "alpha", "name": "  "}}), "invalid"),
        (json!({"owner": {"language": ""}}), "invalid"),
        (json!({}), "invalid"),
        (json!({"product": {"id": "nope", "name": "N"}}), "not_found"),
    ];
    for (params, want) in cases {
        let r = c.call("registry.update", params.clone());
        assert_eq!(kind(&r), want, "{params} gave {r}");
    }
    assert_eq!(c.ok("registry.get", json!({})), before);
}

#[test]
fn a_folder_that_is_away_does_not_stop_a_change_of_the_others() {
    let e = env();
    let core = start(&e);
    let mut c = Framed::connect(&core.socket.path);
    let second = e.dir.0.join("alpha-api");
    std::fs::create_dir_all(&second).unwrap();
    std::fs::remove_dir_all(&e.work).unwrap();
    let (away, here) = (e.work.display().to_string(), second.display().to_string());
    let mut set = |paths: Value| {
        c.call(
            "registry.update",
            json!({"product": {"id": "alpha", "paths": paths}}),
        )
    };
    let r = set(json!([away, here]));
    assert_eq!(
        r["result"]["products"][0]["paths"],
        json!([away, here]),
        "{r}"
    );
    assert_eq!(kind(&set(json!([away, "/no/such"]))), "invalid");
    let r = set(json!([here]));
    assert_eq!(r["result"]["products"][0]["paths"], json!([here]), "{r}");
}

#[test]
fn a_failed_write_changes_neither_the_owner_nor_the_product() {
    let e = env();
    // The write of the product fails after the one of the owner.
    rusqlite::Connection::open(e.root.join("agentsi.db"))
        .unwrap()
        .execute_batch(
            "create trigger no_change before update of name on products when new.name = 'Changed'
             begin select raise(abort, 'no'); end",
        )
        .unwrap();
    let core = start(&e);
    let mut c = Framed::connect(&core.socket.path);
    let before = c.ok("registry.get", json!({}));
    let r = c.call(
        "registry.update",
        json!({"owner": {"name": "Bea"}, "product": {"id": "alpha", "name": "Changed"}}),
    );
    assert_eq!(kind(&r), "internal", "{r}");
    assert_eq!(c.ok("registry.get", json!({})), before);
    let listed = c.ok("product.list", json!({}));
    assert_eq!(listed["products"][0]["name"], "Alpha");
}

#[test]
fn a_concurrent_roles_apply_loses_no_edit() {
    let e = env();
    let core = start(&e);
    let socket = core.socket.path.clone();
    for round in 0..5 {
        let socket2 = socket.clone();
        let (roster, roles) = if round % 2 == 0 {
            (json!(["pm", "dev"]), json!({"pm": "x", "dev": "y"}))
        } else {
            (json!(["pm"]), json!({"pm": "x"}))
        };
        let stage = json!({"brief.json": brief(&roles), "roster.json": roster.to_string()});
        let apply = std::thread::spawn(move || {
            let mut c = Framed::connect(&socket2);
            c.ok(
                "roles.apply",
                json!({"product": "alpha", "yes": true,
                       "stage": stage}),
            )
        });
        let mut c = Framed::connect(&socket);
        let name = format!("Alpha {round}");
        c.ok(
            "registry.update",
            json!({"product": {"id": "alpha", "name": name}}),
        );
        let applied = apply.join().unwrap();
        assert_eq!(applied["applied"], true, "{applied}");
        let who = c.ok("product.whoami", json!({"product": "alpha"}));
        assert_eq!(who["product"]["name"], name);
        assert_eq!(who["product"]["roles"], roster);
    }
}

#[test]
fn registry_update_makes_no_commit_in_a_data_root_that_is_a_git_repo() {
    let e = env();
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
            .args(args)
            .current_dir(&e.root)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    git(&["init", "-q"]);
    git(&["add", "agentsi.config.json"]);
    git(&["commit", "-q", "-m", "registry"]);
    let core = start(&e);
    let mut c = Framed::connect(&core.socket.path);
    c.ok("registry.update", json!({"owner": {"language": "Spanish"}}));
    assert_eq!(git(&["rev-list", "--count", "HEAD"]).trim(), "1");
    assert!(!git(&["status", "--porcelain"]).contains("agentsi.config.json"));
}

#[test]
fn a_folder_that_moved_is_not_found_and_one_call_relinks_it() {
    let e = env();
    let home = e.dir.0.join("home");
    let (old, new) = (home.join("src/alpha"), home.join("work/alpha"));
    std::fs::create_dir_all(home.join("work")).unwrap();
    std::fs::create_dir_all(&old).unwrap();
    std::fs::write(e.root.join("agentsi.config.json"), registry(&old)).unwrap();
    let git = |dir: &Path, args: &[&str]| {
        let ok = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .current_dir(dir)
            .status()
            .unwrap()
            .success();
        assert!(ok, "git {args:?}");
    };
    git(&old, &["init", "-q"]);
    git(&old, &["commit", "-q", "--allow-empty", "-m", "one"]);
    let core = CoreProc::start_with(
        &e.dir,
        &[("AGENTSI_HOME", e.root.as_path()), ("HOME", home.as_path())],
    );
    let mut c = Framed::connect(&core.socket.path);
    c.ok("core.subscribe", json!({"topics": ["data"]}));
    let folder =
        |c: &mut Framed| c.ok("registry.get", json!({}))["products"][0]["folders"][0].clone();
    // The core reads the fingerprint by itself, after the start.
    common::wait_until("the fingerprint", || {
        folder(&mut c)["root_commit"].is_string()
    });
    assert_eq!(folder(&mut c)["state"], "found");
    assert_eq!(
        cell(&e.root, "select path from product_folders"),
        "src/alpha"
    );

    std::fs::rename(&old, &new).unwrap();
    assert_eq!(folder(&mut c)["state"], "not_found");
    let found = c.ok("registry.candidates", json!({"product": "alpha"}));
    assert_eq!(
        found,
        json!({"paths": [new.display().to_string()], "complete": true})
    );
    assert_eq!(
        folder(&mut c)["state"],
        "not_found",
        "a search relinks nothing"
    );

    let relink = |c: &mut Framed, path: &Path, position: u32| {
        c.call(
            "registry.relink",
            json!({"product": "alpha", "position": position, "path": path.display().to_string()}),
        )
    };
    let other = home.join("other");
    std::fs::create_dir_all(&other).unwrap();
    git(&other, &["init", "-q"]);
    git(&other, &["commit", "-q", "--allow-empty", "-m", "another"]);
    for (path, position, want) in [
        (&other, 0, "invalid"),
        (&old, 0, "invalid"),
        (&new, 7, "not_found"),
    ] {
        let r = relink(&mut c, path, position);
        assert_eq!(kind(&r), want, "{r}");
    }
    let r = relink(&mut c, &new, 0);
    assert_eq!(
        r["result"]["products"][0]["folders"][0]["state"], "found",
        "{r}"
    );
    assert_eq!(c.next_event("data.changed")["kind"], "product");
    assert_eq!(
        cell(&e.root, "select path from product_folders"),
        "work/alpha"
    );
}
