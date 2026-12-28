//! The chat over a fake core: what the owner does, and what the core is asked.

use std::time::Duration;

use agentsi_ui::kit::Answer;
use gpui::{TestAppContext, VisualTestContext};
use gpui_kit::component::Root;
use gpui_kit::{
    AppContext as _, ClipboardEntry, ClipboardItem, Context, Entity, Image, ImageFormat, Window,
};
use serde_json::{Value, json};

use super::rows::Kind;
use super::{ChatScreen, Prose};
use crate::model::{CoreState, LinkState, take_event};
use crate::screens::changes::ChangesScreen;
use crate::shell::fake::{Data, FakeCore, item, note, product, said, thread};
use crate::voice;

pub(super) const AT: &str = "2026-12-28T14:32:00Z";

struct Rig<'a> {
    chat: Entity<ChatScreen>,
    core: Entity<CoreState>,
    fake: FakeCore,
    cx: &'a mut VisualTestContext,
}

pub(super) fn data(items: Vec<Value>) -> Data {
    let mut d = Data {
        products: vec![product("lumen", "Lumen")],
        threads: vec![thread("c1", "lumen", Some("Plan"), "idle", AT)],
        items,
        ..Data::default()
    };
    d.answers
        .insert("agents.providers", json!({"providers": []}));
    d.answers.insert(
        "voice.status",
        json!({"pill": true, "local_voice": true, "espeak": true, "language": "en",
            "engine": "local", "speed": 1.0, "now": null}),
    );
    d.answers.insert("voice.stop", json!({}));
    d.answers.insert("threads.stop", json!({"stopped": true}));
    d
}

fn rig(cx: &mut TestAppContext, data: Data) -> Rig<'_> {
    cx.update(|cx| {
        agentsi_ui::init(cx);
        agentsi_ui::appearance::Motion::Reduced.apply(cx);
    });
    let (fake, _events) = FakeCore::new(data);
    let core = cx.new(|_| {
        let mut s = CoreState::new(fake.link.clone());
        s.link_state = LinkState::Up;
        s.products = fake
            .data
            .products
            .iter()
            .map(|p| serde_json::from_value(p.clone()).unwrap())
            .collect();
        s.chats.read_starts();
        s.chats.read_ended(Some(
            fake.data
                .threads
                .iter()
                .map(|t| serde_json::from_value(t.clone()).unwrap())
                .collect(),
        ));
        s
    });
    let mut made = None;
    let c = core.clone();
    let (_, cx) = cx.add_window_view(|window, cx| {
        let chat = cx.new(|cx| ChatScreen::new("lumen".into(), "c1".into(), c, window, cx));
        made = Some(chat.clone());
        Root::new(chat, window, cx)
    });
    let mut rig = Rig {
        chat: made.unwrap(),
        core,
        fake,
        cx,
    };
    rig.settle();
    rig
}

impl Rig<'_> {
    fn settle(&mut self) {
        for _ in 0..3 {
            loop {
                self.cx.run_until_parked();
                if self.fake.answer() == 0 {
                    break;
                }
            }
            self.cx.update(|window, cx| window.draw(cx).clear(cx));
        }
    }

    fn act<R>(
        &mut self,
        f: impl FnOnce(&mut ChatScreen, &mut Window, &mut Context<ChatScreen>) -> R,
    ) -> R {
        let r = self.chat.update_in(self.cx, f);
        self.settle();
        r
    }

    fn event(&mut self, method: &str, params: Value) {
        take_event(&self.core, &note(method, params), &mut self.cx.to_async());
        self.settle();
    }

    fn item(&mut self, entry: Value) {
        self.event(
            "threads.item",
            json!({"product": "lumen", "thread": "c1", "entry": entry}),
        );
    }

    fn delta(&mut self, offset: u64, text: &str) {
        self.event(
            "threads.delta",
            json!({"product": "lumen", "thread": "c1", "agent": "pm", "offset": offset, "text": text}),
        );
    }

    /// The row of the conversation changes.
    fn row(&mut self, change: impl FnOnce(&mut Value)) {
        let mut row = self.fake.data.threads[0].clone();
        change(&mut row);
        self.fake.data.threads[0] = row.clone();
        self.event("threads.changed", json!({"thread": row}));
    }

    fn kinds(&self) -> Vec<Kind> {
        self.chat
            .read_with(self.cx, |c, _| c.rows.iter().map(|r| r.kind).collect())
    }

    /// The params of each call of `method` since the last look.
    fn asked(&mut self, method: &str) -> Vec<Value> {
        let all = std::mem::take(&mut self.fake.asked);
        let (ours, others): (Vec<_>, Vec<_>) = all.into_iter().partition(|r| r["method"] == method);
        self.fake.asked = others;
        ours.into_iter().map(|r| r["params"].clone()).collect()
    }

    fn typed(&self) -> String {
        self.chat.read_with(self.cx, |c, cx| {
            let m = c.composer.read(cx).message(cx);
            m.text
        })
    }

    fn keys(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(keys);
        self.settle();
    }

    fn write(&mut self, text: &str) {
        self.act(|c, window, cx| c.ask(window, cx));
        self.cx.simulate_input(text);
        self.settle();
    }
}

pub(super) fn step(seq: i64, status: &str) -> Value {
    item(
        seq,
        json!({"kind": "step", "step": "command", "title": format!("Run: test {seq}"),
            "status": status, "ms": 1500, "has_output": true}),
    )
}

pub(super) fn owner(seq: i64, text: &str) -> Value {
    let mut e = item(seq, json!({"kind": "owner", "text": text}));
    (e["by"], e["turn"]) = (Value::Null, json!(seq));
    e
}

const CLOSED: Kind = Kind::Work {
    live: false,
    open: false,
};

#[gpui::test]
fn a_reply_streams_into_one_row_and_its_item_closes_it(cx: &mut TestAppContext) {
    let mut r = rig(cx, data(vec![owner(1, "Hi")]));
    r.row(|t| t["state"] = json!("working"));
    r.item(step(2, "running"));
    let live = Kind::Work {
        live: true,
        open: false,
    };
    assert_eq!(r.kinds(), [Kind::Item, live]);
    r.item(step(2, "done"));
    r.delta(0, "Two ");
    r.delta(4, "things");
    // The same part comes again after a read.
    r.delta(4, "things");
    assert_eq!(r.kinds(), [Kind::Item, CLOSED, Kind::Live]);
    let text = r.chat.read_with(r.cx, |c, cx| {
        let live = c.live.as_ref().unwrap();
        assert_eq!(live.bytes, 10);
        live.text.read(cx).rendered_text(cx).trim_end().to_string()
    });
    assert_eq!(text, "Two things");
    r.item(said(3, "Two things."));
    assert_eq!(r.kinds(), [Kind::Item, CLOSED, Kind::Item]);
    // The end of a run that never sent its item takes the text away.
    r.delta(0, "More");
    r.row(|t| t["state"] = json!("idle"));
    assert_eq!(r.kinds().len(), 3);
    // Another conversation changes nothing here.
    r.event(
        "threads.item",
        json!({"product": "lumen", "thread": "c2", "entry": said(9, "No")}),
    );
    assert_eq!(r.kinds().len(), 3);
}

#[gpui::test]
fn a_block_opens_its_steps_and_a_step_opens_its_output(cx: &mut TestAppContext) {
    let mut d = data(vec![step(1, "done"), step(2, "failed"), said(3, "Done")]);
    d.answers.insert(
        "threads.item",
        json!({"entry": step(2, "failed"), "output": "2 tests failed"}),
    );
    let mut r = rig(cx, d);
    assert_eq!(r.kinds(), [CLOSED, Kind::Item]);
    r.act(|c, _, cx| c.toggle_block(1, cx));
    assert_eq!(r.kinds().len(), 4);
    r.act(|c, _, cx| c.toggle_step(2, cx));
    assert_eq!(r.asked("threads.item"), [json!({"thread": "c1", "seq": 2})]);
    r.chat.read_with(r.cx, |c, _| {
        assert_eq!(
            c.outputs[&2].value(),
            Some(&Some("2 tests failed".to_string()))
        );
    });
    r.act(|c, _, cx| {
        c.toggle_step(2, cx);
        c.toggle_block(1, cx)
    });
    assert_eq!(r.kinds(), [CLOSED, Kind::Item]);
}

#[gpui::test]
fn older_messages_load_at_the_start_and_the_rows_in_view_stay(cx: &mut TestAppContext) {
    let mut d = data((401..=600).map(|n| said(n, "Hello")).collect());
    d.older = true;
    let mut r = rig(cx, d);
    assert_eq!(r.kinds().len(), 200);
    r.fake.asked.clear();
    r.act(|c, _, cx| {
        c.place.show(3);
        c.load_more(cx)
    });
    // A second call while the first one runs asks nothing.
    assert_eq!(r.asked("threads.get")[0]["before"], 401);
    let (rows, first) = r
        .chat
        .read_with(r.cx, |c, _| (c.rows.clone(), c.place.first()));
    assert!(rows.len() >= 400, "{}", rows.len());
    assert_eq!(rows[first].first, 404, "the row in view did not move");
}

#[gpui::test]
fn a_failed_read_says_why_and_a_new_one_shows_the_chat(cx: &mut TestAppContext) {
    let mut d = data(vec![said(1, "Hi")]);
    d.fails.insert("threads.get", "the disk is full");
    let mut r = rig(cx, d);
    r.chat.read_with(r.cx, |c, _| {
        assert!(c.read.value().is_none());
        assert!(c.read.error().unwrap().contains("the disk is full"));
    });
    // What comes before the conversation waits for it.
    r.item(said(2, "Later"));
    assert!(r.kinds().is_empty());
    r.fake.data.fails.clear();
    r.act(|c, window, cx| c.reload(window, cx));
    assert_eq!(r.kinds().len(), 2);
}

#[gpui::test]
fn enter_sends_the_message_and_a_refused_one_stays(cx: &mut TestAppContext) {
    let mut d = data(vec![]);
    d.fails.insert("threads.send", "Claude is not signed in");
    let mut r = rig(cx, d);
    r.write("Fix the retry");
    r.keys("enter");
    assert_eq!(r.asked("threads.send")[0]["text"], "Fix the retry");
    assert_eq!(r.typed(), "Fix the retry", "the text stays");
    r.fake.data.fails.clear();
    r.fake.data.answers.insert(
        "threads.send",
        json!({"seq": 1, "queued": null, "opened": []}),
    );
    r.keys("shift-enter");
    assert!(r.asked("threads.send").is_empty(), "a new line");
    r.keys("enter");
    assert_eq!(r.asked("threads.send").len(), 1);
    assert_eq!(r.typed(), "");
}

#[gpui::test]
fn the_draft_comes_back_and_follows_the_text_after_a_pause(cx: &mut TestAppContext) {
    let mut d = data(vec![]);
    d.draft = json!({"text": "Not sent", "attachments": [{"kind": "ticket", "id": "C014"}]});
    let mut r = rig(cx, d);
    assert_eq!(r.typed(), "Not sent");
    r.write(" yet");
    assert_eq!(r.typed(), "Not sent yet");
    assert!(r.asked("threads.draft").is_empty());
    r.cx.executor().advance_clock(Duration::from_secs(1));
    r.settle();
    let sent = r.asked("threads.draft");
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["text"], "Not sent yet");
    assert_eq!(sent[0]["attachments"][0]["id"], "C014");
    // The owner leaves the chat before the pause ends.
    r.write("!");
    r.act(|c, _, cx| c.show(false, cx));
    assert_eq!(r.asked("threads.draft")[0]["text"], "Not sent yet!");
}

#[gpui::test]
fn a_mark_lists_agents_files_and_tickets_and_the_keys_choose(cx: &mut TestAppContext) {
    let mut d = data(vec![]);
    d.answers.insert(
        "threads.suggest",
        json!({"items": [{"kind": "file", "path": "src/queue.ts"}]}),
    );
    let mut r = rig(cx, d);
    r.write("Look at @");
    let asked: Vec<_> = r
        .asked("threads.suggest")
        .into_iter()
        .map(|p| p["kind"].clone())
        .collect();
    assert_eq!(asked, ["agent", "file", "ticket"]);
    // The first one is @all, and the arrow goes to the file.
    r.keys("down enter");
    assert_eq!(r.typed(), "Look at src/queue.ts ");
    let attached = r
        .chat
        .read_with(r.cx, |c, cx| c.composer.read(cx).message(cx).attachments);
    assert_eq!(
        serde_json::to_value(attached).unwrap(),
        json!([{"kind": "file", "path": "src/queue.ts"}])
    );
    assert!(
        r.asked("threads.send").is_empty(),
        "Enter chose, and sent nothing"
    );
    // Esc closes the list and keeps it closed for this word.
    r.write("@a");
    r.keys("escape");
    r.write("l");
    assert!(
        r.chat
            .read_with(r.cx, |c, cx| !c.composer.read(cx).has_list())
    );
    r.write("l what is next?");
    assert_eq!(r.typed(), "Look at src/queue.ts @all what is next?");
}

#[gpui::test]
fn a_pasted_image_goes_with_the_message(cx: &mut TestAppContext) {
    let mut d = data(vec![]);
    d.answers.insert(
        "threads.image_add",
        json!({"attachment": {"kind": "image", "id": "i1", "name": "Pasted image.png"}}),
    );
    d.answers.insert(
        "threads.send",
        json!({"seq": 1, "queued": null, "opened": []}),
    );
    let mut r = rig(cx, d);
    r.write("");
    r.cx.write_to_clipboard(ClipboardItem {
        entries: vec![ClipboardEntry::Image(Image::from_bytes(
            ImageFormat::Png,
            vec![1, 2, 3],
        ))],
    });
    r.keys("ctrl-v");
    let sent = r.asked("threads.image_add");
    assert_eq!(sent[0]["data"], agentsi_proto::base64::encode(&[1, 2, 3]));
    // An image is enough for a message.
    r.keys("enter");
    assert_eq!(r.asked("threads.send")[0]["attachments"][0]["id"], "i1");
}

#[gpui::test]
fn a_file_outside_the_project_is_refused_with_the_reason(cx: &mut TestAppContext) {
    let mut r = rig(cx, data(vec![]));
    r.act(|c, _, cx| {
        c.composer.update(cx, |c, cx| {
            c.add_paths(
                vec!["/etc/hosts".into(), "/home/ana/code/lumen/src/a.rs".into()],
                cx,
            )
        })
    });
    r.chat.read_with(r.cx, |c, cx| {
        let c = c.composer.read(cx);
        assert_eq!(c.message(cx).attachments.len(), 1);
        assert!(c.error().unwrap().contains("hosts is not in the folder"));
    });
}

#[gpui::test]
fn a_message_that_waits_can_change_and_go(cx: &mut TestAppContext) {
    let mut d = data(vec![]);
    d.threads[0]["state"] = json!("working");
    d.queue = vec![json!({"id": 7, "text": "Add a test", "at": AT})];
    d.answers.insert(
        "threads.queue_edit",
        json!({"queue": [{"id": 7, "text": "Add two tests", "at": AT}]}),
    );
    d.answers
        .insert("threads.queue_remove", json!({"queue": []}));
    d.answers.insert("threads.queue_run", json!({}));
    let mut r = rig(cx, d);
    let composer = r.chat.read_with(r.cx, |c, _| c.composer.clone());
    composer.update_in(r.cx, |c, window, cx| c.edit(7, window, cx));
    r.settle();
    composer.update_in(r.cx, |c, window, cx| {
        c.set_edit("Add two tests", window, cx);
        c.save_edit(cx)
    });
    r.settle();
    assert_eq!(r.asked("threads.queue_edit")[0]["text"], "Add two tests");
    composer.update(r.cx, |c, cx| c.run(Some(7), cx));
    r.settle();
    assert_eq!(r.asked("threads.queue_run")[0]["id"], 7);
    composer.update(r.cx, |c, cx| c.remove(7, cx));
    r.settle();
    assert_eq!(r.asked("threads.queue_remove")[0]["id"], 7);
    composer.read_with(r.cx, |c, _| assert!(c.queued().is_empty()));
}

#[gpui::test]
fn esc_stops_the_voice_first_and_then_the_agent(cx: &mut TestAppContext) {
    let mut d = data(vec![owner(1, "Hi"), said(2, "One. Two.")]);
    d.threads[0]["state"] = json!("working");
    d.answers
        .insert("voice.play", json!({"play": "p1", "sentences": [2]}));
    let mut r = rig(cx, d);
    r.act(|c, _, cx| c.play(2, cx));
    assert_eq!(
        r.asked("voice.play")[0]["parts"],
        json!([{"agent": "pm", "text": "One. Two."}])
    );
    r.event(
        "voice.state",
        json!({"play": "p1", "terminal": null, "state": "playing", "part": 0,
        "sentence": 1, "agent": "pm", "text": "Two.", "engine": "local"}),
    );
    r.chat.read_with(r.cx, |c, _| {
        assert_eq!(c.marked, Some((2, "Two.".into())));
    });
    r.write("");
    r.keys("escape");
    assert_eq!(r.asked("voice.stop"), [json!({"play": "p1"})]);
    assert!(r.asked("threads.stop").is_empty());
    r.keys("escape");
    assert_eq!(r.asked("threads.stop"), [json!({"thread": "c1"})]);
    // The end of the play that the owner stopped changes nothing.
    r.event(
        "voice.state",
        json!({"play": "p1", "terminal": null, "state": "stopped", "part": 0,
        "sentence": 1, "agent": "pm", "text": "", "engine": "local"}),
    );
    r.chat.read_with(r.cx, |c, _| assert_eq!(c.marked, None));
}

#[gpui::test]
fn without_a_local_voice_play_offers_the_download_and_then_speaks(cx: &mut TestAppContext) {
    let mut d = data(vec![said(1, "Hello.")]);
    d.answers.get_mut("voice.status").unwrap()["local_voice"] = json!(false);
    d.answers
        .insert("models.download", json!({"id": "kokoro", "started": true}));
    d.answers
        .insert("voice.play", json!({"play": "p1", "sentences": [1]}));
    let mut r = rig(cx, d);
    r.act(|c, _, cx| c.play(1, cx));
    assert!(r.asked("voice.play").is_empty());
    let core = r.core.clone();
    let v = r.cx.update(|_, cx| voice::shared(&core, cx));
    v.read_with(r.cx, |v, _| assert_eq!(v.say(), Some(&voice::Say::NoVoice)));
    v.update(r.cx, |v, cx| v.download(cx));
    r.settle();
    assert_eq!(r.asked("models.download")[0]["id"], "kokoro");
    r.fake.data.answers.get_mut("voice.status").unwrap()["local_voice"] = json!(true);
    r.event("models.done", json!({"id": "kokoro"}));
    assert_eq!(r.asked("voice.play").len(), 1, "it speaks when it is here");
    // A change to the local voice is said one time.
    let fell = json!({"play": "p1", "part": 0, "sentence": 0, "reason": "quota",
        "message": "ElevenLabs has no credits left."});
    r.event("voice.fallback", fell.clone());
    v.read_with(r.cx, |v, _| {
        assert!(matches!(v.say(), Some(voice::Say::Note(_))))
    });
    v.update(r.cx, |v, cx| v.close_line(cx));
    r.event("voice.fallback", fell);
    v.read_with(r.cx, |v, _| assert_eq!(v.say(), None));
}

pub(super) fn permission(state: &str) -> Value {
    item(
        5,
        json!({"kind": "permission", "permission": {"id": "q1", "product": "lumen",
            "thread": "c1", "agent": "dev", "agent_name": "Dev", "at": AT, "kind": "command",
            "title": "Run a command in the work copy", "detail": "cargo test -p core",
            "reason": "I want to see the failure.",
            "warnings": ["The files of the tests can change later."],
            "in_chat": "Each run of exactly this command in this chat.", "not_in_copy": 2,
            "state": state}}),
    )
}

#[gpui::test]
fn a_permission_card_answers_at_once_and_a_failure_can_be_answered_again(cx: &mut TestAppContext) {
    let mut d = data(vec![owner(1, "Go"), permission("waiting")]);
    d.threads[0]["state"] = json!("working");
    d.fails
        .insert("threads.permission_answer", "it has an answer already");
    let mut r = rig(cx, d);
    assert_eq!(r.kinds(), [Kind::Item, Kind::Item]);
    r.act(|c, _, cx| c.answer("q1", Answer::AllowInChat, cx));
    assert_eq!(
        r.asked("threads.permission_answer"),
        [json!({"id": "q1", "answer": "allow_in_chat"})]
    );
    r.chat.read_with(r.cx, |c, _| {
        assert!(matches!(&c.answers["q1"], agentsi_ui::kit::Asked::Failed(why) if why.contains("already")));
    });
    r.item(permission("allowed_in_chat"));
    assert_eq!(
        r.kinds(),
        [
            Kind::Item,
            Kind::Work {
                live: true,
                open: false
            }
        ]
    );
    r.chat.read_with(r.cx, |c, _| assert!(c.answers.is_empty()));
}

/// The end of a long command is out of view, so the card says that there is more.
#[gpui::test]
fn a_permission_card_says_when_its_command_is_longer_than_its_area(cx: &mut TestAppContext) {
    let mut d = data(vec![permission("waiting")]);
    d.threads[0]["state"] = json!("working");
    let mut r = rig(cx, d);
    assert!(r.cx.debug_bounds("scroll-more").is_none());
    r.item(long_permission());
    assert!(r.cx.debug_bounds("scroll-more").is_some());
}

pub(super) fn long_permission() -> Value {
    let mut p = permission("waiting");
    let command = format!("make docs\n{}python3 send.py", "#\n".repeat(40));
    p["item"]["permission"]["detail"] = json!(command);
    p
}

#[gpui::test]
fn the_keyboard_alone_reaches_and_answers_a_permission_card(cx: &mut TestAppContext) {
    let mut d = data(vec![permission("waiting")]);
    d.threads[0]["state"] = json!("working");
    d.answers.insert(
        "threads.permission_answer",
        json!({"permission": permission("denied")["item"]["permission"]}),
    );
    let mut r = rig(cx, d);
    r.act(|c, window, cx| c.ask(window, cx));
    // The Tab key goes from the text through each control, until the first answer has the focus.
    let there = (0..40).any(|_| {
        r.keys("tab");
        let answers = r.cx.debug_bounds("permission-answers").unwrap();
        let ring = r.cx.debug_bounds("kit-focus-ring");
        ring.is_some_and(|ring| answers.contains(&ring.center()))
    });
    assert!(there, "the Tab key reaches the answers");
    r.keys("enter");
    // A press on a control ends when the key goes up.
    let keystroke = gpui::Keystroke::parse("enter").unwrap();
    r.cx.simulate_event(gpui::KeyUpEvent { keystroke });
    r.settle();
    let answered = r.asked("threads.permission_answer");
    assert_eq!(answered[0]["answer"], "allow", "Allow is the first answer");
}

#[gpui::test]
fn a_mode_goes_to_the_core_and_a_missing_lockfile_shows(cx: &mut TestAppContext) {
    use agentsi_proto::permission_api::Mode;
    let mut d = data(vec![]);
    let mut after = d.threads[0].clone();
    after["mode"]["now"] = json!("ask");
    d.answers.insert(
        "threads.mode",
        json!({"thread": after, "folder": {"problem": null, "branch": "main", "uncommitted": 2,
            "message": "2 files have open changes.", "missing_lockfiles": [{"folder": "",
            "manifest": "package.json", "lockfile": "package-lock.json",
            "command": "npm install --package-lock-only", "not_in_git": false,
            "message": "package.json has no package-lock.json."}]}}),
    );
    let mut r = rig(cx, d);
    assert!(
        r.asked("work.check").is_empty(),
        "a chat that reads needs no check"
    );
    r.act(|c, _, cx| c.composer.update(cx, |c, cx| c.choose_mode(Mode::Ask, cx)));
    assert_eq!(
        r.asked("threads.mode"),
        [json!({"thread": "c1", "mode": "ask"})]
    );
    r.chat.read_with(r.cx, |c, cx| {
        assert_eq!(c.row(cx).unwrap().mode.now, Mode::Ask);
        assert_eq!(
            c.composer
                .read(cx)
                .folder()
                .unwrap()
                .missing_lockfiles
                .len(),
            1
        );
    });
}

#[gpui::test]
fn two_quick_choices_go_one_after_the_other_and_the_last_pair_stays(cx: &mut TestAppContext) {
    use super::model::Field;
    let d = data(vec![]);
    let mut r = rig(cx, d);
    let composer = r.chat.read_with(r.cx, |c, _| c.composer.clone());
    composer.update(r.cx, |c, cx| {
        c.choose(Field::Model, "opus".into(), cx);
        c.choose(Field::Effort, "high".into(), cx);
    });
    let mut row = r.fake.data.threads[0].clone();
    row["model"] = json!("opus");
    r.fake
        .data
        .answers
        .insert("threads.configure", json!({"thread": row}));
    r.settle();
    let sent = r.asked("threads.configure");
    assert_eq!(sent.len(), 2);
    assert_eq!(
        (&sent[0]["model"], &sent[0]["effort"]),
        (&json!("opus"), &Value::Null)
    );
    assert_eq!(
        (&sent[1]["model"], &sent[1]["effort"]),
        (&json!("opus"), &json!("high"))
    );
}

pub(super) fn decision(status: &str, waiting: Value) -> Value {
    json!({"decisions": [{"id": 3, "kind": "minutes", "minutes_id": "m1", "text": "Move the launch",
        "why": "The retry is not in.", "action": "Move it.", "status": status, "archived": false,
        "agent": "pm", "waiting": waiting}]})
}

#[gpui::test]
fn one_press_decides_with_the_delay_of_the_core_and_undo_takes_it_back(cx: &mut TestAppContext) {
    use agentsi_ui::kit::{Decision, Verdict};
    let mut d = data(vec![item(
        1,
        json!({"kind": "view", "view": {"kind": "decisions", "ids": [3]}}),
    )]);
    d.answers
        .insert("decision.get", decision("pending", Value::Null));
    d.answers.insert(
        "decision.decide",
        json!({"product": "lumen", "minutes_id": "m1",
        "status": "approved", "action": null, "applies_at": AT}),
    );
    let mut r = rig(cx, d);
    let core = r.core.clone();
    let verdicts = r.cx.update(|_, cx| crate::verdicts::shared(&core, cx));
    r.fake.data.answers.insert(
        "decision.get",
        decision(
            "pending",
            json!({"status": "approved", "reason": null, "at": AT}),
        ),
    );
    verdicts.update(r.cx, |v, cx| v.decide("lumen", 3, Verdict::Approve, cx));
    r.settle();
    let sent = r.asked("decision.decide");
    assert_eq!(
        sent,
        [json!({"decision": 3, "status": "approved", "delay_ms": 5000})]
    );
    verdicts.read_with(r.cx, |v, _| {
        assert_eq!(v.now(3, "pending"), Decision::Saving(Verdict::Approve))
    });
    let pending = decision("pending", Value::Null);
    r.fake.data.answers.insert(
        "decision.undo",
        json!({"decision": pending["decisions"][0]}),
    );
    r.fake.data.answers.insert("decision.get", pending);
    verdicts.update(r.cx, |v, cx| v.undo("lumen", 3, cx));
    r.settle();
    assert_eq!(r.asked("decision.undo"), [json!({"decision": 3})]);
    verdicts.read_with(r.cx, |v, _| {
        assert_eq!(v.now(3, "pending"), Decision::Pending)
    });
    // The delay ends in the core, and the event brings the new state.
    r.fake
        .data
        .answers
        .insert("decision.get", decision("rejected", Value::Null));
    r.event(
        "data.changed",
        json!({"kind": "decision", "product": "lumen"}),
    );
    verdicts.read_with(r.cx, |v, _| {
        assert_eq!(v.now(3, "pending"), Decision::Rejected)
    });
    // The owner approved it, but its target had changed: nothing applied, and nobody rejected it.
    verdicts.read_with(r.cx, |v, _| assert_eq!(v.now(4, "stale"), Decision::Stale));
}

/// Each component, also the ones of older versions.
pub(super) fn components() -> Vec<Value> {
    [
        json!({"kind": "question", "questions": [{"text": "Which retry rule?", "options": ["2 s, 8 s and 30 s", "Only one try"]}]}),
        json!({"kind": "plan", "title": "Fix the retry", "steps": [{"text": "Write a failing test"}, {"text": "Add the wait"}]}),
        json!({"kind": "changes"}),
        json!({"kind": "changes", "story": "S004"}),
        json!({"kind": "checks", "title": "CI of main", "checks": [{"name": "Tests", "state": "failed", "link": "https://example.com/1"}, {"name": "Lint", "state": "passed"}]}),
        json!({"kind": "decisions", "ids": [3]}),
        json!({"kind": "story", "id": "S004"}),
        json!({"kind": "tickets", "ids": ["C014"]}),
        json!({"kind": "table", "title": "Providers", "columns": ["Name", "Price"], "rows": [["Mailgun", "$35"], ["Postmark", "$15"]]}),
        json!({"kind": "chart", "chart": "bar", "title": "Lost reminders", "labels": ["Mon", "Tue"], "values": [4.0, 7.0]}),
        json!({"kind": "chart", "chart": "line", "title": "Cost by week", "labels": ["W1", "W2", "W3"], "values": [1.0, 3.5, 2.0]}),
        json!({"kind": "file", "path": "docs/launch.md", "title": "The launch plan"}),
        json!({"kind": "priorities", "minutes_id": "m1"}),
        json!({"kind": "diff", "story_id": "S004"}),
        json!({"kind": "checklist", "title": "Launch steps", "items": ["Buy the domain", "Send the mail"]}),
        json!({"kind": "page", "title": "Report", "html": ""}),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, view)| item(i as i64 + 10, json!({"kind": "view", "view": view, "checked": [0]})))
    .collect()
}

#[gpui::test]
fn each_component_draws_and_reads_its_things(cx: &mut TestAppContext) {
    let mut r = rig(cx, data(components()));
    r.cx.simulate_resize(gpui::size(
        gpui::Pixels::from(900.),
        gpui::Pixels::from(9000.),
    ));
    r.settle();
    let mut asked: Vec<String> = r
        .fake
        .asked
        .iter()
        .map(|a| a["method"].as_str().unwrap().to_string())
        .collect();
    asked.sort();
    asked.dedup();
    for method in [
        "decision.get",
        "minutes.get",
        "story.get",
        "story.review",
        "threads.changes",
        "ticket.get",
    ] {
        assert!(asked.iter().any(|a| a == method), "{method}: {asked:?}");
    }
    // One read for each thing, also after more draws.
    assert_eq!(r.asked("story.review").len(), 1);
    r.settle();
    assert!(r.asked("story.get").len() == 1 && r.asked("ticket.get").len() == 1);
    // A change of the tickets reads only the tickets again.
    r.fake.asked.clear();
    r.event(
        "data.changed",
        json!({"kind": "tickets", "product": "lumen"}),
    );
    assert_eq!(r.asked("ticket.get").len(), 1);
    assert!(r.asked("story.get").is_empty());
}

#[gpui::test]
fn an_answer_and_an_approved_plan_go_as_messages(cx: &mut TestAppContext) {
    let mut d = data(components()[..2].to_vec());
    d.answers.insert(
        "threads.send",
        json!({"seq": 30, "queued": null, "opened": []}),
    );
    let mut r = rig(cx, d);
    r.act(|c, _, cx| c.say("Only one try".into(), cx));
    assert_eq!(r.asked("threads.send")[0]["text"], "Only one try");
    assert!(r.chat.read_with(r.cx, |c, _| !c.answered(10)));
    r.item(owner(30, "Only one try"));
    assert!(r.chat.read_with(r.cx, |c, _| c.answered(10)));
}

pub(super) fn meeting(state: &str) -> Vec<Value> {
    let mut all = vec![
        owner(1, "@all What blocks the launch?"),
        item(
            2,
            json!({"kind": "meeting", "run": {"meeting": "m", "question": "What blocks the launch?",
            "state": state, "minutes": "m1", "message": null, "agents": [
            {"agent": "dev", "name": "Dev", "provider": null, "model": null, "state": "answered", "answer": 3, "reason": null},
            {"agent": "qa", "name": "QA", "provider": null, "model": null, "state": "failed", "answer": null, "reason": "The program did not start."}]}}),
        ),
        item(
            3,
            json!({"kind": "answer", "text": "The retry.", "claims": [], "concerns": [], "cost_usd": 0.02, "tokens": null, "duration_ms": 4000}),
        ),
        item(
            4,
            json!({"kind": "card", "text": "Fix the retry first.", "card": {"minutes": "m1",
            "question": "What blocks the launch?", "summary": "Fix the **retry** first.", "decisions_total": 5,
            "decisions": [{"id": 3, "text": "Move the launch", "why": "The retry is not in.", "action": null,
                "by": {"agent": "dev", "name": "Dev"}, "sources": [], "unsourced": true, "status": "pending",
                "reason": null, "decided_at": null, "waiting": null}],
            "disagreements": [{"topic": "The date", "positions": [{"agent": "dev", "name": "Dev", "view": "Two weeks."}]}],
            "missing": [{"agent": "qa", "name": "QA", "reason": "The program did not start."}],
            "failures": [], "cost_usd": 0.05, "tokens": null}}),
        ),
    ];
    all[2]["by"]["agent"] = json!("dev");
    all.iter_mut().for_each(|e| e["turn"] = json!(1));
    all
}

#[gpui::test]
fn play_on_the_question_of_a_meeting_speaks_the_answers_and_then_the_card(cx: &mut TestAppContext) {
    let mut d = data(meeting("done"));
    d.answers
        .insert("voice.play", json!({"play": "p1", "sentences": [1, 1]}));
    let mut r = rig(cx, d);
    r.act(|c, _, cx| c.play(1, cx));
    assert_eq!(
        r.asked("voice.play")[0]["parts"],
        json!([{"agent": "dev", "text": "The retry."}, {"agent": "pm", "text": "Fix the retry first."}])
    );
    r.event(
        "voice.state",
        json!({"play": "p1", "terminal": null, "state": "playing", "part": 1,
        "sentence": 0, "agent": "pm", "text": "Fix the retry first.", "engine": "local"}),
    );
    r.chat
        .read_with(r.cx, |c, _| assert_eq!(c.marked.as_ref().unwrap().0, 4));
}

#[gpui::test]
fn the_brief_needs_each_answer_or_a_skip(cx: &mut TestAppContext) {
    let ask = |state: &str| {
        item(
            2,
            json!({"kind": "brief", "ask": {"state": state, "text": "The agents do not know the project yet.",
            "questions": [{"field": "what", "text": "What is it?"}, {"field": "audience", "text": "Who is it for?"},
                {"field": "goal", "text": "What must be true in three months?"}]}}),
        )
    };
    let mut d = data(vec![owner(1, "@all What next?"), ask("open")]);
    d.answers.insert("meeting.brief", json!({}));
    let mut r = rig(cx, d);
    r.act(|c, _, cx| c.send_brief(2, true, cx));
    assert!(
        r.asked("meeting.brief").is_empty(),
        "an empty answer is no answer"
    );
    r.act(|c, _, cx| c.send_brief(2, false, cx));
    assert_eq!(
        r.asked("meeting.brief"),
        [json!({"thread": "c1", "seq": 2})]
    );
    r.item(ask("skipped"));
    assert_eq!(r.kinds().len(), 2);
}

#[gpui::test]
fn the_changed_files_are_counted_at_the_end_of_a_run_and_not_during_it(cx: &mut TestAppContext) {
    let mut d = data(vec![]);
    let work = json!({"path": "/tmp/w", "branch": "agentsi/plan-c1", "not_in_copy": 0});
    d.threads[0]["work"] = work.clone();
    d.threads[0]["state"] = json!("working");
    d.answers.insert(
        "threads.changes",
        json!({"work": work, "version": "v1", "diff": "", "diff_cut": false,
        "into": "main", "problem": null,
        "files": [{"path": "a.rs", "change": "added", "added": 3, "removed": 0}]}),
    );
    let mut r = rig(cx, d);
    assert!(r.asked("threads.changes").is_empty());
    r.row(|t| t["state"] = json!("idle"));
    assert_eq!(r.asked("threads.changes").len(), 1);
    r.chat
        .read_with(r.cx, |c, _| assert_eq!(c.changed, Some(1)));
}

/// A merge always asks: `Cancel` sends nothing, and `Merge` sends the version that the owner saw.
#[gpui::test]
fn apply_asks_first_and_sends_the_version_that_shows(cx: &mut TestAppContext) {
    let mut d = data(Vec::new());
    d.answers.insert("threads.changes", super::shots::changes());
    d.answers.insert("threads.allowed", json!({"allowed": []}));
    d.answers.insert(
        "threads.apply",
        json!({"result": "applied", "branch": "main", "commit": "0123456789"}),
    );
    let mut r = rig(cx, d);
    let core = r.core.clone();
    let changes = r.cx.update(|window, cx| {
        let view = cx.new(|cx| ChangesScreen::new("c1".into(), core, cx));
        let shown = view.clone();
        window.replace_root(cx, |window, cx| Root::new(shown, window, cx));
        view
    });
    r.settle();
    for (tabs, sent) in [(1, 0), (2, 1)] {
        changes.update(r.cx, |c, cx| {
            c.ask_apply();
            cx.notify();
        });
        r.settle();
        assert_eq!(r.asked("threads.apply").len(), 0, "the dialog asks first");
        for _ in 0..tabs {
            r.keys("tab");
        }
        r.keys("enter");
        let keystroke = gpui::Keystroke::parse("enter").unwrap();
        r.cx.simulate_event(gpui::KeyUpEvent { keystroke });
        r.settle();
        let asked = r.asked("threads.apply");
        assert_eq!(asked.len(), sent, "{tabs} tabs: {asked:?}");
        if sent == 1 {
            assert_eq!(asked[0]["version"], "v1");
            assert_eq!(asked[0]["into"], "main");
        }
    }
    // Other changes than the ones that the owner saw close the question.
    changes.update(r.cx, |c, _| c.ask_apply());
    let mut newer = super::shots::changes();
    newer["version"] = json!("v2");
    r.fake.data.answers.insert("threads.changes", newer);
    changes.update(r.cx, |c, cx| c.reload(cx));
    r.settle();
    changes.read_with(r.cx, |c, _| assert!(!c.asks()));
}

#[gpui::test]
fn a_chat_at_rest_asks_for_no_frame_and_reads_nothing(cx: &mut TestAppContext) {
    let mut items = meeting("done");
    items.extend(components());
    let mut r = rig(cx, data(items));
    r.fake.asked.clear();
    // The notices of what loads come after a moment.
    r.cx.executor().advance_clock(Duration::from_secs(1));
    r.settle();
    let draws = std::rc::Rc::new(std::cell::Cell::new(0));
    let seen = draws.clone();
    let chat = r.chat.clone();
    let _watch =
        r.cx.update(|_, cx| cx.observe(&chat, move |_, _| seen.set(seen.get() + 1)));
    r.cx.executor().advance_clock(Duration::from_secs(120));
    r.settle();
    assert_eq!(draws.get(), 0, "nothing asks for a draw");
    assert!(r.fake.asked.is_empty(), "{:?}", r.fake.asked);
}

#[gpui::test]
fn two_thousand_items_open_scroll_and_stream_in_little_time(cx: &mut TestAppContext) {
    let items = (1..=2000)
        .map(|n| {
            if n % 3 == 0 {
                said(n, "A reply with `code` and **words**.")
            } else {
                step(n, "done")
            }
        })
        .collect();
    let mut r = rig(cx, data(items));
    r.row(|t| t["state"] = json!("working"));
    let start = std::time::Instant::now();
    for i in 0..100u64 {
        r.chat.update(r.cx, |c, cx| {
            c.stream("pm", i * 6, "words ", cx);
            c.sync(cx);
        });
        r.cx.run_until_parked();
        r.cx.update(|window, cx| window.draw(cx).clear(cx));
    }
    let each = start.elapsed() / 100;
    // A frame has 16 ms. This is a debug build on a busy machine, so the limit is wide: a part
    // that costs the length of the conversation takes far more.
    assert!(each < Duration::from_millis(120), "{each:?} for one part");
}

/// An answer can be older than the events that came while the core made it.
#[gpui::test]
fn what_came_during_a_read_stays_after_its_answer(cx: &mut TestAppContext) {
    let mut d = data(vec![owner(1, "Go"), step(2, "running")]);
    d.threads[0]["state"] = json!("working");
    let mut r = rig(cx, d);
    r.chat.update_in(r.cx, |c, window, cx| c.reload(window, cx));
    r.cx.run_until_parked();
    // The core still has the old step in its answer.
    let done = json!({"product": "lumen", "thread": "c1", "entry": step(2, "done")});
    r.event("threads.item", done);
    r.chat.read_with(r.cx, |c, _| {
        assert_eq!(
            serde_json::to_value(c.items.get(2)).unwrap(),
            step(2, "done")
        )
    });
}

#[gpui::test]
fn a_part_that_did_not_come_reads_the_chat_again_one_time(cx: &mut TestAppContext) {
    let mut d = data(vec![owner(1, "Go")]);
    d.threads[0]["state"] = json!("working");
    let mut r = rig(cx, d);
    r.delta(0, "One ");
    r.asked("threads.get");
    r.delta(9, "three");
    assert_eq!(r.asked("threads.get").len(), 1);
    r.delta(14, " four");
    assert_eq!(
        r.asked("threads.get").len(),
        0,
        "it does not read in a loop"
    );
    r.item(said(2, "One two three four"));
    assert_eq!(r.asked("threads.get").len(), 0);
}

#[gpui::test]
fn a_question_takes_one_answer_and_opens_again_when_it_did_not_go(cx: &mut TestAppContext) {
    let mut d = data(components()[..1].to_vec());
    d.fails.insert("threads.send", "The core stopped.");
    let mut r = rig(cx, d);
    let press = |r: &mut Rig| {
        r.act(|c, _, cx| {
            if c.parts.sent_once(10) {
                c.reply(Some(10), "Only one try".into(), cx)
            }
        })
    };
    press(&mut r);
    assert_eq!(r.asked("threads.send").len(), 1);
    r.fake.data.fails.clear();
    r.fake.data.answers.insert(
        "threads.send",
        json!({"seq": null, "queued": 4, "opened": []}),
    );
    press(&mut r);
    press(&mut r);
    assert_eq!(
        r.asked("threads.send").len(),
        1,
        "the second press does nothing"
    );
}

/// A yes to a plan must not read as a yes to the plan after it.
#[gpui::test]
fn a_newer_plan_takes_back_a_yes_that_waits(cx: &mut TestAppContext) {
    use agentsi_ui::kit::Verdict;
    let mut r = rig(cx, data(components()[1..2].to_vec()));
    let key = r.chat.read_with(r.cx, |c, _| c.plan_key(11));
    let sent = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = sent.clone();
    r.cx.update(|_, cx| {
        let send = std::rc::Rc::new(move |_, cx: &mut gpui_kit::App| {
            count.set(count.get() + 1);
            cx.background_spawn(async { Ok(()) })
        });
        crate::delayed::decide(key, Verdict::Approve, send, cx);
    });
    let mut newer = components()[1].clone();
    newer["seq"] = json!(12);
    r.item(newer);
    r.cx.executor().advance_clock(Duration::from_secs(6));
    r.settle();
    assert_eq!(sent.get(), 0);
}

#[gpui::test]
fn a_stop_before_the_answer_of_play_stops_that_play(cx: &mut TestAppContext) {
    let mut d = data(vec![said(1, "Hello."), said(2, "Bye.")]);
    d.answers
        .insert("voice.play", json!({"play": "p1", "sentences": [1]}));
    let mut r = rig(cx, d);
    r.chat.update(r.cx, |c, cx| c.play(1, cx));
    let core = r.core.clone();
    let v = r.cx.update(|_, cx| voice::shared(&core, cx));
    v.update(r.cx, |v, cx| v.stop(cx));
    r.settle();
    assert_eq!(r.asked("voice.stop"), [json!({"play": "p1"})]);
    // Two quick plays reach the core one after the other, and the last one stays.
    r.chat.update(r.cx, |c, cx| c.play(1, cx));
    r.chat.update(r.cx, |c, cx| c.play(2, cx));
    r.settle();
    let asked = r.asked("voice.play");
    let texts: Vec<_> = asked.iter().map(|p| &p["parts"][0]["text"]).collect();
    assert_eq!(texts, ["Hello.", "Hello.", "Bye."]);
    v.read_with(r.cx, |v, _| {
        assert_eq!(v.now().and_then(|n| n.part()).map(|p| p.seq), Some(2))
    });
}

#[gpui::test]
fn a_decision_that_does_not_load_is_asked_one_time_and_again_on_a_press(cx: &mut TestAppContext) {
    let mut d = data(components()[5..6].to_vec());
    d.fails.insert("decision.get", "No database.");
    let mut r = rig(cx, d);
    for _ in 0..3 {
        r.chat.update(r.cx, |_, cx| cx.notify());
        r.settle();
    }
    assert_eq!(r.asked("decision.get").len(), 1);
    let core = r.core.clone();
    let verdicts = r.cx.update(|_, cx| crate::verdicts::shared(&core, cx));
    verdicts.read_with(r.cx, |v, _| assert!(v.missing(3).is_some()));
    r.fake.data.fails.clear();
    // The core has no decision 3 any more.
    r.fake
        .data
        .answers
        .insert("decision.get", json!({"decisions": []}));
    verdicts.update(r.cx, |v, cx| v.retry(3, cx));
    r.settle();
    assert_eq!(r.asked("decision.get").len(), 1);
    verdicts.read_with(r.cx, |v, _| {
        assert!(v.missing(3).unwrap().contains("not in the project"))
    });
}

#[gpui::test]
fn what_the_owner_wrote_is_never_lost(cx: &mut TestAppContext) {
    let mut d = data(vec![said(1, "Hello.")]);
    d.threads[0]["state"] = json!("working");
    d.queue = vec![json!({"id": 7, "text": "Add a test", "at": AT})];
    d.answers.insert(
        "threads.send",
        json!({"seq": null, "queued": 8, "opened": []}),
    );
    let mut r = rig(cx, d);
    // A button of a card adds to the message, and does not take its place.
    r.write("Half a thought");
    r.act(|c, window, cx| c.write("Fix the checks".into(), window, cx));
    assert_eq!(r.typed(), "Half a thought\n\nFix the checks");
    // The message goes to the agent while the owner changes it.
    let composer = r.chat.read_with(r.cx, |c, _| c.composer.clone());
    composer.update_in(r.cx, |c, window, cx| {
        c.edit(7, window, cx);
        c.set_edit("Add two tests", window, cx);
    });
    r.settle();
    r.event(
        "threads.queue",
        json!({"product": "lumen", "thread": "c1", "queue": []}),
    );
    composer.update(r.cx, |c, cx| c.save_edit(cx));
    r.settle();
    assert_eq!(r.asked("threads.send")[0]["text"], "Add two tests");
}

/// A login that ended stops a message before the core stores it.
#[gpui::test]
fn try_again_after_a_login_sends_what_the_owner_wrote_and_no_old_message(cx: &mut TestAppContext) {
    let mut d = data(vec![owner(1, "Old question"), said(2, "Old answer")]);
    d.threads[0]["state"] = json!("auth");
    d.answers.insert(
        "threads.send",
        json!({"seq": 3, "queued": null, "opened": []}),
    );
    let mut r = rig(cx, d);
    r.act(|c, window, cx| c.go_on(window, cx));
    assert!(r.asked("threads.send").is_empty());
    r.write("New question");
    r.act(|c, window, cx| c.go_on(window, cx));
    assert_eq!(r.asked("threads.send")[0]["text"], "New question");
}

// ---- A long reply ---------------------------------------------------------------------

/// A reply with each kind of block, `n` times.
pub(super) fn long(n: usize) -> String {
    (1..=n)
        .map(|i| {
            format!(
                "## Step {i}\n\nThe queue drops a job after **one** failure. See \
                 [the page](https://example.com/{i}), and wait for the answer of the provider \
                 before the next job starts.\n\n\
                 - Read the state of job `{i}`.\n- Write one line.\n\n  More about it.\n\n\
                 1. First\n2. Second\n\n> A quote {i}\n\n| Try | Wait |\n|---|---|\n| {i} | 2 s |\n\n\
                 ```rust\nfn retry_{i}() {{\n    send();\n\n    sleep();\n}}\n```\n\n\
                 ### Part {i}\n\nA last word {i}.\n\n---\n\nAfter the line {i}.\n\n"
            )
        })
        .collect()
}

impl Rig<'_> {
    /// Streams `text` in parts of `size` bytes, with one frame for each. The text is ASCII.
    fn stream(&mut self, text: &str, size: usize) {
        for (i, part) in text.as_bytes().chunks(size).enumerate() {
            let part = std::str::from_utf8(part).unwrap();
            self.chat.update(self.cx, |c, cx| {
                c.stream("pm", (i * size) as u64, part, cx);
                c.sync(cx);
            });
            self.frame();
        }
    }

    fn frame(&mut self) {
        self.cx.run_until_parked();
        self.cx.update(|window, cx| {
            agentsi_ui::kit::restart_probes();
            window.draw(cx).clear(cx)
        });
    }

    fn live(&self) -> Entity<Prose> {
        self.chat
            .read_with(self.cx, |c, _| c.live.as_ref().unwrap().text.clone())
    }

    /// The bytes of the reply that one frame lays out.
    fn laid_out(&mut self, prose: &Entity<Prose>) -> usize {
        let count = |r: &Self| prose.read_with(r.cx, |p, _| p.laid_out());
        let before = count(self);
        self.chat.update(self.cx, |_, cx| cx.notify());
        self.frame();
        count(self) - before
    }

    /// Where the text of the last message is.
    fn last_body(&mut self) -> gpui_kit::Bounds<gpui_kit::Pixels> {
        self.frame();
        let all = (0..40).filter_map(|i| self.cx.debug_bounds(format!("kit-body-{i}").leak()));
        all.last().unwrap()
    }

    fn wheel(&mut self, y: f32) {
        self.cx.simulate_event(gpui_kit::ScrollEvent {
            position: gpui_kit::point(gpui_kit::px(300.), gpui_kit::px(200.)),
            delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(
                gpui_kit::px(0.),
                gpui_kit::px(y),
            )),
            ..Default::default()
        });
        self.settle();
    }

    fn copied(&mut self) -> String {
        self.keys("ctrl-c");
        let item = self.cx.read_from_clipboard();
        item.and_then(|i| i.text()).unwrap_or_default()
    }
}

/// A chat with the reply `text`, which came as a stream or was there at the start.
fn with_reply<'a>(cx: &'a mut TestAppContext, text: &str, streams: bool) -> Rig<'a> {
    if !streams {
        return rig(cx, data(vec![owner(1, "Hi"), said(2, text)]));
    }
    let mut r = rig(cx, data(vec![owner(1, "Hi")]));
    r.row(|t| t["state"] = json!("working"));
    r.stream(text, 64);
    r
}

#[gpui::test]
fn a_new_part_of_a_long_reply_does_no_work_for_its_finished_blocks(cx: &mut TestAppContext) {
    let text = long(80);
    assert!(text.len() > 30_000, "{}", text.len());
    let mut r = with_reply(cx, &text[..text.len() - 64 * 20], true);
    let prose = r.live();
    let count = |r: &Rig| prose.read_with(r.cx, |p, _| p.laid_out());
    let from = count(&r);
    let at = text.len() - 64 * 20;
    for i in 0..20 {
        let part = &text[at + i * 64..at + (i + 1) * 64];
        r.chat.update(r.cx, |c, cx| {
            c.stream("pm", (at + i * 64) as u64, part, cx);
            c.sync(cx);
        });
        r.frame();
    }
    let each = (count(&r) - from) / 20;
    // The window shows about 2 KB of it. A part is laid out one time more when it ends.
    assert!(each > 0 && each < 8_000, "{each} of {} bytes", text.len());
    r.item(said(2, &text));
    let stored = r.laid_out(&prose);
    assert!(stored < 8_000, "{stored} bytes for the stored reply");
}

#[gpui::test]
fn a_reply_that_ends_becomes_the_stored_item_with_no_jump(cx: &mut TestAppContext) {
    let mut text = long(12);
    // Each level of heading starts a part.
    for level in 1..=6 {
        text += &format!("{}\n\n{} Level\n\n", "word ".repeat(220), "#".repeat(level));
    }
    text += &format!("{}\n\nUnder\n===\n\nThe end.", "word ".repeat(220));
    let mut whole = Vec::new();
    // 28 px in place of 14 is text at 200%.
    for size in [0, 14] {
        for streams in [true, false] {
            let mut r = with_reply(cx, &text, streams);
            // The heights that the parts keep are of the old size.
            let look = agentsi_ui::appearance::Appearance { text_offset: size };
            r.cx.update(|_, cx| look.apply(cx));
            r.settle();
            if streams {
                assert!(r.live().read_with(r.cx, |p, _| p.parts()) > 3);
                let live = r.last_body();
                r.item(said(2, &text));
                assert_eq!(r.last_body().size, live.size, "at the end of the stream");
            }
            whole.push(r.last_body().size.height);
        }
    }
    assert_eq!(whole[0], whole[1], "in parts and in one");
    assert_eq!(whole[2], whole[3], "in parts and in one, with large text");
    assert!(whole[2] > whole[0]);
}

#[gpui::test]
fn a_stored_text_that_differs_from_the_stream_shows_whole_at_once(cx: &mut TestAppContext) {
    let text = long(20);
    let mut r = with_reply(cx, &format!("\n{text}"), true);
    let live = r.last_body().size.height;
    r.chat.update(r.cx, |c, cx| {
        c.item(serde_json::from_value(said(2, &text)).unwrap(), cx);
        c.sync(cx);
    });
    // One frame, before any work in the background.
    r.cx.update(|window, cx| {
        agentsi_ui::kit::restart_probes();
        window.draw(cx).clear(cx)
    });
    let first = (0..40).filter_map(|i| r.cx.debug_bounds(format!("kit-body-{i}").leak()));
    assert_eq!(first.last().unwrap().size.height, live);
    assert_eq!(r.last_body().size.height, live);
}

#[gpui::test]
fn a_press_between_two_blocks_puts_the_focus_in_the_reply(cx: &mut TestAppContext) {
    let mut r = with_reply(cx, &long(12), true);
    let body = r.last_body();
    // The room between two blocks is at least 12 px. This goes over more than one part.
    for up in (0..42).map(|i| 8. + i as f32 * 10.) {
        r.act(|c, window, cx| c.ask(window, cx));
        let at = body.bottom_left() + gpui_kit::point(gpui_kit::px(8.), gpui_kit::px(-up));
        r.cx.simulate_click(at, gpui_kit::Modifiers::default());
        r.frame();
        r.cx.simulate_keystrokes("ctrl-a");
        r.frame();
        assert!(r.copied().contains("Step 1\n"), "{up} px over the end");
        r.cx.write_to_clipboard(ClipboardItem::new_string(String::new()));
    }
}

#[gpui::test]
fn the_view_follows_a_long_reply_until_the_owner_scrolls_up(cx: &mut TestAppContext) {
    let text = long(12);
    let mut r = with_reply(cx, &text, true);
    let follows = |r: &Rig| r.chat.read_with(r.cx, |c, _| c.place.follows());
    assert!(follows(&r));
    let end = r.last_body().bottom();
    r.wheel(900.);
    assert!(!follows(&r));
    let up = r.last_body();
    assert!(up.bottom() > end);
    let prose = r.live();
    let at = text.len() as u64;
    r.delta(at, "\n\nMore of it.\n\nAnd more.");
    assert_eq!(r.last_body().top(), up.top(), "the text in view stays");
    // What comes into view draws in the same frame.
    let shown = r.laid_out(&prose);
    assert!(shown > 500 && shown < 8_000, "{shown}");
    r.wheel(-9000.);
    assert!(follows(&r));
}

#[gpui::test]
fn the_parts_of_a_reply_select_and_copy_as_one_text(cx: &mut TestAppContext) {
    let text = long(12);
    let mut all = Vec::new();
    for streams in [true, false] {
        let mut r = with_reply(cx, &text, streams);
        if streams {
            assert!(r.live().read_with(r.cx, |p, _| p.parts()) > 2);
        }
        // The end is in view.
        let body = r.last_body();
        let end = body.bottom_left() + gpui_kit::point(gpui_kit::px(8.), gpui_kit::px(-8.));
        r.cx.simulate_click(end, gpui_kit::Modifiers::default());
        r.settle();
        r.keys("ctrl-a");
        let copied = r.copied();
        assert!(copied.contains("Step 1") && copied.contains("After the line 12."));
        // From the end to a place far over the view, as a drag with a scroll goes.
        let from = body.bottom_right() - gpui_kit::point(gpui_kit::px(4.), gpui_kit::px(8.));
        let none = gpui_kit::Modifiers::default();
        let left = gpui_kit::MouseButton::Left;
        r.cx.simulate_mouse_down(from, left, none);
        r.settle();
        for y in [-40., -400., -8000.] {
            let to = gpui_kit::point(body.left(), from.y + gpui_kit::px(y));
            r.cx.simulate_mouse_move(to, left, none);
            r.settle();
        }
        let to = gpui_kit::point(body.left(), from.y - gpui_kit::px(8000.));
        r.cx.simulate_mouse_up(to, left, none);
        r.settle();
        let dragged = r.copied();
        assert!(
            dragged.contains("Step 1") && dragged.contains("Part 12"),
            "{dragged}"
        );
        all.push((copied, dragged));
    }
    assert_eq!(all[0].0, all[1].0, "Ctrl+A");
    assert_eq!(all[0].1, all[1].1, "a drag");
}

#[gpui::test]
fn the_keyboard_reaches_each_link_and_each_code_button_of_a_long_reply(cx: &mut TestAppContext) {
    let mut stops = Vec::new();
    for streams in [true, false] {
        let mut r = with_reply(cx, &long(8), streams);
        if streams {
            r.item(said(2, &long(8)));
        }
        r.act(|c, window, cx| c.ask(window, cx));
        let (mut opened, mut copied) = (Vec::new(), Vec::new());
        for _ in 0..60 {
            r.keys("shift-tab");
            r.keys("enter");
            // A press on a link ends when the key goes up.
            let keystroke = gpui::Keystroke::parse("enter").unwrap();
            r.cx.simulate_event(gpui::KeyUpEvent { keystroke });
            if let Some(url) = r.cx.opened_url()
                && opened.last() != Some(&url)
            {
                opened.push(url);
            }
            let text = r.cx.read_from_clipboard().and_then(|i| i.text());
            copied.extend(text.filter(|t| t.starts_with("fn retry_")));
        }
        for all in [&mut opened, &mut copied] {
            all.sort();
            all.dedup();
            assert_eq!(all.len(), 8, "{all:?}");
        }
        stops.push((opened, copied));
    }
    assert_eq!(stops[0], stops[1]);
}

#[gpui::test]
fn the_parts_of_a_reply_read_as_the_whole_text(cx: &mut TestAppContext) {
    let mut r = with_reply(cx, &long(6), true);
    let prose = r.live();
    let whole = r.chat.update(r.cx, |c, cx| {
        let place = c.place.clone();
        cx.new(|cx| Prose::new(&long(6), &place, cx))
    });
    r.settle();
    let shown = |r: &Rig, p: &Entity<Prose>| p.read_with(r.cx, |p, cx| p.rendered_text(cx));
    assert_eq!(shown(&r, &prose), shown(&r, &whole));
}
