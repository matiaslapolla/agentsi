//! The record: the filters, the pages, the new entries and what an entry opens.

use agentsi_proto::activity_api::{ActivityEntry, ActivityListResult, GithubState};
use gpui::{TestAppContext, VisualTestContext};
use gpui_kit::{App, AppContext as _, Context, Entity, px, size};
use serde_json::{Value, json};

use super::github::sentence;
use super::{ActivityScreen, View, joined, web};
use crate::model::ActivityNotice;
use crate::model::test_core::{TestCore, received, test_core};
use crate::nav::{Nav, ScreenRequest};
use crate::screens::{ScreenKind, git::GitAt};

fn entry(id: i64, kind: &str, text: &str, more: Value) -> ActivityEntry {
    let mut v = json!({"id": id, "product": "demo", "type": kind, "text": text,
        "at": format!("2026-12-28T10:{:02}:{:02}.000Z", id / 60, id % 60),
        "open": {"kind": "ticket", "id": format!("C{id:03}")}});
    for (k, x) in more.as_object().unwrap() {
        v[k] = x.clone();
    }
    serde_json::from_value(v).unwrap()
}

fn ticket(id: i64) -> ActivityEntry {
    entry(id, "ticket", &format!("Ticket {id}"), json!({}))
}

fn page(entries: Vec<ActivityEntry>, next: Option<&str>) -> ActivityListResult {
    ActivityListResult {
        entries,
        next: next.map(Into::into),
        agents: vec!["Dev".into(), "PM".into()],
    }
}

fn open(cx: &mut TestAppContext) -> (TestCore, Entity<ActivityScreen>, &mut VisualTestContext) {
    let t = test_core(cx);
    cx.update(agentsi_ui::init);
    let core = t.core.clone();
    let (screen, cx) = cx.add_window_view(|_, cx| ActivityScreen::new("demo".into(), core, cx));
    cx.simulate_resize(size(px(360.), px(500.)));
    (t, screen, cx)
}

fn draw(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }
}

fn top(screen: &Entity<ActivityScreen>, cx: &mut VisualTestContext) -> i64 {
    screen.read_with(cx, |s, _| {
        s.entries()[s.list.logical_scroll_top().item_ix].id
    })
}

#[gpui::test]
fn a_new_entry_comes_in_above_and_moves_nothing(cx: &mut TestAppContext) {
    let (t, screen, cx) = open(cx);
    let first: Vec<_> = (50..100).rev().map(ticket).collect();
    screen.update(cx, |s, cx| s.loaded(Ok(page(first, None)), cx));
    draw(cx);
    assert_eq!(top(&screen, cx), 99);
    let y = |cx: &mut VisualTestContext, i: &'static str| cx.debug_bounds(i).unwrap().top();
    let before = y(cx, "activity-0");
    for id in [100, 101] {
        t.core
            .update(cx, |_, cx| cx.emit(ActivityNotice(ticket(id))));
    }
    draw(cx);
    assert_eq!(top(&screen, cx), 99, "the owner still reads the same entry");
    // The button takes the room of a line, and the entries keep their order below it.
    assert!(cx.debug_bounds("activity-new").is_some());
    assert!(y(cx, "activity-2") >= before);
    screen.read_with(cx, |s, _| assert_eq!(s.above, 2));
    // Enter opens the entry that the owner sees, and not the new one above it.
    screen.read_with(cx, |s, _| assert_eq!(s.entries()[s.cursor_at()].id, 99));
    // An entry that changes keeps its place.
    let changed = entry(99, "ticket", "Ticket 99 is done", json!({"state": "done"}));
    t.core.update(cx, |_, cx| cx.emit(ActivityNotice(changed)));
    draw(cx);
    assert_eq!(top(&screen, cx), 99);
    screen.update(cx, |s, cx| s.show_newest(cx));
    draw(cx);
    assert_eq!(top(&screen, cx), 101);
    assert!(cx.debug_bounds("activity-new").is_none());
    // Another project is not here.
    let mut other = ticket(102);
    other.product = "x".into();
    t.core.update(cx, |_, cx| cx.emit(ActivityNotice(other)));
    screen.read_with(cx, |s, _| assert_eq!(s.entries().len(), 52));
}

#[gpui::test]
fn older_entries_come_when_the_owner_reaches_the_end(cx: &mut TestAppContext) {
    let (mut t, screen, cx) = open(cx);
    received(&mut t.sent);
    let first: Vec<_> = (50..100).rev().map(ticket).collect();
    screen.update(cx, |s, cx| s.loaded(Ok(page(first, Some("p2"))), cx));
    draw(cx);
    assert!(received(&mut t.sent).is_empty(), "the end is far");
    // The keyboard alone.
    screen.update_in(cx, |s, window, cx| window.focus(&s.focus, cx));
    cx.simulate_keystrokes("end");
    draw(cx);
    let sent = received(&mut t.sent);
    assert_eq!(sent.len(), 1, "one read, not one for each key: {sent:?}");
    assert_eq!(sent[0]["params"]["before"], "p2");
    screen.update(cx, |s, cx| s.added(Err("offline".into()), cx));
    draw(cx);
    screen.update(cx, |s, cx| s.scrolled(50, cx));
    assert!(
        received(&mut t.sent).is_empty(),
        "a failure waits for the owner"
    );
    screen.update(cx, |s, cx| s.read_more(cx));
    let older: Vec<_> = (0..51).rev().map(ticket).collect();
    screen.update(cx, |s, cx| s.added(Ok(page(older, None)), cx));
    draw(cx);
    screen.read_with(cx, |s, _| {
        assert_eq!(s.entries().len(), 100, "an entry on both pages comes once");
        assert_eq!(s.list.item_count(), 100);
    });
}

#[gpui::test]
fn the_filters_ask_the_core_and_an_answer_for_an_earlier_one_is_dropped(cx: &mut TestAppContext) {
    let (mut t, screen, cx) = open(cx);
    let link = t.core.read_with(cx, |s, _| s.link.clone());
    draw(cx);
    let first = received(&mut t.sent)[0]["id"].clone();
    screen.update(cx, |s, cx| {
        s.filter(cx, |s| {
            s.kind = Some(agentsi_proto::activity_api::ActivityType::Agent);
            s.agent = Some("PM".into());
        })
    });
    let asked = received(&mut t.sent);
    assert_eq!(asked[0]["params"]["types"], json!(["agent"]));
    assert_eq!(asked[0]["params"]["agent"], "PM");
    let old = serde_json::to_value(page(vec![ticket(1)], None)).unwrap();
    link.take(&json!({"jsonrpc": "2.0", "id": first, "result": old}));
    cx.run_until_parked();
    assert!(screen.read_with(cx, |s, _| s.data.value().is_none()));
    let by = |id, name: &str| {
        let actor = json!({"actor": {"kind": "agent", "name": name}, "state": "done"});
        entry(id, "agent", "Done", actor)
    };
    screen.update(cx, |s, cx| {
        s.loaded(Ok(page(vec![by(5, "PM")], None)), cx);
        // Only what fits comes in.
        s.heard(by(6, "Dev"), cx);
        s.heard(ticket(7), cx);
        s.heard(by(8, "PM"), cx);
        let ids: Vec<_> = s.entries().iter().map(|e| e.id).collect();
        assert_eq!(ids, [8, 5]);
    });
}

#[gpui::test]
fn each_entry_opens_what_it_names(cx: &mut TestAppContext) {
    let (t, screen, cx) = open(cx);
    let (nav, mut asked) = Nav::channel();
    cx.update(|_, cx| cx.set_global(nav));
    let mut go = |cx: &mut VisualTestContext, what: Value| {
        let e = entry(1, "commit", "x", json!({"open": what}));
        screen.update(cx, |s, cx| s.open(&e, cx));
        asked.try_recv().ok()
    };
    let commit = GitAt::Commit {
        repo: "/r".into(),
        sha: "abc".into(),
    };
    for (what, request) in [
        (
            json!({"kind": "commit", "repo": "/r", "sha": "abc"}),
            ScreenRequest::git_at("demo", &commit),
        ),
        (
            json!({"kind": "branch", "repo": "/r", "name": "fix/x"}),
            ScreenRequest::git_at("demo", &GitAt::Branch("fix/x".into())),
        ),
        (
            json!({"kind": "ticket", "id": "C001"}),
            ScreenRequest::ticket("demo", "C001"),
        ),
        (
            json!({"kind": "story", "id": "S001"}),
            ScreenRequest::story("demo", "S001"),
        ),
        (
            json!({"kind": "meeting", "minutes": "m1"}),
            ScreenRequest::minute("demo", "m1"),
        ),
        (
            json!({"kind": "decision", "id": 7, "minutes": "m1", "thread": "c1"}),
            ScreenRequest::minute("demo", "m1"),
        ),
        (
            json!({"kind": "decision", "id": 8}),
            ScreenRequest::decisions("demo"),
        ),
        (json!({"kind": "chat"}), ScreenRequest::desk("demo")),
    ] {
        assert_eq!(go(cx, what), Some(request));
    }
    assert_eq!(ScreenRequest::git_at("demo", &commit).kind, ScreenKind::Git);
    // What is gone says so.
    for what in [
        json!({"kind": "terminal", "id": "t1"}),
        json!({"kind": "chat", "thread": "c1"}),
        json!({"kind": "url", "url": "file:///etc/passwd"}),
    ] {
        assert_eq!(go(cx, what), None);
        assert!(screen.read_with(cx, |s, _| s.note.is_some()));
    }
    let url = json!({"kind": "url", "url": "https://github.com/a/b/pull/1"});
    assert_eq!(go(cx, url), None);
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://github.com/a/b/pull/1")
    );
    drop(t);
}

#[gpui::test]
fn a_result_of_a_trigger_shows_here_and_the_list_comes_back(cx: &mut TestAppContext) {
    let (mut t, screen, cx) = open(cx);
    let link = t.core.read_with(cx, |s, _| s.link.clone());
    draw(cx);
    received(&mut t.sent);
    let e = entry(
        1,
        "agent",
        "Dev: x",
        json!({"open": {"kind": "run", "id": 7}}),
    );
    screen.update(cx, |s, cx| {
        s.loaded(Ok(page(vec![e.clone()], None)), cx);
        s.open(&e, cx)
    });
    cx.run_until_parked();
    let sent = received(&mut t.sent);
    assert_eq!(sent[0]["method"], "triggers.runs");
    link.take(&json!({"jsonrpc": "2.0", "id": sent[0]["id"], "result": {"runs": []}}));
    draw(cx);
    screen.update_in(cx, |s, window, cx| {
        let run = s.run.as_ref().unwrap();
        assert!(run.data.error().is_some(), "one that is gone says so");
        s.close_run(window, cx);
        assert_eq!(s.entries().len(), 1);
    });
}

#[test]
fn only_a_web_page_opens() {
    assert!(web("https://github.com/a").is_some());
    for bad in [
        "http://a",
        "javascript:x",
        "file:///x",
        "https://a b",
        "HTTPS://a",
        "",
    ] {
        assert!(web(bad).is_none(), "{bad}");
    }
}

#[test]
fn a_second_read_joins_what_the_list_has() {
    let of = |ids: &[i64]| ids.iter().map(|i| ticket(*i)).collect::<Vec<_>>();
    let ids = |(all, kept): (Vec<ActivityEntry>, bool)| {
        (all.iter().map(|e| e.id).collect::<Vec<_>>(), kept)
    };
    assert_eq!(
        ids(joined(of(&[9, 8, 7]), &of(&[8, 7, 6, 5]), true)),
        (vec![9, 8, 7, 6, 5], true)
    );
    // The entries between the two are not known, so the old ones go.
    assert_eq!(
        ids(joined(of(&[9, 8]), &of(&[5, 4]), true)),
        (vec![9, 8], false)
    );
    // The whole record is in the page: an entry that is gone goes.
    assert_eq!(ids(joined(of(&[9]), &of(&[8, 7]), false)), (vec![9], false));
    assert_eq!(ids(joined(vec![], &of(&[8]), false)), (vec![], false));
}

#[gpui::test]
fn the_open_pull_requests_and_the_checks_follow_the_events(cx: &mut TestAppContext) {
    let (mut t, screen, cx) = open(cx);
    draw(cx);
    received(&mut t.sent);
    screen.update(cx, |s, cx| s.set_view(View::GitHub, cx));
    cx.run_until_parked();
    assert_eq!(
        received(&mut t.sent)[0]["params"]["types"],
        json!(["ci", "pr"])
    );
    let pr = |id, state: &str| {
        entry(
            id,
            "pr",
            "Retry",
            json!({"state": state,
        "open": {"kind": "url", "url": "https://github.com/a/b/pull/1"}}),
        )
    };
    screen.update(cx, |s, cx| {
        s.github_loaded(Ok(vec![pr(2, "open"), pr(1, "merged")]), cx)
    });
    let open_ones = |s: &ActivityScreen| {
        s.github
            .of(agentsi_proto::activity_api::ActivityType::Pr)
            .filter(|e| e.state.as_deref() == Some("open"))
            .count()
    };
    screen.read_with(cx, |s, _| assert_eq!(open_ones(s), 1));
    t.core
        .update(cx, |_, cx| cx.emit(ActivityNotice(pr(2, "merged"))));
    screen.read_with(cx, |s, _| assert_eq!(open_ones(s), 0));
    // With no answer the screen says it, and the owner can ask again.
    draw(cx);
    assert!(cx.debug_bounds("github-state").is_some());
    screen.update(cx, |s, cx| s.ask_github(cx));
    let sent = received(&mut t.sent);
    assert_eq!(sent[0]["method"], "activity.open");
    t.core.update(cx, |s, cx| {
        s.github.insert("demo".into(), GithubState::Ok);
        cx.notify()
    });
    screen.update(cx, |_, cx| cx.notify());
    draw(cx);
    assert!(cx.debug_bounds("github-state").is_none());
}

#[test]
fn each_state_of_github_is_a_sentence_with_no_command() {
    use GithubState::*;
    assert_eq!(sentence(Ok), None);
    for state in [Off, Unchecked, NoGh, NoLogin, NoRemote, Offline, Failed] {
        let text = sentence(state).unwrap();
        assert!(
            text.ends_with('.') && !text.contains('_') && !text.contains('`'),
            "{text}"
        );
    }
}

#[test]
#[ignore = "writes images"]
fn shots_of_activity() {
    type Fill = fn(&mut ActivityScreen, &mut Context<ActivityScreen>);
    let view = |state: Option<GithubState>, fill: Fill, cx: &mut App| {
        let (core, end) = crate::shots::core(cx);
        if let Some(state) = state {
            core.update(cx, |s, _| s.github.insert("demo".into(), state));
        }
        (
            cx.new(|cx| {
                let mut s = ActivityScreen::new("demo".into(), core, cx);
                fill(&mut s, cx);
                s
            })
            .into(),
            end,
        )
    };
    fn some() -> Vec<ActivityEntry> {
        let by = |kind: &str, name: &str| json!({"kind": kind, "name": name});
        let url = json!({"kind": "url", "url": "https://github.com/a/b/pull/1"});
        let mut all = vec![
            entry(
                20,
                "agent",
                "claude asks for a permission: run the tests of the queue",
                json!({"actor": by("agent", "Claude"), "state": "blocked"}),
            ),
            entry(
                19,
                "commit",
                "fix(queue): wait before the next try",
                json!({"actor": by("agent", "Claude")}),
            ),
            entry(
                18,
                "ci",
                "Checks failed on main: test, lint",
                json!({"state": "failed", "open": url}),
            ),
            entry(
                17,
                "pr",
                "#42 Retry a reminder that failed, and keep the ones that never left the queue after the last restart of the server",
                json!({"state": "open", "actor": by("person", "ana"), "open": url}),
            ),
            entry(
                16,
                "ticket",
                "C014 Retry a reminder that failed",
                json!({"state": "done", "actor": by("person", "Ana")}),
            ),
            entry(
                15,
                "story",
                "S004 Retry of the queue",
                json!({"state": "changes_requested", "actor": by("agent", "Dev")}),
            ),
            entry(
                14,
                "meeting",
                "What blocks the launch?",
                json!({"state": "valid"}),
            ),
            entry(13, "branch", "fix/retry", json!({"state": "created"})),
            entry(
                21,
                "decision",
                "Decision proposed: Ship the retry before the launch",
                json!({"state": "pending", "actor": by("agent", "Dev")}),
            ),
            entry(
                12,
                "ci",
                "Checks passed on fix/retry",
                json!({"state": "passed", "open": url}),
            ),
            entry(
                11,
                "ci",
                "Checks run on fix/colors",
                json!({"state": "pending", "open": url}),
            ),
            entry(
                10,
                "pr",
                "#41 <script>alert(1)</script> [press](https://example.com)",
                json!({"state": "draft", "actor": by("person", "someone"), "open": url}),
            ),
        ];
        all.extend((1..10).rev().map(|i| {
            entry(
                i,
                "commit",
                &format!("docs: part {i} of the guide"),
                json!({"actor": by("person", "Ana")}),
            )
        }));
        all
    }
    let record: Fill = |s, cx| s.loaded(Ok(page(some(), Some("n"))), cx);
    let on_github: Fill = |s, cx| {
        s.set_view(View::GitHub, cx);
        let of = |e: &ActivityEntry| matches!(e.kind.as_str(), "ci" | "pr");
        s.github_loaded(Ok(some().into_iter().filter(of).collect()), cx)
    };
    let bare: Fill = |s, cx| {
        s.set_view(View::GitHub, cx);
        s.github_loaded(Ok(vec![]), cx)
    };
    crate::shots::take("activity", |_, cx| view(None, record, cx));
    // The image of the guide: the record with no title that tries to be markup.
    crate::shots::take("activity-guide", |_, cx| {
        view(
            None,
            |s, cx| {
                let plain = some()
                    .into_iter()
                    .filter(|e| !format!("{e:?}").contains("<script>"));
                s.loaded(Ok(page(plain.collect(), None)), cx)
            },
            cx,
        )
    });
    crate::shots::take("activity-new", |_, cx| {
        view(
            None,
            |s, cx| {
                s.loaded(Ok(page(some(), None)), cx);
                s.heard(ticket(30), cx);
                s.heard(ticket(31), cx);
            },
            cx,
        )
    });
    crate::shots::take("activity-loading", |_, cx| view(None, |_, _| {}, cx));
    crate::shots::take("activity-empty", |_, cx| {
        view(None, |s, cx| s.loaded(Ok(page(vec![], None)), cx), cx)
    });
    crate::shots::take("activity-filter-empty", |_, cx| {
        view(
            None,
            |s, cx| {
                s.kind = Some(agentsi_proto::activity_api::ActivityType::Story);
                s.loaded(Ok(page(vec![], None)), cx)
            },
            cx,
        )
    });
    crate::shots::take("activity-failed", |_, cx| {
        view(
            None,
            |s, cx| s.loaded(Err("The core did not answer in time.".into()), cx),
            cx,
        )
    });
    crate::shots::take("activity-stale", |_, cx| {
        view(
            None,
            |s, cx| {
                s.loaded(Ok(page(some(), None)), cx);
                s.loaded(Err("The core did not answer in time.".into()), cx)
            },
            cx,
        )
    });
    let result: Fill = |s, cx| {
        s.open_run(7, cx);
        let run = serde_json::from_value(
            json!({"id": 7, "product": "demo", "agent": "qa", "name": "QA",
            "provider": {"id": "claude", "name": "Claude", "experimental": false},
            "reasons": [{"kind": "commit", "text": "fix(queue): wait before the next try"}],
            "started_at": "2026-12-28T10:00:00Z", "ended_at": "2026-12-28T10:02:00Z", "state": "done",
            "answer": "The new wait has no test for the last try.\n\n[press](https://example.com)", "message": null,
            "cost_usd": 0.1, "tokens": 1200, "duration_ms": 120000, "mark": null}),
        );
        s.run.as_mut().unwrap().data.settle(Ok(run.unwrap()));
    };
    crate::shots::take("activity-run", |_, cx| view(None, result, cx));
    crate::shots::take("github", |_, cx| view(Some(GithubState::Ok), on_github, cx));
    crate::shots::take("github-offline", |_, cx| {
        view(Some(GithubState::Offline), on_github, cx)
    });
    crate::shots::take("github-no-gh", |_, cx| {
        view(Some(GithubState::NoGh), bare, cx)
    });
    crate::shots::take("github-off", |_, cx| view(Some(GithubState::Off), bare, cx));
}
