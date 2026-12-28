//! One conversation: the messages, the work of the agents, what they ask and what they show, and
//! the composer. The core has the conversation, and `threads.*` keeps this screen current.
//!
//! - `rows.rs` says which rows the items make. Only the rows in view draw.
//! - `items.rs` draws one row. `parts.rs` draws the components that an agent shows, and
//!   `meeting.rs` a meeting.
//! - `composer.rs` is where the owner writes.
//!
//! Spec: `docs/specs/redesign-u1-chat.md`.

mod composer;
mod items;
mod meeting;
pub mod model;
mod parts;
mod rows;
#[cfg(test)]
mod shots;
mod suggest;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use agentsi_proto::Event as _;
use agentsi_proto::events::{DataChanged, Lagged};
use agentsi_proto::permission_api::ThreadsChanges;
use agentsi_proto::rpc::Notification;
use agentsi_proto::show_api::View as Shown;
use agentsi_proto::threads_api::{
    Attachment, Message, ThreadEntry, ThreadIdParams, ThreadItem, ThreadState, ThreadView,
    ThreadsChanged, ThreadsDelta, ThreadsDeltaParams, ThreadsGet, ThreadsGetParams,
    ThreadsGetResult, ThreadsItem, ThreadsItemEvent, ThreadsItemParams, ThreadsQueue,
};
use agentsi_ui::kit::{self, Gap, Place, Transcript, layout};
use gpui_kit::component::text::TextViewState;
use gpui_kit::*;

use self::composer::{Composer, Said};
use self::rows::{Items, Kind, Row};
use super::detail::{self, Fetch};
use super::parts::Live as Screens;
use crate::link::CallError;
use crate::model::{ChatNotice, CoreState};
use crate::nav::Nav;
use crate::screens::ScreenSpec;
use crate::verdicts;
use crate::voice::{self, Say, Voice};

/// The message that streams.
struct Live {
    agent: String,
    text: Entity<TextViewState>,
    /// The bytes that came. A part that is in it already comes again after a read.
    bytes: u64,
    _parsed: Subscription,
}

/// The output of a step, once the owner opened it.
type Output = Fetch<Option<String>>;

pub struct ChatScreen {
    product: String,
    thread: String,
    core: Entity<CoreState>,
    /// The first read: it loads, it failed, or the conversation is here.
    read: Fetch<()>,
    items: Items,
    /// There are older items than the first one here.
    more: bool,
    /// The older items load.
    loading_more: bool,
    more_failed: Option<String>,
    rows: Vec<Row>,
    place: Place,
    live: Option<Live>,
    /// The events that came while a read ran. Its answer can be older than they are.
    early: Vec<Notification>,
    reading: bool,
    /// A part of the message that streams did not come.
    gap: bool,
    /// What the rows were made from.
    synced: Option<(u64, u64, bool, bool)>,
    /// Grows when a block opens or closes.
    opened: u64,
    /// The first item of each block of steps that the owner opened.
    open: HashSet<i64>,
    /// The steps that the owner opened, with what they gave.
    outputs: HashMap<i64, Output>,
    /// The Markdown of the messages that were in view.
    texts: HashMap<i64, Entity<TextViewState>>,
    /// The images of the messages. `None` while one loads, or when it cannot show.
    images: HashMap<String, Option<Arc<Image>>>,
    parts: parts::Parts,
    meeting: meeting::Forms,
    /// The answers that go to an agent, by the id of the question, and why one did not go.
    answers: HashMap<String, kit::Asked>,
    /// The sentence that sounds, with the message that has its mark.
    marked: Option<(i64, SharedString)>,
    composer: Entity<Composer>,
    /// The number of changed files in the work copy, after the last run.
    changed: Option<usize>,
    /// Counts the reads, so an old answer does nothing.
    reads: u64,
    shown: bool,
    stamp: u64,
    _subs: Vec<Subscription>,
}

impl ChatScreen {
    pub fn new(
        product: String,
        thread: String,
        core: Entity<CoreState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> ChatScreen {
        let composer = {
            let (product, thread, core) = (product.clone(), thread.clone(), core.clone());
            cx.new(|cx| Composer::new(product, thread, core, window, cx))
        };
        let me = cx.weak_entity();
        let place = Place::new(move |_, cx| {
            let _ = me.update(cx, |this, cx| this.load_more(cx));
        });
        let voice = voice::shared(&core, cx);
        let verdicts = verdicts::shared(&core, cx);
        let delayed = crate::delayed::shared(cx);
        let subs = vec![
            cx.subscribe_in(&core, window, |this, _, n: &ChatNotice, window, cx| {
                this.take(&n.0, window, cx)
            }),
            // The row of the list has the state, the mode and the questions of this conversation.
            cx.observe(&core, |_, _, cx| cx.notify()),
            cx.observe(&voice, |this, voice, cx| this.mark(&voice, cx)),
            cx.observe(&verdicts, |this, _, cx| this.cards_changed(cx)),
            cx.observe(&delayed, |this, _, cx| this.cards_changed(cx)),
            cx.subscribe(&composer, |this, _, e: &Said, cx| match e {
                Said::Sent => {
                    this.place.to_end();
                    cx.notify();
                }
                Said::Refused(seq) => {
                    this.parts.take_back(*seq);
                    this.cards_changed(cx);
                }
            }),
        ];
        let stamp = Screens::tick(cx);
        let mut me = ChatScreen {
            product,
            thread,
            core,
            read: Fetch::default(),
            items: Items::default(),
            more: false,
            loading_more: false,
            more_failed: None,
            rows: Vec::new(),
            place,
            live: None,
            early: Vec::new(),
            reading: false,
            gap: false,
            synced: None,
            opened: 0,
            open: HashSet::new(),
            outputs: HashMap::new(),
            texts: HashMap::new(),
            images: HashMap::new(),
            parts: parts::Parts::default(),
            meeting: meeting::Forms::default(),
            answers: HashMap::new(),
            marked: None,
            composer,
            changed: None,
            reads: 0,
            shown: true,
            stamp,
            _subs: subs,
        };
        let weak = cx.weak_entity();
        Screens::add_chat(cx, weak);
        me.load(window, cx);
        me
    }

    pub fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.composer.read(cx).focus_handle(cx)
    }

    pub fn composer(&self) -> &Entity<Composer> {
        &self.composer
    }

    pub fn stamp(&self) -> u64 {
        self.stamp
    }

    pub fn shown(&self) -> bool {
        self.shown
    }

    pub fn show(&mut self, shown: bool, cx: &mut Context<Self>) {
        self.shown = shown;
        if shown {
            self.stamp = Screens::tick(cx);
        } else {
            self.composer.update(cx, |c, cx| c.save_draft(cx));
        }
    }

    /// The palette entry "Write in the chat".
    pub fn ask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.composer.update(cx, |c, cx| c.focus(window, cx));
    }

    fn row<'a>(&self, cx: &'a App) -> Option<&'a ThreadView> {
        self.core.read(cx).chats.get(&self.thread)
    }

    fn busy(&self, cx: &App) -> bool {
        self.row(cx).is_some_and(|t| t.state.is_busy())
    }

    // ---- Reading ----------------------------------------------------------------------

    /// Reads the conversation again: after a new connection, or after lost events. What is here
    /// stays until the answer comes.
    pub fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.load(window, cx);
        self.parts.reread(None);
        self.cards_changed(cx);
    }

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reads += 1;
        self.reading = true;
        let read = self.reads;
        let call = self
            .core
            .read(cx)
            .link
            .call::<ThreadsGet>(&ThreadsGetParams {
                thread: self.thread.clone(),
                before: None,
                after: None,
                limit: None,
            });
        cx.spawn_in(window, async move |this, cx| {
            let result = call.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.reads == read {
                    this.loaded(result, window, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn loaded(
        &mut self,
        result: Result<ThreadsGetResult, CallError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reading = false;
        let early = std::mem::take(&mut self.early);
        let r = match result {
            Ok(r) => r,
            Err(e) => {
                if self.read.value().is_some() {
                    early.iter().for_each(|n| self.apply(n, cx));
                    self.sync(cx);
                }
                self.read.settle(Err(e.to_string()));
                cx.notify();
                return;
            }
        };
        // The items before this page stay when the page goes on from them.
        let goes_on = r
            .items
            .first()
            .is_some_and(|e| self.items.last().is_some_and(|last| last >= e.seq));
        if !goes_on {
            self.items = Items::default();
            self.synced = None;
            self.texts.clear();
            self.more = r.more_before;
        }
        r.items.into_iter().for_each(|e| self.items.put(e));
        // An image that did not load gets another try.
        self.images.retain(|_, image| image.is_some());
        self.live = None;
        if let Some(live) = r.live {
            self.stream(&live.by.agent, 0, &live.text, cx);
        }
        // The list has a newer row when the row changed during the read.
        if !early.iter().any(|n| n.method == ThreadsChanged::NAME) {
            self.core.update(cx, |s, cx| {
                if s.chats.put(r.thread) {
                    cx.notify();
                }
            });
        }
        self.composer
            .update(cx, |c, cx| c.loaded(r.queue, r.draft, window, cx));
        self.read.settle(Ok(()));
        early.iter().for_each(|n| self.apply(n, cx));
        self.sync(cx);
        self.count_changes(cx);
        cx.notify();
    }

    /// The items before the first one here, when the owner scrolls near it.
    fn load_more(&mut self, cx: &mut Context<Self>) {
        if !self.more || self.loading_more || self.more_failed.is_some() {
            return;
        }
        let Some(first) = self.items.first() else {
            return;
        };
        self.loading_more = true;
        let call = self
            .core
            .read(cx)
            .link
            .call::<ThreadsGet>(&ThreadsGetParams {
                thread: self.thread.clone(),
                before: Some(first),
                after: None,
                limit: None,
            });
        cx.spawn(async move |this, cx| {
            let result = call.await;
            let _ = this.update(cx, |this, cx| {
                this.loading_more = false;
                match result {
                    Ok(r) => {
                        this.more = r.more_before && !r.items.is_empty();
                        r.items.into_iter().for_each(|e| this.items.put(e));
                        this.sync(cx);
                    }
                    Err(e) => this.more_failed = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    // ---- Events -----------------------------------------------------------------------

    fn take(&mut self, n: &Notification, window: &mut Window, cx: &mut Context<Self>) {
        if n.method == Lagged::NAME {
            self.reload(window, cx);
            return;
        }
        if n.method == DataChanged::NAME {
            let of = |key: &str| n.params.get(key).and_then(|v| v.as_str());
            if of("product").is_some_and(|p| p != self.product) {
                return;
            }
            match of("kind") {
                Some("clear") => self.reload(window, cx),
                Some(kind) => {
                    if self.parts.reread(Some(kind)) {
                        self.cards_changed(cx);
                    }
                }
                None => {}
            }
            return;
        }
        let ours = n.params.get("thread").is_some_and(|t| {
            t.as_str() == Some(&self.thread) || t["id"].as_str() == Some(&self.thread)
        });
        if !ours {
            return;
        }
        if self.reading || self.read.value().is_none() {
            self.early.push(n.clone());
            return;
        }
        let gap = self.gap;
        self.apply(n, cx);
        self.sync(cx);
        if self.gap && !gap {
            self.load(window, cx);
        }
    }

    fn apply(&mut self, n: &Notification, cx: &mut Context<Self>) {
        if let Some(p) = n.parse::<ThreadsDelta>() {
            let ThreadsDeltaParams {
                agent,
                offset,
                text,
                ..
            } = p;
            self.stream(&agent, offset, &text, cx);
        } else if let Some(p) = n.parse::<ThreadsQueue>() {
            self.composer.update(cx, |c, cx| c.take_queue(p.queue, cx));
        } else if let Some(p) = n.parse::<ThreadsItemEvent>() {
            self.item(p.entry, cx);
        } else if let Some(p) = n.parse::<ThreadsChanged>()
            && !p.thread.state.is_busy()
        {
            // The run ended: a message that never got its item goes.
            self.live = None;
            // An answer that is still in the queue stays sent. One that the owner removed does not.
            if p.thread.queued == 0 && self.parts.reopen() {
                self.cards_changed(cx);
            }
            self.count_changes(cx);
        }
    }

    /// A part of the message that streams, after its first `at` bytes.
    fn stream(&mut self, agent: &str, at: u64, text: &str, cx: &mut Context<Self>) {
        let goes_on = self
            .live
            .as_ref()
            .is_some_and(|l| l.agent == agent && at > 0);
        if goes_on && self.live.as_ref().is_some_and(|l| at < l.bytes) {
            return;
        }
        // Without the text before it, a part would make a message with a hole. A new read has all.
        let here = self
            .live
            .as_ref()
            .filter(|_| goes_on)
            .map_or(0, |l| l.bytes);
        if at > here {
            self.gap = true;
            return;
        }
        self.gap = false;
        if !goes_on {
            let state = cx.new(|cx| TextViewState::markdown("", cx));
            // The text parses in the background, so its height changes after the part came.
            let parsed = cx.observe(&state, |this, _, cx| {
                let last = this.rows.len();
                if this.live.is_some() && last > 0 {
                    this.place.changed(last - 1..last);
                }
                cx.notify();
            });
            self.live = Some(Live {
                agent: agent.to_string(),
                text: state,
                bytes: 0,
                _parsed: parsed,
            });
        }
        if let Some(live) = &mut self.live {
            live.bytes = at + text.len() as u64;
            live.text.update(cx, |t, cx| t.push_str(text, cx));
        }
    }

    /// An item that is new or that changed.
    fn item(&mut self, entry: ThreadEntry, cx: &mut Context<Self>) {
        let seq = entry.seq;
        self.gap = false;
        match &entry.item {
            // A yes to the plan before this one must not read as a yes to this one.
            ThreadItem::View {
                view: Shown::Plan { .. },
                ..
            } => {
                let plans = self.items.iter().filter(|e| {
                    let ThreadItem::View { view, .. } = &e.item else {
                        return false;
                    };
                    e.seq < seq && matches!(view, Shown::Plan { .. })
                });
                let keys: Vec<_> = plans.map(|e| self.plan_key(e.seq)).collect();
                keys.iter().for_each(|k| crate::delayed::undo(k, cx));
            }
            ThreadItem::Reply { text, .. } => {
                // The text that streamed is the message now, so nothing parses again.
                if let Some(live) = self.live.take() {
                    live.text.update(cx, |t, cx| t.set_text(text, cx));
                    self.keep_text(seq, live.text, cx);
                } else if let Some(old) = self.texts.get(&seq) {
                    old.update(cx, |t, cx| t.set_text(text, cx));
                }
            }
            ThreadItem::Permission { permission } => {
                self.answers.remove(&permission.id);
            }
            ThreadItem::Step { .. } => {
                // The end of a step has its whole output.
                if self.outputs.contains_key(&seq) {
                    self.read_output(seq, cx);
                }
            }
            ThreadItem::End { .. } | ThreadItem::Error { .. } => self.live = None,
            _ => {}
        }
        self.items.put(entry);
        cx.notify();
    }

    /// Makes the rows again, and tells the list only what is different.
    fn sync(&mut self, cx: &mut Context<Self>) {
        let (busy, live) = (self.busy(cx), self.live.is_some());
        let from = Some((self.items.version(), self.opened, busy, live));
        if self.synced == from {
            return;
        }
        self.synced = from;
        let new = rows::rows(&self.items, &self.open, busy, live);
        if let Some((gone, come)) = rows::change(&self.rows, &new) {
            if gone.len() == come {
                self.place.changed(gone);
            } else {
                self.place.splice(gone, come);
            }
            cx.notify();
        }
        self.rows = new;
    }

    /// The rows with a card can have another height now.
    fn cards_changed(&mut self, cx: &mut Context<Self>) {
        for (i, row) in self.rows.iter().enumerate() {
            let has_card = row.kind == Kind::Item
                && self.items.get(row.first).is_some_and(|e| {
                    matches!(
                        e.item,
                        ThreadItem::View { .. }
                            | ThreadItem::Card { .. }
                            | ThreadItem::Brief { .. }
                            | ThreadItem::Permission { .. }
                    )
                });
            if has_card {
                self.place.changed(i..i + 1);
            }
        }
        cx.notify();
    }

    fn row_changed(&mut self, seq: i64, cx: &mut Context<Self>) {
        if let Some(i) = self
            .rows
            .iter()
            .position(|r| (r.first..=r.last).contains(&seq) && r.kind != Kind::Live)
        {
            self.place.changed(i..i + 1);
            if matches!(self.rows[i].kind, Kind::Work { open: true, .. })
                && let Some(step) = self
                    .rows
                    .iter()
                    .position(|r| r.kind == Kind::Step && r.first == seq)
            {
                self.place.changed(step..step + 1);
            }
        }
        cx.notify();
    }

    // ---- The texts, the images and the outputs of the rows ----------------------------

    /// The Markdown of the message `seq`. The first draw makes it.
    fn text(&mut self, seq: i64, text: &str, cx: &mut Context<Self>) -> Entity<TextViewState> {
        if let Some(state) = self.texts.get(&seq) {
            return state.clone();
        }
        let state = cx.new(|cx| TextViewState::markdown(text, cx));
        self.keep_text(seq, state.clone(), cx);
        state
    }

    fn keep_text(&mut self, seq: i64, state: Entity<TextViewState>, cx: &mut Context<Self>) {
        // A long text parses in the background: its row gets its height after that.
        if state.read(cx).is_parsing() {
            cx.observe(&state, move |this, _, cx| this.row_changed(seq, cx))
                .detach();
        }
        self.texts.insert(seq, state);
    }

    fn image(&mut self, id: &str, cx: &mut Context<Self>) -> Option<Arc<Image>> {
        if let Some(image) = self.images.get(id) {
            return image.clone();
        }
        self.images.insert(id.to_string(), None);
        let call = self
            .core
            .read(cx)
            .link
            .call::<agentsi_proto::threads_api::ThreadsImage>(
                &agentsi_proto::threads_api::ThreadsImageParams {
                    thread: self.thread.clone(),
                    id: id.to_string(),
                },
            );
        let id = id.to_string();
        cx.spawn(async move |this, cx| {
            let Ok(r) = call.await else { return };
            let image = cx
                .background_spawn(async move {
                    // A GIF moves, and a window at rest draws nothing: it shows as its name.
                    let format = match r.mime.as_str() {
                        "image/png" => ImageFormat::Png,
                        "image/jpeg" => ImageFormat::Jpeg,
                        "image/webp" => ImageFormat::Webp,
                        _ => return None,
                    };
                    let bytes = agentsi_proto::base64::decode(&r.data)?;
                    Some(Arc::new(Image::from_bytes(format, bytes)))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.images.insert(id, image);
                let n = this.place.len();
                this.place.changed(0..n);
                cx.notify();
            });
        })
        .detach();
        None
    }

    /// Opens a step, or closes it. The first time it asks for the output.
    fn toggle_step(&mut self, seq: i64, cx: &mut Context<Self>) {
        if self.outputs.remove(&seq).is_none() {
            self.outputs.insert(seq, Output::default());
            self.read_output(seq, cx);
        }
        self.row_changed(seq, cx);
    }

    fn read_output(&mut self, seq: i64, cx: &mut Context<Self>) {
        let call = self
            .core
            .read(cx)
            .link
            .call::<ThreadsItem>(&ThreadsItemParams {
                thread: self.thread.clone(),
                seq,
            });
        cx.spawn(async move |this, cx| {
            let result = call.await.map(|r| r.output).map_err(|e| e.to_string());
            let _ = this.update(cx, |this, cx| {
                if let Some(output) = this.outputs.get_mut(&seq) {
                    output.settle(result);
                    this.row_changed(seq, cx);
                }
            });
        })
        .detach();
    }

    fn toggle_block(&mut self, first: i64, cx: &mut Context<Self>) {
        if !self.open.remove(&first) {
            self.open.insert(first);
        }
        self.opened += 1;
        self.sync(cx);
        cx.notify();
    }

    // ---- The changes of the work copy -------------------------------------------------

    /// Counts the changed files, for the line over the composer. It reads git, so it runs only at
    /// the end of a run and when the conversation opens.
    fn count_changes(&mut self, cx: &mut Context<Self>) {
        let works = self.row(cx).is_some_and(|t| t.work.is_some());
        if !works || self.busy(cx) {
            if !works && self.changed.take().is_some() {
                cx.notify();
            }
            return;
        }
        let call = self
            .core
            .read(cx)
            .link
            .call::<ThreadsChanges>(&ThreadIdParams {
                thread: self.thread.clone(),
            });
        cx.spawn(async move |this, cx| {
            let result = call.await.map_err(|e| e.to_string());
            let _ = this.update(cx, |this, cx| {
                this.changed = result.as_ref().ok().map(|r| r.files.len());
                this.parts.take_changes(&this.thread, result);
                this.cards_changed(cx);
            });
        })
        .detach();
    }

    // ---- The voice --------------------------------------------------------------------

    /// Plays the message `seq`, or stops it. The message of an `@all` plays the whole meeting.
    fn play(&mut self, seq: i64, cx: &mut Context<Self>) {
        let voice = voice::shared(&self.core, cx);
        if voice.read(cx).speaks(&self.thread, seq).is_some() {
            voice.update(cx, |v, cx| v.stop(cx));
            return;
        }
        let parts = self.spoken(seq);
        voice.update(cx, |v, cx| v.play(parts, cx));
    }

    /// Whether the owner message `seq` started a meeting that has something to play.
    fn meets(&self, seq: i64, turn: Option<i64>) -> bool {
        let turn = turn.unwrap_or(seq);
        self.items
            .between(seq, i64::MAX)
            .take_while(|e| e.turn.is_none_or(|t| t <= turn))
            .any(|e| {
                e.turn == Some(turn)
                    && matches!(e.item, ThreadItem::Answer { .. } | ThreadItem::Card { .. })
            })
    }

    /// What the message `seq` says. The answers of a meeting come in their order, then the card
    /// with the voice of the agent `pm`.
    fn spoken(&self, seq: i64) -> Vec<voice::Part> {
        let part = |e: &ThreadEntry| {
            let (agent, text) = match &e.item {
                ThreadItem::Card { text, .. } => ("pm".to_string(), text),
                ThreadItem::Reply { text, .. }
                | ThreadItem::Answer { text, .. }
                | ThreadItem::Text { text } => (
                    e.by.as_ref().map_or_else(String::new, |b| b.agent.clone()),
                    text,
                ),
                _ => return None,
            };
            Some(voice::Part {
                thread: self.thread.clone(),
                seq: e.seq,
                agent,
                text: text.clone(),
            })
        };
        let Some(entry) = self.items.get(seq) else {
            return Vec::new();
        };
        if matches!(
            entry.item,
            ThreadItem::Owner { .. } | ThreadItem::Meeting { .. }
        ) {
            let turn = entry.turn.unwrap_or(seq);
            return self
                .items
                .iter()
                .filter(|e| {
                    e.turn == Some(turn)
                        && matches!(e.item, ThreadItem::Answer { .. } | ThreadItem::Card { .. })
                })
                .filter_map(part)
                .collect();
        }
        part(entry).into_iter().collect()
    }

    /// Puts the mark on the sentence that sounds.
    fn mark(&mut self, voice: &Entity<Voice>, cx: &mut Context<Self>) {
        let now = voice.read(cx).now().and_then(|n| {
            let part = n.part().filter(|p| p.thread == self.thread)?;
            Some((part.seq, n.sentence.clone()))
        });
        if self.marked != now {
            if let Some((seq, _)) = &self.marked
                && now.as_ref().map(|(s, _)| s) != Some(seq)
                && let Some(text) = self.texts.get(seq)
            {
                text.update(cx, |t, cx| t.clear_range_highlights(cx));
            }
            if let Some((seq, sentence)) = &now
                && let Some(text) = self.texts.get(seq)
            {
                text.update(cx, |t, cx| kit::mark_sentence(t, sentence, cx));
            }
            self.marked = now;
        }
        cx.notify();
    }

    // ---- What the owner says from a card ----------------------------------------------

    /// Sends `text` as a message of the owner.
    fn say(&mut self, text: String, cx: &mut Context<Self>) {
        self.reply(None, text, cx);
    }

    /// Sends `text` as the answer to the item `seq`.
    fn reply(&mut self, seq: Option<i64>, text: String, cx: &mut Context<Self>) {
        let message = Message {
            text,
            attachments: Vec::new(),
        };
        self.composer.update(cx, |c, cx| c.say(message, seq, cx));
    }

    /// Adds `text` to the composer, for the owner to change.
    fn write(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.composer.update(cx, |c, cx| {
            c.add(
                Message {
                    text,
                    attachments: Vec::new(),
                },
                window,
                cx,
            );
            c.focus(window, cx);
        });
    }

    /// Sends the last message of the owner again, after a failure.
    fn again(&mut self, cx: &mut Context<Self>) {
        let last = self.items.iter().rev().find_map(|e| match &e.item {
            ThreadItem::Owner { text, attachments } => Some(Message {
                text: text.clone(),
                attachments: attachments.clone(),
            }),
            _ => None,
        });
        if let Some(message) = last {
            self.composer.update(cx, |c, cx| c.say(message, None, cx));
        }
    }

    /// "Try again" when the agent could not start: what the owner wrote, what waits, or the last
    /// message when it has no answer.
    fn go_on(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let composer = self.composer.clone();
        if !composer.read(cx).message(cx).is_empty() {
            composer.update(cx, |c, cx| c.send(window, cx));
        } else if composer.read(cx).waits() {
            composer.update(cx, |c, cx| c.run(None, cx));
        } else if self.unanswered() {
            self.again(cx);
        } else {
            composer.update(cx, |c, cx| c.read_providers(true, cx));
        }
    }

    /// The last thing in the conversation is a message of the owner.
    fn unanswered(&self) -> bool {
        self.items
            .iter()
            .rev()
            .find(|e| !matches!(e.item, ThreadItem::End { .. } | ThreadItem::Note { .. }))
            .is_some_and(|e| matches!(e.item, ThreadItem::Owner { .. }))
    }

    /// An owner message after the item `seq`: what the item asked has its answer.
    fn answered(&self, seq: i64) -> bool {
        self.items
            .iter()
            .rev()
            .take_while(|e| e.seq > seq)
            .any(|e| matches!(e.item, ThreadItem::Owner { .. }))
    }

    fn press<F>(&self, cx: &Context<Self>, f: F) -> impl Fn(&mut Window, &mut App) + use<F>
    where
        F: Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    {
        let me = cx.weak_entity();
        move |window, cx| {
            let _ = me.update(cx, |this, cx| f(this, window, cx));
        }
    }

    // ---- Drawing ----------------------------------------------------------------------

    fn body(&mut self, cx: &mut Context<Self>) -> AnyElement {
        if self.read.value().is_none() {
            let retry = self.press(cx, |this, window, cx| this.reload(window, cx));
            return detail::not_loaded(&self.read, "the chat", retry).into_any_element();
        }
        if self.rows.is_empty() {
            let name = self
                .row(cx)
                .map_or("the agent", |t| &t.agent.name)
                .to_string();
            let ask = "What waits for me?";
            return kit::Notice::empty(
                "empty",
                format!("Nothing is here yet. Ask {name} about the project, or give it work."),
                kit::Button::secondary("suggest", ask)
                    .on_press(self.press(cx, move |this, _, cx| this.say(ask.into(), cx))),
            )
            .into_any_element();
        }
        let me = cx.weak_entity();
        Transcript::new("chat", "Messages", &self.place, move |i, window, cx| {
            me.update(cx, |this, cx| this.draw(i, window, cx))
                .unwrap_or_else(|_| div().into_any_element())
        })
        .into_any_element()
    }

    /// The line over the messages: old data, and older messages that did not load.
    fn over(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let retry = self.press(cx, |this, window, cx| this.reload(window, cx));
        let stale =
            detail::stale(&self.read, &self.core, cx, retry).map(IntoElement::into_any_element);
        let more = self.more_failed.clone().map(|why| {
            kit::Notice::error(
                "older",
                "The older messages did not load",
                why,
                self.press(cx, |this, _, cx| {
                    this.more_failed = None;
                    this.load_more(cx);
                }),
            )
            .inline()
            .into_any_element()
        });
        let loading = self.loading_more.then(|| {
            kit::Notice::loading("loading-older", "Loading older messages")
                .inline()
                .into_any_element()
        });
        stale.into_iter().chain(more).chain(loading).collect()
    }

    fn voice_line(&self, cx: &mut Context<Self>) -> Option<Div> {
        let voice = voice::shared(&self.core, cx);
        let press = |f: fn(&mut Voice, &mut Context<Voice>)| {
            let voice = voice.clone();
            move |_: &mut Window, cx: &mut App| voice.update(cx, f)
        };
        let close = || {
            kit::Button::icon("close-voice", kit::Icon::Close, "Close")
                .small()
                .on_press(press(Voice::close_line))
        };
        let v = voice.read(cx);
        let said = match v.say() {
            Some(Say::NoVoice) => Some(
                layout::split()
                    .child(layout::rest().child(layout::said(
                        kit::Work::NeedsYou,
                        "The voice of this computer is not here yet. It is a download of about 350 MB, and it stays on this computer.",
                    )))
                    .child(
                        kit::Button::secondary("download-voice", "Download")
                            .small()
                            .on_press(press(Voice::download)),
                    )
                    .child(close()),
            ),
            Some(Say::Downloading) => Some(
                layout::split()
                    .child(layout::rest().child(layout::said(
                        kit::Work::Running,
                        "The voice downloads. It speaks when it is here.",
                    )))
                    .child(close()),
            ),
            Some(Say::Failed(why)) => Some(
                layout::split()
                    .child(
                        layout::rest()
                            .child(layout::said(kit::Work::Failed, format!("No voice: {why}"))),
                    )
                    .child(close()),
            ),
            Some(Say::Note(note)) => Some(
                layout::split()
                    .child(layout::rest().child(layout::said(kit::Work::NeedsYou, note.clone())))
                    .child(close()),
            ),
            None => None,
        };
        let now = v.now().map(|now| {
            let speed = v.speed();
            let shown = |s: f32| format!("{s}x");
            let speeds = voice::SPEEDS.into_iter().fold(
                kit::Menu::new("speed", format!("Speed: {}", shown(speed))),
                |menu, s| {
                    let voice = voice.clone();
                    let item = kit::MenuItem::new(shown(s), move |_, cx| {
                        voice.update(cx, |v, cx| v.set_speed(s, cx))
                    });
                    menu.item(if (s - speed).abs() < 0.01 {
                        item.icon(kit::Icon::Check)
                    } else {
                        item
                    })
                },
            );
            let words = if now.starting {
                "The voice starts".to_string()
            } else {
                now.sentence.to_string()
            };
            layout::split()
                .child(layout::rest().child(kit::Status::word(kit::Work::Running).text(words)))
                .child(
                    kit::Button::icon("skip-sentence", kit::Icon::Skip, "Next sentence")
                        .small()
                        .on_press(press(|v, cx| {
                            v.skip(agentsi_proto::speech_api::SkipBy::Sentence, cx)
                        })),
                )
                .children(now.has_next_part().then(|| {
                    kit::Button::icon("skip-part", kit::Icon::SkipPart, "Next agent")
                        .small()
                        .on_press(press(|v, cx| {
                            v.skip(agentsi_proto::speech_api::SkipBy::Part, cx)
                        }))
                }))
                .child(speeds)
                .child(
                    kit::Button::secondary("stop-voice", "Stop")
                        .small()
                        .keys("Esc")
                        .with_icon(kit::Icon::Stop)
                        .on_press(press(Voice::stop)),
                )
        });
        if said.is_none() && now.is_none() {
            return None;
        }
        Some(layout::column(Gap::Small).children(said).children(now))
    }

    /// What the agent changed, with the way to look at it.
    fn changes_line(&self, cx: &Context<Self>) -> Option<Div> {
        let n = self.changed.filter(|n| *n > 0)?;
        let spec = ScreenSpec::changes(&self.product, &self.thread);
        let text = format!(
            "{} changed in the work copy of this chat",
            rows::count(n, "file")
        );
        let _ = cx;
        Some(
            layout::split()
                .child(layout::rest().child(kit::Text::ui(text).quiet().one_line()))
                .child(
                    kit::Button::secondary("open-changes", "Look and apply")
                        .small()
                        .on_press(move |_, cx| Nav::open(cx, spec.clone())),
                ),
        )
    }

    /// Why the agent cannot go on, when the state of the conversation says it.
    fn state_line(&self, cx: &Context<Self>) -> Option<Div> {
        let row = self.row(cx)?;
        let (work, text) = match row.state {
            ThreadState::Auth => (
                kit::Work::NeedsYou,
                row.message
                    .clone()
                    .unwrap_or_else(|| format!("{} needs a login.", row.agent.provider.name)),
            ),
            ThreadState::Waiting => (
                kit::Work::Running,
                "Other chats work now. This one starts when one of them ends.".into(),
            ),
            // A failure during a run is an item. One before it has only these words.
            ThreadState::Failed
                if !self
                    .items
                    .iter()
                    .rev()
                    .take(2)
                    .any(|e| matches!(e.item, ThreadItem::Error { .. })) =>
            {
                (
                    kit::Work::Failed,
                    row.message
                        .clone()
                        .unwrap_or_else(|| format!("{} did not start.", row.agent.name)),
                )
            }
            ThreadState::Stopping => (kit::Work::Running, "Stopping".into()),
            _ => return None,
        };
        let line = layout::split().child(layout::rest().child(layout::said(work, text)));
        Some(
            if matches!(row.state, ThreadState::Auth | ThreadState::Failed) {
                line.child(
                    kit::Button::secondary("auth-again", "Try again")
                        .small()
                        .on_press(self.press(cx, |this, window, cx| this.go_on(window, cx))),
                )
            } else {
                line
            },
        )
    }
}

impl Render for ChatScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The state of the conversation can come after its last item.
        self.sync(cx);
        let body = self.body(cx);
        let over = self.over(cx);
        let ready = self.read.value().is_some();
        let state = self.state_line(cx);
        let changes = self.changes_line(cx);
        let voice = self.voice_line(cx);
        let lines = [voice, state, changes].into_iter().flatten().collect();
        let voice_on = self.core.clone();
        detail::frame()
            // Esc stops the voice from each place of the chat. The composer has its own Esc.
            .on_key_down(move |e, _, cx| {
                if e.keystroke.key != "escape" || e.keystroke.modifiers.modified() {
                    return;
                }
                let voice = voice::shared(&voice_on, cx);
                if voice.read(cx).now().is_some() {
                    voice.update(cx, |v, cx| v.stop(cx));
                    cx.stop_propagation();
                }
            })
            .children((!over.is_empty()).then(|| layout::panel(Gap::Small).children(over)))
            .child(layout::rest().child(body))
            .children(ready.then(|| {
                layout::foot()
                    .children(layout::notices("notices", lines, window))
                    .child(self.composer.clone())
            }))
    }
}

/// A message in one line: its text, or what goes with it.
fn one_line(m: &Message) -> String {
    let text = m.text.split_whitespace().collect::<Vec<_>>().join(" ");
    if !text.is_empty() {
        return text;
    }
    let names: Vec<String> = m.attachments.iter().map(|a| attached(a).1).collect();
    names.join(", ")
}

/// The icon and the name of what goes with a message.
fn attached(a: &Attachment) -> (kit::Icon, String) {
    match a {
        Attachment::File { path } => (kit::Icon::File, path.clone()),
        Attachment::Ticket { id } => (kit::Icon::Ticket, id.clone()),
        Attachment::Skill { name } => (kit::Icon::Book, format!("/{name}")),
        Attachment::Image { name, .. } => (kit::Icon::Image, name.clone()),
    }
}
