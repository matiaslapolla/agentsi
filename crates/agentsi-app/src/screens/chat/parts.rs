//! The components that an agent shows with the tool `show`, and the ones that older conversations
//! have. A component keeps the ids and the small data that the agent gave. It reads the things of
//! the project from the core, so it always says what is true now.
//!
//! No component runs code of an agent, opens a file of it with another program or loads something
//! from the network.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use agentsi_proto::Method;
use agentsi_proto::desk_api::{MinutesDetail, MinutesGet, MinutesGetParams};
use agentsi_proto::permission_api::{FileChange, ThreadsChanges, ThreadsChangesResult};
use agentsi_proto::show_api::{ChartKind, Check, CheckState, PlanStatus, PlanStep, Question, View};
use agentsi_proto::story_api::{
    StoryGet, StoryGetResult, StoryIdParams, StoryReview, StoryReviewResult,
};
use agentsi_proto::threads_api::{
    Attachment, Message, ThreadEntry, ThreadIdParams, ThreadItem, ThreadsItem, ThreadsItemParams,
    ThreadsSend, ThreadsSendParams,
};
use agentsi_proto::ticket_api::{Ticket, TicketGet, TicketGetParams, TicketState};
use agentsi_ui::kit::{self, Decision, Gap, Object, ObjectBlock, Verdict, Work, layout};
use gpui_kit::*;

use super::ChatScreen;
use super::rows::count;
use crate::delayed::{self, Dispatch};
use crate::link::CallError;
use crate::nav::{Nav, Runs};
use crate::screens::ScreenSpec;
use crate::screens::detail::Fetch;
use crate::verdicts;

/// The most bytes of a file that a conversation shows.
const FILE_MAX: u64 = 200_000;

/// What the components read, by the name of the thing.
#[derive(Default)]
pub(super) struct Parts {
    stories: HashMap<String, Fetch<Box<StoryGetResult>>>,
    reviews: HashMap<String, Fetch<Box<StoryReviewResult>>>,
    tickets: HashMap<String, Fetch<Ticket>>,
    minutes: HashMap<String, Fetch<Box<MinutesDetail>>>,
    changes: HashMap<String, Fetch<Box<ThreadsChangesResult>>>,
    /// The text of a file or of an old page, once the owner opened it.
    texts: HashMap<i64, Fetch<String>>,
    /// The reads that are out, or done. A key starts with the kind of the data that ends it.
    asked: HashSet<String>,
    /// The options that the owner chose, by the item and then by the question.
    picked: HashMap<i64, Vec<HashSet<usize>>>,
    /// The questions whose answer went to the core.
    sent: HashSet<i64>,
}

impl Parts {
    /// The data of `kind` changed, or all of it. The next draw reads what is in view. True when
    /// something was read.
    pub(super) fn reread(&mut self, kind: Option<&str>) -> bool {
        let before = self.asked.len();
        self.asked
            .retain(|k| kind.is_some_and(|kind| !k.starts_with(kind)));
        self.asked.len() != before
    }

    /// True for the first answer to the question `seq`.
    pub(super) fn sent_once(&mut self, seq: i64) -> bool {
        self.sent.insert(seq)
    }

    /// The answer to the question `seq` did not go, so the owner can choose again.
    pub(super) fn take_back(&mut self, seq: i64) {
        self.sent.remove(&seq);
        self.picked.remove(&seq);
    }

    /// The run ended and nothing waits. A question with no message after it is open again.
    pub(super) fn reopen(&mut self) -> bool {
        let had = !self.sent.is_empty();
        self.sent.clear();
        had
    }

    /// The changes of the work copy, which the screen reads at the end of each run.
    pub(super) fn take_changes(
        &mut self,
        thread: &str,
        result: Result<ThreadsChangesResult, String>,
    ) {
        self.asked.insert(format!("threads:{thread}"));
        self.changes
            .entry(thread.to_string())
            .or_default()
            .settle(result.map(Box::new));
    }
}

type Slot<T> = fn(&mut Parts) -> &mut HashMap<String, Fetch<Box<T>>>;

fn title(id: usize, name: impl Into<SharedString>, object: Object) -> ObjectBlock {
    ObjectBlock::new(("view", id), name, object)
}

fn check_work(state: CheckState) -> (Work, &'static str) {
    match state {
        CheckState::Passed => (Work::Done, "passed"),
        CheckState::Failed => (Work::Failed, "failed"),
        CheckState::Running => (Work::Running, "running"),
        CheckState::Skipped => (Work::Idle, "skipped"),
    }
}

fn ticket_work(state: TicketState) -> Work {
    match state {
        TicketState::Open => Work::Idle,
        TicketState::Waiting => Work::NeedsYou,
        TicketState::Done => Work::Done,
        TicketState::Dropped => Work::Idle,
    }
}

fn story_work(s: &StoryGetResult) -> Work {
    let session = s.story.session.as_ref().map(|x| x.state.as_str());
    match (session, s.story.status.as_str(), s.story.approval.as_str()) {
        (Some("ready"), ..) => Work::NeedsYou,
        (Some("failed"), ..) => Work::Failed,
        (Some(_), ..) => Work::Running,
        (None, "implemented", _) => Work::Done,
        (None, _, "pending") => Work::NeedsYou,
        _ => Work::Idle,
    }
}

/// The text of a plan, for the owner to change.
fn plan_text(steps: &[PlanStep]) -> String {
    let lines: Vec<String> = steps
        .iter()
        .enumerate()
        .map(|(i, s)| format!("{}. {}", i + 1, s.text))
        .collect();
    format!("Change the plan to this:\n{}", lines.join("\n"))
}

/// The answers as a message. With one question, the message is the answer.
fn answers(questions: &[Question], picked: &[HashSet<usize>]) -> String {
    let line = |q: &Question, picks: &HashSet<usize>| {
        let mut at: Vec<usize> = picks.iter().copied().collect();
        at.sort_unstable();
        let names: Vec<&str> = at
            .iter()
            .filter_map(|i| q.options.get(*i).map(String::as_str))
            .collect();
        names.join(", ")
    };
    match questions {
        [one] => picked.first().map_or_else(String::new, |p| line(one, p)),
        all => all
            .iter()
            .zip(picked)
            .map(|(q, p)| format!("{}\n{}", q.text, line(q, p)))
            .collect::<Vec<_>>()
            .join("\n\n"),
    }
}

/// Reads a text file of the folder of the project, or says why it cannot show here.
fn read_text(folder: PathBuf, path: String) -> Result<String, String> {
    let root = folder
        .canonicalize()
        .map_err(|_| "The folder of the project is not here.".to_string())?;
    let file = root
        .join(&path)
        .canonicalize()
        .map_err(|_| format!("{path} is not there any more."))?;
    // A link can leave the project.
    if !file.starts_with(&root) || !file.is_file() {
        return Err(format!("{path} is not a file of the project."));
    }
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    if size > FILE_MAX {
        return Err(format!("{path} is too large to show here."));
    }
    let bytes = std::fs::read(&file).map_err(|e| e.to_string())?;
    String::from_utf8(bytes).map_err(|_| format!("{path} is no text."))
}

impl ChatScreen {
    /// Asks the core for `key` one time, and puts the answer in its slot.
    fn want<M: Method + 'static>(
        &mut self,
        kind: &str,
        key: &str,
        params: &M::Params,
        slot: Slot<M::Result>,
        cx: &mut Context<Self>,
    ) where
        M::Result: 'static,
    {
        if !self.parts.asked.insert(format!("{kind}:{key}")) {
            return;
        }
        slot(&mut self.parts).entry(key.to_string()).or_default();
        let call = self.core.read(cx).link.call::<M>(params);
        let key = key.to_string();
        cx.spawn(async move |this, cx| {
            let result: Result<M::Result, CallError> = call.await;
            let _ = this.update(cx, |this, cx| {
                slot(&mut this.parts)
                    .entry(key)
                    .or_default()
                    .settle(result.map(Box::new).map_err(|e| e.to_string()));
                this.cards_changed(cx);
            });
        })
        .detach();
    }

    /// What a component shows while its thing loads, or when it did not.
    fn missing<T>(&self, fetch: Option<&Fetch<T>>, key: String, cx: &Context<Self>) -> Object {
        match fetch.and_then(|f| f.error()) {
            Some(why) => Object::failed(
                why.to_string(),
                self.press(cx, move |this, _, cx| {
                    this.parts.asked.remove(&key);
                    this.cards_changed(cx);
                }),
            ),
            None => Object::Loading,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn view(
        &mut self,
        e: &ThreadEntry,
        view: &View,
        checked: &[u32],
        html_len: Option<u64>,
        _last: bool,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let seq = e.seq;
        let id = seq as usize;
        match view {
            View::Question { questions } => self.question(seq, questions, cx),
            View::Plan { title: name, steps } => self.plan(seq, name.as_deref(), steps, cx),
            View::Changes { story: Some(story) } | View::Diff { story_id: story } => {
                self.story_changes(id, story, cx)
            }
            View::Changes { story: None } => self.own_changes(id, cx),
            View::Checks {
                title: name,
                checks,
            } => self.checks(id, name, checks, cx),
            View::Decisions { ids } => self.decisions(ids, cx),
            View::Story { id: story } => self.story(id, story, cx),
            View::Tickets { ids } => self.tickets(id, ids, cx),
            View::Table {
                title: name,
                columns,
                rows,
            } => {
                let text = |c: &String| SharedString::from(c.clone());
                let tabs: Vec<String> = std::iter::once(columns)
                    .chain(rows)
                    .map(|r| r.join("\t"))
                    .collect();
                let object = Object::Table {
                    columns: columns.iter().map(text).collect(),
                    rows: rows.iter().map(|r| r.iter().map(text).collect()).collect(),
                };
                title(id, name.clone(), object)
                    .copies(tabs.join("\n"))
                    .into_any_element()
            }
            View::Chart {
                chart,
                title: name,
                labels,
                values,
            } => {
                let points: Vec<_> = labels
                    .iter()
                    .map(|l| SharedString::from(l.clone()))
                    .zip(values.iter().copied())
                    .collect();
                let copy: Vec<String> = labels
                    .iter()
                    .zip(values)
                    .map(|(l, v)| format!("{l}\t{v}"))
                    .collect();
                let object = match chart {
                    ChartKind::Line | ChartKind::Area => Object::Trend(points),
                    // The length of a bar reads better than an angle.
                    ChartKind::Bar | ChartKind::Pie => Object::Chart(points),
                };
                title(id, name.clone(), object)
                    .copies(copy.join("\n"))
                    .into_any_element()
            }
            View::File { path, title: name } => {
                let folder = self.folder(cx);
                let file = path.clone();
                let read = move || match folder {
                    Some(folder) => read_text(folder, file),
                    None => Err("The project has no folder.".into()),
                };
                let shown = name.clone().unwrap_or_else(|| path.clone());
                let block = title(id, shown, Object::Own(kit::Icon::File));
                let block = if name.is_some() {
                    block.note(path.clone())
                } else {
                    block
                };
                let button = "Show the file";
                self.with_text(seq, block, path.clone(), button, cx, move |_, cx| {
                    cx.background_spawn(async move { read() })
                })
            }
            // ---- The components of a version before 0.3.0 ----
            View::Priorities { minutes_id } => self.priorities(id, minutes_id, cx),
            View::Checklist { title: name, items } => {
                let items = items.iter().enumerate().map(|(i, t)| {
                    let work = if checked.contains(&(i as u32)) {
                        Work::Done
                    } else {
                        Work::Idle
                    };
                    (work, SharedString::from(t.clone()))
                });
                title(id, name.clone(), Object::Parts(items.collect())).into_any_element()
            }
            View::Page { title: name, .. } => {
                let note = html_len.map_or_else(String::new, |n| format!("{n} characters of HTML"));
                let block = title(id, name.clone(), Object::Own(kit::Icon::File)).note(note);
                let thread = self.thread.clone();
                let button = "Show the source";
                self.with_text(seq, block, "HTML".into(), button, cx, move |this, cx| {
                    let params = ThreadsItemParams { thread, seq };
                    let call = this.core.read(cx).link.call::<ThreadsItem>(&params);
                    cx.background_spawn(async move {
                        match call.await.map_err(|e| e.to_string())?.entry.item {
                            ThreadItem::View {
                                view: View::Page { html, .. },
                                ..
                            } => Ok(html),
                            _ => Err("The page is not there.".into()),
                        }
                    })
                })
            }
        }
    }

    /// The folder that the agent works in: its copy, or the project.
    fn folder(&self, cx: &App) -> Option<PathBuf> {
        if let Some(work) = self.row(cx).and_then(|t| t.work.as_ref()) {
            return Some(PathBuf::from(&work.path));
        }
        let core = self.core.read(cx);
        let path = core.product(&self.product)?.path.as_deref()?;
        Some(PathBuf::from(crate::format::expand_home(path)))
    }

    /// A component with a long text behind a button. The text shows as text: nothing opens it or
    /// runs it.
    fn with_text(
        &mut self,
        seq: i64,
        block: ObjectBlock,
        name: String,
        button: &'static str,
        cx: &mut Context<Self>,
        read: impl FnOnce(&mut Self, &mut Context<Self>) -> Task<Result<String, String>>
        + Clone
        + 'static,
    ) -> AnyElement {
        let id = seq as usize;
        let open = self.parts.texts.get(&seq);
        let shown = match open.map(|f| (f.value(), f.error())) {
            None => None,
            Some((Some(text), _)) => {
                Some(kit::Code::new(("text", id), name, text.clone()).into_any_element())
            }
            Some((None, Some(why))) => {
                Some(layout::said(Work::Failed, why.to_string()).into_any_element())
            }
            Some((None, None)) => Some(
                kit::Notice::loading(("text-loads", id), "Loading")
                    .inline()
                    .into_any_element(),
            ),
        };
        let is_open = open.is_some();
        let press = self.press(cx, move |this, _, cx| {
            if this.parts.texts.remove(&seq).is_none() {
                this.parts.texts.insert(seq, Fetch::default());
                let task = read.clone()(this, cx);
                cx.spawn(async move |this, cx| {
                    let result = task.await;
                    let _ = this.update(cx, |this, cx| {
                        if let Some(f) = this.parts.texts.get_mut(&seq) {
                            f.settle(result);
                            this.cards_changed(cx);
                        }
                    });
                })
                .detach();
            }
            this.cards_changed(cx);
        });
        block
            .child(
                layout::line(Gap::Small).child(
                    kit::Button::secondary(
                        ("show-text", id),
                        if is_open { "Hide" } else { button },
                    )
                    .small()
                    .on_press(press),
                ),
            )
            .children(shown)
            .into_any_element()
    }

    fn question(&mut self, seq: i64, questions: &[Question], cx: &mut Context<Self>) -> AnyElement {
        let id = seq as usize;
        let closed = self.answered(seq) || self.parts.sent.contains(&seq);
        let none = vec![HashSet::new(); questions.len()];
        let picked = self.parts.picked.get(&seq).unwrap_or(&none).clone();
        // One question with one answer needs no second press.
        let at_once = matches!(questions, [q] if !q.multi);
        let all: Vec<Question> = questions.to_vec();
        let parts = questions.iter().enumerate().map(|(n, q)| {
            let rows = q.options.iter().enumerate().map(|(i, o)| {
                let chosen = picked[n].contains(&i);
                let row = kit::Row::new(("option", i), o.clone())
                    .status(if chosen { Work::Done } else { Work::Idle })
                    .selected(chosen);
                if closed {
                    return row.disabled(true);
                }
                let (all, multi) = (all.clone(), q.multi);
                row.on_open(self.press(cx, move |this, _, cx| {
                    let picks = this
                        .parts
                        .picked
                        .entry(seq)
                        .or_insert_with(|| vec![HashSet::new(); all.len()]);
                    let had = picks[n].contains(&i);
                    if !multi {
                        picks[n].clear();
                    }
                    if had {
                        picks[n].remove(&i);
                    } else {
                        picks[n].insert(i);
                    }
                    if at_once {
                        let text = answers(&all, picks);
                        if !text.is_empty() && this.parts.sent_once(seq) {
                            this.reply(Some(seq), text, cx);
                        }
                    }
                    this.cards_changed(cx);
                }))
            });
            layout::column(Gap::Tight)
                .child(kit::Text::ui(q.text.clone()).strong())
                .children(q.multi.then(|| kit::Text::meta("You can choose several.")))
                .child(kit::Rows::new(("options", n), q.text.clone()).rows(rows))
        });
        let parts: Vec<_> = parts.collect();
        let ready = picked.iter().all(|p| !p.is_empty());
        let send = (!closed && !at_once).then(|| {
            let all = all.clone();
            layout::line(Gap::Small).child(
                kit::Button::primary(("send-answers", id), "Send the answers")
                    .small()
                    .disabled(!ready)
                    .on_press(self.press(cx, move |this, _, cx| {
                        let picks = this.parts.picked.get(&seq).cloned().unwrap_or_default();
                        if this.parts.sent_once(seq) {
                            this.reply(Some(seq), answers(&all, &picks), cx);
                            this.cards_changed(cx);
                        }
                    })),
            )
        });
        let hint = if closed {
            "You answered."
        } else {
            "You can also write your own answer."
        };
        let name = match questions.len() {
            1 => "A question for you".to_string(),
            n => format!("{n} questions for you"),
        };
        title(id, name, Object::Own(kit::Icon::Message))
            .children(parts)
            .children(send)
            .child(kit::Text::meta(hint))
            .into_any_element()
    }

    pub(super) fn plan_key(&self, seq: i64) -> String {
        format!("plan:{}:{seq}", self.thread)
    }

    fn plan(
        &mut self,
        seq: i64,
        name: Option<&str>,
        steps: &[PlanStep],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = seq as usize;
        let parts = steps.iter().map(|s| {
            let work = match s.status {
                PlanStatus::Todo => Work::Idle,
                PlanStatus::Doing => Work::Running,
                PlanStatus::Done => Work::Done,
            };
            (work, SharedString::from(s.text.clone()))
        });
        let done = steps
            .iter()
            .filter(|s| s.status == PlanStatus::Done)
            .count();
        let block = title(
            id,
            name.unwrap_or("Plan").to_string(),
            Object::Parts(parts.collect()),
        )
        .note(format!("{done} of {}", steps.len()));
        // A plan that started, an answer or a newer plan closes the question.
        let newer = self.items.iter().rev().any(|e| {
            e.seq > seq
                && matches!(
                    e.item,
                    ThreadItem::View {
                        view: View::Plan { .. },
                        ..
                    }
                )
        });
        let started = steps.iter().any(|s| s.status != PlanStatus::Todo);
        let key = self.plan_key(seq);
        // A yes that waits keeps its Undo.
        let waits = delayed::shared(cx).read(cx).can_undo(&key);
        if !waits && (newer || started || self.answered(seq)) {
            return block.into_any_element();
        }
        let which = name.map_or_else(String::new, |n| format!(" \"{n}\""));
        let (link, thread) = (self.core.read(cx).link.clone(), self.thread.clone());
        let send: Dispatch = std::rc::Rc::new(move |verdict, cx: &mut App| {
            let text = match verdict {
                Verdict::Approve => format!("I approve the plan{which}. Go on with it."),
                Verdict::Reject => format!("I do not want the plan{which}. Do not start it."),
            };
            let call = link.call::<ThreadsSend>(&ThreadsSendParams {
                thread: thread.clone(),
                message: Message {
                    text,
                    attachments: Vec::<Attachment>::new(),
                },
            });
            cx.background_spawn(async move { call.await.map(|_| ()).map_err(|e| e.to_string()) })
        });
        let text = plan_text(steps);
        let decide = delayed::block(
            ("plan", id),
            "Do you approve this plan?",
            key,
            Decision::Pending,
            send,
            cx,
        );
        let change = kit::Button::quiet(("change-plan", id), "Change it")
            .small()
            .with_icon(kit::Icon::Edit)
            .on_press(self.press(cx, move |this, window, cx| {
                this.write(text.clone(), window, cx)
            }));
        block
            .child(decide)
            .child(layout::line(Gap::Small).child(change))
            .into_any_element()
    }

    fn own_changes(&mut self, id: usize, cx: &mut Context<Self>) -> AnyElement {
        let thread = self.thread.clone();
        self.want::<ThreadsChanges>(
            "threads",
            &thread,
            &ThreadIdParams {
                thread: thread.clone(),
            },
            |p| &mut p.changes,
            cx,
        );
        let fetch = self.parts.changes.get(&thread);
        let Some(r) = fetch.and_then(|f| f.value()) else {
            let object = self.missing(fetch, format!("threads:{thread}"), cx);
            return title(id, "Changes of this chat", object).into_any_element();
        };
        let (mut added, mut removed) = (0, 0);
        let rows: Vec<Vec<SharedString>> = r
            .files
            .iter()
            .map(|f| {
                added += f.added.unwrap_or(0);
                removed += f.removed.unwrap_or(0);
                let word = match f.change {
                    FileChange::Added => "new",
                    FileChange::Changed => "changed",
                    FileChange::Deleted => "deleted",
                    FileChange::Renamed => "renamed",
                };
                vec![
                    f.path.clone().into(),
                    word.into(),
                    lines(f.added, f.removed).into(),
                ]
            })
            .collect();
        if rows.is_empty() {
            return title(id, "Changes of this chat", Object::Own(kit::Icon::File))
                .child(kit::Text::ui("Nothing is changed now.").quiet())
                .into_any_element();
        }
        let spec = ScreenSpec::changes(&self.product, &self.thread);
        let object = Object::Table {
            columns: ["File", "Change", "Lines"].map(SharedString::from).to_vec(),
            rows,
        };
        title(id, count(r.files.len(), "changed file"), object)
            .note(format!("+{added} -{removed}"))
            .on_open(move |_, cx| Nav::open(cx, spec.clone()))
            .into_any_element()
    }

    fn story_changes(&mut self, id: usize, story: &str, cx: &mut Context<Self>) -> AnyElement {
        let params = StoryIdParams {
            product: self.product.clone(),
            id: story.to_string(),
        };
        self.want::<StoryReview>("stories:review", story, &params, |p| &mut p.reviews, cx);
        let fetch = self.parts.reviews.get(story);
        let spec = ScreenSpec::story(&self.product, story);
        let object = match fetch.and_then(|f| f.value()) {
            Some(r) if r.diff.trim().is_empty() => {
                return title(
                    id,
                    format!("Changes of {story}"),
                    Object::Own(kit::Icon::File),
                )
                .on_open(move |_, cx| Nav::open(cx, spec.clone()))
                .child(kit::Text::ui("The branch of the story has no change.").quiet())
                .into_any_element();
            }
            // The story screen has the whole diff.
            Some(r) => Object::Diff(first_lines(&r.diff, 400).into()),
            None => self.missing(fetch, format!("stories:review:{story}"), cx),
        };
        title(id, format!("Changes of {story}"), object)
            .on_open(move |_, cx| Nav::open(cx, spec.clone()))
            .into_any_element()
    }

    fn checks(&self, id: usize, name: &str, checks: &[Check], cx: &Context<Self>) -> AnyElement {
        let rows = checks.iter().enumerate().map(|(i, c)| {
            let (work, word) = check_work(c.state);
            let row = kit::Row::new(("check", i), c.name.clone())
                .status(work)
                .note(word);
            match c.link.clone() {
                // The owner sees where the link goes before the browser opens it.
                Some(link) if link.starts_with("https://") => row
                    .detail(link.clone())
                    .on_open(move |_, cx| cx.open_url(&link)),
                _ => row,
            }
        });
        let failed: Vec<&str> = checks
            .iter()
            .filter(|c| c.state == CheckState::Failed)
            .map(|c| c.name.as_str())
            .collect();
        let passed = checks
            .iter()
            .filter(|c| c.state == CheckState::Passed)
            .count();
        let fix = (!failed.is_empty()).then(|| {
            let text = format!(
                "These checks failed: {}. Find out why, and fix them.",
                failed.join(", ")
            );
            layout::line(Gap::Small).child(
                kit::Button::secondary(("fix", id), "Ask to fix them")
                    .small()
                    .on_press(self.press(cx, move |this, window, cx| {
                        this.write(text.clone(), window, cx)
                    })),
            )
        });
        title(id, name.to_string(), Object::Own(kit::Icon::Check))
            .note(format!("{passed} of {} passed", checks.len()))
            .child(kit::Rows::new(("checks", id), name.to_string()).rows(rows))
            .children(fix)
            .into_any_element()
    }

    /// The decisions with these ids. The core has their words, so an agent cannot change what the
    /// owner approves.
    fn decisions(&mut self, ids: &[i64], cx: &mut Context<Self>) -> AnyElement {
        let verdicts = verdicts::shared(&self.core, cx);
        let blocks: Vec<AnyElement> = ids
            .iter()
            .map(|id| {
                let known = verdicts.update(cx, |v, cx| v.get(&self.product, *id, cx).cloned());
                let why = verdicts.read(cx).missing(*id).cloned();
                if let (None, Some(why)) = (&known, why) {
                    let (id, verdicts) = (*id, verdicts.clone());
                    return kit::Notice::error(
                        ("decision-missing", id as usize),
                        format!("Decision {id} did not load"),
                        why,
                        move |_, cx| verdicts.update(cx, |v, cx| v.retry(id, cx)),
                    )
                    .inline()
                    .into_any_element();
                }
                let Some(d) = known else {
                    return kit::Notice::loading(
                        ("decision", *id as usize),
                        "Loading the decision",
                    )
                    .inline()
                    .into_any_element();
                };
                let status = d.status.clone().unwrap_or_default();
                self.decision(
                    *id,
                    &d.text,
                    d.why.as_deref(),
                    d.agent.as_deref(),
                    d.action.as_deref(),
                    &status,
                    cx,
                )
            })
            .collect();
        layout::column(Gap::Large)
            .children(blocks)
            .into_any_element()
    }

    /// One decision with its verdict, and its action once it is approved.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn decision(
        &self,
        id: i64,
        text: &str,
        why: Option<&str>,
        by: Option<&str>,
        action: Option<&str>,
        status: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (mut block, approved) =
            verdicts::block(&self.core, &self.product, id, text.to_string(), status, cx);
        if let Some(why) = why.filter(|w| !w.is_empty()) {
            block = block.reason(why.to_string());
        }
        if let Some(by) = by {
            block = block.from(by.to_string());
        }
        let action = action.filter(|a| approved && !a.is_empty()).map(|action| {
            let (product, run) = (self.product.clone(), action.to_string());
            let ask = action.to_string();
            layout::column(Gap::Tight)
                .child(kit::Text::meta(format!("Next: {action}")))
                .child(
                    layout::line(Gap::Small)
                        .child(
                            kit::Button::secondary(("ask-action", id as usize), "Ask for it here")
                                .small()
                                .on_press(self.press(cx, move |this, window, cx| {
                                    this.write(ask.clone(), window, cx)
                                })),
                        )
                        .child(
                            kit::Button::quiet(("run-action", id as usize), "Run in a terminal")
                                .small()
                                .with_icon(kit::Icon::Terminal)
                                .on_press(move |_, cx| Runs::run(cx, &product, &run)),
                        ),
                )
        });
        layout::column(Gap::Small)
            .child(block)
            .children(action)
            .into_any_element()
    }

    fn story(&mut self, id: usize, story: &str, cx: &mut Context<Self>) -> AnyElement {
        let params = StoryIdParams {
            product: self.product.clone(),
            id: story.to_string(),
        };
        self.want::<StoryGet>("stories:get", story, &params, |p| &mut p.stories, cx);
        let fetch = self.parts.stories.get(story);
        let spec = ScreenSpec::story(&self.product, story);
        let open = move |_: &mut Window, cx: &mut App| Nav::open(cx, spec.clone());
        let Some(s) = fetch.and_then(|f| f.value()) else {
            let object = self.missing(fetch, format!("stories:get:{story}"), cx);
            return title(id, story.to_string(), object)
                .on_open(open)
                .into_any_element();
        };
        let text = if s.story.i_want.is_empty() {
            s.story.title.clone()
        } else {
            s.story.i_want.clone()
        };
        let criteria = s.story.criteria.len();
        title(
            id,
            format!("{} {}", s.story.id, s.story.title),
            Object::Story {
                status: story_work(s),
                text: text.into(),
            },
        )
        .note(match criteria {
            0 => String::new(),
            1 => "1 criterion".into(),
            n => format!("{n} criteria"),
        })
        .on_open(open)
        .into_any_element()
    }

    fn tickets(&mut self, id: usize, ids: &[String], cx: &mut Context<Self>) -> AnyElement {
        for ticket in ids {
            if !self.parts.asked.insert(format!("tickets:{ticket}")) {
                continue;
            }
            self.parts.tickets.entry(ticket.clone()).or_default();
            let call = self.core.read(cx).link.call::<TicketGet>(&TicketGetParams {
                product: self.product.clone(),
                id: ticket.clone(),
            });
            let key = ticket.clone();
            cx.spawn(async move |this, cx| {
                let result = call.await.map(|r| r.ticket).map_err(|e| e.to_string());
                let _ = this.update(cx, |this, cx| {
                    this.parts.tickets.entry(key).or_default().settle(result);
                    this.cards_changed(cx);
                });
            })
            .detach();
        }
        let rows = ids.iter().map(|ticket| {
            let spec = ScreenSpec::ticket(&self.product, ticket);
            let fetch = self.parts.tickets.get(ticket);
            let row = |name: String| kit::Row::new(SharedString::from(ticket.clone()), name);
            match (fetch.and_then(|f| f.value()), fetch.and_then(|f| f.error())) {
                (Some(t), _) => row(t.title.clone())
                    .status(ticket_work(t.state))
                    .note(format!("{} · {}", t.id, t.state.as_str()))
                    .on_open(move |_, cx| Nav::open(cx, spec.clone())),
                (None, Some(why)) => row(ticket.clone())
                    .status(Work::Failed)
                    .detail(why.to_string()),
                (None, None) => row(ticket.clone()).loading(true),
            }
        });
        title(
            id,
            count(ids.len(), "ticket"),
            Object::Own(kit::Icon::Ticket),
        )
        .child(kit::Rows::new(("tickets", id), "Tickets").rows(rows))
        .into_any_element()
    }

    fn priorities(&mut self, id: usize, minutes: &str, cx: &mut Context<Self>) -> AnyElement {
        let params = MinutesGetParams { id: minutes.into() };
        self.want::<MinutesGet>("minutes", minutes, &params, |p| &mut p.minutes, cx);
        let fetch = self.parts.minutes.get(minutes);
        let spec = ScreenSpec::minute(&self.product, minutes);
        let object = match fetch.and_then(|f| f.value()) {
            Some(m) => Object::Parts(
                m.priorities
                    .iter()
                    .map(|p| (Work::Idle, SharedString::from(p.title.clone())))
                    .collect(),
            ),
            None => self.missing(fetch, format!("minutes:{minutes}"), cx),
        };
        title(id, "Priorities of a meeting", object)
            .on_open(move |_, cx| Nav::open(cx, spec.clone()))
            .into_any_element()
    }
}

fn lines(added: Option<u32>, removed: Option<u32>) -> String {
    match (added, removed) {
        (None, None) => "binary".into(),
        (a, r) => format!("+{} -{}", a.unwrap_or(0), r.unwrap_or(0)),
    }
}

fn first_lines(text: &str, most: usize) -> String {
    let mut lines: Vec<&str> = text.lines().take(most + 1).collect();
    if lines.len() > most {
        lines.pop();
        lines.push(" … Open the story to see the rest.");
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    // `gpui_kit::*` has a macro with the same name.
    use core::prelude::v1::test;

    use super::*;

    fn question(text: &str, options: &[&str]) -> Question {
        Question {
            text: text.into(),
            options: options.iter().map(|o| o.to_string()).collect(),
            multi: true,
        }
    }

    #[test]
    fn the_answers_read_as_a_message_of_the_owner() {
        let one = [question("Which one?", &["Red", "Blue", "Green"])];
        let picks = |p: &[usize]| p.iter().copied().collect::<HashSet<_>>();
        assert_eq!(answers(&one, &[picks(&[2, 0])]), "Red, Green");
        let two = [
            question("Which one?", &["Red"]),
            question("When?", &["Now"]),
        ];
        assert_eq!(
            answers(&two, &[picks(&[0]), picks(&[0])]),
            "Which one?\nRed\n\nWhen?\nNow"
        );
    }

    #[test]
    fn a_file_shows_only_from_inside_the_project() {
        let dir = std::env::temp_dir().join(format!("agentsi-file-{}", std::process::id()));
        let inside = dir.join("project");
        std::fs::create_dir_all(&inside).unwrap();
        std::fs::write(inside.join("a.md"), "Hi").unwrap();
        std::fs::write(inside.join("b.bin"), [0xff, 0xfe]).unwrap();
        std::fs::write(dir.join("secret"), "x").unwrap();
        std::os::unix::fs::symlink(dir.join("secret"), inside.join("link")).unwrap();
        let read = |p: &str| read_text(inside.clone(), p.into());
        assert_eq!(read("a.md").unwrap(), "Hi");
        assert!(
            read("link")
                .unwrap_err()
                .contains("not a file of the project")
        );
        assert!(
            read("../secret")
                .unwrap_err()
                .contains("not a file of the project")
        );
        assert!(read("b.bin").unwrap_err().contains("no text"));
        assert!(read("gone").unwrap_err().contains("not there"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_change_of_the_data_reads_only_its_kind_again() {
        let mut p = Parts::default();
        for key in ["stories:get:S1", "tickets:C1", "minutes:m"] {
            p.asked.insert(key.into());
        }
        assert!(p.reread(Some("tickets")));
        assert!(!p.reread(Some("tickets")));
        assert!(!p.reread(Some("decision")));
        assert_eq!(p.asked.len(), 2);
        assert!(p.reread(None));
        assert!(p.asked.is_empty());
    }
}
