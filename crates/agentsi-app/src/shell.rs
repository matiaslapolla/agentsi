//! The window: the sidebar, the centre and one detail, under the lines about the connection and
//! below the floating layers.
//!
//! - The centre shows one conversation, the terminals of one project, or a page of the app
//!   (`shell/centre.rs`).
//! - The detail shows one screen of a project (`shell/detail.rs`).
//! - The window opens with no core, and connects by itself (`shell/link.rs`).
//!
//! At the first connection the shell restores the saved layout. Each change saves it again.
//! `screens/mod.rs` says how a unit adds a screen, and `needs.rs` how it adds a source to
//! "Needs you".

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use agentsi_proto::knowledge_api::{KbIndexParams, KnowledgeIndex};
use agentsi_ui::bench::{Bench, BenchKind};
use agentsi_ui::kit;
use agentsi_ui::layer::{Layer, layer};
use futures::StreamExt;
use futures::channel::mpsc;
use gpui_kit::component::dock::{panel_handle, register_panel};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::actions;
use crate::alerts::{Alerts, Raised};
use crate::bench::{BenchHandle, BenchPlan};
use crate::columns::ScreenColumns;
use crate::connect::Line;
use crate::files::HideIgnored;
use crate::grid::{self, GridId};
use crate::layout::{self, CentreSave, Layout, SpaceSave, TERMINAL_PANEL};
use crate::menus::{self, Cmd, MenuRequest, RunRequest, Target};
use crate::model::{CoreEvent, CoreState, ProductRef, take_sessions};
use crate::nav::{Nav, ScreenRequest};
use crate::needs::Go;
use crate::palette::{Palette, PaletteStep, Recent};
use crate::pane::{QUITTING, TerminalPanel};
use crate::prompt::{Prompt, PromptEvent};
use crate::screens::decisions::DecisionsScreen;
use crate::screens::git::{GitScreen, Tab as GitTab};
use crate::screens::meeting;
use crate::screens::news;
use crate::screens::parts::{FIRST_SCREEN_READY, Live, first_screen_ready};
use crate::screens::settings::{OpenedSection, Section, SettingsFeed, SettingsFeedGlobal};
use crate::screens::{ScreenKind, ScreenPanel, ScreenSpec};
use crate::shelf::{Doc, Shelf};
use crate::sidebar::{Arranged, Pick, Sidebar, arranged};

mod alert_actions;
mod centre;
mod detail;
#[cfg(test)]
pub(crate) mod fake;
mod link;
mod menu_actions;
mod palette_actions;
#[cfg(test)]
mod shots;
#[cfg(test)]
mod tests;

pub use centre::Centre;
pub use palette_actions::keep_settings;

/// The time between a change of the layout and its save.
const SAVE_DELAY: Duration = Duration::from_millis(300);
/// How long the quit waits for the core to take the last settings.
const QUIT_WAIT: Duration = Duration::from_secs(1);
/// The version of the docks in the saved layout.
const DOCK_VERSION: usize = 1;

/// The terminal panels that the shell opened or restored, to find them again.
#[derive(Default)]
pub struct Open {
    pub terminals: Vec<WeakEntity<TerminalPanel>>,
}

/// Where the shell keeps its layout.
#[derive(Clone)]
pub enum Persist {
    /// Read the layout at start and write it on each change.
    Save(Doc),
    /// Read it, never write it: the start bench.
    ReadOnly(Doc),
    /// No saved layout: the other benches.
    None,
}

/// A terminal, by its id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaneRef {
    pub id: String,
}

/// What a prompt of the shell asks about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    /// Another title of this conversation.
    ChatTitle(String),
    /// The title of a new ticket for this product.
    NewTicket(ProductRef),
    /// What the ticket waits on: the product and the ticket id.
    TicketWait(ProductRef, String),
    /// The branch that the worktree of this product switches to.
    SwitchBranch(ProductRef),
    /// The model of the conversation on screen.
    ChatModel,
    /// The effort of the conversation on screen.
    ChatEffort,
}

pub(crate) struct Asking {
    what: Ask,
    prompt: Entity<Prompt>,
    /// The palette under the question, when a palette entry asked it.
    pub(crate) step: Option<PaletteStep>,
    _answer: Subscription,
}

/// What runs after a yes in the dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Confirmed {
    Menu(Target, Cmd),
    /// Deletes a conversation and the changes of its work copy, which the version names.
    DeleteChanges(ProductRef, String, String),
    RestartCore,
}

/// The question of the dialog. It stays after the answer, so the dialog can leave with its words.
#[derive(Clone)]
pub(crate) struct Confirm {
    pub question: menus::Question,
    pub what: Confirmed,
    pub open: bool,
}

pub struct Shell {
    pub(crate) core: Entity<CoreState>,
    /// The terminals of each project that has one open.
    grids: BTreeMap<GridId, centre::Grid>,
    centre: Centre,
    /// What the centre showed last of each project, in this run.
    last: BTreeMap<ProductRef, centre::Last>,
    detail: detail::Detail,
    /// The screens that the owner used last, newest first.
    screens: Vec<Entity<ScreenPanel>>,
    sidebar: Entity<Sidebar>,
    /// The owner closed the sidebar of a window that has room for it.
    sidebar_closed: bool,
    /// The sidebar of a narrow window is open over the centre.
    folded_open: bool,
    open: Rc<RefCell<Open>>,
    connection: link::Connection,
    pub(crate) palette: Option<Palette>,
    /// The targets that the owner opened last, for the palette.
    pub(crate) recent: Recent,
    pub(crate) asking: Option<Asking>,
    pub(crate) confirm: Option<Confirm>,
    /// The context menu that is open.
    menu: Option<menu_actions::OpenMenu>,
    /// The link under the pointer when the menu of a terminal opened.
    menu_link: Option<agentsi_term_view::Link>,
    toasts: Entity<kit::Toasts>,
    /// The notices about the data that the owner closed.
    seen_notices: Vec<String>,
    /// The version of the last "What's new". `None` until the core said where its data is from.
    seen_version: Option<String>,
    persist: Persist,
    /// false until the restore ended: a save before it would write an empty layout.
    restored: bool,
    save: Option<Task<()>>,
    bench: Option<Bench>,
    plan: Option<BenchPlan>,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

/// Registers the panel builder of the saved docks. Call it once, before the restore.
pub fn register_panels(core: &Entity<CoreState>, open: &Rc<RefCell<Open>>, cx: &mut App) {
    let (core, open) = (core.clone(), open.clone());
    register_panel(cx, TERMINAL_PANEL, move |ctx, window, cx| {
        let id = layout::terminal_of(ctx.state())
            .unwrap_or_default()
            .to_string();
        let core = core.clone();
        let panel = cx.new(|cx| TerminalPanel::new(id, core, None, None, window, cx));
        open.borrow_mut().terminals.push(panel.downgrade());
        panel_handle(panel)
    });
}

impl Shell {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        core: Entity<CoreState>,
        line: Line,
        open: Rc<RefCell<Open>>,
        persist: Persist,
        bench: Option<Bench>,
        plan: Option<BenchPlan>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let probe = plan.as_ref().and_then(|p| p.probe.clone());
        let sidebar = cx.new(|cx| Sidebar::new(core.clone(), probe, cx));
        let mut subscriptions = vec![
            cx.subscribe_in(&sidebar, window, |this, _, pick: &Pick, window, cx| {
                this.picked(pick.clone(), window, cx)
            }),
            cx.subscribe(&sidebar, |this, _, _: &Arranged, cx| this.schedule_save(cx)),
            cx.observe(&core, |this, _, cx| {
                this.sync_here(cx);
                cx.notify()
            }),
        ];
        // A write of the core, also one by the CLI, makes the open screens read again.
        subscriptions.push(cx.subscribe_in(
            &core,
            window,
            |this, core, e: &CoreEvent, window, cx| match e {
                CoreEvent::Products => {
                    this.repair_active(window, cx);
                    Self::read_sessions(core.clone(), cx);
                }
                CoreEvent::DataChanged => this.reload_data(cx),
                // The screens of the agents hear it themselves.
                CoreEvent::Runs => {}
            },
        ));
        if let Some(center) = Alerts::try_get(cx) {
            subscriptions.push(cx.subscribe_in(
                &center,
                window,
                |this, _, raised: &Raised, window, cx| this.alert_raised(&raised.0, window, cx),
            ));
        }
        subscriptions.push(cx.observe_global::<OpenedSection>(|this, cx| this.schedule_save(cx)));
        subscriptions.push(cx.observe_global::<ScreenColumns>(|this, cx| this.schedule_save(cx)));
        subscriptions.push(cx.observe_global::<HideIgnored>(|this, cx| this.schedule_save(cx)));
        let hub = menus::install(cx);
        subscriptions.push(cx.subscribe_in(
            &hub,
            window,
            |this, _, r: &MenuRequest, window, cx| this.open_menu(r.clone(), window, cx),
        ));
        subscriptions.push(
            cx.subscribe_in(&hub, window, |this, _, r: &RunRequest, window, cx| {
                this.run_menu(r.0.clone(), r.1, window, cx)
            }),
        );
        let (nav, requests) = Nav::channel();
        cx.set_global(nav);
        let (runs, claude_runs) = crate::nav::Runs::channel();
        cx.set_global(runs);
        let (edits, edit_requests) = crate::nav::Edits::channel();
        cx.set_global(edits);
        let (terminals, terminal_requests) = crate::nav::Terminals::channel();
        cx.set_global(terminals);
        let feed = cx.new(|_| SettingsFeed);
        cx.set_global(SettingsFeedGlobal(feed.clone()));
        if let Some(b) = &bench {
            cx.set_global(BenchHandle(b.clone()));
            b.start(window, cx);
        }
        let toasts = cx.new(|_| kit::Toasts::default());
        let mut shell = Shell {
            core,
            grids: BTreeMap::new(),
            centre: Centre::Nothing,
            last: BTreeMap::new(),
            detail: detail::Detail::default(),
            screens: Vec::new(),
            sidebar,
            sidebar_closed: false,
            folded_open: false,
            open,
            connection: link::Connection::default(),
            palette: None,
            recent: Recent::default(),
            asking: None,
            confirm: None,
            menu: None,
            menu_link: None,
            toasts,
            seen_notices: Vec::new(),
            seen_version: None,
            persist,
            restored: false,
            save: None,
            bench,
            plan,
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        shell.pump_requests(requests, window, cx);
        shell.pump_claude_runs(claude_runs, window, cx);
        shell.pump_edits(edit_requests, window, cx);
        shell.pump_terminals(terminal_requests, window, cx);
        shell.keep_connected(line, feed, window, cx);
        window.focus(&shell.focus, cx);
        shell
    }

    /// Opens the screens that a screen asks for.
    fn pump_requests(
        &self,
        mut requests: mpsc::UnboundedReceiver<ScreenRequest>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            while let Some(r) = requests.next().await {
                let _ = this.update_in(cx, |this, window, cx| this.show_screen(r, window, cx));
            }
        })
        .detach();
    }

    /// Opens a Claude terminal for each "Run in Claude" click of a screen.
    fn pump_claude_runs(
        &self,
        mut runs: mpsc::UnboundedReceiver<crate::nav::ClaudeRun>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            while let Some(r) = runs.next().await {
                let _ = this.update_in(cx, |this, window, cx| {
                    let product = ProductRef { id: r.product };
                    this.open_terminal_in(
                        Some(product),
                        vec!["claude".into(), crate::nav::claude_prompt(&r.text)],
                        window,
                        cx,
                    )
                });
            }
        })
        .detach();
    }

    /// Opens a path link of a pane in the editor, for each link that a pane sends.
    fn pump_edits(
        &self,
        mut edits: mpsc::UnboundedReceiver<crate::nav::EditRequest>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            while let Some(r) = edits.next().await {
                let editor = std::env::var("EDITOR").ok();
                let _ =
                    this.update_in(cx, |this, window, cx| this.edit_file(r, editor, window, cx));
            }
        })
        .detach();
    }

    /// Shows each terminal that a page asks for.
    fn pump_terminals(
        &self,
        mut requests: mpsc::UnboundedReceiver<PaneRef>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            while let Some(p) = requests.next().await {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.focus_terminal(&p.id, window, cx)
                });
            }
        })
        .detach();
    }

    /// `$EDITOR +line path` in a new terminal in the folder of the pane. `editor` is
    /// the `$EDITOR`. With no editor it opens the file as a
    /// `file://` URL.
    pub(super) fn edit_file(
        &mut self,
        r: crate::nav::EditRequest,
        editor: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let core = self.core.clone();
        let Some(t) = core.read(cx).terminals.get(&r.pane).cloned() else {
            self.notice("This terminal is gone.", cx);
            return;
        };
        let home = std::env::var("HOME").ok();
        let Some(full) = crate::pane::resolve_path(&r.path, &t.cwd, home.as_deref()) else {
            self.notice(
                &format!(
                    "The folder of this terminal is not known, so {} cannot open.",
                    r.path
                ),
                cx,
            );
            return;
        };
        if !std::path::Path::new(&full).exists() {
            self.notice(&format!("{full} does not exist."), cx);
            return;
        }
        // A relative path stays as the pane showed it, in the folder of the pane.
        let (cwd, arg) = if r.path.starts_with('/') || r.path.starts_with("~/") {
            let dir = std::path::Path::new(&full)
                .parent()
                .map(|d| d.to_string_lossy().into_owned())
                .unwrap_or_else(|| "/".into());
            (dir, full.clone())
        } else {
            (t.cwd.clone(), r.path.clone())
        };
        match crate::pane::editor_argv(&arg, r.line, editor.as_deref()) {
            Some(argv) => self.create_terminal(cwd, argv, t.product, None, window, cx),
            None => cx.open_url(&crate::pane::file_url(&full)),
        }
    }

    fn restore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(plan) = self.plan.clone() {
            self.restored = true;
            plan.run(self, window, cx);
            return;
        }
        let saved = match &self.persist {
            Persist::Save(d) | Persist::ReadOnly(d) => layout::read(d),
            Persist::None => {
                self.restored = true;
                return;
            }
        };
        Self::read_sessions(self.core.clone(), cx);
        let mut saved = saved.unwrap_or_default();
        self.recent = Recent::load(&saved.recent);
        self.seen_notices = std::mem::take(&mut saved.seen_notices);
        self.seen_version = saved.seen_version.take();
        self.sidebar_closed = saved.sidebar_closed;
        let (tree, order) = (
            std::mem::take(&mut saved.tree),
            std::mem::take(&mut saved.order),
        );
        self.sidebar.update(cx, |s, cx| s.arrange(tree, order, cx));
        cx.set_global(HideIgnored(saved.hide_ignored));
        cx.set_global(ScreenColumns::load(&saved.columns));
        // Before the centre, so a saved settings screen opens at the section.
        if let Some(s) = saved.settings_section.as_deref().and_then(Section::from_id) {
            cx.set_global(OpenedSection(s));
        }
        self.restore_grids(std::mem::take(&mut saved.spaces), window, cx);
        if let Some(d) = &saved.detail {
            self.detail.wide = d.wide;
            self.detail.width = d.width.unwrap_or(self.detail.width);
        }
        // The active project comes first: the detail follows it.
        let active = saved
            .active_product
            .map(|id| ProductRef { id })
            .filter(|p| self.has_product(p, cx))
            .or_else(|| self.products(cx).into_iter().next().map(|(p, _)| p));
        if let Some(p) = &active {
            self.activate(p, window, cx);
        }
        match saved.centre {
            Some(CentreSave::Terminals { space })
                if self.grids.contains_key(&GridId::from_key(&space)) =>
            {
                self.show(Centre::Terminals(GridId::from_key(&space)), window, cx);
            }
            Some(CentreSave::Screen { screen }) if self.can_show(&screen, cx) => {
                self.show_screen(screen, window, cx)
            }
            _ => {
                if let Some(p) = &active {
                    self.select_product(p, window, cx);
                }
            }
        }
        if let Some(d) = saved.detail
            && let Some(spec) = d.screen.filter(|s| self.can_show(s, cx))
        {
            let panel = self.screen(spec, window, cx);
            if d.open {
                self.show_detail(panel, cx);
            } else {
                self.detail.screen = Some(panel);
            }
        }
        self.focus_centre(window, cx);
        self.restored = true;
        self.grids_changed(cx);
        // The start bench waits for the first screen. A centre of terminals, and no project at
        // all, have none.
        if !matches!(self.centre, Centre::Screen(_)) {
            first_screen_ready();
        }
        cx.notify();
    }

    /// After an update, opens "What's new" one time in the detail. `updated_data` says that the
    /// data is older than this version, for a version that saved none.
    fn news_once(&mut self, updated_data: bool, window: &mut Window, cx: &mut Context<Self>) {
        // A bench and a window that saves nothing would show it at each start.
        if !self.restored || !matches!(self.persist, Persist::Save(_)) {
            return;
        }
        if news::is_new(self.seen_version.as_deref(), updated_data, news::VERSION) {
            if kit::Frame::has_room(window, self.sidebar_shown(window)) {
                // The focus stays in the centre.
                let panel = self.screen(ScreenSpec::news(), window, cx);
                self.show_detail(panel, cx);
            } else {
                // The detail would cover the centre.
                let me = cx.weak_entity();
                let text = format!("AgentSI is now version {}.", news::VERSION);
                let toast = kit::Toast::info(text).action("What's new", move |window, cx| {
                    let _ = me.update(cx, |this, cx| {
                        this.show_screen(ScreenSpec::news(), window, cx)
                    });
                });
                self.toasts.update(cx, |t, cx| t.show(toast, cx));
            }
        }
        if self.seen_version.as_deref() != Some(news::VERSION) {
            self.seen_version = Some(news::VERSION.into());
            self.schedule_save(cx);
        }
    }

    /// The core still has the project and the conversation of `spec`.
    fn can_show(&self, spec: &ScreenSpec, cx: &App) -> bool {
        let core = self.core.read(cx);
        let there = spec.product.is_empty() || core.product(&spec.product).is_some();
        let chat = spec.kind != crate::screens::ScreenKind::Desk
            || spec
                .arg
                .as_ref()
                .is_none_or(|id| core.chats.get(id).is_some());
        spec.is_whole() && there && chat
    }

    /// Loads the saved docks. A terminal that the core does not have goes, and the owner hears
    /// how many did.
    fn restore_grids(
        &mut self,
        saved: BTreeMap<String, SpaceSave>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let known: BTreeSet<String> = self.core.read(cx).terminals.keys().cloned().collect();
        let mut gone = 0;
        for (key, mut space) in saved {
            gone += layout::prune(&mut space.dock, &known).len();
            if !layout::holds_a_panel(&space.dock.center) {
                continue;
            }
            let dock = self.grid(&GridId::from_key(&key), window, cx);
            // The owner opened a terminal here before the restore. A load would remove its
            // panel, and a removal ends the program.
            if grid::zones(dock.read(cx))
                .iter()
                .any(|z| !z.panels.is_empty())
            {
                continue;
            }
            dock.update(cx, |d, cx| {
                if let Err(e) = d.load(space.dock, window, cx) {
                    eprintln!("agentsi-app: the terminals of {key} do not load: {e}");
                }
            });
        }
        if gone > 0 {
            let s = if gone == 1 { "" } else { "s" };
            self.notice(
                &format!("{gone} terminal{s} of the last time ended with the core of AgentSI."),
                cx,
            );
        }
    }

    pub(crate) fn schedule_save(&mut self, cx: &mut Context<Self>) {
        let Persist::Save(doc) = self.persist.clone() else {
            return;
        };
        if !self.restored {
            return;
        }
        self.save = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVE_DELAY).await;
            let _ = this.update(cx, |this, cx| this.save_now(&doc, cx));
        }));
    }

    pub fn save_now(&self, to: &Doc, cx: &App) {
        let sidebar = self.sidebar.read(cx);
        let spaces = self
            .grids
            .iter()
            .map(|(id, g)| {
                (
                    id.key(),
                    SpaceSave {
                        dock: g.dock.read(cx).dump(cx),
                    },
                )
            })
            .filter(|(_, s)| layout::holds_a_panel(&s.dock.center))
            .collect();
        // Only what the core still says: the list does not grow with each start.
        let notices = &self.core.read(cx).data_notices;
        let seen = self.seen_notices.iter();
        let layout = Layout {
            version: layout::VERSION,
            active_product: self.core.read(cx).active.as_ref().map(|p| p.id.clone()),
            tree: sidebar.tree().clone(),
            order: sidebar.order().to_vec(),
            centre: self.save_centre(cx),
            spaces,
            detail: Some(self.detail.save(cx)),
            sidebar_closed: self.sidebar_closed,
            settings_section: cx
                .try_global::<OpenedSection>()
                .map(|s| s.0.id().to_string()),
            columns: cx
                .try_global::<ScreenColumns>()
                .map(ScreenColumns::save)
                .unwrap_or_default(),
            hide_ignored: cx.try_global::<HideIgnored>().is_some_and(|h| h.0),
            recent: self.recent.save(),
            seen_notices: seen
                .filter(|n| notices.is_empty() || notices.contains(n))
                .cloned()
                .collect(),
            seen_version: self.seen_version.clone(),
        };
        if let Err(e) = layout::write(to, &layout) {
            eprintln!("agentsi-app: cannot save the layout: {e}");
        }
    }

    /// Saves the layout at once and marks the quit, so no panel kills its terminal. It waits for
    /// the core to take the last settings, at most [`QUIT_WAIT`].
    pub fn before_quit(&self, cx: &App) {
        QUITTING.store(true, Ordering::Relaxed);
        if let Persist::Save(doc) = &self.persist
            && self.restored
        {
            self.save_now(doc, cx);
        }
        if let Some(shelf) = cx.try_global::<Shelf>() {
            // With no core there is nobody to wait for.
            let wait = if self.core.read(cx).is_up() {
                QUIT_WAIT
            } else {
                Duration::ZERO
            };
            shelf.close(wait);
        }
    }

    pub fn core(&self) -> &Entity<CoreState> {
        &self.core
    }

    pub fn bench(&self) -> Option<&Bench> {
        self.bench.as_ref()
    }

    /// The bench that times each frame of this window.
    fn stream_bench(&self) -> Option<&Bench> {
        self.bench
            .as_ref()
            .filter(|b| b.kind() == BenchKind::Stream)
    }

    pub fn open(&self) -> &Rc<RefCell<Open>> {
        &self.open
    }

    /// What the owner chose in the sidebar.
    fn picked(&mut self, pick: Pick, window: &mut Window, cx: &mut Context<Self>) {
        match pick {
            Pick::Search => {
                self.folded_open = false;
                self.toggle_palette(window, cx)
            }
            Pick::Settings => self.show_screen(ScreenSpec::settings(), window, cx),
            Pick::AddProject => self.add_project(window, cx),
            Pick::Need(need) => self.go(need.go, window, cx),
            Pick::Project(p) => self.select_product(&p, window, cx),
            Pick::NewChat(p) => self.new_chat(&p, window, cx),
            Pick::Chat(p, id) => self.show_screen(ScreenSpec::chat(&p.id, &id), window, cx),
            Pick::Terminal(id) => self.focus_terminal(&id, window, cx),
        }
    }

    pub(crate) fn go(&mut self, go: Go, window: &mut Window, cx: &mut Context<Self>) {
        match go {
            Go::Terminal(id) => self.focus_terminal(&id, window, cx),
            Go::Screen(spec) => self.show_screen(spec, window, cx),
        }
    }

    fn add_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_screen(ScreenSpec::add_project(), window, cx)
    }

    /// The sidebar is in view: beside the centre, or over it in a narrow window.
    fn sidebar_shown(&self, window: &Window) -> bool {
        if kit::Frame::is_narrow(window) {
            self.folded_open
        } else {
            !self.sidebar_closed
        }
    }

    /// Opens or closes the sidebar. The focus goes to its list, and back to the centre.
    pub fn toggle_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open = !self.sidebar_shown(window);
        if kit::Frame::is_narrow(window) {
            self.folded_open = open;
        } else {
            self.sidebar_closed = !open;
            self.schedule_save(cx);
        }
        if open {
            let list = self.sidebar.read(cx).list_focus();
            window.focus(&list, cx);
        } else {
            self.focus_centre(window, cx);
        }
        cx.notify();
    }

    /// After a change of the product list: an active product that its core no longer lists
    /// gives its place to the first product. A page about it goes too.
    fn repair_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let active = self.core.read(cx).active.clone();
        let kept = self.core.read(cx).keep_active(active.as_ref());
        if kept == active || !self.restored {
            return;
        }
        self.core.update(cx, |s, cx| {
            s.active = kept.clone();
            cx.notify();
        });
        let gone = active.map(|p| p.id).unwrap_or_default();
        let about = |p: &Entity<ScreenPanel>| p.read(cx).product == gone;
        let centre = match &self.centre {
            Centre::Screen(p) => about(p),
            Centre::Terminals(_) | Centre::Nothing => false,
        };
        let detail = self.detail_screen().is_some_and(about);
        if detail {
            self.close_detail(window, cx);
        }
        self.screens.retain(|p| p.read(cx).product != gone);
        if centre {
            match kept {
                Some(p) => self.select_product(&p, window, cx),
                None => self.show(Centre::Nothing, window, cx),
            }
        }
        self.schedule_save(cx);
    }

    /// The last terminal of the centre is gone: the centre shows the newest conversation.
    fn after_terminals_left(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Centre::Terminals(id) = self.centre.clone() else {
            return;
        };
        if self.terminal_in_view(cx).is_some() {
            return;
        }
        let product = id.product().cloned().or(self.core.read(cx).active.clone());
        match product.filter(|p| self.has_product(p, cx)) {
            Some(p) => self.show_screen(ScreenSpec::desk(&p.id), window, cx),
            None => self.show(Centre::Nothing, window, cx),
        }
    }

    fn has_product(&self, product: &ProductRef, cx: &App) -> bool {
        self.core.read(cx).product(&product.id).is_some()
    }

    /// Makes `product` active and shows its newest conversation.
    pub fn open_desk(&mut self, product: &ProductRef, window: &mut Window, cx: &mut Context<Self>) {
        if self.has_product(product, cx) {
            self.show_screen(ScreenSpec::desk(&product.id), window, cx);
        }
    }

    /// Each product in the order of the sidebar, with its name in the palette.
    pub(crate) fn products(&self, cx: &App) -> Vec<(ProductRef, String)> {
        let products = &self.core.read(cx).products;
        arranged(products, self.sidebar.read(cx).order())
            .into_iter()
            .map(|p| (ProductRef { id: p.id.clone() }, p.name.clone()))
            .collect()
    }

    /// Opens a screen of the active product.
    fn show_active(
        &mut self,
        spec: fn(&str) -> ScreenSpec,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.core.read(cx).active.clone() {
            Some(p) => self.show_screen(spec(&p.id), window, cx),
            None => self.notice(NO_PROJECT, cx),
        }
    }

    /// The project and the id of the conversation in the centre.
    fn chat_in_view(&self, cx: &App) -> Option<(String, String)> {
        let Centre::Screen(p) = &self.centre else {
            return None;
        };
        let p = p.read(cx);
        let id = p.arg.clone().filter(|_| p.kind == ScreenKind::Desk)?;
        Some((p.product.clone(), id))
    }

    /// Opens the decisions of the active project and runs `act` on them.
    fn on_decisions(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        act: impl FnOnce(&mut DecisionsScreen, &mut Window, &mut Context<DecisionsScreen>),
    ) {
        self.show_active(ScreenSpec::decisions, window, cx);
        let screen = self.detail_screen().and_then(|p| p.read(cx).decisions());
        if let Some(screen) = screen {
            screen.update(cx, |s, cx| act(s, window, cx));
        }
    }

    /// Reads the documents and the commits of the active project again, for the agents.
    fn update_index(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.core.read(cx).active.clone() else {
            return self.notice(NO_PROJECT, cx);
        };
        let call = self
            .core
            .read(cx)
            .link
            .call::<KnowledgeIndex>(&KbIndexParams {
                product: p.id,
                force: false,
            });
        cx.spawn(async move |this, cx| {
            let result = call.await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(r) => {
                    let took = r.ms as f64 / 1000.0;
                    this.notice(&format!("The index is new. It took {took:.1} s."), cx)
                }
                Err(e) => this.failed("The index was not updated", &e.to_string(), cx),
            });
        })
        .detach();
    }

    /// Starts the meeting in the question field of the open meeting screen of `product`.
    fn start_meeting(&self, product: &ProductRef, cx: &mut Context<Self>) {
        let spec = ScreenSpec::meeting(&product.id);
        let panel = self
            .open_screens()
            .into_iter()
            .find(|p| p.read(cx).is(&spec));
        if let Some(p) = panel {
            p.update(cx, |p, cx| p.start_meeting(cx));
        }
    }

    /// Runs `f` on each open screen `spec` of the active product.
    fn on_active(
        &self,
        spec: fn(&str) -> ScreenSpec,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl Fn(&mut ScreenPanel, &mut Window, &mut Context<ScreenPanel>),
    ) {
        let Some(p) = self.core.read(cx).active.clone() else {
            return;
        };
        let spec = spec(&p.id);
        for panel in self.open_screens() {
            if panel.read(cx).is(&spec) {
                panel.update(cx, |p, cx| f(p, window, cx));
            }
        }
    }

    /// Shows the git screen of the active product and acts on it.
    fn on_git(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl Fn(&mut GitScreen, &mut Window, &mut Context<GitScreen>),
    ) {
        self.show_active(ScreenSpec::git, window, cx);
        self.on_active(ScreenSpec::git, window, cx, |p, window, cx| {
            if let Some(git) = p.git() {
                git.update(cx, |s, cx| f(s, window, cx));
            }
        });
    }

    /// Reads each open screen from its core again.
    fn reload_screens(&self, cx: &mut Context<Self>) {
        for p in self.open_screens() {
            p.update(cx, |p, cx| p.reload(cx));
        }
    }

    /// Reads the open screens again after a change of the data. The settings follow their own
    /// events, and the guide has no data.
    fn reload_data(&self, cx: &mut Context<Self>) {
        for p in self.open_screens() {
            let kind = p.read(cx).kind;
            // The local sessions are files of other programs: no change of the data is in them.
            if !kind.of_no_product() && kind != crate::screens::ScreenKind::Sessions {
                p.update(cx, |p, cx| p.reload(cx));
            }
        }
    }

    /// Reads the story sessions of each product of `core`.
    fn read_sessions(core: Entity<CoreState>, cx: &mut Context<Self>) {
        let reads = core.update(cx, |s, _| {
            let all: Vec<String> = s.products.iter().map(|p| p.id.clone()).collect();
            s.read_sessions(all)
        });
        cx.spawn(async move |_, cx| take_sessions(&core, reads, cx))
            .detach();
    }

    fn toggle_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.is_some() {
            self.close_palette(window, cx);
        } else {
            self.open_palette("", window, cx);
        }
    }

    /// Closes the palette. The focus goes back to the centre.
    pub(crate) fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(palette) = self.palette.take() else {
            return;
        };
        // An entry that asks a question has the focus now, and Escape there comes back here.
        if let Some(asking) = self.asking.as_mut() {
            asking.step.get_or_insert(PaletteStep {
                query: palette.query().to_string(),
            });
            cx.notify();
            return;
        }
        self.refocus(window, cx);
    }

    /// Opens the question for `what`.
    pub fn ask(&mut self, what: Ask, window: &mut Window, cx: &mut Context<Self>) {
        let Some(prompt) = self
            .menu_prompt(&what, window, cx)
            .or_else(|| self.step_prompt(&what, window, cx))
        else {
            return;
        };
        let answer = cx.subscribe_in(&prompt, window, |this, _, e: &PromptEvent, window, cx| {
            this.asked(e.clone(), window, cx)
        });
        self.asking = Some(Asking {
            what,
            prompt,
            step: None,
            _answer: answer,
        });
        cx.notify();
    }

    /// Asks before `what` runs.
    pub(crate) fn ask_yes(
        &mut self,
        question: menus::Question,
        what: Confirmed,
        cx: &mut Context<Self>,
    ) {
        self.confirm = Some(Confirm {
            question,
            what,
            open: true,
        });
        cx.notify();
    }

    /// The answer of the dialog.
    pub(crate) fn answered(&mut self, yes: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(confirm) = self.confirm.as_mut().filter(|c| c.open) else {
            return;
        };
        confirm.open = false;
        let what = confirm.what.clone();
        cx.notify();
        if !yes {
            return;
        }
        match what {
            Confirmed::Menu(target, cmd) => self.perform(target, cmd, window, cx),
            Confirmed::DeleteChanges(p, id, version) => {
                self.delete_chat(p, id, Some(version), window, cx)
            }
            Confirmed::RestartCore => self.restart_core(cx),
        }
    }

    /// Runs `ask` with the active product, or says that there is none.
    fn ask_product(
        &mut self,
        make: fn(ProductRef) -> Ask,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.core.read(cx).active.clone() {
            Some(p) => self.ask(make(p), window, cx),
            None => self.notice(NO_PROJECT, cx),
        }
    }

    /// News for the owner about a thing that is not in view.
    pub(crate) fn notice(&mut self, text: &str, cx: &mut Context<Self>) {
        let toast = kit::Toast::info(text.to_string());
        self.toasts.update(cx, |t, cx| t.show(toast, cx));
    }

    /// Something failed. It stays until the owner closes it.
    pub(crate) fn failed(&mut self, what: &str, why: &str, cx: &mut Context<Self>) {
        let toast = kit::Toast::error(what.to_string(), why.to_string());
        self.toasts.update(cx, |t, cx| t.show(toast, cx));
    }

    /// The owner answered the question, or left it.
    fn asked(&mut self, event: PromptEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(asking) = self.asking.take() else {
            return;
        };
        if let (PromptEvent::Cancel, Some(step)) = (&event, &asking.step) {
            self.open_palette(&step.query, window, cx);
            return;
        }
        if let PromptEvent::Answer(text) = &event {
            let _ = self.menu_answer(&asking.what, text, cx)
                || self.step_answer(&asking.what, text, window, cx);
        }
        self.refocus(window, cx);
    }

    /// The focus goes back to the centre.
    fn refocus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_centre(window, cx);
        cx.notify();
    }

    fn select_nth(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((product, _)) = self.products(cx).into_iter().nth(n) {
            self.select_product(&product, window, cx);
        }
    }

    /// The dialog of a question. It stays in the tree when it is closed, so the focus goes back.
    fn dialog(&self, cx: &mut Context<Self>) -> kit::Dialog {
        let me = cx.weak_entity();
        let answer = move |yes: bool| {
            let me = me.clone();
            move |window: &mut Window, cx: &mut App| {
                let _ = me.update(cx, |this, cx| this.answered(yes, window, cx));
            }
        };
        let Some(c) = &self.confirm else {
            return kit::Dialog::new("confirm", "", false);
        };
        let q = &c.question;
        let yes = if q.danger {
            kit::Button::danger("confirm-yes", q.yes)
        } else {
            kit::Button::primary("confirm-yes", q.yes)
        };
        kit::Dialog::new("confirm", q.title.clone(), c.open)
            .text(q.text.clone())
            .action(kit::Button::secondary("confirm-no", "Cancel").on_press(answer(false)))
            .action(yes.on_press(answer(true)))
            .on_close(answer(false))
    }

    /// The floating layers, from below: the menu, the palette and the prompt.
    fn layers(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let palette = self.palette_view(cx).map(|p| layer(Layer::Palette, p));
        let prompt = self
            .asking
            .as_ref()
            .map(|a| layer(Layer::Prompt, a.prompt.clone()));
        self.menu_layer()
            .into_iter()
            .chain(palette)
            .chain(prompt)
            .collect()
    }

    fn centre_view(&self, sidebar_shown: bool, cx: &mut Context<Self>) -> AnyElement {
        let body = match &self.centre {
            Centre::Nothing => self.empty_centre(cx),
            Centre::Screen(p) => p.clone().into_any_element(),
            Centre::Terminals(_) => match (self.dock(), self.plan.as_ref().and_then(|p| p.size)) {
                (Some(dock), Some((w, h))) => {
                    let (w, h): (Pixels, Pixels) = (w.into(), h.into());
                    div().w(w).h(h).child(dock).into_any_element()
                }
                (Some(dock), None) => dock.into_any_element(),
                (None, _) => div().into_any_element(),
            },
        };
        kit::layout::surface()
            .debug_selector(|| "centre".into())
            .size_full()
            .min_h_0()
            .children(self.centre_header(sidebar_shown, cx))
            .child(div().flex_1().min_h_0().w_full().child(body))
            .into_any_element()
    }
}

/// What a command says when the window has no active project.
const NO_PROJECT: &str = "Choose a project in the sidebar first.";

/// The program of a new shell: the shell of the settings.
fn shell_argv(cx: &App) -> Vec<String> {
    vec![crate::terminal_settings::local_shell(cx)]
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(b) = self.stream_bench() {
            b.frame_start();
        }
        let sidebar_shown = self.sidebar_shown(window);
        let centre = self.centre_view(sidebar_shown && !kit::Frame::is_narrow(window), cx);
        let mut frame = kit::Frame::new("frame", centre);
        if sidebar_shown {
            let me = cx.weak_entity();
            // Cached: an event of a screen does not build each row again.
            let sidebar =
                AnyView::from(self.sidebar.clone()).cached(StyleRefinement::default().size_full());
            frame = frame.side(sidebar, move |window, cx| {
                let _ = me.update(cx, |this, cx| this.toggle_sidebar(window, cx));
            });
        }
        if let Some(detail) = self.detail_view(kit::Frame::has_room(window, sidebar_shown), cx) {
            let me = cx.weak_entity();
            let (width, wide) = (self.detail.width, self.detail.wide);
            frame = frame.detail(detail, width, wide, move |width, _, cx| {
                let _ = me.update(cx, |this, cx| this.set_detail_width(width, cx));
            });
        }
        kit::layout::fill()
            .id("shell")
            .track_focus(&self.focus)
            .key_context("Shell")
            .on_action(cx.listener(|this, _: &actions::TogglePalette, window, cx| {
                this.toggle_palette(window, cx)
            }))
            .on_action(cx.listener(|this, _: &actions::NewTerminal, window, cx| {
                this.open_terminal(shell_argv(cx), window, cx)
            }))
            .on_action(cx.listener(|this, _: &actions::NewClaude, window, cx| {
                this.open_terminal(vec!["claude".into()], window, cx)
            }))
            .on_action(cx.listener(|this, _: &actions::OpenDesk, window, cx| {
                if let Some(p) = this.core.read(cx).active.clone() {
                    this.open_desk(&p, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &actions::OpenMinutes, window, cx| {
                this.show_active(ScreenSpec::minutes, window, cx)
            }))
            .on_action(cx.listener(|this, _: &actions::OpenAgentList, window, cx| {
                this.show_active(ScreenSpec::agent_list, window, cx)
            }))
            .on_action(cx.listener(|this, _: &actions::NewAgent, window, cx| {
                if let Some(p) = this.core.read(cx).active.clone() {
                    let spec = ScreenSpec::agent(&p.id, crate::screens::agent::NEW);
                    this.show_screen(spec, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &actions::OpenStories, window, cx| {
                this.show_active(ScreenSpec::stories, window, cx)
            }))
            .on_action(cx.listener(|this, _: &actions::OpenTickets, window, cx| {
                this.show_active(ScreenSpec::tickets, window, cx)
            }))
            .on_action(cx.listener(|this, _: &actions::OpenAgents, window, cx| {
                this.show_active(ScreenSpec::agents, window, cx)
            }))
            .on_action(cx.listener(|this, _: &actions::OpenGit, window, cx| {
                this.show_active(ScreenSpec::git, window, cx)
            }))
            .on_action(cx.listener(|this, _: &actions::GitFetch, window, cx| {
                this.on_git(window, cx, |s, _, cx| s.fetch(cx))
            }))
            .on_action(cx.listener(|this, _: &actions::GitPull, window, cx| {
                this.on_git(window, cx, |s, _, cx| s.pull(cx))
            }))
            .on_action(cx.listener(|this, _: &actions::GitPush, window, cx| {
                this.on_git(window, cx, |s, _, cx| s.ask_push(cx))
            }))
            .on_action(
                cx.listener(|this, _: &actions::GitSwitchBranch, window, cx| {
                    this.ask_branch(window, cx)
                }),
            )
            .on_action(
                cx.listener(|this, _: &actions::ChooseChatModel, window, cx| {
                    this.ask_chat_pick(Ask::ChatModel, window, cx)
                }),
            )
            .on_action(
                cx.listener(|this, _: &actions::ChooseChatEffort, window, cx| {
                    this.ask_chat_pick(Ask::ChatEffort, window, cx)
                }),
            )
            .on_action(
                cx.listener(|this, _: &actions::ReopenTerminal, window, cx| {
                    this.reopen_terminal(window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &actions::NextProduct, window, cx| {
                this.step_product(true, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &actions::PreviousProduct, window, cx| {
                    this.step_product(false, window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &actions::RestartCore, _, cx| this.ask_restart(cx)))
            .on_action(
                cx.listener(|this, _: &actions::ReloadSettingsFiles, _, cx| {
                    this.reload_settings(cx)
                }),
            )
            .on_action(cx.listener(|this, _: &actions::GitNewBranch, window, cx| {
                this.on_git(window, cx, |s, window, cx| {
                    s.set_tab(GitTab::Branches, cx);
                    s.open_new_branch(None, window, cx);
                })
            }))
            .on_action(cx.listener(|this, _: &actions::OpenProject, window, cx| {
                this.show_active(ScreenSpec::project, window, cx)
            }))
            .on_action(cx.listener(|this, _: &actions::OpenActivity, window, cx| {
                this.show_active(ScreenSpec::activity, window, cx)
            }))
            .on_action(cx.listener(|this, _: &actions::OpenSessions, window, cx| {
                this.show_active(ScreenSpec::sessions, window, cx)
            }))
            .on_action(cx.listener(|this, _: &actions::NewProduct, window, cx| {
                this.show_screen(ScreenSpec::add_project(), window, cx)
            }))
            .on_action(cx.listener(|this, _: &actions::OpenMeeting, window, cx| {
                this.show_active(ScreenSpec::meeting, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &actions::OpenMeetingMinutes, window, cx| {
                    if let Some(p) = this.core.read(cx).active.clone()
                        && let Some(id) = meeting::minutes_of(&p.id, &this.core, cx)
                    {
                        this.show_screen(ScreenSpec::minute(&p.id, &id), window, cx);
                    }
                }),
            )
            .on_action(cx.listener(|this, _: &actions::OpenDecisions, window, cx| {
                this.show_active(ScreenSpec::decisions, window, cx)
            }))
            .on_action(cx.listener(|this, _: &actions::NewDecision, window, cx| {
                this.on_decisions(window, cx, |s, window, cx| s.open_form(window, cx))
            }))
            .on_action(
                cx.listener(|this, _: &actions::ShowArchivedDecisions, window, cx| {
                    this.on_decisions(window, cx, |s, _, cx| s.toggle_archive(cx))
                }),
            )
            .on_action(cx.listener(|this, _: &actions::OpenChanges, window, cx| {
                match this.chat_in_view(cx) {
                    Some((p, id)) => this.show_screen(ScreenSpec::changes(&p, &id), window, cx),
                    None => this.notice("Open a chat first.", cx),
                }
            }))
            .on_action(cx.listener(|this, _: &actions::WriteInChat, window, cx| {
                match Live::chat(cx) {
                    Some(chat) => chat.update(cx, |c, cx| c.ask(window, cx)),
                    None => {
                        if let Some(p) = this.core.read(cx).active.clone() {
                            this.open_desk(&p, window, cx);
                        }
                    }
                }
            }))
            .on_action(cx.listener(|this, _: &actions::UpdateIndex, _, cx| this.update_index(cx)))
            .on_action(
                cx.listener(|this, _: &actions::ReloadScreens, _, cx| this.reload_screens(cx)),
            )
            .on_action(cx.listener(|this, _: &actions::OpenSettings, window, cx| {
                this.show_screen(ScreenSpec::settings(), window, cx)
            }))
            .on_action(
                cx.listener(|this, a: &actions::OpenSettingsSection, window, cx| {
                    this.show_screen(ScreenSpec::settings_at(a.section), window, cx)
                }),
            )
            .on_action(
                cx.listener(|this, _: &actions::OpenDataSettings, window, cx| {
                    this.show_screen(ScreenSpec::settings_at(Section::Data), window, cx)
                }),
            )
            .on_action(
                cx.listener(|this, _: &actions::ShowMeetingContext, window, cx| {
                    this.show_active(ScreenSpec::meeting, window, cx);
                    this.on_active(ScreenSpec::meeting, window, cx, |p, _, cx| {
                        p.meeting_context(cx)
                    });
                }),
            )
            .on_action(
                cx.listener(|this, _: &actions::AskMeetingRole, window, cx| {
                    this.show_active(ScreenSpec::meeting, window, cx);
                    this.on_active(ScreenSpec::meeting, window, cx, |p, window, cx| {
                        p.meeting_ask(window, cx)
                    });
                }),
            )
            .on_action(
                cx.listener(|this, _: &actions::OpenOwnerSettings, window, cx| {
                    this.show_screen(ScreenSpec::settings_at(Section::You), window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &actions::CheckHealth, window, cx| {
                this.show_screen(ScreenSpec::settings_at(Section::Health), window, cx);
                for p in this.open_screens() {
                    if p.read(cx).is(&ScreenSpec::settings()) {
                        p.update(cx, |p, cx| p.check_health(cx));
                    }
                }
            }))
            .on_action(cx.listener(|this, _: &actions::BackUpData, window, cx| {
                this.show_screen(ScreenSpec::settings(), window, cx);
                for p in this.open_screens() {
                    if p.read(cx).is(&ScreenSpec::settings()) {
                        p.update(cx, |p, cx| p.back_up_now(cx));
                    }
                }
            }))
            .on_action(cx.listener(|this, _: &actions::OpenGuide, window, cx| {
                this.show_screen(ScreenSpec::guide(), window, cx)
            }))
            .on_action(cx.listener(|this, _: &actions::OpenNews, window, cx| {
                match news::entry(news::VERSION) {
                    Some(_) => this.show_screen(ScreenSpec::news(), window, cx),
                    None => this.notice("This version has no list of changes.", cx),
                }
            }))
            .on_action(
                cx.listener(|this, _: &actions::OpenGuideStart, window, cx| {
                    this.show_screen(ScreenSpec::guide(), window, cx);
                    for p in this.open_screens() {
                        if p.read(cx).is(&ScreenSpec::guide()) {
                            p.update(cx, |p, cx| p.reveal_section(crate::guide::INSTALL, cx));
                        }
                    }
                }),
            )
            .on_action(cx.listener(|this, _: &actions::TalkToPane, window, cx| {
                if let Some(p) = this.focused_terminal(window, cx) {
                    p.update(cx, |p, cx| p.talk(cx));
                }
            }))
            .map(|el| menu_actions::handlers(el, cx))
            .on_action(
                cx.listener(|this, _: &actions::OpenContextMenu, window, cx| {
                    this.open_context_menu(window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &actions::ToggleSidebar, window, cx| {
                this.toggle_sidebar(window, cx)
            }))
            .on_action(cx.listener(|this, _: &actions::ToggleDetail, window, cx| {
                this.toggle_detail(window, cx)
            }))
            .on_action(cx.listener(|this, _: &actions::WidenDetail, _, cx| this.widen_detail(cx)))
            .on_action(cx.listener(|this, _: &actions::Quit, window, cx| {
                this.before_quit(cx);
                window.remove_window();
            }))
            .on_action(
                cx.listener(|this, _: &actions::SelectProduct1, w, cx| this.select_nth(0, w, cx)),
            )
            .on_action(
                cx.listener(|this, _: &actions::SelectProduct2, w, cx| this.select_nth(1, w, cx)),
            )
            .on_action(
                cx.listener(|this, _: &actions::SelectProduct3, w, cx| this.select_nth(2, w, cx)),
            )
            .on_action(
                cx.listener(|this, _: &actions::SelectProduct4, w, cx| this.select_nth(3, w, cx)),
            )
            .on_action(
                cx.listener(|this, _: &actions::SelectProduct5, w, cx| this.select_nth(4, w, cx)),
            )
            .on_action(
                cx.listener(|this, _: &actions::SelectProduct6, w, cx| this.select_nth(5, w, cx)),
            )
            .on_action(
                cx.listener(|this, _: &actions::SelectProduct7, w, cx| this.select_nth(6, w, cx)),
            )
            .on_action(
                cx.listener(|this, _: &actions::SelectProduct8, w, cx| this.select_nth(7, w, cx)),
            )
            .on_action(
                cx.listener(|this, _: &actions::SelectProduct9, w, cx| this.select_nth(8, w, cx)),
            )
            .when_some(
                self.bench
                    .as_ref()
                    // The start bench times the first paint of the conversation: from the
                    // moment that the first screen has its data.
                    .filter(|b| {
                        b.kind() != BenchKind::Start || FIRST_SCREEN_READY.load(Ordering::Relaxed)
                    }),
                |el, b| el.child(b.marker()),
            )
            .children(self.bands(cx))
            .child(div().flex_1().min_h_0().w_full().child(frame))
            .children(self.layers(cx))
            .child(self.dialog(cx))
            .child(self.toasts.clone())
            .when_some(self.stream_bench(), |el, b| el.child(b.frame_end()))
    }
}
