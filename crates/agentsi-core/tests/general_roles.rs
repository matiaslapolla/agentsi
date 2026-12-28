//! `role.general.*` and `roles.roster` over the socket: a general role is a file of the data
//! root that every product can add to its roster. Each write sends `data.changed` of kind
//! `roles` and makes no commit, also when the data root is a git repo.

mod common;

use common::framed::Framed;
use common::{CoreProc, TempDir, cell};
use serde_json::{Value, json};
use std::path::Path;
use std::process::Command;

const REGISTRY: &str = r#"{
  "owner": { "name": "Ada", "language": "English" },
  "products": [
    { "id": "alpha", "name": "Alpha", "paths": ["/work/alpha"], "status": "active", "roles": ["pm", "dev"] },
    { "id": "beta", "name": "Beta", "paths": ["/work/beta"], "status": "active", "roles": ["pm"] }
  ]
}
"#;

fn kind(reply: &Value) -> &str {
    reply["error"]["data"]["kind"].as_str().unwrap_or("none")
}

fn message(reply: &Value) -> &str {
    reply["error"]["message"].as_str().unwrap_or_default()
}

fn git(root: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn data_root(dir: &TempDir) -> std::path::PathBuf {
    let root = dir.0.join("root");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("agentsi.config.json"), REGISTRY).unwrap();
    agentsi_store::db::open_writer(&root.join("agentsi.db")).unwrap();
    git(&root, &["init", "-q"]);
    git(&root, &["config", "user.name", "t"]);
    git(&root, &["config", "user.email", "t@example.com"]);
    git(&root, &["add", "agentsi.config.json"]);
    git(&root, &["commit", "-q", "-m", "registry"]);
    root
}

fn designer() -> Value {
    json!({
        "id": "designer",
        "name": "Designer",
        "description": "Reads the screens.",
        "body": "You are the designer."
    })
}

#[test]
fn a_general_role_is_stored_and_two_rosters_add_it_and_it_cannot_be_deleted_while_used() {
    let dir = TempDir::new();
    let root = data_root(&dir);
    let core = CoreProc::start_with(&dir, &[("AGENTSI_HOME", root.as_path())]);
    let mut c = Framed::connect(&core.socket.path);
    c.ok("core.subscribe", json!({"topics": ["data"]}));

    let made = c.ok("role.general.create", designer());
    assert_eq!(made["role"], designer());
    assert_eq!(
        c.next_event("data.changed"),
        json!({"product": "", "kind": "roles"})
    );
    let body = || {
        cell(
            &root,
            "select v.prompt from agents a join agent_versions v on v.agent = a.id and v.version = a.version where a.product = '' and a.id = 'designer' and a.archived_at is null",
        )
    };
    assert_eq!(body(), "You are the designer.");
    assert_eq!(git(&root, &["status", "--porcelain", "plugin"]), "");

    let r = c.call(
        "role.general.create",
        json!({"id": "dev", "name": "", "description": "", "body": "x"}),
    );
    assert_eq!(kind(&r), "invalid", "{r}");

    for product in ["alpha", "beta"] {
        let set = c.ok(
            "roles.roster",
            json!({"product": product, "roles": ["pm", "designer"]}),
        );
        assert_eq!(set["roster"], json!(["pm", "designer"]));
        assert_eq!(
            c.next_event("data.changed"),
            json!({"product": product, "kind": "roles"})
        );
        let listed = c.ok("roles.list", json!({"product": product}));
        assert_eq!(listed["roster"][1]["id"], "designer");
        assert_eq!(listed["roster"][1]["source"], "global");
    }
    let r = c.call(
        "roles.roster",
        json!({"product": "alpha", "roles": ["pm", "ghost"]}),
    );
    assert_eq!(kind(&r), "invalid", "{r}");

    let list = c.ok("role.general.list", json!({}));
    assert_eq!(list["roles"][0]["id"], "designer");
    assert_eq!(list["roles"][0]["used_by"], json!(["alpha", "beta"]));
    assert_eq!(
        list["builtin"],
        json!(["pm", "social", "dev", "qa", "scout"])
    );

    let r = c.call("role.general.delete", json!({"id": "designer"}));
    assert_eq!(kind(&r), "invalid", "{r}");
    assert!(message(&r).contains("alpha, beta"), "{r}");
    assert!(!body().is_empty());

    let mut edited = designer();
    edited["body"] = json!("You review the screens.");
    c.ok("role.general.update", edited);
    assert_eq!(c.next_event("data.changed")["kind"], "roles");
    let r = c.call(
        "role.general.update",
        json!({"id": "ghost", "name": "", "description": "", "body": "x"}),
    );
    assert_eq!(kind(&r), "not_found", "{r}");

    for product in ["alpha", "beta"] {
        c.ok("roles.roster", json!({"product": product, "roles": ["pm"]}));
    }
    c.ok("role.general.delete", json!({"id": "designer"}));
    assert_eq!(body(), "");
    assert_eq!(git(&root, &["rev-list", "--count", "HEAD"]).trim(), "1");
    assert_eq!(git(&root, &["diff", "--cached", "--name-only"]), "");
}

#[test]
fn make_general_moves_a_custom_role_and_the_roster_keeps_it() {
    let dir = TempDir::new();
    let root = data_root(&dir);
    let conn = agentsi_store::db::open_writer(&root.join("agentsi.db")).unwrap();
    conn.execute(
        "insert into agent_overlays (product, agent, body) values ('alpha', 'seo', '---\ndescription: Search\n---\nYou rank pages.')",
        [],
    )
    .unwrap();
    drop(conn);
    std::fs::write(
        root.join("agentsi.config.json"),
        REGISTRY.replace(r#""roles": ["pm", "dev"]"#, r#""roles": ["pm", "seo"]"#),
    )
    .unwrap();
    let core = CoreProc::start_with(&dir, &[("AGENTSI_HOME", root.as_path())]);
    let mut c = Framed::connect(&core.socket.path);
    c.ok("core.subscribe", json!({"topics": ["data"]}));

    let before = c.ok("roles.list", json!({"product": "alpha"}));
    assert_eq!(before["roster"][1]["source"], "custom");

    let made = c.ok(
        "role.general.promote",
        json!({"product": "alpha", "agent": "seo"}),
    );
    assert_eq!(made["role"]["id"], "seo");
    assert_eq!(made["role"]["description"], "Search");
    assert_eq!(
        c.next_event("data.changed"),
        json!({"product": "alpha", "kind": "roles"})
    );
    assert_ne!(
        cell(
            &root,
            "select prompt from agent_versions where product = '' and agent = 'seo'"
        ),
        ""
    );

    let after = c.ok("roles.list", json!({"product": "alpha"}));
    assert_eq!(after["roster"][1]["id"], "seo");
    assert_eq!(after["roster"][1]["source"], "global");
    assert_eq!(after["overlays"], json!([]));
    c.ok(
        "roles.roster",
        json!({"product": "beta", "roles": ["pm", "seo"]}),
    );

    let r = c.call(
        "role.general.promote",
        json!({"product": "alpha", "agent": "seo"}),
    );
    assert_eq!(kind(&r), "not_found", "{r}");
}
