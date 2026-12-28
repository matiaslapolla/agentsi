//! The agent screens over a core that the test answers: what they send, and when.

use std::os::unix::net::UnixStream;
use std::sync::Arc;

use agentsi_proto::frame::read_frame;
use gpui::{KeyUpEvent, Keystroke, TestAppContext, VisualTestContext};
use gpui_kit::component::Root;
use gpui_kit::{AppContext as _, Entity};
use serde_json::{Value, json};

use super::{AgentScreen, Ask, NEW, Part, arg_parts, draft, key, words};
use crate::link::Link;
use crate::model::CoreState;
use crate::nav::Nav;
use crate::screens::agent_list::AgentListScreen;
use crate::screens::{ScreenKind, ScreenSpec};
use agentsi_proto::agents_api::AgentContent;

pub(crate) fn state(kind: &str, message: Option<&str>) -> Value {
    json!({"kind": kind, "message": message, "version": null, "resets_at": null})
}

/// One agent of the list, as `agents.list` gives it.
pub(crate) fn view(product: Option<&str>, id: &str, name: &str, on: bool) -> Value {
    json!({"product": product, "id": id, "name": name,
        "purpose": "Tells you if the next release is safe to ship.", "template": "qa",
        "provider": {"id": "claude", "name": "Claude", "experimental": false},
        "state": state("ready", None), "model": null, "effort": null, "access": "read",
        "tools": null, "turn_tokens": null,
        "triggers": [{"kind": "schedule", "days": ["mon", "tue"], "at": "09:00"},
            {"kind": "ci", "result": "failed"}],
        "voice": {"local": null, "elevenlabs": null},
        "on_in": if on { vec!["demo"] } else { vec![] }, "memory": [], "version": 3,
        "updated_at": "2026-12-28T10:00:00Z", "updated_by": "owner", "archived_at": null})
}

pub(crate) fn full(id: &str, name: &str) -> Value {
    let mut v = view(Some("demo"), id, name, true);
    v["prompt"] = json!(
        "You are Release Watcher.\n# Job\nSay if the release is safe.\n# Rules\n- You only read."
    );
    v
}

pub(crate) fn run(id: i64, state: &str, answer: Option<&str>) -> Value {
    json!({"id": id, "product": "demo", "agent": "qa", "name": "Release watcher",
        "provider": {"id": "claude", "name": "Claude", "experimental": false},
        "reasons": [{"kind": "ci", "text": "A check of main failed: build"}],
        "started_at": "2026-12-28T09:00:00Z", "ended_at": "2026-12-28T09:01:00Z",
        "state": state, "answer": answer, "message": null, "cost_usd": 0.07, "tokens": 9000,
        "duration_ms": 60000, "mark": null})
}

pub(crate) fn triggers(on: bool) -> Value {
    let trigger =
        |t: Value, text: &str| json!({"trigger": t, "text": text, "on": on, "next_at": null});
    json!({"enabled": true, "agents": [{"product": "demo", "agent": "qa",
        "name": "Release watcher",
        "provider": {"id": "claude", "name": "Claude", "experimental": false},
        "triggers": [
            trigger(json!({"kind": "schedule", "days": ["mon", "tue"], "at": "09:00"}),
                "Mon, Tue at 09:00"),
            trigger(json!({"kind": "ci", "result": "failed"}), "A check that fails")],
        "limits": {"starts_a_day": 6, "usd": 0.5, "tokens": 400000, "minutes": 10},
        "starts_today": 2,
        "state": {"kind": "waiting", "message": "It waits for its next start."},
        "note": null, "last_run": run(1, "done", Some("RISK: the build fails."))}]})
}

pub(crate) fn learning(on: bool) -> Value {
    json!({"product": "demo", "agent": "qa", "on": on, "off_since": null,
        "items": [{"id": "m-1", "text": "Check the retry before you report a failing e2e job.",
            "at": "2026-12-20T10:00:00Z", "edited": null,
            "from": [{"kind": "meeting", "text": "What blocks the launch?",
                "minutes": "2026-12-20-1000-launch", "thread": null, "decision": null,
                "why": null}]}],
        "changes": [{"item": "m-0", "before": "Always run all tests.", "after": null,
            "author": "owner", "at": "2026-12-21T10:00:00Z"}],
        "decisions": {"agent": "qa", "approved": 3, "rejected": 1, "pending": 0,
            "share": 0.75}})
}

pub(crate) fn providers() -> Value {
    let provider = |id: &str, name: &str, experimental: bool, s: Value| {
        json!({"id": id, "name": name, "experimental": experimental, "state": s,
            "models": [], "turn_tokens": null})
    };
    json!({"providers": [
        provider("claude", "Claude", false, state("ready", None)),
        provider("codex", "OpenAI Codex (Experimental)", true,
            state("missing", Some("Codex is not installed. Install it, then check again.")))]})
}

/// What the core of the tests answers.
fn answer(method: &str) -> Value {
    match method {
        "agents.list" => json!({"agents": [view(Some("demo"), "qa", "Release watcher", true)]}),
        "agents.get" | "agents.update" | "agents.create" => full("qa", "Release watcher"),
        "agents.providers" => providers(),
        "agents.templates" => json!({"templates": []}),
        "agents.versions" => json!({"versions": []}),
        "agents.enable" => json!({"agents": []}),
        "triggers.list" | "triggers.set" => triggers(true),
        "triggers.runs" => json!({"runs": []}),
        "learning.get" => learning(true),
        "agents.archive" => full("qa", "Release watcher"),
        _ => Value::Null,
    }
}

struct Core {
    core: Entity<CoreState>,
    socket: UnixStream,
}

impl Core {
    fn new(cx: &mut TestAppContext) -> Core {
        cx.update(agentsi_ui::init);
        let (end, socket) = UnixStream::pair().expect("a socket pair");
        socket.set_nonblocking(true).expect("nonblocking");
        let core = cx.new(|_| CoreState::new(Arc::new(Link::for_tests(end))));
        Core { core, socket }
    }

    /// Answers each request that came, and gives them.
    fn serve(&mut self, cx: &mut VisualTestContext) -> Vec<Value> {
        let mut seen = Vec::new();
        loop {
            cx.run_until_parked();
            let mut came = false;
            while let Ok(Some(frame)) = read_frame(&mut self.socket) {
                let r: Value = serde_json::from_slice(&frame.payload).expect("a request");
                came = true;
                let result = answer(r["method"].as_str().unwrap_or_default());
                if !result.is_null() {
                    let link = self.core.read_with(cx, |s, _| s.link.clone());
                    link.take(&json!({"jsonrpc": "2.0", "id": r["id"], "result": result}));
                }
                seen.push(r);
            }
            if !came {
                return seen;
            }
        }
    }
}

fn methods(seen: &[Value]) -> Vec<&str> {
    seen.iter().filter_map(|r| r["method"].as_str()).collect()
}

fn agent_screen<'a>(
    core: &Core,
    arg: &str,
    cx: &'a mut TestAppContext,
) -> (Entity<AgentScreen>, &'a mut VisualTestContext) {
    let state = core.core.clone();
    let arg = arg.to_string();
    let mut made = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let screen = cx.new(|cx| AgentScreen::new("demo".into(), &arg, state, cx));
        made = Some(screen.clone());
        Root::new(screen, window, cx)
    });
    (made.expect("the screen"), cx)
}

#[test]
fn an_argument_names_the_agent_and_the_part() {
    assert_eq!(arg_parts("qa"), ("qa", Part::Definition));
    assert_eq!(arg_parts("qa#triggers"), ("qa", Part::Triggers));
    assert_eq!(arg_parts("+new"), (NEW, Part::Definition));
    assert_eq!(arg_parts("qa#nothing"), ("qa", Part::Definition));
    assert!(ScreenSpec::agent("demo", "qa").is_whole());
    assert_eq!(ScreenKind::parse("memory"), Some(ScreenKind::Roles));
}

#[gpui::test]
fn a_change_is_sent_only_by_save_and_stays_when_the_screen_closes(cx: &mut TestAppContext) {
    let mut core = Core::new(cx);
    let (screen, vcx) = agent_screen(&core, "qa", cx);
    core.serve(vcx);
    screen.update(vcx, |s, cx| {
        s.edit(cx, |d| d.content.name = "Watcher".into())
    });
    assert_eq!(methods(&core.serve(vcx)), [] as [&str; 0], "no write");

    // The screen closes, and another one of the same agent has the change.
    let (screen, vcx) = agent_screen(&core, "qa", cx);
    core.serve(vcx);
    screen.read_with(vcx, |s, cx| {
        assert!(s.dirty(cx));
        assert_eq!(s.draft(cx).content.name, "Watcher");
    });
    screen.update(vcx, |s, cx| s.save(cx));
    let sent = core.serve(vcx);
    let update = sent
        .iter()
        .find(|r| r["method"] == "agents.update")
        .expect("a save");
    assert_eq!(update["params"]["base_version"], 3);
    assert_eq!(update["params"]["content"]["name"], "Watcher");
    screen.read_with(vcx, |s, cx| assert!(!s.dirty(cx)));
}

#[gpui::test]
fn a_change_back_to_the_saved_text_is_no_change(cx: &mut TestAppContext) {
    let mut core = Core::new(cx);
    let (screen, vcx) = agent_screen(&core, "qa", cx);
    core.serve(vcx);
    screen.update(vcx, |s, cx| {
        s.edit(cx, |d| d.content.name = "Watcher".into());
        s.edit(cx, |d| d.content.name = "Release watcher".into());
        assert!(!s.dirty(cx));
    });
}

#[gpui::test]
fn a_paid_draft_and_try_wait_for_the_confirm_and_a_new_agent_saves_nothing_before_save(
    cx: &mut TestAppContext,
) {
    let mut core = Core::new(cx);
    let (screen, vcx) = agent_screen(&core, NEW, cx);
    core.serve(vcx);
    screen.update(vcx, |s, cx| {
        s.edit(cx, |d| d.sentence = "Watch the release.".into());
        s.set_ask(Some(Ask::Draft), cx);
    });
    assert_eq!(methods(&core.serve(vcx)), [] as [&str; 0]);
    screen.update(vcx, |s, cx| s.confirmed(cx));
    let sent = core.serve(vcx);
    assert_eq!(methods(&sent), ["agents.draft"]);
    assert_eq!(sent[0]["params"]["sentence"], "Watch the release.");

    screen.update(vcx, |s, cx| {
        s.edit(cx, |d| {
            d.content.name = "Watcher".into();
            d.content.prompt = "Watch.".into();
        });
        s.run_try("Is it safe?".into(), cx);
    });
    let sent = core.serve(vcx);
    assert_eq!(methods(&sent), ["agents.try"]);
    assert!(sent[0]["params"].get("id").is_none_or(Value::is_null));

    screen.update(vcx, |s, cx| s.save(cx));
    let sent = core.serve(vcx);
    assert_eq!(sent[0]["method"], "agents.create");
    assert_eq!(sent[0]["params"]["product"], "demo");
    assert_eq!(sent[0]["params"]["on_in"], json!(["demo"]));
    vcx.update(|_, cx| {
        let drafts = draft::shared(cx);
        assert!(drafts.read(cx).get(&key(Some("demo"), NEW)).is_none());
    });
}

#[gpui::test]
fn a_learned_item_is_deleted_only_after_the_confirm(cx: &mut TestAppContext) {
    let mut core = Core::new(cx);
    let (screen, vcx) = agent_screen(&core, "qa#learning", cx);
    core.serve(vcx);
    screen.update(vcx, |s, cx| s.set_ask(Some(Ask::Forget("m-1".into())), cx));
    assert_eq!(methods(&core.serve(vcx)), [] as [&str; 0]);
    screen.update(vcx, |s, cx| s.confirmed(cx));
    let sent = core.serve(vcx);
    assert_eq!(sent[0]["method"], "learning.delete");
    assert_eq!(sent[0]["params"]["item"], "m-1");
}

#[gpui::test]
fn turn_off_stops_the_triggers_and_the_meetings_and_delete_waits_for_the_confirm(
    cx: &mut TestAppContext,
) {
    let mut core = Core::new(cx);
    let state = core.core.clone();
    let (screen, vcx) = cx.add_window_view(|_, cx| AgentListScreen::new("demo".into(), state, cx));
    core.serve(vcx);
    let agent: agentsi_proto::agents_api::AgentView =
        serde_json::from_value(view(Some("demo"), "qa", "Release watcher", true)).unwrap();
    screen.update(vcx, |s, cx| {
        assert!(s.is_on(&agent));
        s.turn(&agent, false, cx)
    });
    let sent = core.serve(vcx);
    assert_eq!(methods(&sent)[..2], ["triggers.set", "agents.enable"]);
    assert_eq!(sent[1]["params"]["on"], false);

    screen.update(vcx, |s, cx| s.ask_delete(agent.clone(), cx));
    assert_eq!(methods(&core.serve(vcx)), [] as [&str; 0]);
    screen.update(vcx, |s, cx| s.delete(cx));
    assert_eq!(methods(&core.serve(vcx))[0], "agents.archive");
}

#[gpui::test]
fn the_keyboard_alone_opens_a_new_agent(cx: &mut TestAppContext) {
    let mut core = Core::new(cx);
    let (nav, mut opened) = Nav::channel();
    cx.update(|cx| cx.set_global(nav));
    let state = core.core.clone();
    let mut made = None;
    let (_, vcx) = cx.add_window_view(|window, cx| {
        let screen = cx.new(|cx| AgentListScreen::new("demo".into(), state, cx));
        made = Some(screen.clone());
        Root::new(screen, window, cx)
    });
    core.serve(vcx);
    // The shell puts the focus on the screen.
    let screen = made.expect("the screen");
    vcx.update(|window, cx| {
        let focus = screen.read(cx).focus_handle();
        window.focus(&focus, cx);
        window.draw(cx).clear(cx);
    });
    // The first stop of the Tab key is the button of the header.
    vcx.update(|window, cx| window.focus_next(cx));
    vcx.simulate_keystrokes("enter");
    // A button presses when the key goes up.
    vcx.simulate_event(KeyUpEvent {
        keystroke: Keystroke::parse("enter").expect("a key"),
    });
    vcx.run_until_parked();
    assert_eq!(opened.try_recv().ok(), Some(ScreenSpec::agent("demo", NEW)));
}

/// What an agent or a web page wrote is shown as plain text.
#[test]
fn no_screen_of_an_agent_renders_markdown_or_opens_a_link() {
    let files = [
        include_str!("mod.rs"),
        include_str!("definition.rs"),
        include_str!("learning.rs"),
        include_str!("triggers.rs"),
        include_str!("versions.rs"),
        include_str!("../agent_list.rs"),
    ];
    for text in files {
        for word in [
            "open_url",
            "TextView",
            "markdown",
            "Runs::run",
            "Terminals::",
        ] {
            assert!(!text.contains(word), "{word}");
        }
    }
}

#[gpui::test]
fn a_change_in_one_panel_reaches_the_fields_of_another(cx: &mut TestAppContext) {
    let mut core = Core::new(cx);
    let (first, vcx) = agent_screen(&core, "qa", cx);
    core.serve(vcx);
    vcx.update(|window, cx| first.update(cx, |s, cx| s.fill_form(window, cx)));
    let (second, vcx) = agent_screen(&core, "qa#triggers", cx);
    core.serve(vcx);
    second.update(vcx, |s, cx| {
        s.edit(cx, |d| d.content.name = "Watcher".into())
    });
    let shown = |vcx: &mut VisualTestContext| {
        vcx.update(|window, cx| {
            first.update(cx, |s, cx| {
                s.fill_form(window, cx);
                s.form.as_ref().expect("fields").name(cx)
            })
        })
    };
    assert_eq!(shown(vcx), "Watcher");
    second.update(vcx, |s, cx| s.discard(cx));
    assert_eq!(shown(vcx), "Release watcher", "also after a discard");
}

#[test]
fn a_draft_keeps_what_the_owner_changed_while_it_ran() {
    let then = AgentContent {
        name: "Old".into(),
        prompt: "Old prompt.".into(),
        ..AgentContent::default()
    };
    let now = AgentContent {
        prompt: "My prompt.".into(),
        ..then.clone()
    };
    let made = AgentContent {
        name: "Watcher".into(),
        prompt: "Drafted.".into(),
        ..AgentContent::default()
    };
    let got = words::keep_changes(made, &then, &now);
    assert_eq!(
        (got.name.as_str(), got.prompt.as_str()),
        ("Watcher", "My prompt.")
    );
}
