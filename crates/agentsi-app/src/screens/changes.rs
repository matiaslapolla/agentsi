//! What a conversation changed in its work copy: the files, their diff, Apply and Discard, and
//! what the owner allowed for the rest of the conversation. A merge and a discard always ask.

use agentsi_proto::Event as _;
use agentsi_proto::events::Lagged;
use agentsi_proto::permission_api::{
    Allowed, ChangedFile, FileChange, ThreadsAllowed, ThreadsAllowedRemove,
    ThreadsAllowedRemoveParams, ThreadsApply, ThreadsApplyParams, ThreadsApplyResult,
    ThreadsChanges, ThreadsChangesResult, ThreadsDiscard, ThreadsDiscardParams,
};
use agentsi_proto::rpc::Notification;
use agentsi_proto::threads_api::{ThreadIdParams, ThreadsChanged};
use agentsi_proto::visible::{visible, visible_diff};
use agentsi_ui::kit::{self, Gap, Work, layout};
use gpui_kit::*;

use super::detail::{self, Fetch, Room};
use crate::model::{ChatNotice, CoreState};

/// What the dialog asks.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ask {
    Apply,
    Discard,
}

/// What the dialog asks about: the changes that showed when it opened.
#[derive(Clone)]
struct Asking {
    what: Ask,
    version: String,
    into: String,
    files: usize,
}

pub struct ChangesScreen {
    thread: String,
    core: Entity<CoreState>,
    data: Fetch<Box<ThreadsChangesResult>>,
    allowed: Vec<Allowed>,
    /// The file whose diff shows, by its path.
    file: Option<String>,
    ask: Option<Asking>,
    /// The question of the dialog stays after the answer, so it leaves with its words.
    last_ask: Option<Asking>,
    busy: bool,
    said: Option<(Work, String)>,
    room: Room,
    focus: FocusHandle,
    _notices: Subscription,
}

/// The part of `diff` that is about `path`.
fn diff_of(diff: &str, path: &str) -> String {
    let mut out = String::new();
    let mut ours = false;
    let name = match quoted(path) {
        Some(path) => format!(" \"b/{path}\""),
        None => format!(" b/{path}"),
    };
    for line in diff.lines() {
        if line.starts_with("diff --git ") {
            ours = line.ends_with(&name) || line.contains(&format!("{name} "));
        }
        if ours {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// A path as git writes it in a diff, when it has a character that git puts into quotes.
fn quoted(path: &str) -> Option<String> {
    if !path.contains(|c: char| c.is_ascii_control() || c == '"' || c == '\\') {
        return None;
    }
    let mut out = String::new();
    for c in path.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            '\x07' => out.push_str("\\a"),
            '\x08' => out.push_str("\\b"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\x0b' => out.push_str("\\v"),
            '\x0c' => out.push_str("\\f"),
            '\r' => out.push_str("\\r"),
            c if c.is_ascii_control() => out.push_str(&format!("\\{:03o}", c as u32)),
            c => out.push(c),
        }
    }
    Some(out)
}

fn files(n: usize) -> String {
    match n {
        1 => "1 file".into(),
        n => format!("{n} files"),
    }
}

impl ChangesScreen {
    pub fn new(thread: String, core: Entity<CoreState>, cx: &mut Context<Self>) -> ChangesScreen {
        let notices = cx.subscribe(&core, |this, _, n: &ChatNotice, cx| this.take(&n.0, cx));
        let mut me = ChangesScreen {
            thread,
            core,
            data: Fetch::default(),
            allowed: Vec::new(),
            file: None,
            ask: None,
            last_ask: None,
            busy: false,
            said: None,
            room: Room::default(),
            focus: cx.focus_handle().tab_stop(true),
            _notices: notices,
        };
        me.reload(cx);
        me
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    /// A run that ended has new changes. During a run nothing reads: each step would run git.
    fn take(&mut self, n: &Notification, cx: &mut Context<Self>) {
        let ended = n
            .parse::<ThreadsChanged>()
            .is_some_and(|p| p.thread.id == self.thread && !p.thread.state.is_busy());
        if ended || n.method == Lagged::NAME {
            self.reload(cx);
        }
    }

    fn params(&self) -> ThreadIdParams {
        ThreadIdParams {
            thread: self.thread.clone(),
        }
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let link = self.core.read(cx).link.clone();
        let changes = link.call::<ThreadsChanges>(&self.params());
        let allowed = link.call::<ThreadsAllowed>(&self.params());
        cx.spawn(async move |this, cx| {
            let changes = changes.await.map(Box::new).map_err(|e| e.to_string());
            let allowed = allowed.await;
            let _ = this.update(cx, |this, cx| {
                this.data.settle(changes);
                // The owner did not see these changes, so the question is about nothing now.
                let version = this.data.value().map(|d| &d.version);
                if this
                    .ask
                    .as_ref()
                    .is_some_and(|a| Some(&a.version) != version)
                {
                    this.ask = None;
                    this.said = Some((
                        Work::NeedsYou,
                        "The changes are other ones now. Look at them, and choose again.".into(),
                    ));
                }
                if let Ok(r) = allowed {
                    this.allowed = r.allowed;
                }
                let files = this.data.value().map_or(&[][..], |d| &d.files);
                if !files.iter().any(|f| Some(&f.path) == this.file.as_ref()) {
                    this.file = files.first().map(|f| f.path.clone());
                }
                cx.notify();
            });
        })
        .detach();
    }

    #[cfg(test)]
    pub(crate) fn ask_apply(&mut self) {
        self.open(Ask::Apply);
    }

    #[cfg(test)]
    pub(crate) fn asks(&self) -> bool {
        self.ask.is_some()
    }

    fn open(&mut self, what: Ask) {
        let Some(d) = self.data.value() else { return };
        self.ask = Some(Asking {
            what,
            version: d.version.clone(),
            into: d.into.clone().unwrap_or_default(),
            files: d.files.len(),
        });
        self.last_ask = self.ask.clone();
    }

    fn apply(&mut self, seen: Asking, cx: &mut Context<Self>) {
        let call = self
            .core
            .read(cx)
            .link
            .call::<ThreadsApply>(&ThreadsApplyParams {
                thread: self.thread.clone(),
                version: seen.version,
                into: seen.into,
            });
        self.write(call, cx, |r| match r {
            ThreadsApplyResult::Applied { branch, commit } => (
                Work::Done,
                format!(
                    "The changes are in {branch} now ({}).",
                    commit.get(..8).unwrap_or(&commit)
                ),
            ),
            ThreadsApplyResult::Conflict { files } => (
                Work::NeedsYou,
                format!(
                    "Nothing changed. Your branch and this chat changed the same lines of: {}. Ask the agent to work on the new state, or discard the changes.",
                    files.join(", ")
                ),
            ),
            ThreadsApplyResult::NotCommitted { files } => (
                Work::NeedsYou,
                format!(
                    "Nothing changed. These files have open changes in your project: {}. Commit them first.",
                    files.join(", ")
                ),
            ),
        });
    }

    fn discard(&mut self, seen: Asking, cx: &mut Context<Self>) {
        let call = self
            .core
            .read(cx)
            .link
            .call::<ThreadsDiscard>(&ThreadsDiscardParams {
                thread: self.thread.clone(),
                version: seen.version,
            });
        self.write(call, cx, |_| (Work::Done, "The changes are gone.".into()));
    }

    fn write<T: 'static>(
        &mut self,
        call: impl Future<Output = Result<T, crate::link::CallError>> + 'static,
        cx: &mut Context<Self>,
        say: impl FnOnce(T) -> (Work, String) + 'static,
    ) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.said = None;
        cx.spawn(async move |this, cx| {
            let result = call.await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                this.said = Some(match result {
                    Ok(r) => say(r),
                    Err(e) => (Work::Failed, e.to_string()),
                });
                // The changes can be other ones than the owner saw: then the core refused.
                this.reload(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn forget(&mut self, id: i64, cx: &mut Context<Self>) {
        let call =
            self.core
                .read(cx)
                .link
                .call::<ThreadsAllowedRemove>(&ThreadsAllowedRemoveParams {
                    thread: self.thread.clone(),
                    id,
                });
        self.write(call, cx, |_| {
            (Work::Done, "The agent asks for it again.".into())
        });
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

    fn row(&self, i: usize, f: &ChangedFile, cx: &Context<Self>) -> kit::Row {
        let (word, tone) = match f.change {
            FileChange::Added => ("new", kit::Tone::Ok),
            FileChange::Changed => ("changed", kit::Tone::Quiet),
            FileChange::Deleted => ("deleted", kit::Tone::Danger),
            FileChange::Renamed => ("renamed", kit::Tone::Quiet),
        };
        let lines = match (f.added, f.removed) {
            (None, None) => "binary".to_string(),
            (a, r) => format!("+{} -{}", a.unwrap_or(0), r.unwrap_or(0)),
        };
        let path = f.path.clone();
        let row = kit::Row::new(("file", i), visible(&f.path))
            .icon(kit::Icon::File)
            .badge(word, tone)
            .note(lines)
            .selected(self.file.as_ref() == Some(&f.path))
            .on_open(self.press(cx, move |this, _, cx| {
                this.file = Some(path.clone());
                cx.notify();
            }));
        match &f.from {
            Some(from) => row.detail(format!("from {}", visible(from))),
            None => row,
        }
    }

    fn dialog(&self, cx: &Context<Self>) -> kit::Dialog {
        let asking = self.ask.as_ref().or(self.last_ask.as_ref());
        let n = files(asking.map_or(0, |a| a.files));
        let into = asking.map_or("", |a| &a.into);
        let answer = |yes: bool| {
            self.press(cx, move |this, _, cx| {
                let ask = this.ask.take();
                match ask.filter(|_| yes) {
                    Some(a) if a.what == Ask::Apply => this.apply(a, cx),
                    Some(a) => this.discard(a, cx),
                    None => {}
                }
                cx.notify();
            })
        };
        let (title, text, yes) = match asking.map_or(Ask::Apply, |a| a.what) {
            Ask::Apply => (
                format!("Merge {n} into {into}?"),
                format!(
                    "The changes of this chat become a commit on {into} in your project. Nothing is pushed."
                ),
                kit::Button::primary("yes", "Merge"),
            ),
            Ask::Discard => (
                format!("Discard the changes in {n}?"),
                "AgentSI deletes the work copy of this chat. Nothing brings the changes back."
                    .into(),
                kit::Button::danger("yes", "Discard"),
            ),
        };
        kit::Dialog::new("ask", title, self.ask.is_some())
            .text(text)
            .action(kit::Button::secondary("no", "Cancel").on_press(answer(false)))
            .action(yes.on_press(answer(true)))
            .on_close(answer(false))
    }

    fn allowed(&self, cx: &Context<Self>) -> Option<Div> {
        if self.allowed.is_empty() {
            return None;
        }
        let rows = self.allowed.iter().map(|a| {
            let id = a.id;
            layout::split()
                .child(layout::rest().child(kit::Text::ui(a.text.clone()).quiet()))
                .child(
                    kit::Button::quiet(("forget", id as usize), "Ask again")
                        .small()
                        .on_press(self.press(cx, move |this, _, cx| this.forget(id, cx))),
                )
        });
        Some(
            layout::panel(Gap::Small)
                .child(kit::Text::heading("Allowed in this chat"))
                .children(rows),
        )
    }
}

impl Render for ChangesScreen {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let retry = self.press(cx, |this, _, cx| this.reload(cx));
        let data = self.data.value();
        let running = self
            .core
            .read(cx)
            .chats
            .get(&self.thread)
            .is_some_and(|t| t.state.is_busy());
        let header = kit::Header::new("Changes");
        let Some(d) = data else {
            return detail::frame()
                .track_focus(&self.focus)
                .child(header)
                .child(detail::not_loaded(&self.data, "the changes", retry));
        };
        let any = !d.files.is_empty();
        let off = self.busy || running;
        // The copy is gone, or it has something: both can start again.
        let can_discard = d.work.is_some() && (any || d.version.is_empty());
        let mut header = header.meta(match &d.into {
            Some(into) if any => format!("{} · for {into}", files(d.files.len())),
            _ => files(d.files.len()),
        });
        if can_discard {
            header = header.action(
                kit::Button::danger("discard", "Discard")
                    .small()
                    .disabled(off)
                    .on_press(self.press(cx, |this, _, cx| {
                        this.open(Ask::Discard);
                        cx.notify();
                    })),
            );
        }
        if any {
            let ready = d.problem.is_none() && d.into.is_some();
            header = header.action(
                kit::Button::primary("apply", "Apply")
                    .small()
                    .loading(self.busy)
                    .disabled(off || !ready)
                    .on_press(self.press(cx, |this, _, cx| {
                        this.open(Ask::Apply);
                        cx.notify();
                    })),
            );
        }
        let lines = layout::panel(Gap::Small)
            .children(detail::stale(&self.data, &self.core, cx, retry))
            .children(running.then(|| {
                layout::said(
                    Work::Running,
                    "The agent works now. You can apply or discard when it ends.",
                )
            }))
            .children(d.problem.clone().map(|p| layout::said(Work::NeedsYou, p)))
            .children(d.work.as_ref().filter(|w| w.not_in_copy > 0).map(|w| {
                kit::Text::meta(format!(
                    "{} with open changes in your project were not in the copy when it was made.",
                    files(w.not_in_copy as usize)
                ))
            }))
            .children(
                self.said
                    .clone()
                    .map(|(work, text)| layout::said(work, text)),
            );
        let body = if any {
            let list = kit::Rows::new("files", "Changed files")
                .scrolls()
                .rows(d.files.iter().enumerate().map(|(i, f)| self.row(i, f, cx)));
            let path = self.file.clone().unwrap_or_default();
            let mut diff = diff_of(&d.diff, &path);
            if diff.is_empty() {
                diff = if d.diff_cut {
                    "The diff is too long to show this file here.".into()
                } else {
                    "AgentSI has no text to show for this file. Look at it in the work copy before you apply.".into()
                };
            }
            let code = kit::Code::new("diff", visible(&path), visible_diff(&diff))
                .diff()
                .fill();
            let list = layout::rest().child(list);
            let code = layout::rest().child(layout::panel(Gap::Small).h_full().child(code));
            let both = layout::rest();
            if self.room.side_by_side() {
                both.flex_row().child(list).child(code.flex_grow(2.))
            } else {
                both.child(list).child(code.flex_grow(2.))
            }
        } else {
            layout::rest().child(kit::Notice::empty(
                "none",
                "This chat changed nothing that your project does not have.",
                kit::Button::secondary("look", "Look again")
                    .on_press(self.press(cx, |this, _, cx| this.reload(cx))),
            ))
        };
        detail::frame()
            .track_focus(&self.focus)
            .child(self.room.measure(cx.entity_id()))
            .child(header)
            .child(lines)
            .child(body)
            .children(self.allowed(cx))
            .child(self.dialog(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::diff_of;

    #[test]
    fn the_diff_of_one_file_has_only_its_lines() {
        let diff =
            "diff --git a/a.rs b/a.rs\n@@ -1 +1 @@\n-x\n+y\ndiff --git a/src/a.rs b/src/a.rs\n+z\n";
        assert_eq!(
            diff_of(diff, "a.rs"),
            "diff --git a/a.rs b/a.rs\n@@ -1 +1 @@\n-x\n+y\n"
        );
        assert_eq!(
            diff_of(diff, "src/a.rs"),
            "diff --git a/src/a.rs b/src/a.rs\n+z\n"
        );
        assert_eq!(diff_of(diff, "gone"), "");
    }

    /// The names come from git itself, so the quotes are the ones that it writes.
    #[test]
    fn a_name_that_git_quotes_has_its_diff() {
        let dir = std::env::temp_dir().join(format!("agentsi-quoted-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let git = |args: &[&str]| {
            let out = std::process::Command::new("git")
                .args(["-c", "core.quotePath=false"])
                .args(args)
                .current_dir(&dir)
                .output()
                .unwrap();
            String::from_utf8(out.stdout).unwrap()
        };
        git(&["init", "-q"]);
        for name in ["a\"b.yml", "c\\d", "t\tn\nr\r\x1b\x7f", "é"] {
            std::fs::write(dir.join(name), "one\n").unwrap();
            git(&["add", "-A"]);
            let diff = git(&["diff", "--cached"]);
            assert!(diff_of(&diff, name).contains("+one"), "{name:?} in {diff}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
