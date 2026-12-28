//! A project on a real core: `registry.suggest` and `registry.add`, the first conversation with
//! no setup, the brief and the stories of the owner, and `search.find`.

mod common;

use common::framed::Framed;
use common::{CoreProc, TempDir};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

struct Env {
    dir: TempDir,
    home: PathBuf,
}

fn env() -> Env {
    let dir = TempDir::new();
    let home = dir.0.join("home");
    std::fs::create_dir_all(home.join("code")).unwrap();
    std::fs::create_dir_all(dir.0.join("root")).unwrap();
    Env { dir, home }
}

fn start(e: &Env) -> CoreProc {
    let root = e.dir.0.join("root");
    CoreProc::start_with(&e.dir, &[("AGENTSI_HOME", &root), ("HOME", &e.home)])
}

fn repo(at: &Path) -> String {
    std::fs::create_dir_all(at.join(".git")).unwrap();
    std::fs::write(at.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    at.display().to_string()
}

fn kind(reply: &Value) -> &str {
    reply["error"]["data"]["kind"].as_str().unwrap_or("none")
}

fn files(dir: &Path) -> usize {
    std::fs::read_dir(dir).unwrap().count()
}

#[test]
fn a_suggested_repo_is_a_project_with_one_call_and_takes_a_conversation_at_once() {
    let e = env();
    let lumen = repo(&e.home.join("code/lumen"));
    let other = repo(&e.home.join("code/other"));
    let core = start(&e);
    let mut c = Framed::connect(&core.socket.path);
    c.ok("core.subscribe", json!({"topics": ["data"]}));
    let r = c.ok("registry.suggest", json!({}));
    let mut paths: Vec<_> = r["folders"].as_array().unwrap().clone();
    paths.sort_by_key(|f| f["name"].to_string());
    assert_eq!(
        json!(paths),
        json!([{"path": lumen, "name": "lumen"}, {"path": other, "name": "other"}])
    );
    assert_eq!(r["complete"], true);

    let r = c.ok("registry.add", json!({"path": lumen}));
    assert_eq!(r, json!({"product": "lumen", "added": true}));
    let event = c.next_event("data.changed");
    assert_eq!(
        (&event["product"], &event["kind"]),
        (&json!("lumen"), &json!("product"))
    );
    assert_eq!(
        files(Path::new(&lumen)),
        1,
        "nothing is written in the folder"
    );
    let listed = c.ok("product.list", json!({}));
    assert_eq!(listed["products"][0]["path"], lumen.as_str());
    assert_eq!(
        c.ok("roles.brief", json!({"product": "lumen"}))["brief"],
        Value::Null
    );
    assert_eq!(
        c.ok("roles.validate", json!({"product": "lumen"}))["valid"],
        true
    );
    let t = c.ok("threads.create", json!({"product": "lumen"}));
    assert_eq!(t["thread"]["agent"]["id"], "pm");

    // It is no suggestion any more, and a second add gives the same project.
    let r = c.ok("registry.suggest", json!({}));
    assert_eq!(r["folders"], json!([{"path": other, "name": "other"}]));
    let r = c.ok("registry.add", json!({"path": format!("{lumen}/")}));
    assert_eq!(r, json!({"product": "lumen", "added": false}));
    c.ok(
        "archive.archive",
        json!({"product": "lumen", "kind": "product"}),
    );
    c.ok("registry.add", json!({"path": lumen}));
    let listed = c.ok("product.list", json!({}));
    assert_eq!(listed["products"][0]["archived"], Value::Null, "{listed}");
}

#[test]
fn any_folder_can_be_a_project_and_a_path_that_is_none_is_refused() {
    let e = env();
    let plain = e.dir.0.join("Notes of 2026");
    std::fs::create_dir_all(&plain).unwrap();
    std::fs::write(plain.join("a.txt"), "x").unwrap();
    let core = start(&e);
    let mut c = Framed::connect(&core.socket.path);
    let r = c.ok("registry.add", json!({"path": plain.display().to_string()}));
    assert_eq!(r["product"], "notes-of-2026");
    let file = plain.join("a.txt").display().to_string();
    for bad in ["code", "/no/such/folder", file.as_str()] {
        assert_eq!(
            kind(&c.call("registry.add", json!({"path": bad}))),
            "invalid",
            "{bad}"
        );
    }
    assert_eq!(
        c.ok("product.list", json!({}))["products"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn the_owner_writes_the_brief_and_turns_stories_on_and_off() {
    let e = env();
    let lumen = repo(&e.home.join("code/lumen"));
    let core = start(&e);
    let mut c = Framed::connect(&core.socket.path);
    c.ok("registry.add", json!({"path": lumen}));
    let brief = json!({"what": "Reminders", "stage": "building", "out_of_scope": ["A web app"],
        "objectives": [{"id": "", "text": "Ten users", "signal": "Logins", "due": "2027-03-01"}]});
    let r = c.ok(
        "roles.brief_set",
        json!({"product": "lumen", "brief": brief}),
    );
    assert_eq!(r["brief"]["objectives"][0]["id"], "o1");
    assert_eq!(c.ok("roles.brief", json!({"product": "lumen"})), r);
    assert_eq!(
        c.ok("roles.validate", json!({"product": "lumen"}))["valid"],
        true
    );
    let bad = json!({"what": "Reminders", "stage": "dreaming", "objectives": []});
    let refused = c.call("roles.brief_set", json!({"product": "lumen", "brief": bad}));
    assert_eq!(kind(&refused), "invalid");
    assert_eq!(c.ok("roles.brief", json!({"product": "lumen"})), r);

    let config = json!({"product": "lumen"});
    assert!(c.call("story.config", config.clone())["error"].is_object());
    c.ok(
        "story.configure",
        json!({"product": "lumen",
        "stories": {"test": "npm test -- {files}", "gate": ["npm run lint"]}}),
    );
    let on = c.ok("story.config", config.clone());
    assert_eq!(
        (&on["repo"], &on["budget_usd"]),
        (&json!(lumen), &json!(5.0))
    );
    for bad in [
        json!({"test": "npm test", "gate": ["x"]}),
        json!({"test": "t {files}", "gate": []}),
        json!({"test": "t {files}", "gate": ["x"], "budget_usd": -1.0}),
    ] {
        let r = c.call(
            "story.configure",
            json!({"product": "lumen", "stories": bad}),
        );
        assert_eq!(kind(&r), "invalid", "{r}");
    }
    assert_eq!(c.ok("story.config", config.clone()), on);
    c.ok(
        "story.configure",
        json!({"product": "lumen", "stories": null}),
    );
    assert!(c.call("story.config", config)["error"].is_object());
}

#[test]
fn the_search_finds_a_ticket_of_each_project() {
    let e = env();
    let core_paths = ["one", "two"].map(|n| repo(&e.home.join("code").join(n)));
    let core = start(&e);
    let mut c = Framed::connect(&core.socket.path);
    for (path, product) in core_paths.iter().zip(["one", "two"]) {
        c.ok("registry.add", json!({"path": path}));
        c.ok(
            "ticket.add",
            json!({"product": product, "kind": "todo", "title": "Retry the queue",
            "body": "It gives up after one error.", "author": {"by": "owner", "id": ""}}),
        );
    }
    let hits = |c: &mut Framed, params: Value| -> Vec<Value> {
        c.ok("search.find", params)["hits"]
            .as_array()
            .unwrap()
            .clone()
    };
    assert_eq!(
        hits(&mut c, json!({"kind": "ticket", "query": "queue"})).len(),
        2
    );
    let one = hits(
        &mut c,
        json!({"kind": "ticket", "query": "gives up", "product": "two"}),
    );
    assert_eq!(one.len(), 1);
    assert_eq!(one[0]["product"], "two");
    assert_eq!(one[0]["snippet"], "It gives up after one error.");
    for kind in ["minutes", "story"] {
        assert!(hits(&mut c, json!({"kind": kind, "query": "queue"})).is_empty());
    }
}
