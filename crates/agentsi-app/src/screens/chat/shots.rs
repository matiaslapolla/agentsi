//! Images of the chat in each state, for a person or an agent to look at. How to make them:
//! `docs/specs/redesign-u1-chat.md`.

use std::cell::Cell;
use std::rc::Rc;

use gpui::HeadlessAppContext;
use gpui_kit::{AnyWindowHandle, AppContext as _, Context, Entity, Window};
use serde_json::{Value, json};

use super::tests::{
    AT, components, data, decision, long, long_permission, meeting, owner, permission, step,
};
use super::{ChatScreen, voice};
use crate::model::{CoreState, LinkState};
use crate::screens::changes::ChangesScreen;
use crate::screens::decisions::DecisionsScreen;
use crate::shell::fake::{Data, FakeCore, item, said};
use crate::shots::take_with;

/// 420 px is a narrow window, and 880 px the full column.
const WIDTHS: [f32; 3] = [420., 680., 880.];

type Act = fn(&mut ChatScreen, &mut Window, &mut Context<ChatScreen>);

struct Kept {
    fake: FakeCore,
    chat: Option<Entity<ChatScreen>>,
    acted: Rc<Cell<bool>>,
}

fn core(fake: &FakeCore, cx: &mut gpui_kit::App) -> Entity<CoreState> {
    cx.new(|_| {
        let mut s = CoreState::new(fake.link.clone());
        s.link_state = LinkState::Up;
        let read = |all: &[Value]| all.to_vec();
        s.products = read(&fake.data.products)
            .into_iter()
            .map(|p| serde_json::from_value(p).unwrap())
            .collect();
        s.chats.read_starts();
        s.chats.read_ended(Some(
            read(&fake.data.threads)
                .into_iter()
                .map(|t| serde_json::from_value(t).unwrap())
                .collect(),
        ));
        for (product, all) in &fake.data.decisions {
            let all = all
                .iter()
                .map(|d| serde_json::from_value(d.clone()).unwrap())
                .collect();
            s.decisions.insert(product.clone(), all);
        }
        s
    })
}

fn answer(
    kept: &mut Kept,
    act: Option<Act>,
    cx: &mut HeadlessAppContext,
    w: AnyWindowHandle,
) -> usize {
    let n = kept.fake.answer();
    if n == 0
        && let (Some(act), Some(chat)) = (act, &kept.chat)
        && !kept.acted.replace(true)
    {
        let _ = cx.update_window(w, |_, window, cx| {
            chat.update(cx, |c, cx| act(c, window, cx))
        });
        return 1;
    }
    n
}

fn chat(state: &str, data: Data, act: Option<Act>) {
    take_with(
        state,
        &WIDTHS,
        move |window, cx| {
            let (fake, _) = FakeCore::new(data.clone());
            let core = core(&fake, cx);
            let chat = cx.new(|cx| ChatScreen::new("lumen".into(), "c1".into(), core, window, cx));
            let kept = Kept {
                fake,
                chat: Some(chat.clone()),
                acted: Rc::default(),
            };
            (chat.into(), kept)
        },
        move |kept, cx, w| answer(kept, act, cx, w),
    );
}

const REPLY: &str = "Two things block it:\n\n1. **The retry of the queue.** A job goes after one failure, so a late reminder never leaves.\n2. The text of the first message waits for your answer.\n\n```rust\nfn retry(job: &Job) -> Result<(), Error> {\n    for wait in [2, 8, 30] {\n        // The provider can be away for a moment.\n        if send(job).is_ok() {\n            return Ok(());\n        }\n        sleep(Duration::from_secs(wait));\n    }\n    Err(Error::Dead(\"no answer\"))\n}\n```\n\nI propose to do it first, because the text can change after the launch.";

fn full() -> Data {
    let mut items = vec![owner(
        1,
        "What blocks the launch of the reminders? Look at src/queue.ts",
    )];
    items[0]["item"]["attachments"] =
        json!([{"kind": "file", "path": "src/queue.ts"}, {"kind": "ticket", "id": "C014"}]);
    items.extend((2..=41).map(|n| step(n, if n == 20 { "failed" } else { "done" })));
    items.push(said(42, REPLY));
    items.push(item(
        43,
        json!({"kind": "end", "cost_usd": 0.12, "duration_ms": 184_000}),
    ));
    data(items)
}

fn working() -> Data {
    let mut d = full();
    d.threads[0]["state"] = json!("working");
    d.items = vec![owner(1, "Fix the retry")];
    d.items
        .extend((2..=24).map(|n| step(n, if n == 24 { "running" } else { "done" })));
    d.queue = vec![json!({"id": 7, "text": "Add a test for the third failure too", "at": AT})];
    d
}

fn asks() -> Data {
    let mut d = data(vec![
        owner(1, "Fix the retry"),
        step(2, "done"),
        permission("waiting"),
    ]);
    d.threads[0]["state"] = json!("working");
    d.threads[0]["mode"]["now"] = json!("ask");
    d.answers.insert("work.check", folder());
    d
}

fn folder() -> Value {
    json!({"problem": null, "branch": "main", "uncommitted": 2,
        "message": "2 files in the project have open changes. The work copy does not have them.",
        "missing_lockfiles": [{"folder": "", "manifest": "package.json", "lockfile": "package-lock.json",
            "command": "npm install --package-lock-only", "not_in_git": false,
            "message": "package.json has no package-lock.json, so the tests can fail. This command creates it: npm install --package-lock-only"}]})
}

fn edit() -> Data {
    let mut d = asks();
    let mut p = permission("waiting");
    p["item"]["permission"]["kind"] = json!("edit");
    p["item"]["permission"]["title"] = json!("Change src/queue.ts");
    p["item"]["permission"]["detail"] = json!(
        "--- a/src/queue.ts\n+++ b/src/queue.ts\n@@ -10,3 +10,5 @@\n const job = next();\n-send(job);\n+for (const wait of [2, 8, 30]) {\n+  if (send(job)) break;\n+}\n"
    );
    p["item"]["permission"]["in_chat"] = Value::Null;
    d.items[2] = p;
    d
}

fn long_command() -> Data {
    let mut d = asks();
    d.items[2] = long_permission();
    d
}

fn shown() -> Data {
    let mut d = data(components());
    d.answers
        .insert("decision.get", decision("pending", Value::Null));
    let story = json!({"id": "S004", "type": "story", "slug": "a", "title": "Retry of the queue", "owner_role": "dev",
        "i_want": "A reminder goes again after a failure.", "criteria": [{"text": "Three tries"}],
        "status": "not_implemented", "approval": "approved", "proposed_by": "pm", "created_at": AT, "updated_at": AT});
    let patch = "diff --git a/src/queue.ts b/src/queue.ts\n@@ -1 +1,2 @@\n-send(job)\n+retry(job)\n+log(job)\n";
    d.answers.insert(
        "story.get",
        json!({"story": story, "markdown": "", "actions": [], "log": "", "archived": false}),
    );
    d.answers.insert(
        "story.review",
        json!({"story": story, "stat": "", "diff": patch, "repo": "/r"}),
    );
    d.answers.insert("ticket.get", json!({"markdown": "", "ticket": {"product": "lumen", "id": "C014", "scope": null, "kind": "todo", "state": "open",
        "title": "Retry a reminder that failed", "body": "", "waiting_on": null, "assignee": null, "author": {"by": "owner", "id": ""},
        "updated_by": {"by": "owner", "id": ""}, "links": [], "objective": null, "created_at": AT, "updated_at": AT, "closed_at": null}}));
    d.answers.insert("threads.changes", changes());
    d
}

pub(super) fn changes() -> Value {
    json!({"work": {"path": "/tmp/w", "branch": "agentsi/plan-c1", "not_in_copy": 2}, "version": "v1", "diff_cut": false,
        "into": "main", "problem": null,
        "diff": "diff --git a/src/queue.ts b/src/queue.ts\n--- a/src/queue.ts\n+++ b/src/queue.ts\n@@ -10,3 +10,5 @@\n const job = next();\n-send(job);\n+for (const wait of [2, 8, 30]) {\n+  if (send(job)) break;\n+}\n",
        "files": [{"path": "src/queue.ts", "change": "changed", "added": 3, "removed": 1}, {"path": "src/queue.test.ts", "change": "added", "added": 40, "removed": 0}]})
}

#[test]
#[ignore = "writes images"]
fn shots_of_the_chat() {
    chat("chat-messages", full(), None);
    chat("chat-steps", full(), Some(|c, _, cx| c.toggle_block(2, cx)));
    chat(
        "chat-working",
        working(),
        Some(|c, _, cx| c.stream("pm", 0, "The limit is read **twice**, so", cx)),
    );
    chat("chat-steps-live", working(), None);
    // The same reply twice: it came as a stream, and it was there. The images must be equal.
    chat(
        "chat-long-stream",
        data(vec![owner(1, "Hi")]),
        Some(|c, _, cx| {
            let text = long(12);
            for (i, part) in text.as_bytes().chunks(64).enumerate() {
                c.stream("pm", i as u64 * 64, std::str::from_utf8(part).unwrap(), cx);
            }
            c.item(serde_json::from_value(said(2, &text)).unwrap(), cx);
            c.sync(cx);
        }),
    );
    chat(
        "chat-long-whole",
        data(vec![owner(1, "Hi"), said(2, &long(12))]),
        None,
    );
    chat("chat-long-command", long_command(), None);
    chat("chat-permission", asks(), None);
    chat("chat-edit", edit(), None);
    for (name, from, to) in [("a", 0, 4), ("b", 4, 8), ("c", 8, 12), ("d", 12, 16)] {
        let mut d = shown();
        d.items = d.items[from..to].to_vec();
        chat(&format!("chat-components-{name}"), d, None);
    }
    let mut m = data(meeting("done"));
    m.answers
        .insert("decision.get", decision("pending", Value::Null));
    chat(
        "chat-meeting",
        m.clone(),
        Some(|c, _, cx| {
            c.place.show(0);
            cx.notify()
        }),
    );
    m.answers
        .insert("decision.get", decision("approved", Value::Null));
    chat("chat-card", m, None);
    let brief = item(
        2,
        json!({"kind": "brief", "ask": {"state": "open", "text": "The agents do not know this project yet. Three answers help each meeting.",
        "questions": [{"field": "what", "text": "What is the project?"}, {"field": "audience", "text": "Who is it for?"},
            {"field": "goal", "text": "What must be true in three months?"}]}}),
    );
    chat(
        "chat-brief",
        data(vec![owner(1, "@all What next?"), brief]),
        None,
    );
    chat("chat-empty", data(vec![]), None);
    let mut d = data(vec![]);
    d.fails
        .insert("threads.get", "The database is locked by another program.");
    chat("chat-failed", d, None);
    let mut d = full();
    d.items = vec![
        owner(1, "Hi"),
        item(
            2,
            json!({"kind": "error", "message": "Claude did not answer. Check the network."}),
        ),
    ];
    chat("chat-error", d, None);
    chat(
        "chat-old-data",
        full(),
        Some(|c, _, cx| {
            c.core.update(cx, |s, cx| {
                s.link_state = LinkState::Off("The core closed the connection".into());
                cx.notify();
            })
        }),
    );
    let mut d = full();
    d.answers
        .insert("voice.play", json!({"play": "p1", "sentences": [4]}));
    chat(
        "chat-voice",
        d,
        Some(|c, _, cx| {
            c.place.show(2);
            c.play(42, cx);
            let core = c.core.clone();
            cx.spawn(async move |_, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(1))
                    .await;
                let n = crate::shell::fake::note(
                    "voice.state",
                    json!({"play": "p1", "terminal": null, "state": "playing",
                "part": 0, "sentence": 1, "agent": "pm", "engine": "local",
                "text": "A job goes after one failure, so a late reminder never leaves."}),
                );
                crate::model::take_event(&core, &n, cx);
            })
            .detach();
        }),
    );
    let mut d = full();
    d.answers.get_mut("voice.status").unwrap()["local_voice"] = json!(false);
    chat("chat-no-voice", d, Some(|c, _, cx| c.play(42, cx)));
    let mut d = data(vec![]);
    d.answers.insert("threads.suggest", json!({"items": [
        {"kind": "agent", "id": "dev", "name": "Dev", "purpose": "Writes the code", "provider": {"id": "codex", "name": "OpenAI Codex (Experimental)", "experimental": true}},
        {"kind": "file", "path": "src/queue.ts"}]}));
    chat(
        "chat-list",
        d,
        Some(|c, window, cx| {
            c.write("Look at @".into(), window, cx);
        }),
    );
    let _ = voice::SPEEDS;
}

#[test]
#[ignore = "writes images"]
fn shots_of_the_changes_and_the_decisions() {
    let detail = |state: &str, data: Data, ask: bool| {
        take_with(
            state,
            &[360., 680., 880.],
            move |_, cx| {
                let (fake, _) = FakeCore::new(data.clone());
                let core = core(&fake, cx);
                let kept = Kept {
                    fake,
                    chat: None,
                    acted: Rc::default(),
                };
                let view = cx.new(|cx| ChangesScreen::new("c1".into(), core, cx));
                if ask {
                    // The dialog is about what shows, so it opens after the changes came.
                    cx.observe(&view, |v, cx| {
                        v.update(cx, |v, cx| {
                            if !v.asks() {
                                v.ask_apply();
                                cx.notify();
                            }
                        })
                    })
                    .detach();
                }
                (view.into(), kept)
            },
            |kept, cx, w| answer(kept, None, cx, w),
        );
    };
    let mut d = data(vec![]);
    d.answers.insert("threads.changes", changes());
    d.answers.insert(
        "threads.allowed",
        json!({"allowed": [{"id": 1, "text": "Run exactly: cargo test -p core", "at": AT}]}),
    );
    detail("changes", d.clone(), false);
    detail("changes-merge", d.clone(), true);
    let mut empty = changes();
    (empty["files"], empty["diff"]) = (json!([]), json!(""));
    d.answers.insert("threads.changes", empty);
    d.answers.insert("threads.allowed", json!({"allowed": []}));
    detail("changes-none", d, false);

    let mut d = data(vec![]);
    d.answers
        .insert("decision.get", decision("pending", Value::Null));
    for (state, some) in [("decisions", true), ("decisions-none", false)] {
        let mut d = d.clone();
        if some {
            d.decisions.insert("lumen".into(), vec![json!({"id": 3, "kind": "minutes", "minutes_id": "m1", "reflection_id": null,
                "text": "Move the launch to 14 January", "why": "The retry is not in.", "action": null})]);
        }
        take_with(
            state,
            &[360., 680., 880.],
            move |_, cx| {
                let (fake, _) = FakeCore::new(d.clone());
                let core = core(&fake, cx);
                let kept = Kept {
                    fake,
                    chat: None,
                    acted: Rc::default(),
                };
                (
                    cx.new(|cx| DecisionsScreen::new("lumen".into(), core, cx))
                        .into(),
                    kept,
                )
            },
            |kept, cx, w| answer(kept, None, cx, w),
        );
    }
}
