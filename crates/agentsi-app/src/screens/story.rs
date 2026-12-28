//! One story (U23): its criteria, its session state, the diff of its branch, its log,
//! and the review actions that are legal now. Approve and Reject of a proposal take one press,
//! and wait with Undo (see `crate::delayed`). Reject is `story.discard`. Run, Accept and
//! "Reject the session" cost money, merge or delete, so they ask first, and so does a change
//! request. "Request changes" opens a form with a note and the check box "The PM rewrites the
//! story". "Record a merge" opens a form with the commit. Archive and Restore write at once.

use std::rc::Rc;

use agentsi_proto::marks_api::{ArchiveArchive, ArchiveKind, ArchiveParams, ArchiveRestore};
use agentsi_proto::story_api::{
    Story, StoryAccept, StoryApprove, StoryChanges, StoryChangesParams, StoryConfig,
    StoryConfigGet, StoryConfigParams, StoryDiscard, StoryGet, StoryGetResult, StoryIdParams,
    StoryReject, StoryRejectParams, StoryResultParams, StoryResultSet, StoryReview, StoryRun,
};
use agentsi_ui::kit::{
    Badge, Button, Choice, Code, CopyButton, Decision, Dialog, Field, Gap, Header, Line, Section,
    Text, Tone, Verdict, Work, layout,
};
use gpui_kit::component::input::InputEvent;
use gpui_kit::*;

use super::detail::{self, Fetch};
use super::parts::{first_screen_ready, role_label};
use super::ticket_rows::story_state;
use crate::delayed::{self, Dispatch};
use crate::menus::{self, Target};
use crate::model::{CoreState, ProductRef};
use agentsi_proto::visible::visible_diff;

/// The lines of a diff that the screen draws. The rest is counted.
pub(crate) const DIFF_LINES: usize = 400;
/// The last lines of the log that the screen draws.
const LOG_LINES: usize = 80;

/// What the screen shows of a story.
#[derive(Clone)]
pub struct StoryData {
    /// Why the changes did not load.
    unread: Option<String>,
    pub get: StoryGetResult,
    pub config: Option<StoryConfig>,
    pub stat: SharedString,
    pub diff: SharedString,
}

/// An action that waits for the owner to confirm it.
#[derive(Clone, Debug, PartialEq)]
pub enum Pending {
    Changes { note: String, rewrite: bool },
    Run,
    Accept,
    Reject { force: bool },
}

/// The form "Request changes" or "Record a merge".
struct Form {
    merge: bool,
    /// The note of a change request, or the commit of a merge.
    text: Line,
    /// The PM rewrites the story with the note.
    rewrite: bool,
    /// The merge changed the story before it went in.
    changed: bool,
    _enter: Subscription,
}

pub struct StoryScreen {
    product: String,
    id: String,
    core: Entity<CoreState>,
    data: Fetch<Rc<StoryData>>,
    pending: Option<Pending>,
    message: Option<Result<String, String>>,
    busy: bool,
    /// The form that the next draw opens: true for a merge.
    want_form: Option<bool>,
    form: Option<Form>,
    _delayed: [Subscription; 2],
}

/// What a pending action will do, in plain lines.
pub fn pending_lines(
    p: &Pending,
    s: &Story,
    config: Option<&StoryConfig>,
) -> (String, Vec<String>) {
    let branch = s
        .session
        .as_ref()
        .map(|x| x.branch.clone())
        .unwrap_or_else(|| format!("story/{}-{}", s.id, s.slug));
    match p {
        Pending::Changes { note, rewrite } => (
            "Request changes".into(),
            vec![
                format!("Note: {note}"),
                if *rewrite {
                    "The PM rewrites the story with the note. It calls the model, which costs money. The approval goes back to pending.".into()
                } else {
                    "The approval becomes changes_requested. Only the note is recorded.".into()
                },
            ],
        ),
        Pending::Run => (
            "Start the story session".into(),
            vec![
                format!("A worktree on {branch} from the main branch."),
                "QA writes the criterion tests, then the owner does the work. Each test and gate runs in bubblewrap.".into(),
                match config {
                    Some(c) => format!("Each Claude session stops at USD {:.2}.", c.budget_usd),
                    None => "Each Claude session stops at the budget of the stories block.".into(),
                },
            ],
        ),
        Pending::Accept => (
            "Merge the story".into(),
            vec![
                format!("Merge {branch} with --no-ff into the main branch."),
                "Then remove the worktree and the branch. The status becomes implemented.".into(),
            ],
        ),
        Pending::Reject { force } => (
            "Reject the session".into(),
            [
                (*force).then(|| "Stop the session that still runs.".to_string()),
                Some(format!("Remove the worktree and the branch {branch}.")),
                Some("Record a discarded result. The story can run again.".into()),
            ]
            .into_iter()
            .flatten()
            .collect(),
        ),
    }
}

/// The last `n` lines of `text`, and how many come before them.
pub fn last_lines(text: &str, n: usize) -> (usize, Vec<String>) {
    let all: Vec<&str> = text.lines().collect();
    let skip = all.len().saturating_sub(n);
    (skip, all[skip..].iter().map(|l| l.to_string()).collect())
}

impl StoryScreen {
    pub fn new(
        product: String,
        id: String,
        core: Entity<CoreState>,
        cx: &mut Context<Self>,
    ) -> Self {
        let verdicts = delayed::shared(cx);
        let subscriptions = [
            cx.observe(&verdicts, |_, _, cx| cx.notify()),
            cx.subscribe(&verdicts, |this, verdicts, e: &delayed::Settled, cx| {
                if e.key != this.key() {
                    return;
                }
                let id = &this.id;
                this.message = match verdicts.read(cx).decision(&e.key) {
                    Some(Decision::Approved) => Some(Ok(format!("Approved {id}."))),
                    Some(Decision::Rejected) => Some(Ok(format!("Rejected {id}."))),
                    _ => None,
                };
                this.reload(cx);
            }),
        ];
        let mut screen = StoryScreen {
            product,
            id,
            core,
            data: Fetch::default(),
            pending: None,
            message: None,
            busy: false,
            want_form: None,
            form: None,
            _delayed: subscriptions,
        };
        screen.reload(cx);
        screen
    }

    fn product(&self) -> ProductRef {
        ProductRef {
            id: self.product.clone(),
        }
    }

    fn params(&self) -> StoryIdParams {
        StoryIdParams {
            product: self.product.clone(),
            id: self.id.clone(),
        }
    }

    /// Reads the story, the stories block and, while it has a session, its diff.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let link = self.core.read(cx).link.clone();
        let params = self.params();
        let get = link.call::<StoryGet>(&params);
        let config = link.call::<StoryConfigGet>(&StoryConfigParams {
            product: self.product.clone(),
            run: false,
        });
        let review = link.call::<StoryReview>(&params);
        cx.spawn(async move |this, cx| {
            let result = match get.await {
                Ok(get) => {
                    let config = config.await.ok();
                    let found = if get.story.session.is_some() {
                        review.await.map(|r| (r.stat, r.diff))
                    } else {
                        Ok(Default::default())
                    };
                    let unread = found.as_ref().err().map(|e| e.to_string());
                    let (stat, diff) = found.unwrap_or_default();
                    Ok(StoryData {
                        get,
                        config,
                        stat: visible_diff(&stat).into(),
                        diff: visible_diff(&diff).into(),
                        unread,
                    })
                }
                Err(e) => Err(e.to_string()),
            };
            let _ = this.update(cx, |this, cx| {
                this.data.settle(result.map(Rc::new));
                this.forget_closed(cx);
                first_screen_ready();
                cx.notify();
            });
        })
        .detach();
    }

    fn story(&self) -> Option<&Story> {
        self.data.value().map(|d| &d.get.story)
    }

    /// The name of the verdict on this proposal.
    fn key(&self) -> String {
        format!("story:{}:{}", self.product, self.id)
    }

    /// Drops the record of a verdict that the data of the story shows.
    fn forget_closed(&self, cx: &mut App) {
        let Some(d) = self.data.value().filter(|_| self.data.error().is_none()) else {
            return;
        };
        let closed = match delayed::shared(cx).read(cx).decision(&self.key()) {
            Some(Decision::Approved) => !d.get.actions.iter().any(|a| a == "approve"),
            Some(Decision::Rejected) => !d.get.actions.iter().any(|a| a == "discard"),
            // A verdict that failed has no use once the proposal is closed.
            Some(Decision::Failed(..)) => !d
                .get
                .actions
                .iter()
                .any(|a| a == "approve" || a == "discard"),
            _ => false,
        };
        if closed {
            delayed::forget(&self.key(), cx);
        }
    }

    /// What one press on Approve or Reject sends, after the delay.
    fn verdict(&self, cx: &App) -> Dispatch {
        let link = self.core.read(cx).link.clone();
        let params = self.params();
        std::rc::Rc::new(move |verdict, cx: &mut App| {
            // The call sends its request here, so a quit does not lose it.
            match verdict {
                Verdict::Approve => {
                    let call = link.call::<StoryApprove>(&params);
                    cx.background_spawn(
                        async move { call.await.map(drop).map_err(|e| e.to_string()) },
                    )
                }
                Verdict::Reject => {
                    let call = link.call::<StoryDiscard>(&params);
                    cx.background_spawn(
                        async move { call.await.map(drop).map_err(|e| e.to_string()) },
                    )
                }
            }
        })
    }

    /// Starts an action. Approve and Reject (`discard`) wait with Undo. The others that cost,
    /// merge or delete ask first.
    pub fn act(&mut self, action: &str, cx: &mut Context<Self>) {
        self.message = None;
        let running = self.story().is_some_and(running);
        self.pending = match action {
            "approve" | "discard" => {
                self.pending = None;
                let verdict = if action == "approve" {
                    Verdict::Approve
                } else {
                    Verdict::Reject
                };
                let send = self.verdict(cx);
                delayed::decide(self.key(), verdict, send, cx);
                cx.notify();
                return;
            }
            "changes" | "merge" => {
                self.pending = None;
                self.want_form = Some(action == "merge");
                self.form = None;
                cx.notify();
                return;
            }
            "archive" | "restore" => {
                self.pending = None;
                self.archive(action == "archive", cx);
                return;
            }
            "run" => Some(Pending::Run),
            "accept" => Some(Pending::Accept),
            "reject" => Some(Pending::Reject { force: running }),
            _ => None,
        };
        cx.notify();
    }

    /// Sends a confirmed action.
    fn send(&mut self, pending: Pending, cx: &mut Context<Self>) {
        let link = self.core.read(cx).link.clone();
        let p = self.params();
        let id = self.id.clone();
        let done: Task<Result<String, String>> = match pending {
            Pending::Changes { note, rewrite } => {
                let call = link.call::<StoryChanges>(&StoryChangesParams {
                    product: p.product,
                    id: p.id,
                    note,
                    rewrite,
                });
                cx.background_spawn(async move {
                    call.await
                        .map(|_| format!("Changes requested for {id}."))
                        .map_err(|e| e.to_string())
                })
            }
            Pending::Run => {
                let call = link.call::<StoryRun>(&p);
                cx.background_spawn(async move {
                    call.await
                        .map(|r| {
                            let branch = r.story.session.map(|s| s.branch).unwrap_or_default();
                            format!("The story session of {id} started on {branch}. Press Reload to follow it.")
                        })
                        .map_err(|e| e.to_string())
                })
            }
            Pending::Accept => {
                let call = link.call::<StoryAccept>(&p);
                cx.background_spawn(async move {
                    call.await
                        .map(|r| {
                            format!(
                                "Story {id} merged into the main branch as {} ({}).",
                                r.commit, r.result
                            )
                        })
                        .map_err(|e| e.to_string())
                })
            }
            Pending::Reject { force } => {
                let call = link.call::<StoryReject>(&StoryRejectParams {
                    product: p.product,
                    id: p.id,
                    force,
                });
                cx.background_spawn(async move {
                    call.await
                        .map(|_| format!("Story {id} discarded: worktree and branch removed. It can run again."))
                        .map_err(|e| e.to_string())
                })
            }
        };
        self.finish(done, cx);
    }

    /// Waits for a write, shows its line and reads the story again.
    fn finish(&mut self, done: Task<Result<String, String>>, cx: &mut Context<Self>) {
        self.busy = true;
        cx.spawn(async move |this, cx| {
            let result = done.await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                this.message = Some(result);
                this.reload(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// `archive.archive` or `archive.restore` for the story.
    fn archive(&mut self, archive: bool, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let params = ArchiveParams {
            product: self.product.clone(),
            kind: ArchiveKind::Story,
            id: Some(self.id.clone()),
        };
        let link = self.core.read(cx).link.clone();
        let id = self.id.clone();
        let task = if archive {
            let call = link.call::<ArchiveArchive>(&params);
            cx.background_spawn(async move {
                call.await
                    .map(|_| format!("Archived {id}."))
                    .map_err(|e| e.to_string())
            })
        } else {
            let call = link.call::<ArchiveRestore>(&params);
            cx.background_spawn(async move {
                call.await
                    .map(|_| format!("Restored {id}."))
                    .map_err(|e| e.to_string())
            })
        };
        self.finish(task, cx);
    }

    fn ensure_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(merge) = self.want_form else {
            return;
        };
        if self.form.is_some() {
            return;
        }
        let example = if merge {
            "The full commit hash"
        } else {
            "What should change?"
        };
        let text = agentsi_ui::kit::line(example, window, cx);
        let enter = cx.subscribe(&text, |this, _, e: &InputEvent, cx| match e {
            InputEvent::PressEnter { .. } => this.submit_form(cx),
            InputEvent::Change => cx.notify(),
            _ => {}
        });
        let focus = text.focus_handle(cx);
        window.defer(cx, move |window, cx| window.focus(&focus, cx));
        self.form = Some(Form {
            merge,
            text,
            rewrite: false,
            changed: false,
            _enter: enter,
        });
    }

    fn close_form(&mut self, cx: &mut Context<Self>) {
        self.want_form = None;
        self.form = None;
        cx.notify();
    }

    /// Records the merge, or asks the Confirm of the change request. With no text there is
    /// nothing to do.
    fn submit_form(&mut self, cx: &mut Context<Self>) {
        let Some(form) = &self.form else {
            return;
        };
        let text = form.text.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        let (merge, rewrite, changed) = (form.merge, form.rewrite, form.changed);
        self.close_form(cx);
        if merge {
            if self.busy {
                return;
            }
            let kind = if changed {
                "merged_changed"
            } else {
                "merged_unchanged"
            };
            let call = self
                .core
                .read(cx)
                .link
                .call::<StoryResultSet>(&StoryResultParams {
                    product: self.product.clone(),
                    id: self.id.clone(),
                    kind: kind.into(),
                    commit: text,
                });
            let id = self.id.clone();
            let task = cx.background_spawn(async move {
                call.await
                    .map(|_| format!("Recorded the merge of {id}."))
                    .map_err(|e| e.to_string())
            });
            self.finish(task, cx);
        } else {
            self.pending = Some(Pending::Changes {
                note: text,
                rewrite,
            });
            cx.notify();
        }
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = self.pending.take() {
            self.send(p, cx);
        }
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        self.pending = None;
        cx.notify();
    }
}

/// A story session that has not ended. Archive is off while it runs.
fn running(s: &Story) -> bool {
    s.session
        .as_ref()
        .is_some_and(|x| x.state != "ready" && x.state != "failed")
}

fn label(action: &str) -> &'static str {
    match action {
        "approve" => "Approve",
        "changes" => "Request changes",
        "discard" => "Reject",
        "run" => "Run the story session",
        "accept" => "Accept and merge",
        _ => "Reject the session",
    }
}

fn lines(id: &'static str, name: &'static str, lines: Vec<String>) -> Code {
    Code::new(id, name, lines.join("\n"))
}

impl StoryScreen {
    fn facts(&self, d: &StoryData) -> Div {
        let s = &d.get.story;
        let minutes = s
            .minutes
            .as_ref()
            .map_or(String::new(), |m| format!(" in minutes {m}"));
        let mut badges = layout::line(Gap::Small)
            .child(Text::mono(s.id.clone()))
            .child(Badge::new(s.kind.clone()))
            .child(Badge::new(story_state(s)));
        if d.get.archived {
            badges = badges.child(Badge::new("archived").tone(Tone::Warn));
        }
        layout::column(Gap::Small)
            .child(Text::title(s.title.clone()))
            .child(badges)
            .child(Text::meta(format!(
                "agent {} · {} · {} · proposed by {}{minutes}",
                role_label(&s.owner_role),
                spoken(&s.status),
                approval(&s.approval),
                role_label(&s.proposed_by),
            )))
    }

    /// The proposal that waits for a verdict, or the verdict that waits to go.
    fn decision(&self, d: &StoryData, cx: &mut Context<Self>) -> Option<AnyElement> {
        let has = |a: &str| d.get.actions.iter().any(|x| x == a);
        let recorded = delayed::shared(cx).read(cx).decision(&self.key()).is_some();
        if !recorded && !(has("approve") && has("discard")) {
            return None;
        }
        let send = self.verdict(cx);
        let story = &d.get.story;
        Some(
            delayed::block(
                "story-decision",
                format!("Proposal: {}", story.title),
                self.key(),
                Decision::Pending,
                send,
                cx,
            )
            .from(story.proposed_by.clone())
            .into_any_element(),
        )
    }

    fn actions(&self, d: &StoryData, decides: bool, cx: &mut Context<Self>) -> Div {
        let s = &d.get.story;
        let entity = cx.entity();
        let waits = matches!(
            delayed::shared(cx).read(cx).decision(&self.key()),
            Some(Decision::Saving(_))
        );
        let busy = self.busy || waits;
        let act = |button: Button, action: &str| {
            let (entity, action) = (entity.clone(), action.to_string());
            button.on_press(move |_, cx| entity.update(cx, |this, cx| this.act(&action, cx)))
        };
        layout::line(Gap::Small)
            .children(
                d.get
                    .actions
                    .iter()
                    .enumerate()
                    // The block above has these two.
                    .filter(|(_, a)| !(decides && matches!(a.as_str(), "approve" | "discard")))
                    .map(|(i, a)| {
                        let id = ("story-action", i);
                        let button = match a.as_str() {
                            "approve" | "accept" => Button::primary(id, label(a)),
                            "discard" | "reject" => Button::danger(id, label(a)),
                            _ => Button::secondary(id, label(a)),
                        };
                        // Nobody can agree to a diff that did not load.
                        let off = busy || (a == "accept" && d.unread.is_some());
                        act(button.disabled(off), a)
                    }),
            )
            .child(act(
                Button::secondary("story-merge", "Record a merge")
                    .disabled(busy || s.status == "implemented"),
                "merge",
            ))
            .child(if d.get.archived {
                act(
                    Button::secondary("story-restore", "Restore").disabled(busy),
                    "restore",
                )
            } else {
                act(
                    Button::secondary("story-archive", "Archive").disabled(busy || running(s)),
                    "archive",
                )
            })
    }

    fn form_view(&self, form: &Form, cx: &mut Context<Self>) -> Div {
        let (check, pick, submit, cancel, escape) = (
            cx.entity(),
            cx.entity(),
            cx.entity(),
            cx.entity(),
            cx.entity(),
        );
        let empty = form.text.read(cx).value().trim().is_empty();
        let (title, label, submit_label) = if form.merge {
            ("Record a merge", "Commit", "Record the merge")
        } else {
            ("Request changes", "Note", "Review the request")
        };
        let column = layout::column(Gap::Medium)
            .child(Text::heading(title))
            .child(
                Field::line("story-form-text", label, &form.text)
                    .on_cancel(move |_, cx| escape.update(cx, |this, cx| this.close_form(cx))),
            );
        let column = if form.merge {
            column.child(Choice::one_of(
                "story-form-result",
                "Result",
                ["merged unchanged", "merged with changes"],
                usize::from(form.changed),
                move |i, _, cx| {
                    pick.update(cx, |this, cx| {
                        if let Some(form) = &mut this.form {
                            form.changed = i == 1;
                        }
                        cx.notify();
                    })
                },
            ))
        } else {
            column.child(Choice::check(
                "story-form-rewrite",
                "The PM rewrites the story",
                form.rewrite,
                move |on, _, cx| {
                    check.update(cx, |this, cx| {
                        if let Some(form) = &mut this.form {
                            form.rewrite = on;
                        }
                        cx.notify();
                    })
                },
            ))
        };
        column.child(
            layout::line(Gap::Small)
                .child(
                    Button::primary("story-form-submit", submit_label)
                        .disabled(empty)
                        .on_press(move |_, cx| submit.update(cx, |this, cx| this.submit_form(cx))),
                )
                .child(
                    Button::secondary("story-form-cancel", "Cancel")
                        .on_press(move |_, cx| cancel.update(cx, |this, cx| this.close_form(cx))),
                ),
        )
    }

    /// The Confirm of an action that costs, merges or deletes. It stays in the tree, so the
    /// focus goes back where it was.
    fn confirm_dialog(&self, d: &StoryData, cx: &mut Context<Self>) -> Dialog {
        let (title, lines) = match &self.pending {
            Some(p) => pending_lines(p, &d.get.story, d.config.as_ref()),
            None => Default::default(),
        };
        let (go, cancel, close) = (cx.entity(), cx.entity(), cx.entity());
        Dialog::new("story-confirm-dialog", title, self.pending.is_some())
            .child(layout::column(Gap::Small).children(lines.into_iter().map(Text::ui)))
            .action(
                Button::secondary("story-cancel", "Cancel")
                    .on_press(move |_, cx| cancel.update(cx, |this, cx| this.cancel(cx))),
            )
            .action(
                Button::primary("story-confirm", "Confirm")
                    .on_press(move |_, cx| go.update(cx, |this, cx| this.confirm(cx))),
            )
            .on_close(move |_, cx| close.update(cx, |this, cx| this.cancel(cx)))
    }

    fn page(&mut self, d: &StoryData, cx: &mut Context<Self>) -> Div {
        let s = &d.get.story;
        let decision = self.decision(d, cx);
        let actions = self.actions(d, decision.is_some(), cx);
        let message = self.message.as_ref().map(|m| match m {
            Ok(t) => Text::ui(t.clone()).tone(Tone::Ok),
            Err(e) => Text::ui(e.clone()).tone(Tone::Danger),
        });
        let form = self.form.as_ref().map(|f| self.form_view(f, cx));
        layout::column(Gap::Wide)
            .child(self.facts(d))
            .children(decision)
            .child(actions)
            .children(message)
            .children(form)
            .child(want(s))
            .child(criteria(s))
            .children(session_block(d))
            .children(diff_block(d))
            .children(results_block(s))
            .children(log_block(d))
    }
}

/// The word of a state without its underscore: `not implemented`.
fn spoken(state: &str) -> String {
    state.replace('_', " ")
}

fn approval(state: &str) -> String {
    match state {
        "pending" => "waits for your approval".into(),
        other => spoken(other),
    }
}

/// "As an owner," or "As a developer,". A text that starts with its own article keeps it.
fn as_a(who: &str) -> String {
    let who = who.trim();
    let first = who.split_whitespace().next().unwrap_or_default();
    if ["a", "an", "the"].contains(&first.to_lowercase().as_str()) {
        return format!("As {who},");
    }
    // The sound decides: "a user", "an hour", and in short capitals the name of the letter.
    let capitals = first.len() < 5 && first.chars().all(|c| c.is_ascii_uppercase());
    if capitals {
        let an = first.starts_with(|c| "AEFHILMNORSX".contains(c));
        return format!("As {} {who},", if an { "an" } else { "a" });
    }
    let word = first.to_lowercase();
    let consonant = ["uni", "use", "usa", "one", "eu"];
    let vowel = ["hour", "honest", "heir"];
    let starts = |list: &[&str]| list.iter().any(|w| word.starts_with(w));
    let an = starts(&vowel) || word.starts_with(['a', 'e', 'i', 'o', 'u']) && !starts(&consonant);
    format!("As {} {who},", if an { "an" } else { "a" })
}

fn want(s: &Story) -> Div {
    let mut lines = Vec::new();
    if let Some(a) = s.as_a.as_deref().filter(|a| !a.is_empty()) {
        lines.push(as_a(a));
    }
    lines.push(format!("I want {},", s.i_want));
    lines.push(format!("so that {}.", s.so_that));
    if let Some(note) = s
        .changes_note
        .as_deref()
        .filter(|_| s.approval == "changes_requested")
    {
        lines.push(format!("Changes requested: {note}"));
    }
    layout::column(Gap::Tight).children(lines.into_iter().map(Text::reading))
}

fn criteria(s: &Story) -> Section {
    Section::new("Criteria")
        .count(s.criteria.len())
        .children(s.criteria.iter().map(|c| {
            layout::column(Gap::Tight)
                .child(Text::ui(format!("Given {}", c.given)))
                .child(Text::ui(format!("When {}", c.when)))
                .child(Text::ui(format!("Then {}", c.then)))
                .child(Text::meta(format!(
                    "Test: {} · {}",
                    c.test.as_deref().unwrap_or("none"),
                    c.checks
                )))
        }))
}

fn session_block(d: &StoryData) -> Option<Section> {
    let x = d.get.story.session.as_ref()?;
    let mut section = Section::new("Story session")
        .fact("State", format!("{} · attempt {}", x.state, x.attempts))
        .path("Branch", x.branch.clone())
        .path("Worktree", x.worktree.clone());
    if let Some(c) = &x.tests_commit {
        section = section.path("Tests commit", c.clone());
    }
    if let Some(c) = &x.final_commit {
        section = section.path("Final commit", c.clone());
    }
    if let Some(Some(stop)) = &x.stop {
        section = section.fact(
            "Stopped",
            format!(
                "{}, cap USD {:.2} for each session.",
                stop.reason, stop.cap_usd
            ),
        );
    }
    Some(
        section.children(
            x.failure
                .as_ref()
                .map(|f| Code::new("story-failure", "Failure", f.clone())),
        ),
    )
}

fn diff_block(d: &StoryData) -> Option<Section> {
    if let Some(why) = &d.unread {
        return Some(Section::new("Diff").child(layout::said(
            Work::Failed,
            format!("The changes of the story did not load: {why}"),
        )));
    }
    if d.stat.is_empty() && d.diff.is_empty() {
        return None;
    }
    let total = d.diff.lines().count();
    let shown: Vec<&str> = d.diff.lines().take(DIFF_LINES).collect();
    let more = total.saturating_sub(DIFF_LINES);
    let mut section = Section::new("Diff");
    if !d.stat.is_empty() {
        section = section.child(Code::new("story-stat", "Changed files", d.stat.clone()));
    }
    section = section.child(Code::new("story-diff", "Diff", shown.join("\n")).diff());
    if more > 0 {
        section = section.child(
            layout::line(Gap::Small)
                .child(Text::meta(format!(
                    "{more} more lines are not shown. Copy takes the whole diff."
                )))
                .child(CopyButton::new("story-diff-all", d.diff.clone())),
        );
    }
    Some(section)
}

fn log_block(d: &StoryData) -> Option<Section> {
    if d.get.log.is_empty() {
        return None;
    }
    let (skipped, last) = last_lines(&d.get.log, LOG_LINES);
    let older = (skipped > 0).then(|| Text::meta(format!("{skipped} older lines are not shown.")));
    Some(
        Section::new("Log")
            .children(older)
            .child(lines("story-log", "Log", last)),
    )
}

fn results_block(s: &Story) -> Option<Section> {
    if s.results.is_empty() {
        return None;
    }
    Some(
        Section::new("Results")
            .count(s.results.len())
            .children(s.results.iter().map(|r| {
                Text::mono(match &r.commit {
                    Some(c) => format!("{}: {} ({c})", r.at, r.result),
                    None => format!("{}: {}", r.at, r.result),
                })
            })),
    )
}

impl Render for StoryScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ensure_form(window, cx);
        let (product, id) = (self.product(), self.id.clone());
        let entity = cx.entity();
        let retry =
            move |_: &mut Window, cx: &mut App| entity.update(cx, |this, cx| this.reload(cx));
        let reload = retry.clone();
        let root = detail::frame()
            .debug_selector(|| "story-screen".into())
            .on_mouse_down(MouseButton::Right, move |e, _, cx| {
                menus::request(cx, Target::Story(product.clone(), id.clone()), e.position)
            })
            .child(
                Header::new(format!("Story {}", self.id)).action(
                    Button::quiet("story-reload", "Reload")
                        .small()
                        .on_press(reload),
                ),
            );
        let Some(d) = self.data.value().cloned() else {
            return root.child(detail::not_loaded(&self.data, "the story", retry));
        };
        let stale = detail::stale(&self.data, &self.core, cx, retry);
        let page = self.page(&d, cx);
        root.children(stale.map(|n| layout::inset().child(n)))
            .child(detail::body("story-scroll", "Story", page))
            .child(self.confirm_dialog(&d, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::{Pending, approval, as_a, last_lines, pending_lines, spoken};
    use agentsi_proto::story_api::{Story, StoryConfig};

    #[test]
    fn a_story_reads_as_a_sentence() {
        for (who, line) in [
            ("owner", "As an owner,"),
            ("developer", "As a developer,"),
            ("user of the app", "As a user of the app,"),
            ("hourly worker", "As an hourly worker,"),
            ("UX designer", "As a UX designer,"),
            ("HR lead", "As an HR lead,"),
            ("an admin", "As an admin,"),
            ("the PM", "As the PM,"),
        ] {
            assert_eq!(as_a(who), line);
        }
        assert_eq!(spoken("not_implemented"), "not implemented");
        assert_eq!(approval("changes_requested"), "changes requested");
        assert_eq!(approval("pending"), "waits for your approval");
    }

    fn story() -> Story {
        serde_json::from_value(serde_json::json!({
            "id": "S001", "type": "story", "slug": "filter-mail", "title": "Filter mail", "owner_role": "dev",
            "status": "not_implemented", "approval": "approved", "proposed_by": "pm",
            "created_at": "2026-10-01T10:00:00.000Z", "updated_at": "2026-10-01T10:00:00.000Z"
        }))
        .unwrap()
    }

    #[test]
    fn the_run_confirm_names_the_branch_and_the_budget() {
        let config = StoryConfig {
            repo: "/r".into(),
            test: "t {files}".into(),
            gate: vec![],
            budget_usd: 2.0,
        };
        let (title, lines) = pending_lines(&Pending::Run, &story(), Some(&config));
        assert_eq!(title, "Start the story session");
        assert_eq!(
            lines[0],
            "A worktree on story/S001-filter-mail from the main branch."
        );
        assert_eq!(lines[2], "Each Claude session stops at USD 2.00.");
        let (_, reject) = pending_lines(&Pending::Reject { force: true }, &story(), None);
        assert_eq!(reject[0], "Stop the session that still runs.");
    }

    #[gpui::test]
    fn a_story_action_goes_to_the_core(cx: &mut gpui::TestAppContext) {
        use crate::model::test_core::{methods, test_core};
        use gpui_kit::AppContext as _;
        cx.update(agentsi_ui::init);
        let mut t = test_core(cx);
        let core = t.core.clone();
        let screen = cx.new(|cx| super::StoryScreen::new("demo".into(), "S001".into(), core, cx));
        assert_eq!(
            methods(&mut t.sent),
            ["story.get", "story.config", "story.review"]
        );
        screen.update(cx, |s, cx| s.act("approve", cx));
        assert!(methods(&mut t.sent).is_empty(), "the delay comes first");
        cx.executor().advance_clock(crate::delayed::DELAY);
        cx.run_until_parked();
        assert_eq!(methods(&mut t.sent), ["story.approve"]);
    }

    #[test]
    fn the_log_keeps_its_last_lines() {
        let (skipped, lines) = last_lines("a\nb\nc", 2);
        assert_eq!(
            (skipped, lines),
            (1, vec!["b".to_string(), "c".to_string()])
        );
    }

    fn request(other: &mut std::os::unix::net::UnixStream) -> Option<serde_json::Value> {
        other.set_nonblocking(true).unwrap();
        loop {
            let f = agentsi_proto::frame::read_frame(other).ok().flatten()?;
            let v: serde_json::Value = serde_json::from_slice(&f.payload).ok()?;
            if !["story.get", "story.config", "story.review"]
                .contains(&v["method"].as_str().unwrap_or_default())
            {
                return Some(v);
            }
        }
    }

    fn screen(
        cx: &mut gpui::TestAppContext,
    ) -> (
        gpui::Entity<super::StoryScreen>,
        std::os::unix::net::UnixStream,
        &mut gpui::VisualTestContext,
    ) {
        use gpui_kit::AppContext as _;
        cx.update(agentsi_ui::init);
        let (end, other) = std::os::unix::net::UnixStream::pair().unwrap();
        let core = cx.new(|_| {
            crate::model::CoreState::new(std::sync::Arc::new(crate::link::Link::for_tests(end)))
        });
        let (screen, cx) = cx.add_window_view(|_, cx| {
            super::StoryScreen::new("demo".into(), "S001".into(), core, cx)
        });
        (screen, other, cx)
    }

    #[gpui::test]
    fn changes_opens_a_form_and_the_rewrite_box_reaches_the_confirm_and_the_call(
        cx: &mut gpui::TestAppContext,
    ) {
        let (screen, mut other, cx) = screen(cx);
        screen.update(cx, |s, cx| s.act("changes", cx));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let text = screen.read_with(cx, |s, _| s.form.as_ref().expect("a form").text.clone());
        text.update_in(cx, |t, w, cx| t.set_value("Add a test", w, cx));
        screen.update(cx, |s, cx| {
            s.form.as_mut().unwrap().rewrite = true;
            s.submit_form(cx);
        });
        assert!(request(&mut other).is_none(), "the Confirm comes first");
        assert_eq!(
            screen.read_with(cx, |s, _| s.pending.clone()),
            Some(Pending::Changes {
                note: "Add a test".into(),
                rewrite: true
            })
        );
        screen.update(cx, |s, cx| s.confirm(cx));
        let r = request(&mut other).expect("story.changes");
        assert_eq!(r["method"], "story.changes");
        assert_eq!(r["params"]["rewrite"], true);
        assert_eq!(r["params"]["note"], "Add a test");
    }

    #[gpui::test]
    fn archive_restore_and_record_a_merge_call_their_methods(cx: &mut gpui::TestAppContext) {
        let (screen, mut other, cx) = screen(cx);
        screen.update(cx, |s, cx| s.act("archive", cx));
        let r = request(&mut other).unwrap();
        assert_eq!(r["method"], "archive.archive");
        assert_eq!(
            r["params"],
            serde_json::json!({"product": "demo", "kind": "story", "id": "S001"})
        );
        screen.update(cx, |s, _| s.busy = false);
        screen.update(cx, |s, cx| s.act("restore", cx));
        assert_eq!(request(&mut other).unwrap()["method"], "archive.restore");
        screen.update(cx, |s, _| s.busy = false);

        screen.update(cx, |s, cx| s.act("merge", cx));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let text = screen.read_with(cx, |s, _| s.form.as_ref().unwrap().text.clone());
        text.update_in(cx, |t, w, cx| t.set_value("abc123", w, cx));
        screen.update(cx, |s, cx| {
            s.form.as_mut().unwrap().changed = true;
            s.submit_form(cx);
        });
        let r = request(&mut other).unwrap();
        assert_eq!(r["method"], "story.result");
        assert_eq!(
            r["params"],
            serde_json::json!({"product": "demo", "id": "S001", "kind": "merged_changed", "commit": "abc123"})
        );
    }

    #[gpui::test]
    fn a_rejected_proposal_goes_after_the_delay_and_undo_takes_it_back(
        cx: &mut gpui::TestAppContext,
    ) {
        let (screen, mut other, cx) = screen(cx);
        screen.update(cx, |s, cx| s.act("discard", cx));
        screen.update(cx, |s, cx| crate::delayed::undo(&s.key(), cx));
        cx.executor().advance_clock(crate::delayed::DELAY);
        cx.run_until_parked();
        assert!(request(&mut other).is_none());
        screen.update(cx, |s, cx| s.act("discard", cx));
        cx.executor().advance_clock(crate::delayed::DELAY);
        cx.run_until_parked();
        assert_eq!(request(&mut other).unwrap()["method"], "story.discard");
    }

    #[test]
    #[ignore = "writes images"]
    fn shots_of_work_story() {
        use super::{StoryData, StoryScreen};
        use gpui_kit::AppContext as _;
        fn data(approval: &str, actions: &[&str], session: bool) -> StoryData {
            let mut s = serde_json::json!({
                "id": "S001", "type": "story", "slug": "filter-mail",
                "title": "Filter the mail of the team by the project that it is about",
                "owner_role": "dev", "status": "not_implemented", "approval": approval,
                "proposed_by": "pm", "created_at": "2026-10-01T10:00:00.000Z",
                "updated_at": "2026-10-01T10:00:00.000Z", "as_a": "owner",
                "i_want": "to see only the mail of one project",
                "so_that": "I do not miss the mail that matters",
                "criteria": [{"given": "two projects with mail", "when": "I choose one",
                    "then": "only its mail shows", "checks": "bubblewrap",
                    "test": "tests/filter_of_the_mail_by_project.rs"}]
            });
            if session {
                s["session"] = serde_json::json!({
                    "state": "ready", "attempts": 2,
                    "branch": "story/S001-filter-mail-by-the-project-that-it-is-about",
                    "worktree": "/home/x/.local/state/agentsi/worktrees/demo/S001",
                    "tests_commit": "1a2b3c4d5e6f7a8b9c0d", "failure": null, "stop": null,
                    "final_commit": "9f8e7d6c5b4a39281706", "base": "main", "log": "", "started_at": "2026-10-01T10:00:00.000Z"
                });
            }
            let diff = "diff --git a/src/mail.rs b/src/mail.rs\n@@ -1,3 +1,4 @@\n fn send() {\n-    queue.push(r);\n+    queue.push(r)?;\n+    log(r);\n }\n";
            let get = serde_json::json!({
                "story": s, "actions": actions, "archived": false, "markdown": "",
                "log": if session { "09:00 QA wrote the tests\n09:12 Dev did the work" } else { "" }
            });
            StoryData {
                unread: None,
                get: serde_json::from_value(get).expect("a story"),
                config: None,
                stat: if session {
                    "src/mail.rs | 3 ++-".into()
                } else {
                    String::new().into()
                },
                diff: if session {
                    diff.to_string().into()
                } else {
                    String::new().into()
                },
            }
        }
        fn view(
            reads: Vec<Result<StoryData, String>>,
            act: Option<&'static str>,
            cx: &mut gpui_kit::App,
        ) -> (gpui_kit::AnyView, std::os::unix::net::UnixStream) {
            let (core, end) = crate::shots::core(cx);
            let screen = cx.new(|cx| StoryScreen::new("demo".into(), "S001".into(), core, cx));
            screen.update(cx, |s, cx| {
                for d in reads {
                    s.data.settle(d.map(std::rc::Rc::new));
                }
                if let Some(a) = act {
                    s.act(a, cx);
                }
            });
            (screen.into(), end)
        }
        let pending = || data("pending", &["approve", "changes", "discard"], false);
        let ready = || data("approved", &["accept", "reject"], true);
        crate::shots::take("story", |_, cx| view(vec![Ok(pending())], None, cx));
        crate::shots::take("story-undo", |_, cx| {
            view(vec![Ok(pending())], Some("approve"), cx)
        });
        crate::shots::take("story-session", |_, cx| view(vec![Ok(ready())], None, cx));
        crate::shots::take("story-confirm", |_, cx| {
            view(vec![Ok(ready())], Some("accept"), cx)
        });
        crate::shots::take("story-changes", |_, cx| {
            view(vec![Ok(pending())], Some("changes"), cx)
        });
        crate::shots::take("story-loading", |_, cx| view(vec![], None, cx));
        crate::shots::take("story-error", |_, cx| {
            view(vec![Err("No story S001.".into())], None, cx)
        });
        crate::shots::take("story-stale", |_, cx| {
            view(
                vec![Ok(pending()), Err("The core did not answer.".into())],
                None,
                cx,
            )
        });
    }
}
