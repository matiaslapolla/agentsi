//! `decision.*` and `archive.*` on a real core: the results, the errors, the delay of a verdict,
//! the undo and the `data.changed` event.

mod common;

use common::framed::Framed;
use common::{CoreProc, TempDir};
use serde_json::{Value, json};

const REGISTRY: &str = r#"{"owner":{"name":"Ada","language":"English"},"products":[
  {"id":"alpha","name":"Alpha","paths":["/work/alpha"],"status":"active","roles":["pm"]}]}"#;

const MINUTES: &str = r#"{"id":"m1","product":"alpha","status":"valid","priorities":[
  {"title":"a","why":"w","owner_role":"pm","objective":null,"sources":[]},
  {"title":"b","why":"w","owner_role":"pm","objective":null,"sources":[]}],
  "decisions":[{"text":"go","why":"w","priorities":[1]}]}"#;

fn setup(dir: &TempDir) -> std::path::PathBuf {
    let root = dir.0.join("root");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("agentsi.config.json"), REGISTRY).unwrap();
    let conn = agentsi_store::db::open_writer(&root.join("agentsi.db")).unwrap();
    conn.execute_batch(&format!(
        "insert into products (id, name, status) values ('alpha', 'Alpha', 'active');
         insert into minutes (id, product, status, created_at, data) values ('m1', 'alpha', 'valid', '2026-10-01T10:00:00.000Z', '{}');
         insert into priorities (minutes_id, idx, title) values ('m1', 0, 'a'), ('m1', 1, 'b');
         insert into decisions (id, product, minutes_id, text, why, status, kind, action, agent)
           values (1, 'alpha', 'm1', 'go', 'w', 'pending', 'minutes', 'Run it', 'pm'),
                  (2, 'alpha', null, 'reflect', 'w', 'pending', 'reflection', null, null);",
        MINUTES.replace('\n', "")
    ))
    .unwrap();
    root
}

fn kind(reply: &Value) -> &str {
    reply["error"]["data"]["kind"].as_str().unwrap_or("none")
}

#[test]
fn the_owner_decides_adds_and_archives_and_each_write_sends_an_event() {
    let dir = TempDir::new();
    let home = setup(&dir);
    let core = CoreProc::start_with(&dir, &[("AGENTSI_HOME", home.as_path())]);
    let mut c = Framed::connect(&core.socket.path);
    c.ok("core.subscribe", json!({"topics": ["data"]}));

    let r = c.ok("decision.pending", json!({"product": "alpha"}));
    assert_eq!(
        r["decisions"],
        json!([
            {"id": 1, "minutes_id": "m1", "text": "go", "why": "w", "action": "Run it", "agent": "pm"},
            {"id": 2, "minutes_id": null, "text": "reflect", "why": "w", "action": null, "agent": null}])
    );

    let r = c.ok(
        "decision.decide",
        json!({"decision": 1, "status": "approved"}),
    );
    assert_eq!(
        r,
        json!({"product": "alpha", "minutes_id": "m1", "status": "approved", "action": "Run it"})
    );
    assert_eq!(c.next_event("data.changed")["kind"], "decision");
    assert_eq!(c.next_event("data.changed")["kind"], "minutes");
    let r = c.call(
        "decision.decide",
        json!({"decision": 2, "status": "approved"}),
    );
    assert_eq!(kind(&r), "unavailable", "{r}");
    let r = c.call(
        "decision.decide",
        json!({"decision": 77, "status": "approved"}),
    );
    assert_eq!(kind(&r), "not_found", "{r}");

    let r = c.ok(
        "decision.add",
        json!({"product": "alpha", "text": " Pick a name ", "why": "It is open", "action": ""}),
    );
    assert_eq!(r, json!({"id": 3}));
    assert_eq!(c.next_event("data.changed")["kind"], "decision");
    let r = c.call(
        "decision.add",
        json!({"product": "alpha", "text": " ", "why": "x"}),
    );
    assert_eq!(kind(&r), "invalid", "{r}");
    let r = c.call(
        "decision.add",
        json!({"product": "nope", "text": "t", "why": "w"}),
    );
    assert_eq!(kind(&r), "not_found", "{r}");

    c.ok(
        "archive.archive",
        json!({"product": "alpha", "kind": "decision", "id": "3"}),
    );
    assert_eq!(c.next_event("data.changed")["kind"], "decision");
    let r = c.call(
        "decision.decide",
        json!({"decision": 3, "status": "approved"}),
    );
    assert_eq!(kind(&r), "conflict", "{r}");
    assert_eq!(
        r["error"]["message"],
        "Decision 3 is archived. Run agentsi restore 3 first, then decide."
    );
    let r = c.call(
        "archive.archive",
        json!({"product": "alpha", "kind": "decision", "id": "3"}),
    );
    assert_eq!(r["error"]["message"], "Decision 3 is already archived.");
    c.ok(
        "archive.restore",
        json!({"product": "alpha", "kind": "decision", "id": "3"}),
    );
    c.ok(
        "archive.archive",
        json!({"product": "alpha", "kind": "minutes", "id": "m1"}),
    );
    let r = c.call(
        "archive.restore",
        json!({"product": "alpha", "kind": "minutes", "id": "zz"}),
    );
    assert_eq!(kind(&r), "not_found", "{r}");
    let r = c.call(
        "archive.archive",
        json!({"product": "alpha", "kind": "minutes"}),
    );
    assert_eq!(kind(&r), "invalid", "{r}");
}

#[test]
fn a_data_root_without_a_database_gets_one_on_first_use() {
    let dir = TempDir::new();
    let home = dir.0.join("root");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(home.join("agentsi.config.json"), REGISTRY).unwrap();
    let core = CoreProc::start_with(&dir, &[("AGENTSI_HOME", home.as_path())]);
    let mut c = Framed::connect(&core.socket.path);
    c.ok("decision.pending", json!({"product": "alpha"}));
    assert!(home.join("agentsi.db").exists());
}

/// B7 of the U27 review: the app reads its product list again at this event.
#[test]
fn archiving_and_restoring_a_product_each_send_data_changed_of_kind_product() {
    let dir = TempDir::new();
    let home = setup(&dir);
    let core = CoreProc::start_with(&dir, &[("AGENTSI_HOME", home.as_path())]);
    let mut c = Framed::connect(&core.socket.path);
    c.ok("core.subscribe", json!({"topics": ["data"]}));
    for method in ["archive.archive", "archive.restore"] {
        c.ok(method, json!({"product": "alpha", "kind": "product"}));
        let event = c.next_event("data.changed");
        assert_eq!(
            (event["product"].as_str(), event["kind"].as_str()),
            (Some("alpha"), Some("product"))
        );
        let listed = c.ok("product.list", json!({}));
        assert_eq!(
            listed["products"][0]["archived"].as_bool().unwrap_or(false),
            method == "archive.archive"
        );
    }
}

#[test]
fn decision_archived_lists_the_archived_decisions_and_a_restore_removes_one() {
    let dir = TempDir::new();
    let home = setup(&dir);
    let core = CoreProc::start_with(&dir, &[("AGENTSI_HOME", home.as_path())]);
    let mut c = Framed::connect(&core.socket.path);
    let ids = |c: &mut Framed| -> Vec<i64> {
        let r = c.ok("decision.archived", json!({"product": "alpha"}));
        r["decisions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d["id"].as_i64().unwrap())
            .collect()
    };
    assert!(ids(&mut c).is_empty());
    for id in ["1", "2"] {
        c.ok(
            "archive.archive",
            json!({"product": "alpha", "kind": "decision", "id": id}),
        );
    }
    assert_eq!(ids(&mut c), [2, 1]);
    let r = c.ok("decision.archived", json!({"product": "alpha"}));
    assert_eq!(
        r["decisions"][1],
        json!({"id": 1, "kind": "minutes", "minutes_id": "m1", "text": "go", "why": "w",
               "action": "Run it", "status": "pending"})
    );
    c.ok(
        "archive.restore",
        json!({"product": "alpha", "kind": "decision", "id": "1"}),
    );
    assert_eq!(ids(&mut c), [2]);

    let r = c.call("decision.archived", json!({"product": "nope"}));
    assert_eq!(kind(&r), "not_found", "{r}");
}

#[test]
fn decision_archived_without_a_database_gets_one_on_first_use() {
    let dir = TempDir::new();
    let home = dir.0.join("root");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(home.join("agentsi.config.json"), REGISTRY).unwrap();
    let core = CoreProc::start_with(&dir, &[("AGENTSI_HOME", home.as_path())]);
    let mut c = Framed::connect(&core.socket.path);
    c.ok("decision.archived", json!({"product": "alpha"}));
    assert!(home.join("agentsi.db").exists());
}

fn status(c: &mut Framed, id: i64) -> Value {
    let r = c.ok("decision.get", json!({"product": "alpha", "ids": [id]}));
    r["decisions"][0].clone()
}

#[test]
fn a_verdict_has_a_reason_and_an_undo_and_the_share_counts_it() {
    let dir = TempDir::new();
    let home = setup(&dir);
    let core = CoreProc::start_with(&dir, &[("AGENTSI_HOME", home.as_path())]);
    let mut c = Framed::connect(&core.socket.path);
    let of_pm = json!({"product": "alpha", "agent": "pm"});
    let share = |c: &mut Framed| c.ok("learning.get", of_pm.clone())["decisions"].clone();
    assert_eq!(
        share(&mut c),
        json!({"agent": "pm", "approved": 0, "rejected": 0, "pending": 1, "share": null})
    );
    let undo = json!({"decision": 1});
    assert_eq!(kind(&c.call("decision.undo", undo.clone())), "conflict");
    c.ok(
        "decision.decide",
        json!({"decision": 1, "status": "rejected", "reason": " Too early "}),
    );
    let d = status(&mut c, 1);
    assert_eq!(
        (&d["status"], &d["reason"]),
        (&json!("rejected"), &json!("Too early"))
    );
    assert_eq!(share(&mut c)["share"], 0.0);
    let r = c.ok("decision.undo", undo);
    assert_eq!(r["decision"]["status"], "pending");
    let d = status(&mut c, 1);
    assert_eq!(
        (&d["reason"], &d["decided_at"]),
        (&Value::Null, &Value::Null)
    );
    c.ok(
        "decision.decide",
        json!({"decision": 1, "status": "approved"}),
    );
    assert_eq!(share(&mut c)["share"], 1.0);

    let long = json!({"decision": 1, "status": "approved", "reason": "x".repeat(1001)});
    assert_eq!(kind(&c.call("decision.decide", long)), "invalid");
    let late = json!({"decision": 1, "status": "approved", "delay_ms": 60_001});
    assert_eq!(kind(&c.call("decision.decide", late)), "invalid");
    let who = json!({"product": "alpha", "text": "t", "why": "w", "agent": "nobody"});
    assert_eq!(kind(&c.call("decision.add", who)), "invalid");
}

#[test]
fn a_delayed_verdict_applies_with_no_client_and_after_a_restart_unless_the_owner_takes_it_back() {
    let dir = TempDir::new();
    let home = setup(&dir);
    let start = || CoreProc::start_with(&dir, &[("AGENTSI_HOME", home.as_path())]);
    let core = start();
    let mut c = Framed::connect(&core.socket.path);
    let decide = |id: i64, ms: u32| json!({"decision": id, "status": "approved", "delay_ms": ms});

    let r = c.ok("decision.decide", decide(1, 60_000));
    assert!(r["applies_at"].is_string(), "{r}");
    let d = status(&mut c, 1);
    assert_eq!(
        (&d["status"], &d["waiting"]["status"]),
        (&json!("pending"), &json!("approved"))
    );
    let pending = c.ok("decision.pending", json!({"product": "alpha"}));
    assert_eq!(pending["decisions"].as_array().unwrap().len(), 1);
    c.ok("decision.undo", json!({"decision": 1}));
    assert_eq!(status(&mut c, 1)["waiting"], Value::Null);

    // The client goes away, and the verdict applies.
    c.ok("decision.decide", decide(1, 200));
    drop(c);
    let mut c = Framed::connect(&core.socket.path);
    common::wait_until("the verdict applies", || {
        status(&mut c, 1)["status"] == "approved"
    });
    c.ok("decision.undo", json!({"decision": 1}));

    // The core stops in the delay. The next one applies the verdict.
    c.ok("decision.decide", decide(1, 1_500));
    drop(c);
    drop(core);
    let _core = start();
    let mut c = Framed::connect(&dir.socket().path);
    common::wait_until("the verdict applies", || {
        status(&mut c, 1)["status"] == "approved"
    });
}

#[test]
fn a_delayed_verdict_that_cannot_apply_never_hides_its_decision() {
    let dir = TempDir::new();
    let home = setup(&dir);
    let core = CoreProc::start_with(&dir, &[("AGENTSI_HOME", home.as_path())]);
    let mut c = Framed::connect(&core.socket.path);
    let sql = |text: &str| {
        let conn = agentsi_store::db::open_writer(&home.join("agentsi.db")).unwrap();
        conn.execute_batch(text).unwrap();
    };
    let later = |ms: u32| json!({"decision": 1, "status": "approved", "delay_ms": ms});
    let waits = |c: &mut Framed| {
        let r = c.ok("decision.pending", json!({"product": "alpha"}));
        r["decisions"].to_string().contains("\"go\"")
    };

    // The body of the minutes goes in the delay. The decision waits for the owner again.
    c.ok("decision.decide", later(400));
    assert!(!waits(&mut c));
    sql("update minutes set data = null");
    common::wait_until("the decision is back", || waits(&mut c));
    assert_eq!(status(&mut c, 1)["waiting"], Value::Null);
    // Now the call says it at once.
    assert_eq!(kind(&c.call("decision.decide", later(400))), "not_found");
    assert!(waits(&mut c));

    // An archived decision takes no verdict, also not one that waited.
    sql(&format!(
        "update minutes set data = '{}'",
        MINUTES.replace('\n', "")
    ));
    c.ok("decision.decide", later(60_000));
    c.ok(
        "archive.archive",
        json!({"product": "alpha", "kind": "decision", "id": "1"}),
    );
    let d = status(&mut c, 1);
    assert_eq!(
        (&d["status"], &d["waiting"]),
        (&json!("pending"), &Value::Null)
    );
}

#[test]
fn a_delayed_verdict_and_an_undo_are_each_in_the_activity_record_one_time() {
    let dir = TempDir::new();
    let home = setup(&dir);
    let start = || CoreProc::start_with(&dir, &[("AGENTSI_HOME", home.as_path())]);
    let core = start();
    let mut c = Framed::connect(&core.socket.path);
    // Newest first, without the proposals.
    let verdicts = |c: &mut Framed| -> Vec<String> {
        let r = c.ok(
            "activity.list",
            json!({"product": "alpha", "types": ["decision"]}),
        );
        let texts = r["entries"].as_array().unwrap().iter();
        texts
            .map(|e| e["text"].as_str().unwrap().to_string())
            .filter(|t| !t.starts_with("Decision proposed"))
            .collect()
    };
    let decide = |status: &str, ms: u32| json!({"decision": 1, "status": status, "delay_ms": ms});

    // Taken back in its delay, a verdict leaves nothing. The later entries show that the record
    // was read after it.
    c.ok("decision.decide", decide("rejected", 60_000));
    c.ok("decision.undo", json!({"decision": 1}));
    c.ok("decision.decide", decide("approved", 200));
    let approved = ["Decision approved: go"];
    common::wait_until("the verdict is in the record", || {
        verdicts(&mut c) == approved
    });
    c.ok("decision.undo", json!({"decision": 1}));
    let both = ["Decision open again: go", "Decision approved: go"];
    common::wait_until("the undo is in the record", || verdicts(&mut c) == both);

    // The next start reads the decisions again, and applies the verdict that waits.
    c.ok("decision.decide", decide("rejected", 1_000));
    drop(c);
    drop(core);
    let _core = start();
    let mut c = Framed::connect(&dir.socket().path);
    let all = [
        "Decision rejected: go",
        "Decision open again: go",
        "Decision approved: go",
    ];
    common::wait_until("the last verdict is in the record", || {
        verdicts(&mut c) == all
    });
}
