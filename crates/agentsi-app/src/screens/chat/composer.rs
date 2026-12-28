//! Where the owner writes: the text with its list, what goes with it, the queue, the draft, the
//! mode and the model.

use std::path::{Path, PathBuf};
use std::time::Duration;

use agentsi_proto::agents_api::{AgentsProviders, AgentsProvidersParams, ProviderView};
use agentsi_proto::base64;
use agentsi_proto::permission_api::{Mode, ThreadsMode, ThreadsModeParams};
use agentsi_proto::threads_api::{
    Attachment, IMAGE_BYTES_MAX, Message, QueuedMessage, ThreadIdParams, ThreadView,
    ThreadsConfigure, ThreadsConfigureParams, ThreadsDraft, ThreadsDraftParams, ThreadsImageAdd,
    ThreadsImageAddParams, ThreadsQueueClear, ThreadsQueueEdit, ThreadsQueueEditParams,
    ThreadsQueueIdParams, ThreadsQueueRemove, ThreadsQueueRun, ThreadsQueueRunParams, ThreadsSend,
    ThreadsSendParams, ThreadsStop, ThreadsSuggest, ThreadsSuggestParams,
};
use agentsi_proto::work_api::{Folder, WorkCheck, WorkCheckParams};
use agentsi_ui::kit::{self, Composing, Gap, Suggestions, layout};
use gpui_kit::component::input::InputEvent;
use gpui_kit::*;

use super::model::{self, Field, Pick as Option_};
use super::suggest::{self, Pick, Word};
use crate::model::CoreState;
use crate::voice;

/// How long after the last key the draft goes to the core.
const DRAFT_AFTER: Duration = Duration::from_millis(600);
/// The endings of the images that a message can have.
const IMAGES: [&str; 5] = ["png", "jpg", "jpeg", "gif", "webp"];

/// What the conversation does after the composer.
pub enum Said {
    /// The owner sent a message, so the end of the conversation comes into view.
    Sent,
    /// The answer to this item did not go.
    Refused(i64),
}

/// The list at the word under the cursor.
struct List {
    word: Word,
    picks: Vec<Pick>,
    at: usize,
}

/// A message of the queue that the owner changes.
struct Editing {
    id: i64,
    text: kit::Area,
    before: Message,
    /// The core sent the message before the owner saved the change.
    gone: bool,
}

pub struct Composer {
    product: String,
    thread: String,
    core: Entity<CoreState>,
    text: kit::Area,
    attachments: Vec<Attachment>,
    /// The images that the core stores now.
    adding: usize,
    sending: bool,
    failed: Option<SharedString>,
    queue: Vec<QueuedMessage>,
    editing: Option<Editing>,
    list: Option<List>,
    /// Where the word starts whose list the owner closed.
    closed: Option<usize>,
    /// Grows at each question to the core for a list, so a late answer does nothing.
    asked: u64,
    /// The draft of the core came, so a key can change it.
    drafted: bool,
    draft: Option<Task<()>>,
    /// The draft that the core has.
    saved: Message,
    providers: Vec<ProviderView>,
    /// What a work copy of the project would not have.
    folder: Option<Folder>,
    /// The mode that goes to the core.
    choosing: Option<Mode>,
    /// The model and the effort that go to the core, and the pair after them.
    configuring: Option<(Option<String>, Option<String>)>,
    next: Option<(Option<String>, Option<String>)>,
    _subs: [Subscription; 3],
}

impl EventEmitter<Said> for Composer {}

impl Composer {
    pub fn new(
        product: String,
        thread: String,
        core: Entity<CoreState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Composer {
        let text = kit::message_area("Ask, or use @ and /", window, cx);
        let typed = cx.subscribe_in(&text, window, |this, _, e: &InputEvent, _, cx| match e {
            InputEvent::Change => this.typed(cx),
            InputEvent::Blur => this.close_list(cx),
            _ => {}
        });
        // A quit in the pause after a key keeps the draft.
        let quit = cx.on_app_quit(|this, cx| {
            this.save_draft(cx);
            async {}
        });
        let voice = voice::shared(&core, cx);
        let voice = cx.observe(&voice, |_, _, cx| cx.notify());
        let mut me = Composer {
            product,
            thread,
            core,
            text,
            attachments: Vec::new(),
            adding: 0,
            sending: false,
            failed: None,
            queue: Vec::new(),
            editing: None,
            list: None,
            closed: None,
            asked: 0,
            drafted: false,
            draft: None,
            saved: Message::default(),
            providers: Vec::new(),
            folder: None,
            choosing: None,
            configuring: None,
            next: None,
            _subs: [typed, quit, voice],
        };
        me.read_providers(false, cx);
        me
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.text.focus_handle(cx), cx);
    }

    pub fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.text.focus_handle(cx)
    }

    fn row<'a>(&self, cx: &'a App) -> Option<&'a ThreadView> {
        self.core.read(cx).chats.get(&self.thread)
    }

    /// The conversation came from the core: its queue, and its draft the first time.
    pub fn loaded(
        &mut self,
        queue: Vec<QueuedMessage>,
        draft: Message,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.take_queue(queue, cx);
        if !self.drafted {
            self.saved = draft.clone();
            if self.message(cx).is_empty() && !draft.is_empty() {
                self.put(draft, window, cx);
            }
        }
        self.drafted = true;
        self.check_folder(cx);
    }

    /// Puts `message` in the composer, for the owner to change and send.
    pub fn put(&mut self, message: Message, window: &mut Window, cx: &mut Context<Self>) {
        self.text.update(cx, |t, cx| {
            t.set_value("", window, cx);
            // It puts the cursor at the end, and takes no focus.
            t.insert(message.text, window, cx);
        });
        self.attachments = message.attachments;
        self.close_list(cx);
        self.typed(cx);
    }

    /// Adds `message` after what the owner wrote.
    pub fn add(&mut self, message: Message, window: &mut Window, cx: &mut Context<Self>) {
        let mut all = self.message(cx);
        if !all.text.trim().is_empty() {
            all.text = format!("{}\n\n", all.text.trim_end());
        }
        all.text += &message.text;
        all.attachments.extend(message.attachments);
        self.put(all, window, cx);
    }

    /// Messages wait in the queue.
    pub(super) fn waits(&self) -> bool {
        !self.queue.is_empty()
    }

    pub(super) fn message(&self, cx: &App) -> Message {
        Message {
            text: self.text.read(cx).value().to_string(),
            attachments: self.attachments.clone(),
        }
    }

    // ---- The draft --------------------------------------------------------------------

    fn typed(&mut self, cx: &mut Context<Self>) {
        if self.failed.take().is_some() {
            cx.notify();
        }
        self.look_for_a_list(cx);
        self.changed(cx);
    }

    /// The message changed: the draft follows after a pause.
    fn changed(&mut self, cx: &mut Context<Self>) {
        if !self.drafted {
            return;
        }
        self.draft = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DRAFT_AFTER).await;
            let _ = this.update(cx, |this, cx| this.save_draft(cx));
        }));
    }

    /// Sends the draft now, when it waits: the owner leaves the conversation, or the app closes.
    pub fn save_draft(&mut self, cx: &mut Context<Self>) {
        let message = self.message(cx);
        if self.draft.take().is_none() || self.sending || message == self.saved {
            return;
        }
        self.saved = message.clone();
        let call = self
            .core
            .read(cx)
            .link
            .call::<ThreadsDraft>(&ThreadsDraftParams {
                thread: self.thread.clone(),
                message,
            });
        cx.background_spawn(async move {
            let _ = call.await;
        })
        .detach();
    }

    // ---- The list of @ and / ----------------------------------------------------------

    fn look_for_a_list(&mut self, cx: &mut Context<Self>) {
        let (text, cursor) = {
            let t = self.text.read(cx);
            (t.value(), t.cursor())
        };
        let Some(word) = suggest::word(&text, cursor) else {
            self.closed = None;
            self.close_list(cx);
            return;
        };
        if self.closed == Some(word.range.start) {
            return;
        }
        self.closed = None;
        self.asked += 1;
        let asked = self.asked;
        let link = self.core.read(cx).link.clone();
        let calls: Vec<_> = suggest::kinds(word.mark)
            .iter()
            .map(|(kind, limit)| {
                link.call::<ThreadsSuggest>(&ThreadsSuggestParams {
                    product: self.product.clone(),
                    kind: *kind,
                    query: word.query.clone(),
                    limit: Some(*limit),
                })
            })
            .collect();
        cx.spawn(async move |this, cx| {
            let mut picks: Vec<Pick> = suggest::all(&word).into_iter().collect();
            for answer in futures::future::join_all(calls).await.into_iter().flatten() {
                picks.extend(answer.items.into_iter().map(Pick::One));
            }
            let _ = this.update(cx, |this, cx| {
                if this.asked != asked {
                    return;
                }
                this.list = (!picks.is_empty()).then_some(List { word, picks, at: 0 });
                cx.notify();
            });
        })
        .detach();
    }

    fn close_list(&mut self, cx: &mut Context<Self>) {
        self.asked += 1;
        if self.list.take().is_some() {
            cx.notify();
        }
    }

    fn pick(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(list) = self.list.take() else { return };
        self.asked += 1;
        let Some(pick) = list.picks.get(i) else {
            return;
        };
        let (word, attachment) = pick.take();
        self.text.update(cx, |t, cx| {
            let text = t.value();
            let units = |end: usize| text.get(..end).unwrap_or(&text).encode_utf16().count();
            let range = units(list.word.range.start)..units(list.word.range.end);
            t.replace_text_in_range(Some(range), &word, window, cx);
        });
        if let Some(a) = attachment {
            self.attach(a, cx);
        }
        self.changed(cx);
        self.focus(window, cx);
        cx.notify();
    }

    // ---- What goes with the message ---------------------------------------------------

    fn attach(&mut self, a: Attachment, cx: &mut Context<Self>) {
        if !self.attachments.contains(&a) {
            self.attachments.push(a);
            self.changed(cx);
            cx.notify();
        }
    }

    fn choose_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Add to the message".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = paths.await;
            let _ = this.update_in(cx, |this, _, cx| match result {
                Ok(Ok(Some(paths))) => this.add_paths(paths, cx),
                Ok(Err(e)) => this.fail(format!("The files did not open: {e}"), cx),
                _ => {}
            });
        })
        .detach();
    }

    fn fail(&mut self, why: String, cx: &mut Context<Self>) {
        self.failed = Some(why.into());
        cx.notify();
    }

    /// Adds files by their paths: an image goes to the core, and another file must be in the
    /// project, because the agent reads it there.
    pub fn add_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let folder = self
            .core
            .read(cx)
            .product(&self.product)
            .and_then(|p| p.path.as_deref())
            .map(|p| PathBuf::from(crate::format::expand_home(p)));
        for path in paths {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if is_image(&path) {
                let read = cx.background_spawn(async move { read_image(&path) });
                self.add_image(name, read, cx);
                continue;
            }
            match folder.as_deref().and_then(|f| path.strip_prefix(f).ok()) {
                Some(inside) => {
                    let path = inside.to_string_lossy().into_owned();
                    self.attach(Attachment::File { path }, cx);
                }
                None => self.fail(
                    format!(
                        "{name} is not in the folder of the project, so the agent cannot read it"
                    ),
                    cx,
                ),
            }
        }
    }

    fn add_image(
        &mut self,
        name: String,
        bytes: Task<Result<Vec<u8>, String>>,
        cx: &mut Context<Self>,
    ) {
        self.adding += 1;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let bytes = match bytes.await {
                Ok(bytes) if bytes.len() > IMAGE_BYTES_MAX => {
                    Err(format!("{name} is larger than 5 MB"))
                }
                other => other,
            };
            let data = match bytes {
                Ok(bytes) => {
                    let encoded = cx.background_spawn(async move { base64::encode(&bytes) });
                    Ok(encoded.await)
                }
                Err(e) => Err(e),
            };
            let call = this.update(cx, |this, cx| {
                data.map(|data| {
                    let params = ThreadsImageAddParams {
                        thread: this.thread.clone(),
                        name: name.clone(),
                        data,
                    };
                    this.core.read(cx).link.call::<ThreadsImageAdd>(&params)
                })
            });
            let result = match call {
                Ok(Ok(call)) => call.await.map_err(|e| e.to_string()),
                Ok(Err(e)) => Err(e),
                Err(_) => return,
            };
            let _ = this.update(cx, |this, cx| {
                this.adding -= 1;
                match result {
                    Ok(r) => this.attach(r.attachment, cx),
                    Err(e) => this.fail(e, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Takes the images and the files of the clipboard. A paste of text goes on.
    fn pasted(&mut self, item: &ClipboardItem, cx: &mut Context<Self>) -> bool {
        let mut took = false;
        for entry in item.entries() {
            match entry {
                ClipboardEntry::Image(image) => {
                    took = true;
                    let name = format!("Pasted image.{}", ending(image.format));
                    self.add_image(name, Task::ready(Ok(image.bytes.clone())), cx);
                }
                ClipboardEntry::ExternalPaths(paths) => {
                    took = true;
                    self.add_paths(paths.paths().to_vec(), cx);
                }
                ClipboardEntry::String(_) => {}
            }
        }
        took
    }

    // ---- Send, stop and the queue -----------------------------------------------------

    pub fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let message = self.message(cx);
        if self.sending || self.adding > 0 || message.is_empty() {
            return;
        }
        self.sending = true;
        self.failed = None;
        self.draft = None;
        self.close_list(cx);
        let sent = message.clone();
        let call = self
            .core
            .read(cx)
            .link
            .call::<ThreadsSend>(&ThreadsSendParams {
                thread: self.thread.clone(),
                message,
            });
        cx.spawn_in(window, async move |this, cx| {
            let result = call.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.sending = false;
                match result {
                    Ok(r) => {
                        // What came into the composer during the call stays.
                        let now = this.message(cx);
                        let text = match now.text.strip_prefix(&sent.text) {
                            Some(rest) => rest.trim_start().to_string(),
                            None => now.text,
                        };
                        this.text.update(cx, |t, cx| {
                            t.set_value("", window, cx);
                            t.insert(text, window, cx);
                        });
                        this.attachments.retain(|a| !sent.attachments.contains(a));
                        this.saved = Message::default();
                        this.changed(cx);
                        // The agent of the other conversation cannot run: the message is its draft.
                        if let Some(why) = r.opened.into_iter().find_map(|o| o.error) {
                            this.failed = Some(why.into());
                        }
                        cx.emit(Said::Sent);
                    }
                    Err(e) => {
                        this.failed = Some(format!("Not sent: {e}").into());
                        this.changed(cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Sends `message` at once, and leaves the text of the composer alone. It answers the item
    /// `seq`, when there is one.
    pub fn say(&mut self, message: Message, seq: Option<i64>, cx: &mut Context<Self>) {
        let call = self
            .core
            .read(cx)
            .link
            .call::<ThreadsSend>(&ThreadsSendParams {
                thread: self.thread.clone(),
                message,
            });
        // `threads.send` empties the draft, so what the owner types now goes there again.
        cx.spawn(async move |this, cx| {
            let result = call.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(_) => {
                        cx.emit(Said::Sent);
                        this.saved = Message::default();
                        this.changed(cx);
                    }
                    Err(e) => {
                        this.failed = Some(format!("Not sent: {e}").into());
                        if let Some(seq) = seq {
                            cx.emit(Said::Refused(seq));
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn stop(&mut self, cx: &mut Context<Self>) {
        let call = self
            .core
            .read(cx)
            .link
            .call::<ThreadsStop>(&ThreadIdParams {
                thread: self.thread.clone(),
            });
        self.after(call, cx, |_, _, _| {});
    }

    /// Esc: the voice stops first, then the agent.
    fn escape(&mut self, cx: &mut Context<Self>) {
        let voice = voice::shared(&self.core, cx);
        if voice.read(cx).now().is_some() {
            voice.update(cx, |v, cx| v.stop(cx));
        } else if self.row(cx).is_some_and(|t| t.state.is_busy()) {
            self.stop(cx);
        }
    }

    pub fn take_queue(&mut self, queue: Vec<QueuedMessage>, cx: &mut Context<Self>) {
        if self.queue == queue {
            return;
        }
        // What the owner changed stays, also when the core sent the message in the meantime.
        if let Some(e) = &mut self.editing
            && !queue.iter().any(|q| q.id == e.id)
        {
            e.gone = true;
            if e.text.read(cx).value() == e.before.text {
                self.editing = None;
            }
        }
        self.queue = queue;
        cx.notify();
    }

    pub(super) fn edit(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(q) = self.queue.iter().find(|q| q.id == id).cloned() else {
            return;
        };
        let text = kit::area("The message that waits", window, cx);
        text.update(cx, |t, cx| t.set_value(q.message.text.clone(), window, cx));
        window.focus(&text.focus_handle(cx), cx);
        self.editing = Some(Editing {
            id,
            text,
            before: q.message,
            gone: false,
        });
        cx.notify();
    }

    pub(super) fn save_edit(&mut self, cx: &mut Context<Self>) {
        let Some(e) = &self.editing else { return };
        let message = Message {
            text: e.text.read(cx).value().to_string(),
            attachments: e.before.attachments.clone(),
        };
        if e.gone {
            self.editing = None;
            if !message.is_empty() {
                self.say(message, None, cx);
            }
            cx.notify();
            return;
        }
        let link = self.core.read(cx).link.clone();
        if message.is_empty() {
            let id = e.id;
            self.editing = None;
            return self.remove(id, cx);
        }
        let call = link.call::<ThreadsQueueEdit>(&ThreadsQueueEditParams {
            thread: self.thread.clone(),
            id: e.id,
            message,
        });
        self.after(call, cx, |this, r, cx| {
            this.editing = None;
            this.take_queue(r.queue, cx);
        });
    }

    pub(super) fn remove(&mut self, id: i64, cx: &mut Context<Self>) {
        self.editing.take_if(|e| e.id == id);
        let call = self
            .core
            .read(cx)
            .link
            .call::<ThreadsQueueRemove>(&ThreadsQueueIdParams {
                thread: self.thread.clone(),
                id,
            });
        self.after(call, cx, |this, r, cx| this.take_queue(r.queue, cx));
    }

    fn clear_queue(&mut self, cx: &mut Context<Self>) {
        self.editing = None;
        let call = self
            .core
            .read(cx)
            .link
            .call::<ThreadsQueueClear>(&ThreadIdParams {
                thread: self.thread.clone(),
            });
        self.after(call, cx, |this, r, cx| this.take_queue(r.queue, cx));
    }

    /// Sends a message of the queue now: the first one, or `id`.
    pub(super) fn run(&mut self, id: Option<i64>, cx: &mut Context<Self>) {
        let call = self
            .core
            .read(cx)
            .link
            .call::<ThreadsQueueRun>(&ThreadsQueueRunParams {
                thread: self.thread.clone(),
                id,
            });
        self.after(call, cx, |_, _, _| {});
    }

    /// Runs `done` with the answer of `call`, or shows why it failed.
    fn after<T: 'static>(
        &mut self,
        call: impl Future<Output = Result<T, crate::link::CallError>> + 'static,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    ) {
        cx.spawn(async move |this, cx| {
            let result = call.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(r) => done(this, r, cx),
                    Err(e) => this.failed = Some(e.to_string().into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ---- The mode, the model and the effort -------------------------------------------

    pub(super) fn read_providers(&mut self, recheck: bool, cx: &mut Context<Self>) {
        let call = self
            .core
            .read(cx)
            .link
            .call::<AgentsProviders>(&AgentsProvidersParams { recheck });
        cx.spawn(async move |this, cx| {
            if let Ok(r) = call.await {
                let _ = this.update(cx, |this, cx| {
                    this.providers = r.providers;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// What a work copy would not have. Only a mode with a work copy asks.
    fn check_folder(&mut self, cx: &mut Context<Self>) {
        if !self.row(cx).is_some_and(|t| t.mode.now.works()) {
            return;
        }
        let call = self.core.read(cx).link.call::<WorkCheck>(&WorkCheckParams {
            product: self.product.clone(),
            stories: false,
        });
        cx.spawn(async move |this, cx| {
            if let Ok(folder) = call.await {
                let _ = this.update(cx, |this, cx| {
                    this.folder = Some(folder);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn choose_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        self.choosing = Some(mode);
        let call = self
            .core
            .read(cx)
            .link
            .call::<ThreadsMode>(&ThreadsModeParams {
                thread: self.thread.clone(),
                mode,
            });
        cx.spawn(async move |this, cx| {
            let result = call.await;
            let _ = this.update(cx, |this, cx| {
                this.choosing = None;
                match result {
                    Ok(r) => {
                        this.folder = r.folder;
                        this.core.update(cx, |s, cx| {
                            s.chats.put(r.thread);
                            cx.notify();
                        });
                    }
                    Err(e) => this.failed = Some(e.to_string().into()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The choices of the palette and of the menu, and the one in effect.
    pub fn options(&self, field: Field, cx: &App) -> (Vec<Option_>, String) {
        let Some(row) = self.row(cx) else {
            return (Vec::new(), String::new());
        };
        let (model, effort) = self.pair(row);
        match field {
            Field::Model => (
                model::models(row, &self.providers),
                model.unwrap_or_default(),
            ),
            Field::Effort => (
                model::efforts(row, model.as_deref(), &self.providers),
                effort.unwrap_or_default(),
            ),
        }
    }

    /// The model and the effort that the owner chose, with the choice that goes to the core.
    fn pair(&self, row: &ThreadView) -> (Option<String>, Option<String>) {
        self.next
            .clone()
            .or_else(|| self.configuring.clone())
            .unwrap_or_else(|| (row.model.clone(), row.effort.clone()))
    }

    /// Chooses a model or an effort. An empty value is the one of the agent. The core takes both
    /// in one call, so a second choice waits for the first one and keeps it.
    pub fn choose(&mut self, field: Field, value: String, cx: &mut Context<Self>) {
        let Some(row) = self.row(cx) else { return };
        let mut pair = self.pair(row);
        let value = (!value.is_empty()).then_some(value);
        match field {
            Field::Model => pair.0 = value,
            Field::Effort => pair.1 = value,
        }
        if self.configuring.is_some() {
            self.next = Some(pair);
        } else {
            self.configure(pair, cx);
        }
        cx.notify();
    }

    fn configure(&mut self, pair: (Option<String>, Option<String>), cx: &mut Context<Self>) {
        let call = self
            .core
            .read(cx)
            .link
            .call::<ThreadsConfigure>(&ThreadsConfigureParams {
                thread: self.thread.clone(),
                model: pair.0.clone(),
                effort: pair.1.clone(),
            });
        self.configuring = Some(pair);
        cx.spawn(async move |this, cx| {
            let result = call.await;
            let _ = this.update(cx, |this, cx| {
                this.configuring = None;
                match result {
                    Ok(r) => this.core.update(cx, |s, cx| {
                        s.chats.put(r.thread);
                        cx.notify();
                    }),
                    Err(e) => this.failed = Some(e.to_string().into()),
                }
                if let Some(next) = this.next.take() {
                    this.configure(next, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    #[cfg(test)]
    pub(super) fn has_list(&self) -> bool {
        self.list.is_some()
    }

    #[cfg(test)]
    pub(super) fn error(&self) -> Option<&str> {
        self.failed.as_deref()
    }

    #[cfg(test)]
    pub(super) fn queued(&self) -> &[QueuedMessage] {
        &self.queue
    }

    #[cfg(test)]
    pub(super) fn folder(&self) -> Option<&Folder> {
        self.folder.as_ref()
    }

    #[cfg(test)]
    pub(super) fn set_edit(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let area = self.editing.as_ref().map(|e| e.text.clone());
        if let Some(area) = area {
            area.update(cx, |t, cx| t.set_value(text.to_string(), window, cx));
        }
    }

    // ---- Drawing ----------------------------------------------------------------------

    fn button(
        &self,
        make: kit::Button,
        cx: &Context<Self>,
        f: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> kit::Button {
        let me = cx.weak_entity();
        make.small().on_press(move |window, cx| {
            let _ = me.update(cx, |this, cx| f(this, window, cx));
        })
    }

    fn menu(&self, field: Field, cx: &Context<Self>) -> Option<kit::Menu> {
        let (options, now) = self.options(field, cx);
        let shown = options.iter().find(|o| o.value == now)?;
        // The mark that it is the choice of the agent is only in the list.
        let name = shown.label.trim_end_matches(" (agent)");
        let menu = match field {
            Field::Model if name == "Default" => kit::Menu::new("model", "Default model"),
            Field::Model => kit::Menu::new("model", name.to_string()),
            Field::Effort => kit::Menu::new("effort", format!("{name} effort")),
        };
        Some(options.iter().fold(menu, |menu, o| {
            let (me, value) = (cx.weak_entity(), o.value.clone());
            let item = kit::MenuItem::new(o.label.clone(), move |_, cx| {
                let _ = me.update(cx, |this, cx| this.choose(field, value.clone(), cx));
            });
            menu.item(if o.value == now {
                item.icon(kit::Icon::Check)
            } else {
                item
            })
        }))
    }

    fn modes(&self, row: &ThreadView, cx: &Context<Self>) -> Option<AnyElement> {
        if row.mode.can.len() < 2 {
            return None;
        }
        let now = self.choosing.unwrap_or(row.mode.now);
        let menu = kit::Menu::new("mode", format!("Mode: {}", mode_name(now)));
        Some(
            row.mode
                .can
                .iter()
                .fold(menu, |menu, mode| {
                    let (me, mode) = (cx.weak_entity(), *mode);
                    let name = format!("{}: {}", mode_name(mode), mode_means(mode));
                    let item = kit::MenuItem::new(name, move |_, cx| {
                        let _ = me.update(cx, |this, cx| this.choose_mode(mode, cx));
                    });
                    menu.item(if mode == now {
                        item.icon(kit::Icon::Check)
                    } else {
                        item
                    })
                })
                .into_any_element(),
        )
    }

    /// What the owner must know before the agent works in a copy.
    fn folder_notes(&self, row: &ThreadView, cx: &Context<Self>) -> Option<Div> {
        let folder = self.folder.as_ref().filter(|_| row.mode.now.works())?;
        let lines = folder
            .problem
            .iter()
            .map(|p| layout::said(kit::Work::Failed, p.clone()).into_any_element())
            // The copy is there already, so the changes of today do not matter to it.
            .chain(
                folder
                    .message
                    .iter()
                    .filter(|_| row.work.is_none())
                    .map(|m| layout::said(kit::Work::NeedsYou, m.clone()).into_any_element()),
            )
            .chain(folder.missing_lockfiles.iter().enumerate().map(|(i, m)| {
                layout::split()
                    .child(
                        layout::rest().child(layout::said(kit::Work::NeedsYou, m.message.clone())),
                    )
                    .child(kit::CopyButton::new(("lockfile", i), m.command.clone()))
                    .into_any_element()
            }))
            .collect::<Vec<_>>();
        if lines.is_empty() {
            return None;
        }
        let close = kit::Button::icon("close-folder", kit::Icon::Close, "Close");
        Some(
            layout::split()
                .child(layout::rest().children(lines))
                .child(self.button(close, cx, |this, _, cx| {
                    this.folder = None;
                    cx.notify();
                })),
        )
    }

    fn queue_view(&self, row: &ThreadView, cx: &Context<Self>) -> Option<Div> {
        let gone = self.editing.as_ref().filter(|e| e.gone).map(|e| {
            layout::column(Gap::Small)
                .child(layout::said(
                    kit::Work::NeedsYou,
                    "The agent got this message before you saved the change.",
                ))
                .child(self.edit_view(e, "Send this one too", cx))
        });
        if self.queue.is_empty() {
            return gone;
        }
        let busy = row.state.is_busy();
        let title = match (busy, self.queue.len()) {
            (true, 1) => "1 message waits".to_string(),
            (true, n) => format!("{n} messages wait"),
            (false, 1) => "1 message waits for you".to_string(),
            (false, n) => format!("{n} messages wait for you"),
        };
        let mut head = layout::line(Gap::Small)
            .child(kit::Text::meta(title).strong())
            .child(layout::spring());
        if !busy {
            let go = kit::Button::secondary("run-queue", "Send them");
            head = head.child(self.button(go, cx, |this, _, cx| this.run(None, cx)));
        }
        if self.queue.len() > 1 {
            let clear = kit::Button::quiet("clear-queue", "Remove all");
            head = head.child(self.button(clear, cx, |this, _, cx| this.clear_queue(cx)));
        }
        let rows = self.queue.iter().map(|q| {
            let id = q.id;
            if let Some(e) = self.editing.as_ref().filter(|e| e.id == id) {
                return self.edit_view(e, "Save", cx);
            }
            let key = |name: &'static str| (name, id as usize);
            let now = kit::Button::quiet(key("send-queued"), "Send now");
            let edit = kit::Button::icon(key("edit-queued"), kit::Icon::Edit, "Edit");
            let remove = kit::Button::icon(key("remove-queued"), kit::Icon::Close, "Remove");
            layout::split()
                .child(layout::rest().child(kit::Text::ui(super::one_line(&q.message)).one_line()))
                .child(self.button(now, cx, move |this, _, cx| this.run(Some(id), cx)))
                .child(self.button(edit, cx, move |this, window, cx| this.edit(id, window, cx)))
                .child(self.button(remove, cx, move |this, _, cx| this.remove(id, cx)))
        });
        Some(
            layout::column(Gap::Tight)
                .child(head)
                .children(rows)
                .children(gone),
        )
    }

    fn edit_view(&self, e: &Editing, save: &'static str, cx: &Context<Self>) -> Div {
        let save = kit::Button::primary("save-queued", save);
        let cancel = kit::Button::secondary("cancel-queued", "Cancel");
        let me = cx.weak_entity();
        layout::column(Gap::Small)
            .child(
                kit::Field::area("queued", "Message that waits", &e.text).on_cancel(
                    move |_, cx| {
                        let _ = me.update(cx, |this, cx| {
                            this.editing = None;
                            cx.notify();
                        });
                    },
                ),
            )
            .child(
                layout::line(Gap::Small)
                    .child(self.button(save, cx, |this, _, cx| this.save_edit(cx)))
                    .child(self.button(cancel, cx, |this, _, cx| {
                        this.editing = None;
                        cx.notify();
                    })),
            )
    }

    fn chips(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let mut chips: Vec<AnyElement> = self
            .attachments
            .iter()
            .enumerate()
            .map(|(i, a)| {
                let (icon, name) = super::attached(a);
                let me = cx.weak_entity();
                kit::Chip::new(("attached", i), icon, name)
                    .on_remove(move |_, cx| {
                        let _ = me.update(cx, |this, cx| {
                            if i < this.attachments.len() {
                                this.attachments.remove(i);
                                this.changed(cx);
                                cx.notify();
                            }
                        });
                    })
                    .into_any_element()
            })
            .collect();
        if self.adding > 0 {
            let text = "Adding the image";
            chips.push(
                kit::Status::word(kit::Work::Running)
                    .text(text)
                    .into_any_element(),
            );
        }
        chips
    }
}

impl Render for Composer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let me = cx.weak_entity();
        let Some(row) = self.row(cx).cloned() else {
            return layout::column(Gap::Small);
        };
        let up = self.core.read(cx).is_up();
        let now = if self.sending {
            Composing::Sending
        } else if !up {
            Composing::Blocked("AgentSI has no connection to its core".into())
        } else if row.archived_at.is_some() {
            Composing::Blocked("This chat is in the archive. Restore it to write here".into())
        } else if let Some(why) = &self.failed {
            Composing::Failed(why.clone())
        } else if row.state.is_busy() {
            Composing::Running
        } else {
            Composing::Ready
        };
        let list = self.list.as_ref().map(|l| {
            let act = |f: fn(&mut Self, usize, &mut Window, &mut Context<Self>)| {
                let me = me.clone();
                move |i: usize, window: &mut Window, cx: &mut App| {
                    let _ = me.update(cx, |this, cx| f(this, i, window, cx));
                }
            };
            let close = act(|this, _, _, cx| {
                this.closed = this.list.as_ref().map(|l| l.word.range.start);
                this.close_list(cx);
            });
            Suggestions::new(
                l.picks.iter().enumerate().map(|(i, p)| p.row(i)).collect(),
                l.at,
                act(|this, i, _, cx| {
                    if let Some(l) = &mut this.list {
                        l.at = i;
                        cx.notify();
                    }
                }),
                act(Self::pick),
                move |window, cx| close(0, window, cx),
            )
        });
        let press = |f: fn(&mut Self, &mut Window, &mut Context<Self>)| {
            let me = me.clone();
            move |window: &mut Window, cx: &mut App| {
                let _ = me.update(cx, |this, cx| f(this, window, cx));
            }
        };
        let send = press(Self::send);
        let paste = me.clone();
        let attach = kit::Button::icon("attach", kit::Icon::Add, "Add files or images");
        let busy = row.state.is_busy();
        let next = (busy && row.model != row.agent.model && row.model.is_some())
            .then_some("The next message uses the model that you chose.");
        let reads = (row.mode.can.len() < 2).then(|| "Read only".to_string());
        let lines = [self.queue_view(&row, cx), self.folder_notes(&row, cx)];
        let lines = lines.into_iter().flatten().collect();
        let composer = kit::Composer::new("composer", &self.text, now, move |_, window, cx| {
            send(window, cx)
        })
        .works(busy)
        .on_stop(press(|this, _, cx| this.stop(cx)))
        .on_escape(press(|this, _, cx| this.escape(cx)))
        .on_paste(move |item, _, cx| {
            paste
                .update(cx, |this, cx| this.pasted(item, cx))
                .unwrap_or(false)
        })
        .attached(self.chips(cx))
        .suggest(list)
        .child(self.button(attach, cx, |this, window, cx| this.choose_files(window, cx)))
        .children(self.modes(&row, cx))
        .children(reads.map(kit::Badge::new))
        .children(self.menu(Field::Model, cx))
        .children(self.menu(Field::Effort, cx));
        layout::column(Gap::Small)
            .children(layout::notices("waits", lines, window))
            .child(composer)
            .children(row.mode.why.clone().map(|why| kit::Text::meta(why).quiet()))
            .children(next.map(|n| kit::Text::meta(n).quiet()))
    }
}

fn mode_means(mode: Mode) -> &'static str {
    match mode {
        Mode::Read => "it changes nothing",
        Mode::Ask => "it asks before each change",
        Mode::AutoEdit => "it changes files in a copy",
    }
}

pub fn mode_name(mode: Mode) -> &'static str {
    match mode {
        Mode::Read => "Read",
        Mode::Ask => "Ask",
        Mode::AutoEdit => "Auto-edit",
    }
}

fn is_image(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| IMAGES.contains(&e.to_lowercase().as_str()))
}

fn read_image(path: &Path) -> Result<Vec<u8>, String> {
    let name = || path.file_name().unwrap_or_default().to_string_lossy();
    let size = std::fs::metadata(path)
        .map_err(|e| format!("{} did not open: {e}", name()))?
        .len();
    // The size goes before the read, so a wrong choice does not fill the memory.
    if size > IMAGE_BYTES_MAX as u64 {
        return Err(format!("{} is larger than 5 MB", name()));
    }
    std::fs::read(path).map_err(|e| format!("{} did not open: {e}", name()))
}

fn ending(format: ImageFormat) -> &'static str {
    match format {
        ImageFormat::Jpeg => "jpg",
        ImageFormat::Webp => "webp",
        ImageFormat::Gif => "gif",
        _ => "png",
    }
}
