//! The page of a project: a folder that moved, the brief and the stories.

use agentsi_proto::registry_api::{CandidatesResult, RegistryResult};
use agentsi_proto::roles_api::BriefView;
use agentsi_proto::story_api::StoryConfig;
use gpui::{TestAppContext, VisualTestContext};
use gpui_kit::{App, AppContext as _, Context, Entity, Window};
use serde_json::{Value, json};

use super::{Flash, ProjectScreen};
use crate::model::test_core::{TestCore, received, test_core};

fn registry(folders: &[(&str, &str)]) -> RegistryResult {
    let paths: Vec<_> = folders.iter().map(|(p, _)| *p).collect();
    let folders: Vec<_> = folders
        .iter()
        .map(|(p, state)| json!({"path": p, "state": state}))
        .collect();
    serde_json::from_value(json!({"owner": {"name": "Ana", "language": "English"},
        "products": [{"id": "demo", "name": "Demo", "paths": paths, "status": "active", "folders": folders}]}))
    .unwrap()
}

fn brief() -> BriefView {
    serde_json::from_value(json!({"what": "A mail client that keeps the promises of the owner.",
        "audience": "Small teams", "stage": "building",
        "objectives": [{"id": "o1", "text": "Ten teams use it each day", "signal": "Logins", "due": "2027-03-31"}],
        "north_stars": ["docs/product.md"], "out_of_scope": ["A web version"],
        "sources_of_truth": [{"kind": "issues", "ref": "github.com/a/b", "note": "Bugs"}], "updated_at": null}))
    .unwrap()
}

fn open(cx: &mut TestAppContext) -> (TestCore, Entity<ProjectScreen>, &mut VisualTestContext) {
    let mut t = test_core(cx);
    cx.update(agentsi_ui::init);
    let core = t.core.clone();
    let (screen, cx) = cx.add_window_view(|_, cx| ProjectScreen::new("demo".into(), core, cx));
    cx.run_until_parked();
    let sent: Vec<_> = received(&mut t.sent)
        .iter()
        .map(|r| r["method"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(sent, ["registry.get", "roles.brief", "story.config"]);
    (t, screen, cx)
}

fn reply(t: &TestCore, cx: &mut VisualTestContext, request: &Value, result: Value) {
    let link = t.core.read_with(cx, |s, _| s.link.clone());
    link.take(&json!({"jsonrpc": "2.0", "id": request["id"], "result": result}));
    cx.run_until_parked();
}

fn refuse(t: &TestCore, cx: &mut VisualTestContext, request: &Value, why: &str) {
    let link = t.core.read_with(cx, |s, _| s.link.clone());
    link.take(
        &json!({"jsonrpc": "2.0", "id": request["id"], "error": {"code": -32000,
        "message": why, "data": {"kind": "invalid", "hint": ""}}}),
    );
    cx.run_until_parked();
}

#[gpui::test]
fn a_folder_that_moved_is_looked_for_and_changes_only_with_the_owner(cx: &mut TestAppContext) {
    let (mut t, screen, cx) = open(cx);
    screen.update(cx, |s, cx| {
        s.registry(Ok(registry(&[("/a", "found"), ("/old", "not_found")])), cx)
    });
    cx.run_until_parked();
    let sent = received(&mut t.sent);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["method"], "registry.candidates");
    assert_eq!(sent[0]["params"], json!({"product": "demo", "position": 1}));
    reply(
        &t,
        cx,
        &sent[0],
        json!({"paths": ["/new", "/copy"], "complete": true}),
    );
    assert!(cx.debug_bounds("project-lost").is_some());
    // The same registry again asks nothing, and nothing was written.
    screen.update(cx, |s, cx| {
        s.registry(Ok(registry(&[("/a", "found"), ("/old", "not_found")])), cx)
    });
    assert!(received(&mut t.sent).is_empty());

    screen.update(cx, |s, cx| s.relink(1, "/new".into(), cx));
    let sent = received(&mut t.sent);
    assert_eq!(sent[0]["method"], "registry.relink");
    assert_eq!(
        sent[0]["params"],
        json!({"product": "demo", "position": 1, "path": "/new"})
    );
    let now = serde_json::to_value(registry(&[("/a", "found"), ("/new", "found")])).unwrap();
    reply(&t, cx, &sent[0], now);
    assert!(cx.debug_bounds("project-lost").is_none());
}

#[gpui::test]
fn another_repo_needs_a_second_yes(cx: &mut TestAppContext) {
    let (mut t, screen, cx) = open(cx);
    screen.update(cx, |s, cx| {
        s.registry(Ok(registry(&[("/old", "not_found")])), cx);
        s.relink(0, "/other".into(), cx);
    });
    let sent = received(&mut t.sent);
    refuse(&t, cx, &sent[1], "It is not the same repo.");
    assert!(cx.debug_bounds("project-other").is_some());
    assert!(received(&mut t.sent).is_empty());
    screen.update(cx, |s, cx| s.take_other(cx));
    let sent = received(&mut t.sent);
    assert_eq!(sent[0]["method"], "registry.update");
    assert_eq!(
        sent[0]["params"]["product"],
        json!({"id": "demo", "paths": ["/other"]})
    );
}

#[gpui::test]
fn an_edit_of_the_brief_starts_with_the_stored_one_and_a_bad_one_stays_open(
    cx: &mut TestAppContext,
) {
    let (mut t, screen, cx) = open(cx);
    screen.update_in(cx, |s, window, cx| {
        s.registry(Ok(registry(&[("/a", "found")])), cx);
        s.brief.settle(Ok(Some(brief())));
        s.edit_brief(window, cx);
        s.save_brief(cx);
    });
    let sent = received(&mut t.sent);
    assert_eq!(sent[0]["method"], "roles.brief_set");
    let b = &sent[0]["params"]["brief"];
    assert_eq!(b["what"], brief().what.as_str());
    assert_eq!(b["objectives"][0]["id"], "o1");
    assert_eq!(
        b["sources_of_truth"],
        json!([{"kind": "issues", "ref": "github.com/a/b", "note": "Bugs"}])
    );
    refuse(&t, cx, &sent[0], "Not today.");
    screen.update_in(cx, |s, window, cx| {
        assert!(s.brief_form.is_some(), "the words of the owner stay");
        assert!(matches!(&s.flash, Some((_, Flash::Failed(_)))));
        // A reload of the page keeps them too.
        s.reload(cx);
        assert!(s.brief_form.is_some());
        // A project with no brief starts empty, and asks for the words first.
        s.brief.settle(Ok(None));
        s.edit_brief(window, cx);
        s.save_brief(cx);
    });
    let methods: Vec<_> = received(&mut t.sent)
        .iter()
        .map(|r| r["method"].clone())
        .collect();
    assert!(!methods.contains(&json!("roles.brief_set")), "{methods:?}");
}

#[gpui::test]
fn stories_go_on_with_their_commands(cx: &mut TestAppContext) {
    let (mut t, screen, cx) = open(cx);
    let config = StoryConfig {
        repo: "/a".into(),
        test: "npm test -- {files}".into(),
        gate: vec!["npm run lint".into()],
        budget_usd: 2.5,
    };
    screen.update_in(cx, |s, window, cx| {
        s.registry(Ok(registry(&[("/a", "found")])), cx);
        s.stories.settle(Ok(Some(config)));
        s.edit_stories(window, cx);
        s.save_stories(cx);
    });
    let sent = received(&mut t.sent);
    assert_eq!(sent[0]["method"], "story.configure");
    assert_eq!(
        sent[0]["params"]["stories"],
        json!({"test": "npm test -- {files}", "gate": ["npm run lint"], "budget_usd": 2.5}),
        "the first folder has no name in the setup"
    );
}

#[test]
#[ignore = "writes images"]
fn shots_of_project() {
    type Fill = fn(&mut ProjectScreen, &mut Window, &mut Context<ProjectScreen>);
    let view = |fill: Fill, window: &mut Window, cx: &mut App| {
        let (core, end) = crate::shots::core(cx);
        let screen = cx.new(|cx| ProjectScreen::new("demo".into(), core, cx));
        screen.update(cx, |s, cx| fill(s, window, cx));
        (screen.into(), end)
    };
    fn ready(s: &mut ProjectScreen, cx: &mut Context<ProjectScreen>) {
        s.registry(Ok(registry(&[("/home/ana/code/lumen", "found")])), cx);
        s.brief.settle(Ok(Some(brief())));
        s.stories.settle(Ok(Some(StoryConfig {
            repo: "/home/ana/code/lumen".into(),
            test: "npm test -- {files}".into(),
            gate: vec!["npm run typecheck".into(), "npm run lint".into()],
            budget_usd: 5.0,
        })));
    }
    fn lost(s: &mut ProjectScreen, paths: &[&str], cx: &mut Context<ProjectScreen>) {
        ready(s, cx);
        s.registry(
            Ok(registry(&[
                ("/home/ana/code/lumen", "not_found"),
                ("/home/ana/code/clients/northern-region/lumen-api", "found"),
            ])),
            cx,
        );
        s.candidates
            .get_mut(&0)
            .unwrap()
            .settle(Ok(CandidatesResult {
                paths: paths.iter().map(|p| p.to_string()).collect(),
                complete: true,
            }));
    }
    crate::shots::take("project", |w, cx| view(|s, _, cx| ready(s, cx), w, cx));
    crate::shots::take("project-new", |w, cx| {
        view(
            |s, _, cx| {
                ready(s, cx);
                s.brief.settle(Ok(None));
                s.stories.settle(Ok(None));
            },
            w,
            cx,
        )
    });
    crate::shots::take("project-moved", |w, cx| {
        view(
            |s, _, cx| {
                lost(
                    s,
                    &["/home/ana/work/lumen", "/home/ana/backup/2026/lumen"],
                    cx,
                )
            },
            w,
            cx,
        )
    });
    crate::shots::take("project-gone", |w, cx| {
        view(|s, _, cx| lost(s, &[], cx), w, cx)
    });
    crate::shots::take("project-other", |w, cx| {
        view(
            |s, _, cx| {
                lost(s, &[], cx);
                s.other = Some(super::Other {
                    position: 0,
                    path: "/home/ana/work/another".into(),
                    why:
                        "It is not the same repo: the git remote or the first commit is different."
                            .into(),
                });
            },
            w,
            cx,
        )
    });
    crate::shots::take("project-brief-form", |w, cx| {
        view(
            |s, window, cx| {
                ready(s, cx);
                s.edit_brief(window, cx);
            },
            w,
            cx,
        )
    });
    crate::shots::take("project-stories-form", |w, cx| {
        view(
            |s, window, cx| {
                ready(s, cx);
                s.brief.settle(Ok(None));
                s.edit_stories(window, cx);
            },
            w,
            cx,
        )
    });
    crate::shots::take("project-loading", |w, cx| view(|_, _, _| {}, w, cx));
    crate::shots::take("project-failed", |w, cx| {
        view(
            |s, _, cx| s.registry(Err("The core did not answer in time.".into()), cx),
            w,
            cx,
        )
    });
}
