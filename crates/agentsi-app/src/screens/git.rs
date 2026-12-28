//! The git screen of a product: the branch, the changed files and their diff, stage and
//! unstage, and the commit. A History tab lists the last commits and shows the files and the
//! diff of one (`history`). A Branches tab lists, makes and switches branches, and lists the
//! worktrees (`branches`). The header fetches, pulls and pushes, and a push asks a confirm
//! that lists the commits that go out (`sync`). A Config tab edits the git config of the
//! product (see `git_config`). Specs: `docs/specs/agentsi-desktop-git.md`,
//! `docs/specs/agentsi-desktop-git-more.md`.
//!
//! The screen reads `git.status` when it opens, when it gets the focus (`show`), after each
//! action, when the core sends `data.changed` (the shell reloads each screen), and
//! on `git.changed` of its product while it is in view.

mod branches;
mod history;
mod sync;

use std::rc::Rc;

use agentsi_proto::events::{GitChanged, GitProgress};
use agentsi_proto::git_api::{
    GitBranchesResult, GitCommit, GitCommitInfo, GitCommitParams, GitCommitResult, GitDiff,
    GitDiffParams, GitDiffResult, GitDone, GitLog, GitLogParams, GitLogResult, GitPathsParams,
    GitRepoParams, GitStage, GitStatus, GitStatusResult, GitUnstage,
};
use agentsi_ui::kit::{self, CopyButton, Gap, Icon, Notice, Scroller, Text, Tone, layout};
use gpui_kit::component::diff::{Diff, DiffFile, DiffParseOptions, DiffState};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::detail::{self, Fetch, Room};
use super::git_config::GitConfigEditor;
use super::minutes::cursor_after;
use super::parts::first_screen_ready;
use crate::columns::{self, ScreenColumn};
use crate::model::{CoreState, GitNotice};
use agentsi_proto::Event as _;
use agentsi_proto::rpc::Notification;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Changes,
    History,
    Branches,
    Config,
}

/// One file in one of the two lists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub path: String,
    pub orig_path: Option<String>,
    /// True in the "Staged" list, false in "Changes".
    pub staged: bool,
    /// The state letter: `M` `A` `D` `R` `C` `T` `U` or `?`.
    pub letter: String,
}

/// The rows of the screen: the staged files first, then the changes. A file with both states
/// is in both lists.
pub fn rows_of(status: &GitStatusResult) -> Vec<Row> {
    let side = |staged: bool| {
        status.files.iter().filter_map(move |f| {
            let letter = if staged { &f.staged } else { &f.unstaged };
            Some(Row {
                path: f.path.clone(),
                orig_path: f.orig_path.clone(),
                staged,
                letter: letter.clone()?,
            })
        })
    };
    side(true).chain(side(false)).collect()
}

/// What the file list draws: a title with its count, or a file row.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Item {
    Head { staged: bool, count: usize },
    File(usize),
}

fn items_of(rows: &[Row]) -> Vec<Item> {
    let staged = rows.iter().filter(|r| r.staged).count();
    let mut out = vec![Item::Head {
        staged: true,
        count: staged,
    }];
    out.extend((0..staged).map(Item::File));
    out.push(Item::Head {
        staged: false,
        count: rows.len() - staged,
    });
    out.extend((staged..rows.len()).map(Item::File));
    out
}

/// What the diff area shows.
enum DiffView {
    Loading,
    /// Why there is no diff.
    Message(SharedString),
    Failed(SharedString),
    /// A patch that the viewer did not take.
    Raw,
    Patch,
}

struct Shown {
    path: String,
    staged: bool,
    truncated: bool,
    view: DiffView,
    patch: SharedString,
}

pub struct GitScreen {
    product: String,
    core: Entity<CoreState>,
    status: Fetch<GitStatusResult>,
    /// The rows and the items of the file list, built once for each status.
    files_of: Rc<(Vec<Row>, Vec<Item>)>,
    log: Fetch<Vec<GitCommitInfo>>,
    tab: Tab,
    cursor: usize,
    shown: Option<Shown>,
    diff: Option<Entity<DiffState>>,
    message: Option<Entity<InputState>>,
    /// The line of the last action: a commit id or an error.
    note: Option<Result<String, String>>,
    /// The output of a hook that refused the last commit.
    hook: Option<String>,
    busy: bool,
    visible: bool,
    config: Entity<GitConfigEditor>,
    history: history::History,
    branches: Fetch<GitBranchesResult>,
    branch: branches::Branches,
    sync: sync::Sync,
    focus: FocusHandle,
    /// The rows of the file list, which draws only the ones in view.
    files: ListState,
    room: Room,
    _inputs: Vec<Subscription>,
    _columns: Subscription,
}

impl GitScreen {
    pub fn new(product: String, core: Entity<CoreState>, cx: &mut Context<Self>) -> Self {
        let config = {
            let (product, core) = (product.clone(), core.clone());
            cx.new(|cx| GitConfigEditor::new(Some(product), core, cx))
        };
        let notices = cx.subscribe(&core, |this, _, e: &GitNotice, cx| this.take(&e.0, cx));
        let mut screen = GitScreen {
            product,
            core,
            status: Fetch::default(),
            files_of: Rc::new((Vec::new(), items_of(&[]))),
            log: Fetch::default(),
            tab: Tab::Changes,
            cursor: 0,
            shown: None,
            diff: None,
            message: None,
            note: None,
            hook: None,
            busy: false,
            visible: false,
            config,
            history: history::History::default(),
            branches: Fetch::default(),
            branch: branches::Branches::default(),
            sync: sync::Sync::default(),
            focus: cx.focus_handle().tab_stop(true),
            files: ListState::new(0, ListAlignment::Top, Default::default()),
            room: Room::default(),
            _inputs: vec![notices],
            _columns: columns::observe(cx),
        };
        screen.reload(cx);
        screen
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    /// The dock shows or hides this screen. A screen that comes into view reads again.
    pub fn show(&mut self, shown: bool, cx: &mut Context<Self>) {
        let came = shown && !self.visible;
        self.visible = shown;
        if came {
            self.reload(cx);
        }
    }

    fn repo(&self) -> GitRepoParams {
        GitRepoParams {
            product: self.product.clone(),
            repo: None,
        }
    }

    /// Reads the status, and the tab that is open.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let call = self.core.read(cx).link.call::<GitStatus>(&self.repo());
        cx.spawn(async move |this, cx| {
            let result = call.await.map_err(|e| e.to_string());
            let _ = this.update(cx, |this, cx| this.status_loaded(result, cx));
        })
        .detach();
        self.load_tab(cx);
    }

    fn load_tab(&mut self, cx: &mut Context<Self>) {
        match self.tab {
            Tab::History => self.load_log(cx),
            Tab::Branches => self.load_branches(cx),
            Tab::Config => self.config.update(cx, |c, cx| c.reload(cx)),
            Tab::Changes => {}
        }
    }

    /// One `git.*` event of the core. It acts only on an event of this product.
    fn take(&mut self, n: &Notification, cx: &mut Context<Self>) {
        if n.params.get("product").and_then(|p| p.as_str()) != Some(self.product.as_str()) {
            return;
        }
        if n.method == GitChanged::NAME {
            if self.visible {
                self.reload(cx);
            }
        } else if let Some(p) = n.parse::<GitProgress>() {
            self.take_progress(p, cx);
        }
    }

    /// The answer of `git.status`. The cursor stays on its file when the file is still there.
    pub fn status_loaded(
        &mut self,
        result: Result<GitStatusResult, String>,
        cx: &mut Context<Self>,
    ) {
        let was = self.row().map(|r| (r.path, r.staged));
        self.status.settle(result);
        let rows = self.status.value().map(rows_of).unwrap_or_default();
        let items = items_of(&rows);
        self.files_of = Rc::new((rows, items));
        let rows = self.rows();
        self.cursor = was
            .and_then(|(path, staged)| {
                rows.iter()
                    .position(|r| r.path == path && r.staged == staged)
            })
            .unwrap_or_else(|| self.cursor.min(rows.len().saturating_sub(1)));
        first_screen_ready();
        self.select(cx);
        cx.notify();
    }

    pub fn rows(&self) -> Vec<Row> {
        self.files_of.0.clone()
    }

    fn row(&self) -> Option<Row> {
        self.files_of.0.get(self.cursor).cloned()
    }

    /// Shows the diff of the file under the cursor. It reads the diff again when the
    /// file or its side changed, or when the status is new.
    fn select(&mut self, cx: &mut Context<Self>) {
        let Some(row) = self.row() else {
            self.shown = None;
            return;
        };
        let same = self
            .shown
            .as_ref()
            .is_some_and(|s| s.path == row.path && s.staged == row.staged);
        if !same {
            self.shown = Some(Shown {
                path: row.path.clone(),
                staged: row.staged,
                truncated: false,
                view: DiffView::Loading,
                patch: SharedString::default(),
            });
        }
        let call = self.core.read(cx).link.call::<GitDiff>(&GitDiffParams {
            product: self.product.clone(),
            repo: None,
            path: row.path.clone(),
            staged: row.staged,
        });
        cx.spawn(async move |this, cx| {
            let result = call.await.map_err(|e| e.to_string());
            let _ = this.update(cx, |this, cx| {
                this.diff_loaded(&row.path, row.staged, result, cx)
            });
        })
        .detach();
    }

    /// The answer of `git.diff`. It counts only while the file is still the selected one.
    pub fn diff_loaded(
        &mut self,
        path: &str,
        staged: bool,
        result: Result<GitDiffResult, String>,
        cx: &mut Context<Self>,
    ) {
        let Some(shown) = self.shown.as_mut() else {
            return;
        };
        if shown.path != path || shown.staged != staged {
            return;
        }
        match result {
            Err(e) => {
                shown.truncated = false;
                shown.view = DiffView::Failed(e.into());
            }
            Ok(d) => {
                shown.truncated = d.truncated;
                let patch = agentsi_proto::visible::visible_diff(&d.patch);
                shown.view = patch_view(&patch, d.truncated, &mut self.diff, cx);
                shown.patch = patch.into();
            }
        }
        cx.notify();
    }

    fn load_log(&mut self, cx: &mut Context<Self>) {
        let call = self.core.read(cx).link.call::<GitLog>(&GitLogParams {
            product: self.product.clone(),
            repo: None,
            limit: 50,
        });
        cx.spawn(async move |this, cx| {
            let result = call.await.map_err(|e| e.to_string());
            let _ = this.update(cx, |this, cx| this.log_loaded(result, cx));
        })
        .detach();
    }

    pub fn log_loaded(&mut self, result: Result<GitLogResult, String>, cx: &mut Context<Self>) {
        self.log.settle(result.map(|r| r.commits));
        cx.notify();
    }

    pub fn set_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.tab = tab;
        self.load_tab(cx);
        cx.notify();
    }

    /// Shows a commit or a branch.
    pub fn open_at(&mut self, at: GitAt, cx: &mut Context<Self>) {
        match at {
            GitAt::Commit { repo, sha } => {
                self.set_tab(Tab::History, cx);
                self.select_commit_of(Some(repo), sha, cx);
            }
            GitAt::Branch(name) => {
                self.set_tab(Tab::Branches, cx);
                self.select_branch(&name, cx);
            }
        }
    }

    // The actions.

    /// Stages the file under the cursor, or unstages it.
    pub fn toggle_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(row) = self.row() {
            self.move_files(vec![row.path], !row.staged, cx);
        }
    }

    pub fn stage_all(&mut self, cx: &mut Context<Self>) {
        let paths = self.paths(false);
        self.move_files(paths, true, cx);
    }

    pub fn unstage_all(&mut self, cx: &mut Context<Self>) {
        let paths = self.paths(true);
        self.move_files(paths, false, cx);
    }

    fn paths(&self, staged: bool) -> Vec<String> {
        self.rows()
            .into_iter()
            .filter(|r| r.staged == staged)
            .map(|r| r.path)
            .collect()
    }

    fn move_files(&mut self, paths: Vec<String>, stage: bool, cx: &mut Context<Self>) {
        if paths.is_empty() || self.busy {
            return;
        }
        let p = GitPathsParams {
            product: self.product.clone(),
            repo: None,
            paths,
        };
        let link = self.core.read(cx).link.clone();
        let call = if stage {
            let call = link.call::<GitStage>(&p);
            cx.background_spawn(async move { call.await.map_err(|e| e.to_string()) })
        } else {
            let call = link.call::<GitUnstage>(&p);
            cx.background_spawn(async move { call.await.map_err(|e| e.to_string()) })
        };
        self.busy = true;
        self.note = None;
        cx.spawn(async move |this, cx| {
            let result = call.await;
            let _ = this.update(cx, |this, cx| this.moved(result, cx));
        })
        .detach();
        cx.notify();
    }

    /// The answer of `git.stage` or `git.unstage`. The status is read again in both cases.
    pub fn moved(&mut self, result: Result<GitDone, String>, cx: &mut Context<Self>) {
        self.busy = false;
        if let Err(e) = result {
            self.note = Some(Err(e));
        }
        self.reload(cx);
        cx.notify();
    }

    fn message(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        if let Some(m) = &self.message {
            return m.clone();
        }
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Commit message"));
        self._inputs.push(cx.subscribe_in(
            &input,
            window,
            |this, _, e: &InputEvent, window, cx| match e {
                InputEvent::PressEnter { .. } => this.commit(window, cx),
                InputEvent::Change => cx.notify(),
                _ => {}
            },
        ));
        self.message = Some(input.clone());
        input
    }

    fn text(&self, cx: &App) -> String {
        self.message
            .as_ref()
            .map(|m| m.read(cx).value().trim().to_string())
            .unwrap_or_default()
    }

    /// The button is off with no staged file, an empty message, or an action in flight.
    pub fn can_commit(&self, cx: &App) -> bool {
        !self.busy && self.files_of.0.iter().any(|r| r.staged) && !self.text(cx).is_empty()
    }

    pub fn commit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_commit(cx) {
            return;
        }
        let call = self.core.read(cx).link.call::<GitCommit>(&GitCommitParams {
            product: self.product.clone(),
            repo: None,
            message: self.text(cx),
        });
        self.busy = true;
        self.note = None;
        cx.spawn_in(window, async move |this, cx| {
            let result = call.await.map_err(|e| e.to_string());
            let _ = this.update_in(cx, |this, window, cx| this.committed(result, window, cx));
        })
        .detach();
        cx.notify();
    }

    /// The answer of `git.commit`. A refused commit keeps the message and shows the output.
    pub fn committed(
        &mut self,
        result: Result<GitCommitResult, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.busy = false;
        match result {
            Ok(r) if r.committed => {
                self.hook = None;
                let id: String = r.commit.unwrap_or_default().chars().take(8).collect();
                self.note = Some(Ok(format!("Committed {id}.")));
                if let Some(m) = &self.message {
                    m.update(cx, |i, cx| i.set_value("", window, cx));
                }
            }
            Ok(r) => {
                self.hook = Some(if r.output.is_empty() {
                    "Git refused the commit and gave no output.".into()
                } else {
                    r.output
                });
            }
            Err(e) => self.note = Some(Err(e)),
        }
        self.reload(cx);
        cx.notify();
    }

    fn key_down(&mut self, e: &KeyDownEvent, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        if k.modifiers.modified() {
            return;
        }
        if k.key == "space" {
            self.toggle_selected(cx);
            cx.stop_propagation();
        } else if let Some(to) = cursor_after(&k.key, self.cursor, self.files_of.0.len()) {
            self.cursor = to;
            if let Some(i) = self.files_of.1.iter().position(|it| *it == Item::File(to)) {
                self.files.scroll_to_reveal_item(i);
            }
            self.select(cx);
            cx.stop_propagation();
            cx.notify();
        }
    }
}

/// The view of a patch: the diff viewer when it takes the patch, else its text.
fn patch_view(
    patch: &str,
    truncated: bool,
    state: &mut Option<Entity<DiffState>>,
    cx: &mut App,
) -> DiffView {
    if patch.trim().is_empty() {
        return DiffView::Message("This side has no text change to show.".into());
    }
    let options = DiffParseOptions::new().truncated_hunks(truncated);
    match DiffFile::parse_with(patch, options) {
        Ok(files) if !files.is_empty() => {
            match state {
                Some(s) => s.update(cx, |s, cx| s.set_files(files, cx)),
                None => *state = Some(cx.new(|cx| DiffState::new(files, cx))),
            }
            DiffView::Patch
        }
        _ => DiffView::Raw,
    }
}

/// A place of the git screen that another screen opens.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GitAt {
    /// A commit of the repo at the folder `repo`.
    Commit {
        repo: String,
        sha: String,
    },
    Branch(String),
}

/// The handler of a button of the screen `T`.
pub(super) fn press<T: 'static>(
    cx: &Context<T>,
    f: impl Fn(&mut T, &mut Window, &mut Context<T>) + 'static,
) -> impl Fn(&mut Window, &mut App) + 'static {
    let this = cx.weak_entity();
    move |window, cx| {
        let _ = this.update(cx, |this, cx| f(this, window, cx));
    }
}

/// A short id of a commit.
fn short(id: &str) -> String {
    id.chars().take(8).collect()
}

/// `date` of a commit time.
fn day(secs: i64) -> String {
    crate::format::date_from_secs(secs)
}

fn letter_tone(letter: &str) -> Tone {
    match letter {
        "A" | "?" => Tone::Ok,
        "D" | "U" => Tone::Danger,
        "M" | "T" => Tone::Warn,
        _ => Tone::Quiet,
    }
}

/// A file by its path from the top of the repo, for any folder of it.
fn from_top(path: &str) -> String {
    crate::format::shell_word(&format!(":(top,literal){path}"))
}

/// The command that shows the whole diff of a file of the working tree. It works in any folder.
/// `repo` is the folder of the project, which can be below the top of its repo.
fn whole_diff(repo: &str, path: &str, staged: bool, new: bool) -> String {
    let repo = crate::format::shell_word(repo);
    if new && !staged {
        let path = crate::format::shell_word(path);
        return format!(
            "(cd {repo} && cd \"$(git rev-parse --show-toplevel)\" && git diff --no-index -- /dev/null {path})"
        );
    }
    let cached = if staged { " --cached" } else { "" };
    format!("git -C {repo} diff{cached} -- {}", from_top(path))
}

/// The line of a diff that is cut, with the command that shows the rest.
fn cut_line(command: String) -> Div {
    layout::column(Gap::Tight)
        .child(
            Text::meta("The diff is cut at 512 KiB. This command shows all of it in a terminal:")
                .tone(Tone::Warn),
        )
        .child(
            layout::line(Gap::Small)
                .child(Text::mono(command.clone()))
                .child(CopyButton::new("git-whole-diff", command)),
        )
}

/// The diff of one file: the path, what it is, its buttons, and the patch below.
struct DiffPane<'a> {
    id: &'static str,
    title: String,
    view: &'a DiffView,
    patch: &'a SharedString,
    state: Option<&'a Entity<DiffState>>,
    truncated: bool,
    /// The selector of the line of a cut diff.
    cut: &'static str,
    /// The command that shows the whole diff.
    whole: String,
    /// Long lines wrap: the panel is narrow.
    wrap: bool,
}

impl DiffPane<'_> {
    fn render(
        self,
        action: Option<kit::Button>,
        retry: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Div {
        let id = self.id;
        let body = match self.view {
            DiffView::Loading => {
                Notice::loading((id, 0usize), "Reading the diff").into_any_element()
            }
            DiffView::Message(m) => layout::panel(Gap::Small)
                .child(Text::ui(m.clone()).quiet())
                .into_any_element(),
            DiffView::Failed(e) => {
                Notice::error((id, 1usize), "The diff did not load", e.clone(), retry)
                    .into_any_element()
            }
            DiffView::Raw => kit::Code::new(id, "Patch", self.patch.clone())
                .diff()
                .fill()
                .into_any_element(),
            DiffView::Patch => match self.state {
                Some(state) => Diff::new(state)
                    .header_visible(false)
                    .soft_wrap(self.wrap)
                    .size_full()
                    .into_any_element(),
                None => div().into_any_element(),
            },
        };
        let cut = self.cut;
        layout::rest()
            .child(
                layout::edge().flex_none().child(
                    layout::line(Gap::Small)
                        .items_center()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(Text::mono(self.title).path()),
                        )
                        .when(matches!(self.view, DiffView::Patch), |el| {
                            el.child(CopyButton::new((id, 2usize), self.patch.clone()))
                        })
                        .children(action),
                ),
            )
            .when(self.truncated, |el| {
                el.child(
                    layout::edge()
                        .debug_selector(move || cut.into())
                        .child(cut_line(self.whole)),
                )
            })
            .child(layout::rest().child(body))
    }
}

impl GitScreen {
    /// The folder of the project, from the last read.
    fn folder(&self) -> String {
        self.status
            .value()
            .map_or_else(|| ".".into(), |s| s.repo.clone())
    }

    fn header(&self, cx: &mut Context<Self>) -> kit::Header {
        let status = self.status.value();
        let name = status.map_or("Git".to_string(), |s| {
            s.branch
                .clone()
                .unwrap_or_else(|| format!("detached at {}", s.head.clone().unwrap_or_default()))
        });
        let mut facts = Vec::new();
        if let Some(s) = status {
            facts.extend(s.upstream.clone());
            if s.worktrees.len() > 1 {
                facts.push(format!("{} worktrees", s.worktrees.len()));
            }
        }
        let mut header = kit::Header::new(name);
        if !facts.is_empty() {
            header = header.meta(facts.join(" · "));
        }
        for button in self.sync_buttons(cx) {
            header = header.action(button);
        }
        header.action(
            kit::Button::quiet("git-refresh", "Refresh")
                .small()
                .on_press(press(cx, |this, _, cx| this.reload(cx))),
        )
    }

    fn tabs(&self, cx: &mut Context<Self>) -> kit::Tabs {
        const TABS: [(Tab, &str, &str); 4] = [
            (Tab::Changes, "git-tab-changes", "Changes"),
            (Tab::History, "git-tab-history", "History"),
            (Tab::Branches, "git-tab-branches", "Branches"),
            (Tab::Config, "git-tab-config", "Config"),
        ];
        let chosen = TABS.iter().position(|t| t.0 == self.tab).unwrap_or(0);
        let this = cx.weak_entity();
        let mut tabs = kit::Tabs::new("git-tabs", "Git views", chosen, move |i, _, cx| {
            if let Some((tab, _, _)) = TABS.get(i) {
                let _ = this.update(cx, |this, cx| this.set_tab(*tab, cx));
            }
        })
        .wrap();
        for (_, id, label) in TABS {
            tabs = tabs.tab(kit::Tab::new(id, label));
        }
        tabs
    }

    /// The item `i` of the file list: a title with its count, or a file.
    fn file_item(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) -> Div {
        layout::edge().child(self.file_row(i, window, cx))
    }

    fn file_row(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let list = self.files_of.clone();
        let (rows, items) = (&list.0, &list.1);
        match items.get(i) {
            Some(Item::Head { staged, count }) => self.head(*staged, *count, cx).into_any_element(),
            Some(Item::File(n)) => {
                let n = *n;
                let Some(r) = rows.get(n) else {
                    return div().into_any_element();
                };
                let shows = self.cursor == n
                    && self.focus.is_focused(window)
                    && window.last_input_was_keyboard();
                let row = kit::Row::new(("git-file", i), r.path.clone())
                    .selected(self.cursor == n)
                    .cursor(shows)
                    .badge(r.letter.clone(), letter_tone(&r.letter))
                    .on_open(press(cx, move |this, window, cx| {
                        this.cursor = n;
                        window.focus(&this.focus, cx);
                        this.select(cx);
                        cx.notify();
                    }));
                match &r.orig_path {
                    Some(o) => row.detail(format!("from {o}")),
                    None => row,
                }
                .into_any_element()
            }
            None => div().into_any_element(),
        }
    }

    fn head(&self, staged: bool, count: usize, cx: &mut Context<Self>) -> Div {
        let (title, id, label) = if staged {
            ("Staged", "git-unstage-all", "Unstage all")
        } else {
            ("Changes", "git-stage-all", "Stage all")
        };
        layout::line(Gap::Small)
            .items_center()
            .justify_between()
            .child(Text::ui(format!("{title} {count}")).strong())
            .child(
                kit::Button::quiet(id, label)
                    .small()
                    .disabled(count == 0 || self.busy)
                    .on_press(press(cx, move |this, _, cx| {
                        if staged {
                            this.unstage_all(cx)
                        } else {
                            this.stage_all(cx)
                        }
                    })),
            )
    }

    fn file_list(&mut self, cx: &mut Context<Self>) -> Div {
        let count = self.files_of.1.len();
        if self.files.item_count() != count {
            self.files.reset(count);
        }
        layout::rest()
            .debug_selector(|| "git-list".into())
            .size_full()
            .child(
                list(
                    self.files.clone(),
                    cx.processor(|this, i, window, cx| {
                        this.file_item(i, window, cx).into_any_element()
                    }),
                )
                .size_full(),
            )
    }

    fn diff_pane(&self, cx: &mut Context<Self>) -> Div {
        let Some(shown) = &self.shown else {
            return layout::rest().child(self.no_change(cx));
        };
        let toggle = if shown.staged {
            "Unstage this file"
        } else {
            "Stage this file"
        };
        let new = self.status.value().is_some_and(|s| {
            let mut files = s.files.iter();
            files.any(|f| f.path == shown.path && f.unstaged.as_deref() == Some("?"))
        });
        let pane = DiffPane {
            id: "git-text",
            title: format!(
                "{} · {}",
                shown.path,
                if shown.staged { "staged" } else { "not staged" }
            ),
            view: &shown.view,
            patch: &shown.patch,
            state: self.diff.as_ref(),
            truncated: shown.truncated,
            cut: "git-cut",
            whole: whole_diff(&self.folder(), &shown.path, shown.staged, new),
            wrap: !self.room.side_by_side(),
        };
        let button = kit::Button::secondary("git-toggle", toggle)
            .small()
            .disabled(self.busy)
            .on_press(press(cx, |this, _, cx| this.toggle_selected(cx)));
        pane.render(Some(button), press(cx, |this, _, cx| this.select(cx)))
            .debug_selector(|| "git-diff".into())
    }

    fn no_change(&self, cx: &mut Context<Self>) -> Notice {
        let refresh = kit::Button::secondary("git-empty-refresh", "Refresh")
            .with_icon(Icon::TryAgain)
            .on_press(press(cx, |this, _, cx| this.reload(cx)));
        detail::empty("No changed file.", refresh)
    }

    /// The line of the last commit or stage: a commit id or an error.
    fn note_line(&self) -> Option<Div> {
        self.note.as_ref().map(|n| {
            layout::line(Gap::Small).child(match n {
                Ok(t) => Text::mono(t.clone()),
                Err(e) => Text::ui(format!("Error: {e}")).tone(Tone::Danger),
            })
        })
    }

    fn commit_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let input = self.message(window, cx);
        let can = self.can_commit(cx);
        let bar = layout::panel(Gap::Small)
            .flex_none()
            .child(
                layout::line(Gap::Small)
                    .items_end()
                    .child(div().flex_1().min_w_0().child(kit::Field::line(
                        "git-message",
                        "Commit message",
                        &input,
                    )))
                    .child(
                        kit::Button::primary("git-commit", "Commit")
                            .disabled(!can)
                            .on_press(press(cx, |this, window, cx| this.commit(window, cx))),
                    ),
            )
            .when(self.hook.is_some(), |el| {
                el.child(
                    Text::ui("A hook refused the commit. The message stays.").tone(Tone::Danger),
                )
            })
            .children(self.note_line());
        let Some(out) = self.hook.clone() else {
            return layout::column(Gap::Tight)
                .debug_selector(|| "git-bar".into())
                .flex_none()
                .child(bar);
        };
        // A long output of a hook gets half of the height, not all of it.
        layout::rest()
            .debug_selector(|| "git-bar".into())
            .child(bar)
            .child(
                layout::rest().debug_selector(|| "git-hook".into()).child(
                    layout::edge()
                        .h_full()
                        .child(kit::Code::new("git-hook-output", "Hook output", out).fill()),
                ),
            )
    }

    fn changes_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        if self.status.value().is_none() {
            return layout::rest().child(match self.status.error() {
                Some(e) => Notice::error(
                    "git-status-error",
                    "The repo did not load",
                    format!("{e}. The folder of the project must be a git repo."),
                    press(cx, |this, _, cx| this.reload(cx)),
                ),
                None => Notice::loading("git-status-loading", "Reading the repo"),
            });
        }
        let wide = self.room.side_by_side();
        // With no changed file, a narrow panel has no room for two empty lists.
        if !wide && self.files_of.0.is_empty() {
            return layout::rest()
                .track_focus(&self.focus)
                .child(self.no_change(cx))
                .child(layout::separator())
                .child(self.commit_bar(window, cx));
        }
        let list = self.file_list(cx);
        let body = columns::on_column_drag(div().id("git-body"), ScreenColumn::GitList, cx)
            .track_focus(&self.focus)
            .key_context("GitList")
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| this.key_down(e, cx)))
            .flex()
            .flex_1()
            .min_h_0()
            .map(|el| {
                if wide {
                    el.child(columns::screen_column(ScreenColumn::GitList, list, cx))
                        .child(self.diff_pane(cx))
                } else {
                    el.flex_col()
                        .child(layout::rest().child(list))
                        .child(layout::separator())
                        .child(self.diff_pane(cx))
                }
            });
        let view = layout::rest().child(body);
        view.child(layout::separator())
            .child(self.commit_bar(window, cx))
    }
}

impl Render for GitScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let again = press(cx, |this: &mut Self, _, cx| this.reload(cx));
        let stale = match self.tab {
            Tab::Changes => detail::stale(&self.status, &self.core, cx, again),
            Tab::History => detail::stale(&self.log, &self.core, cx, again),
            Tab::Branches => detail::stale(&self.branches, &self.core, cx, again),
            Tab::Config => None,
        };
        let body = match self.tab {
            Tab::Changes => self.changes_view(window, cx),
            Tab::History => self.history_view(cx),
            Tab::Branches => self.branches_view(cx),
            Tab::Config => {
                detail::body("git-config", "Git config", div().child(self.config.clone()))
            }
        };
        let frame = detail::frame().child(self.room.measure(cx.entity_id()));
        let top = layout::column(Gap::Tight)
            .gap_0()
            .flex_none()
            .child(self.header(cx))
            .child(self.tabs(cx))
            .children(self.sync_strip(cx))
            .children(stale.map(|s| layout::panel(Gap::Tight).flex_none().child(s)));
        // A short and narrow panel, or a large text, leaves no room below the header for two
        // lists. Then the header scrolls away with them.
        let stacked = matches!(self.tab, Tab::Changes | Tab::History)
            && !self.room.side_by_side()
            && !self.room.tall();
        if stacked {
            let all = layout::column(Gap::Tight)
                .gap_0()
                .child(top)
                .child(layout::lists().child(body));
            return frame.child(layout::rest().child(Scroller::new("git-all", "Git", all)));
        }
        frame.child(top).child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::{GitScreen, Item, Row, Tab, items_of, rows_of};
    use crate::link::Link;
    use crate::link::tests::FakeCore;
    use crate::model::CoreState;
    use agentsi_proto::events::{GitChanged, GitChangedParams, GitProgress, GitProgressParams};
    use agentsi_proto::git_api::{GitCommitResult, GitDiffResult, GitDone, GitStatusResult};
    use agentsi_proto::rpc::Notification;
    use gpui::{AppContext as _, Entity, TestAppContext, VisualTestContext};
    use serde_json::{Value, json};
    use std::os::unix::net::UnixStream;
    use std::sync::Arc;

    fn status(files: &[(&str, Option<&str>, Option<&str>)]) -> GitStatusResult {
        let files: Vec<Value> = files
            .iter()
            .map(|(p, s, u)| json!({"path": p, "staged": s, "unstaged": u}))
            .collect();
        serde_json::from_value(json!({
            "repo": "/r", "branch": "main", "head": "abc12345", "upstream": "origin/main",
            "ahead": 1, "behind": 0, "worktrees": [], "files": files,
        }))
        .unwrap()
    }

    fn row(path: &str, staged: bool, letter: &str) -> Row {
        Row {
            path: path.into(),
            orig_path: None,
            staged,
            letter: letter.into(),
        }
    }

    #[test]
    fn the_lists_hold_the_staged_files_first_and_a_file_with_two_states_is_in_both() {
        let s = status(&[
            ("a", None, Some("M")),
            ("b", Some("A"), None),
            ("c", Some("M"), Some("M")),
        ]);
        assert_eq!(
            rows_of(&s),
            vec![
                row("b", true, "A"),
                row("c", true, "M"),
                row("a", false, "M"),
                row("c", false, "M")
            ]
        );
        assert_eq!(
            items_of(&rows_of(&s)),
            vec![
                Item::Head {
                    staged: true,
                    count: 2
                },
                Item::File(0),
                Item::File(1),
                Item::Head {
                    staged: false,
                    count: 2
                },
                Item::File(2),
                Item::File(3),
            ]
        );
        assert_eq!(items_of(&[]).len(), 2);
    }

    struct Ui<'a> {
        screen: Entity<GitScreen>,
        core: Entity<CoreState>,
        fake: FakeCore,
        cx: &'a mut VisualTestContext,
    }

    /// A link with no reader thread: a thread of its own would wake a task under the test
    /// scheduler. The test hands each reply to the screen, as the task of the call does.
    fn ui(cx: &mut TestAppContext) -> Ui<'_> {
        cx.update(agentsi_ui::init);
        let (end, other) = UnixStream::pair().unwrap();
        let core = cx.new(|_| CoreState::new(Arc::new(Link::for_tests(end))));
        let (screen, cx) = {
            let core = core.clone();
            cx.add_window_view(|_, cx| GitScreen::new("alpha".into(), core, cx))
        };
        let mut ui = Ui {
            screen,
            core,
            fake: FakeCore(other),
            cx,
        };
        // The Config tab reads its file at once, then the screen reads the status.
        assert_eq!(ui.methods(2), ["git.config.get", "git.status"]);
        ui
    }

    impl Ui<'_> {
        /// The methods of the next `n` requests.
        fn methods(&mut self, n: usize) -> Vec<String> {
            (0..n)
                .map(|_| self.fake.request()["method"].as_str().unwrap().to_string())
                .collect()
        }

        fn draw(&mut self) {
            self.cx.update(|window, cx| window.draw(cx).clear(cx));
        }

        fn status(&mut self, s: GitStatusResult) {
            self.screen
                .update(self.cx, |s_, cx| s_.status_loaded(Ok(s), cx));
            self.draw();
        }

        fn rows(&mut self) -> Vec<Row> {
            self.screen.read_with(self.cx, |s, _| s.rows())
        }

        fn message(&mut self, text: &str) {
            let text = text.to_string();
            self.screen.update_in(self.cx, |s, window, cx| {
                let input = s.message(window, cx);
                input.update(cx, |i, cx| i.set_value(text, window, cx));
            });
        }

        fn can_commit(&mut self) -> bool {
            self.screen.read_with(self.cx, |s, cx| s.can_commit(cx))
        }

        /// True when the screen sent no request that the test did not read.
        fn no_request(&mut self) -> bool {
            self.fake.0.set_nonblocking(true).unwrap();
            let none = agentsi_proto::frame::read_frame(&mut self.fake.0).is_err();
            self.fake.0.set_nonblocking(false).unwrap();
            none
        }

        fn shows(&mut self, selector: &'static str) -> bool {
            self.cx.debug_bounds(selector).is_some()
        }

        fn emit(&mut self, n: Notification) {
            self.core
                .update(self.cx, |_, cx| cx.emit(crate::model::GitNotice(n)));
        }
    }

    fn commit(id: &str, subject: &str) -> Value {
        json!({"id": id, "subject": subject, "author": "Ada", "time": 1_700_000_000})
    }

    #[gpui::test]
    fn the_screen_stages_a_file_commits_it_with_a_message_and_shows_the_new_state(
        cx: &mut TestAppContext,
    ) {
        let mut ui = ui(cx);
        ui.status(status(&[("a.txt", None, Some("?"))]));
        let req = ui.fake.request();
        assert_eq!(req["method"], "git.diff");
        assert_eq!(
            req["params"],
            json!({"product": "alpha", "path": "a.txt", "staged": false})
        );
        let patch = "diff --git a/a.txt b/a.txt\nnew file mode 100644\nindex 0000000..e69de29\n--- /dev/null\n+++ b/a.txt\n@@ -0,0 +1 @@\n+hello\n";
        ui.screen.update(ui.cx, |s, cx| {
            s.diff_loaded(
                "a.txt",
                false,
                Ok(GitDiffResult {
                    patch: patch.into(),
                    truncated: false,
                }),
                cx,
            )
        });
        ui.draw();
        assert_eq!(ui.rows(), vec![row("a.txt", false, "?")]);
        // The button stays off: nothing is staged and there is no message.
        assert!(!ui.can_commit());

        // Space stages the file under the cursor.
        ui.screen.update(ui.cx, |s, cx| s.toggle_selected(cx));
        let req = ui.fake.request();
        assert_eq!(req["method"], "git.stage");
        assert_eq!(
            req["params"],
            json!({"product": "alpha", "paths": ["a.txt"]})
        );
        ui.screen.update(ui.cx, |s, cx| s.moved(Ok(GitDone {}), cx));
        assert_eq!(ui.methods(1), ["git.status"]);
        ui.status(status(&[("a.txt", Some("A"), None)]));
        let req = ui.fake.request();
        assert_eq!(
            (req["method"].as_str(), req["params"]["staged"].as_bool()),
            (Some("git.diff"), Some(true))
        );
        assert_eq!(ui.rows(), vec![row("a.txt", true, "A")]);

        // A staged file alone is not enough: the message is empty.
        assert!(!ui.can_commit());
        ui.message("feat: add a");
        assert!(ui.can_commit());
        ui.screen
            .update_in(ui.cx, |s, window, cx| s.commit(window, cx));
        let req = ui.fake.request();
        assert_eq!(req["method"], "git.commit");
        assert_eq!(
            req["params"],
            json!({"product": "alpha", "message": "feat: add a"})
        );
        let done = GitCommitResult {
            committed: true,
            commit: Some("abcdef0123456789".into()),
            output: String::new(),
        };
        ui.screen
            .update_in(ui.cx, |s, window, cx| s.committed(Ok(done), window, cx));
        assert_eq!(ui.methods(1), ["git.status"]);
        ui.status(status(&[]));
        ui.draw();

        // The new state: no file, the note with the id, and the message is empty again.
        assert!(ui.rows().is_empty());
        ui.screen.read_with(ui.cx, |s, cx| {
            assert_eq!(s.note, Some(Ok("Committed abcdef01.".to_string())));
            assert_eq!(s.text(cx), "");
            assert!(s.hook.is_none());
        });
        assert!(!ui.can_commit());
    }

    #[gpui::test]
    fn the_lists_the_diff_and_the_commit_bar_each_get_room(cx: &mut TestAppContext) {
        let mut ui = ui(cx);
        ui.status(status(&[
            ("a.txt", None, Some("M")),
            ("b.txt", Some("A"), None),
        ]));
        let patch = "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1 +1 @@\n-a\n+b\n";
        ui.screen.update(ui.cx, |s, cx| {
            s.diff_loaded(
                "b.txt",
                true,
                Ok(GitDiffResult {
                    patch: patch.into(),
                    truncated: false,
                }),
                cx,
            )
        });
        ui.draw();
        let (list, diff, bar) = (
            ui.cx.debug_bounds("git-list").unwrap(),
            ui.cx.debug_bounds("git-diff").unwrap(),
            ui.cx.debug_bounds("git-bar").unwrap(),
        );
        assert!(f32::from(list.size.height) > 100., "{list:?}");
        assert!(f32::from(diff.size.height) > 100., "{diff:?}");
        assert!(f32::from(diff.size.width) > 200., "{diff:?}");
        // The list is left of the diff, and the bar is under both.
        assert!(f32::from(list.right()) <= f32::from(diff.left()) + 1.);
        assert!(
            f32::from(bar.top()) >= f32::from(diff.bottom()) - 1.
                && f32::from(bar.top()) >= f32::from(list.bottom()) - 1.
        );
    }

    #[gpui::test]
    fn a_hook_that_refuses_the_commit_shows_its_output_and_keeps_the_message(
        cx: &mut TestAppContext,
    ) {
        let mut ui = ui(cx);
        ui.status(status(&[("a.txt", Some("A"), None)]));
        ui.message("feat: a");
        ui.screen
            .update_in(ui.cx, |s, window, cx| s.commit(window, cx));
        let refused = GitCommitResult {
            committed: false,
            commit: None,
            output: "lint failed: a.txt".into(),
        };
        ui.screen
            .update_in(ui.cx, |s, window, cx| s.committed(Ok(refused), window, cx));
        ui.draw();
        ui.screen.read_with(ui.cx, |s, cx| {
            assert_eq!(s.hook.as_deref(), Some("lint failed: a.txt"));
            assert_eq!(s.text(cx), "feat: a");
        });
        assert!(ui.cx.debug_bounds("git-hook").is_some());
        assert!(
            ui.can_commit(),
            "the owner fixes the hook and commits again"
        );
    }

    #[test]
    fn the_command_of_a_cut_diff_shows_that_file() {
        use super::whole_diff;
        assert_eq!(
            whole_diff("/w/app", "app/a.rs", false, false),
            "git -C /w/app diff -- ':(top,literal)app/a.rs'"
        );
        assert_eq!(
            whole_diff("/w", "it's.rs", true, false),
            r"git -C /w diff --cached -- ':(top,literal)it'\''s.rs'"
        );
        let dir = std::env::temp_dir().join(format!("agentsi-whole-{}", std::process::id()));
        let app = dir.join("app");
        std::fs::create_dir_all(&app).unwrap();
        let sh = |line: &str| {
            let out = std::process::Command::new("sh")
                .args(["-c", line])
                .current_dir("/")
                .output();
            String::from_utf8(out.unwrap().stdout).unwrap()
        };
        std::fs::write(app.join("new.rs"), "one\n").unwrap();
        sh(&format!("git init -q {}", dir.display()));
        // The project is a folder below the top of the repo.
        let repo = app.to_str().unwrap();
        assert!(sh(&whole_diff(repo, "app/new.rs", false, true)).contains("+one"));
        sh(&format!("git -C {repo} add new.rs"));
        assert!(sh(&whole_diff(repo, "app/new.rs", true, false)).contains("+one"));
        std::fs::write(app.join("new.rs"), "two\n").unwrap();
        assert!(sh(&whole_diff(repo, "app/new.rs", false, false)).contains("+two"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[gpui::test]
    fn a_cut_diff_shows_one_line_that_says_so(cx: &mut TestAppContext) {
        let mut ui = ui(cx);
        ui.status(status(&[("big.txt", None, Some("M"))]));
        let patch =
            "diff --git a/big.txt b/big.txt\n--- a/big.txt\n+++ b/big.txt\n@@ -1 +1 @@\n-a\n+b\n";
        ui.screen.update(ui.cx, |s, cx| {
            s.diff_loaded(
                "big.txt",
                false,
                Ok(GitDiffResult {
                    patch: patch.into(),
                    truncated: true,
                }),
                cx,
            )
        });
        ui.draw();
        assert!(ui.cx.debug_bounds("git-cut").is_some());
        // A diff of a file that is no longer selected changes nothing.
        ui.screen.update(ui.cx, |s, cx| {
            s.diff_loaded(
                "other.txt",
                false,
                Ok(GitDiffResult {
                    patch: String::new(),
                    truncated: false,
                }),
                cx,
            )
        });
        ui.draw();
        assert!(ui.cx.debug_bounds("git-cut").is_some());
    }

    #[gpui::test]
    fn the_screen_reads_again_when_it_gets_the_focus_and_the_history_tab_reads_the_log(
        cx: &mut TestAppContext,
    ) {
        let mut ui = ui(cx);
        ui.screen.update(ui.cx, |s, cx| s.show(false, cx));
        ui.screen.update(ui.cx, |s, cx| s.show(true, cx));
        assert_eq!(ui.methods(1), ["git.status"]);
        // Shown again while shown: no new read.
        ui.screen.update(ui.cx, |s, cx| s.show(true, cx));
        ui.screen.update(ui.cx, |s, cx| s.set_tab(Tab::History, cx));
        let req = ui.fake.request();
        assert_eq!(req["method"], "git.log");
        assert_eq!(req["params"]["limit"], 50);
        let log = serde_json::from_value(json!({"commits": [
            {"id": "0123456789abcdef", "subject": "feat: a", "author": "Ada", "time": 1_700_000_000}]})).unwrap();
        ui.screen.update(ui.cx, |s, cx| s.log_loaded(Ok(log), cx));
        ui.draw();
        ui.screen.update(ui.cx, |s, cx| s.set_tab(Tab::Config, cx));
        ui.draw();
    }

    #[gpui::test]
    fn a_click_on_a_commit_shows_its_files_and_the_diff_of_each_file(cx: &mut TestAppContext) {
        let mut ui = ui(cx);
        ui.screen.update(ui.cx, |s, cx| s.set_tab(Tab::History, cx));
        assert_eq!(ui.methods(1), ["git.log"]);
        let log = serde_json::from_value(json!({"commits": [
            commit("1111111111111111", "feat: two files"), commit("2222222222222222", "first")]}))
        .unwrap();
        ui.screen.update(ui.cx, |s, cx| s.log_loaded(Ok(log), cx));
        ui.draw();
        assert!(ui.shows("git-history"));
        assert!(!ui.shows("git-commit-files"));

        ui.screen.update(ui.cx, |s, cx| {
            s.select_commit("1111111111111111".into(), cx)
        });
        let req = ui.fake.request();
        assert_eq!(req["method"], "git.show");
        assert_eq!(
            req["params"],
            json!({"product": "alpha", "commit": "1111111111111111"})
        );
        let patch = "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1 +1 @@\n-a\n+b\n\
            diff --git a/b.txt b/b.txt\nnew file mode 100644\n--- /dev/null\n+++ b/b.txt\n@@ -0,0 +1 @@\n+new\n";
        let show: agentsi_proto::git_api::GitShowResult = serde_json::from_value(json!({
            "commit": commit("1111111111111111", "feat: two files"),
            "files": [{"path": "a.txt", "letter": "M"}, {"path": "b.txt", "letter": "A"}],
            "patch": patch, "truncated": false}))
        .unwrap();
        // An answer for a commit that is no longer selected changes nothing.
        ui.screen.update(ui.cx, |s, cx| {
            s.show_loaded("2222222222222222", Ok(show.clone()), cx)
        });
        ui.draw();
        assert!(!ui.shows("git-commit-diff"));
        ui.screen.update(ui.cx, |s, cx| {
            s.show_loaded("1111111111111111", Ok(show), cx)
        });
        ui.draw();
        let (files, diff) = (
            ui.cx.debug_bounds("git-commit-files").unwrap(),
            ui.cx.debug_bounds("git-commit-diff").unwrap(),
        );
        // The files are at the left of the diff.
        assert!(f32::from(files.right()) <= f32::from(diff.left()) + 1.);
        assert!(f32::from(diff.size.width) > 200., "{diff:?}");
        ui.screen.read_with(ui.cx, |s, _| {
            assert_eq!(s.history.file, 0);
            assert!(matches!(s.history.view, Some(super::DiffView::Patch)));
        });
        ui.screen.update(ui.cx, |s, cx| s.select_commit_file(1, cx));
        ui.draw();
        ui.screen.read_with(ui.cx, |s, _| {
            assert_eq!(s.history.file, 1);
            assert!(matches!(s.history.view, Some(super::DiffView::Patch)));
        });
        assert!(ui.no_request(), "a file of a loaded commit needs no call");
    }

    fn branches() -> Value {
        json!({
            "local": [
                {"name": "main", "head": "abc12345", "subject": "first", "current": true,
                 "upstream": "origin/main", "ahead": 1, "behind": 0},
                {"name": "feat", "head": "def67890", "subject": "wip", "current": false,
                 "upstream": null, "ahead": null, "behind": null}],
            "remote": [{"name": "origin/main", "head": "abc12345", "subject": "first",
                        "current": false, "upstream": null, "ahead": null, "behind": null}],
            "worktrees": [{"path": "/r", "branch": "main", "head": "abc12345"},
                          {"path": "/r-wt", "branch": "feat", "head": "def67890"}],
        })
    }

    #[gpui::test]
    fn the_branches_tab_lists_switches_shows_dirty_and_makes_a_branch(cx: &mut TestAppContext) {
        let mut ui = ui(cx);
        ui.screen
            .update(ui.cx, |s, cx| s.set_tab(Tab::Branches, cx));
        assert_eq!(ui.methods(1), ["git.branches"]);
        let list = serde_json::from_value(branches()).unwrap();
        ui.screen
            .update(ui.cx, |s, cx| s.branches_loaded(Ok(list), cx));
        ui.draw();
        assert!(ui.shows("git-branches"));
        assert!(ui.shows("git-worktree"));
        // The current branch is selected first.
        ui.screen.read_with(ui.cx, |s, _| {
            assert_eq!(s.branch.selected.as_deref(), Some("main"))
        });

        ui.screen.update(ui.cx, |s, cx| s.select_branch("feat", cx));
        ui.screen
            .update(ui.cx, |s, cx| s.switch_to("feat".into(), cx));
        let req = ui.fake.request();
        assert_eq!(req["method"], "git.switch");
        assert_eq!(req["params"], json!({"product": "alpha", "name": "feat"}));
        let dirty = serde_json::from_value(json!({"outcome": "dirty", "output": "",
            "files": [{"path": "a.txt", "staged": null, "unstaged": "M"}]}))
        .unwrap();
        ui.screen
            .update(ui.cx, |s, cx| s.switched("feat", Ok(dirty), cx));
        // The screen reads the status and the branches again.
        assert_eq!(ui.methods(2), ["git.status", "git.branches"]);
        ui.draw();
        assert!(ui.shows("git-dirty"));

        let done =
            serde_json::from_value(json!({"outcome": "done", "output": "", "files": []})).unwrap();
        ui.screen
            .update(ui.cx, |s, cx| s.switched("feat", Ok(done), cx));
        assert_eq!(ui.methods(2), ["git.status", "git.branches"]);
        ui.draw();
        assert!(!ui.shows("git-dirty"));
        assert!(ui.shows("git-sync-note"));

        ui.screen.update_in(ui.cx, |s, window, cx| {
            s.open_new_branch(Some("origin/main".into()), window, cx)
        });
        ui.draw();
        assert!(ui.shows("git-new-branch"));
        ui.screen.update_in(ui.cx, |s, window, cx| {
            let input = s.branch.form.as_ref().unwrap().input.clone();
            input.update(cx, |i, cx| i.set_value("topic", window, cx));
        });
        ui.screen.update(ui.cx, |s, cx| s.create_branch(cx));
        let req = ui.fake.request();
        assert_eq!(req["method"], "git.branch.create");
        assert_eq!(
            req["params"],
            json!({"product": "alpha", "name": "topic", "from": "origin/main"})
        );
        ui.screen
            .update(ui.cx, |s, cx| s.branch_created("topic", Ok(GitDone {}), cx));
        assert_eq!(ui.methods(1), ["git.branches"]);
        ui.draw();
        assert!(!ui.shows("git-new-branch"));
    }

    #[gpui::test]
    fn push_asks_a_confirm_that_lists_the_outgoing_commits_and_pushes_after_it(
        cx: &mut TestAppContext,
    ) {
        let mut ui = ui(cx);
        ui.status(status(&[]));
        ui.screen.update(ui.cx, |s, cx| s.ask_push(cx));
        let req = ui.fake.request();
        assert_eq!(req["method"], "git.outgoing");
        let out = serde_json::from_value(json!({
            "branch": "main", "head": "cccccccc33", "remote": "origin", "remote_branch": "main",
            "set_upstream": false,
            "count": 2, "commits": [commit("aaaaaaaa11", "two"), commit("bbbbbbbb22", "one")]}))
        .unwrap();
        ui.screen
            .update(ui.cx, |s, cx| s.outgoing_loaded(Ok(out), cx));
        ui.draw();
        assert!(ui.shows("git-push-confirm"));
        assert!(ui.no_request(), "nothing is pushed before the confirm");

        ui.screen.update(ui.cx, |s, cx| s.confirm_push(cx));
        let req = ui.fake.request();
        assert_eq!(req["method"], "git.push");
        assert_eq!(
            req["params"],
            json!({"product": "alpha", "branch": "main", "head": "cccccccc33"})
        );
        ui.draw();
        assert!(!ui.shows("git-push-confirm"));
        assert!(ui.shows("git-progress"));

        // A progress line of this product shows, one of another product does not.
        let line = |product: &str, text: &str| {
            Notification::of::<GitProgress>(&GitProgressParams {
                product: product.into(),
                op: "push".into(),
                line: text.into(),
            })
        };
        ui.emit(line("beta", "other"));
        ui.emit(line("alpha", "Writing objects: 100% (3/3)"));
        ui.screen.read_with(ui.cx, |s, _| {
            assert_eq!(
                s.sync.progress.as_deref(),
                Some("Writing objects: 100% (3/3)")
            )
        });
        let done = serde_json::from_value(json!({"outcome": "done", "output": ""})).unwrap();
        ui.screen
            .update(ui.cx, |s, cx| s.synced(super::sync::Op::Push, Ok(done), cx));
        assert_eq!(ui.methods(1), ["git.status"]);
        ui.draw();
        assert!(!ui.shows("git-progress"));
        assert!(ui.shows("git-sync-note"));

        // A cancel sends nothing.
        ui.screen.update(ui.cx, |s, cx| s.ask_push(cx));
        assert_eq!(ui.methods(1), ["git.outgoing"]);
        ui.screen.update(ui.cx, |s, cx| s.cancel_push(cx));
        ui.draw();
        assert!(!ui.shows("git-push-confirm"));
        assert!(ui.no_request());
    }

    #[gpui::test]
    fn a_diverged_pull_tells_the_owner_to_use_a_terminal(cx: &mut TestAppContext) {
        let mut ui = ui(cx);
        ui.screen.update(ui.cx, |s, cx| s.pull(cx));
        assert_eq!(ui.methods(1), ["git.pull"]);
        let r = serde_json::from_value(json!({"outcome": "diverged", "output": "fatal"})).unwrap();
        ui.screen
            .update(ui.cx, |s, cx| s.synced(super::sync::Op::Pull, Ok(r), cx));
        ui.screen.read_with(ui.cx, |s, _| {
            let note = s.sync.note.clone().unwrap().unwrap_err();
            assert!(note.contains("terminal"), "{note}");
        });
    }

    #[gpui::test]
    fn git_changed_of_its_product_reads_again_only_while_the_screen_is_in_view(
        cx: &mut TestAppContext,
    ) {
        let mut ui = ui(cx);
        let changed = |product: &str| {
            Notification::of::<GitChanged>(&GitChangedParams {
                product: product.into(),
            })
        };
        ui.emit(changed("alpha"));
        assert!(ui.no_request(), "a hidden screen reads on show");
        ui.screen.update(ui.cx, |s, cx| s.show(true, cx));
        assert_eq!(ui.methods(1), ["git.status"]);
        ui.emit(changed("beta"));
        assert!(ui.no_request());
        ui.emit(changed("alpha"));
        assert_eq!(ui.methods(1), ["git.status"]);
    }
}

/// The images of the git screen (`shots.rs`).
#[cfg(test)]
mod shot_tests {
    use std::os::unix::net::UnixStream;

    use gpui_kit::{AnyView, App, AppContext as _, Context, Entity, Window};
    use serde_json::{Value, json};

    use super::{GitScreen, Tab};
    use crate::model::LinkState;

    fn parse<T: serde::de::DeserializeOwned>(v: Value) -> T {
        serde_json::from_value(v).unwrap()
    }

    fn status(files: Value) -> Value {
        json!({
            "repo": "/home/ada/lumen", "branch": "feat/reminder-queue-with-a-long-name",
            "head": "abc12345", "upstream": "origin/main", "ahead": 2, "behind": 1,
            "worktrees": [{"path": "/r", "branch": "main", "head": "abc"},
                          {"path": "/r2", "branch": "x", "head": "def"}],
            "files": files,
        })
    }

    fn files() -> Value {
        json!([
            {"path": "src/queue.rs", "staged": "M", "unstaged": null},
            {"path": "crates/lumen-core/src/reminders/schedule_of_the_week.rs", "staged": "A", "unstaged": "M"},
            {"path": "new name.md", "orig_path": "old name.md", "staged": "R", "unstaged": null},
            {"path": "notes.txt", "staged": null, "unstaged": "?"},
            {"path": "gone.rs", "staged": null, "unstaged": "D"},
        ])
    }

    fn patch() -> String {
        String::from(
            "diff --git a/src/queue.rs b/src/queue.rs\n--- a/src/queue.rs\n+++ b/src/queue.rs\n\
             @@ -1,4 +1,5 @@\n fn send(reminder: &Reminder) -> Result<()> {\n-    queue.push(reminder)\n\
             +    queue.push(reminder)?;\n+    log::info!(\"a very long line that says which reminder went to the queue {reminder:?}\");\n }\n \n",
        )
    }

    fn take(
        state: &str,
        setup: impl Fn(&mut GitScreen, &mut Window, &mut Context<GitScreen>) + Clone + 'static,
    ) {
        let offline = state.ends_with("stale");
        crate::shots::take(state, move |window: &mut Window, cx: &mut App| {
            let (core, other): (_, UnixStream) = crate::shots::core(cx);
            let screen: Entity<GitScreen> =
                cx.new(|cx| GitScreen::new("lumen".into(), core.clone(), cx));
            let setup = setup.clone();
            screen.update(cx, |s, cx| setup(s, window, cx));
            if offline {
                core.update(cx, |c, cx| {
                    c.link_state = LinkState::Off("The core stopped.".into());
                    cx.notify();
                });
            }
            (AnyView::from(screen), (other, core))
        });
    }

    fn changes(s: &mut GitScreen, cx: &mut Context<GitScreen>) {
        s.status_loaded(Ok(parse(status(files()))), cx);
        let row = s.row().unwrap();
        s.diff_loaded(
            &row.path,
            row.staged,
            Ok(parse(json!({"patch": patch(), "truncated": false}))),
            cx,
        );
    }

    #[::core::prelude::v1::test]
    #[ignore = "writes images"]
    fn shots_of_git_changes() {
        take("changes", |s, _, cx| changes(s, cx));
        take("changes-stale", |s, _, cx| changes(s, cx));
        take("changes-loading", |_, _, _| {});
        take("changes-error", |s, _, cx| {
            s.status_loaded(Err("fatal: not a git repository".into()), cx)
        });
        take("changes-empty", |s, _, cx| {
            s.status_loaded(Ok(parse(status(json!([])))), cx)
        });
        take("changes-hook", |s, window, cx| {
            changes(s, cx);
            let out = (0..40)
                .map(|i| format!("lint: error {i} in src/queue.rs: a value is not used"))
                .collect::<Vec<_>>()
                .join("\n");
            s.committed(
                Ok(parse(
                    json!({"committed": false, "commit": null, "output": out}),
                )),
                window,
                cx,
            );
        });
        take("changes-long", |s, _, cx| {
            let many: Vec<Value> = (0..3000)
                .map(|i| json!({"path": format!("dir/file-{i:04}.rs"), "staged": null, "unstaged": "M"}))
                .collect();
            s.status_loaded(Ok(parse(status(Value::Array(many)))), cx);
            let row = s.row().unwrap();
            let mut long = String::from("@@ this patch has no header, so it shows as text @@\n");
            for i in 0..5000 {
                long += &format!("+line {i} of a long file\n");
            }
            s.diff_loaded(
                &row.path,
                row.staged,
                Ok(parse(json!({"patch": long, "truncated": true}))),
                cx,
            );
        });
    }

    #[::core::prelude::v1::test]
    #[ignore = "writes images"]
    fn shots_of_git_history() {
        let log = || {
            json!({"commits": [
                {"id": "1111111111111111", "subject": "feat: queue reminders with no date and keep their order", "author": "Ada", "time": 1_700_000_000},
                {"id": "2222222222222222", "subject": "first", "author": "Ada", "time": 1_690_000_000}]})
        };
        take("history", move |s, _, cx| {
            s.status_loaded(Ok(parse(status(json!([])))), cx);
            s.set_tab(Tab::History, cx);
            s.log_loaded(Ok(parse(log())), cx);
            s.select_commit("1111111111111111".into(), cx);
            s.show_loaded(
                "1111111111111111",
                Ok(parse(json!({
                    "commit": {"id": "1111111111111111", "subject": "feat", "author": "Ada", "time": 1},
                    "files": [{"path": "src/queue.rs", "letter": "M"}, {"path": "b.txt", "letter": "A"}],
                    "patch": patch(), "truncated": false}))),
                cx,
            );
        });
        take("history-empty", |s, _, cx| {
            s.status_loaded(Ok(parse(status(json!([])))), cx);
            s.set_tab(Tab::History, cx);
            s.log_loaded(Ok(parse(json!({"commits": []}))), cx);
        });
        take("history-error", |s, _, cx| {
            s.set_tab(Tab::History, cx);
            s.log_loaded(Err("The core did not answer.".into()), cx);
        });
    }

    #[::core::prelude::v1::test]
    #[ignore = "writes images"]
    fn shots_of_git_branches() {
        let list = || {
            json!({
                "local": [
                    {"name": "main", "head": "abc12345", "subject": "first", "current": true,
                     "upstream": "origin/main", "ahead": 1, "behind": 0},
                    {"name": "feat/reminder-queue-with-a-long-name", "head": "def67890",
                     "subject": "wip", "current": false, "upstream": null, "ahead": null, "behind": null}],
                "remote": [{"name": "origin/main", "head": "abc12345", "subject": "first",
                            "current": false, "upstream": null, "ahead": null, "behind": null}],
                "worktrees": [{"path": "/home/ada/.local/state/agentsi/worktrees/lumen/s001", "branch": "feat", "head": "def67890"}],
            })
        };
        take("branches", move |s, window, cx| {
            s.status_loaded(Ok(parse(status(json!([])))), cx);
            s.set_tab(Tab::Branches, cx);
            s.branches_loaded(Ok(parse(list())), cx);
            s.open_new_branch(None, window, cx);
        });
        take("branches-push", move |s, _, cx| {
            s.status_loaded(Ok(parse(status(json!([])))), cx);
            s.set_tab(Tab::Branches, cx);
            s.branches_loaded(Ok(parse(list())), cx);
            s.ask_push(cx);
            s.outgoing_loaded(
                Ok(parse(json!({
                    "branch": "main", "head": "cccccccc33", "remote": "origin", "remote_branch": "main",
                    "set_upstream": true, "count": 2, "commits": [
                        {"id": "aaaaaaaa11", "subject": "two", "author": "Ada", "time": 1},
                        {"id": "bbbbbbbb22", "subject": "one", "author": "Ada", "time": 1}]}))),
                cx,
            );
        });
        take("branches-error", |s, _, cx| {
            s.status_loaded(Ok(parse(status(json!([])))), cx);
            s.set_tab(Tab::Branches, cx);
            s.branches_loaded(Err("The core did not answer.".into()), cx);
        });
    }

    #[::core::prelude::v1::test]
    #[ignore = "writes images"]
    fn shots_of_git_config() {
        let data = json!({
            "path": "/home/ada/.local/share/agentsi/data/agentsi.db",
            "shared": [{"key": "user.name", "value": "Ada"}, {"key": "core.sshCommand", "value": "ssh -i ~/.ssh/a_long_key_name"}],
            "product": [{"key": "user.email", "value": "ada@example.invalid"}],
            "result": [{"key": "user.name", "value": "Ada", "source": "shared"}],
        });
        take("config", move |s, window, cx| {
            s.status_loaded(Ok(parse(status(json!([])))), cx);
            s.set_tab(Tab::Config, cx);
            let data = data.clone();
            s.config.update(cx, |c, cx| {
                c.loaded(Ok(parse(data)), cx);
                c.fill("alias.st", "!sh -c x", window, cx);
                c.add_from_form(window, cx);
            });
        });
        take("config-empty", |s, _, cx| {
            s.status_loaded(Ok(parse(status(json!([])))), cx);
            s.set_tab(Tab::Config, cx);
            s.config.update(cx, |c, cx| {
                c.loaded(
                    Ok(parse(
                        json!({"path": "/c", "shared": [], "product": [], "result": []}),
                    )),
                    cx,
                )
            });
        });
    }
}
