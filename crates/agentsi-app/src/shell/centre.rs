//! The centre: one conversation, the terminals of one project, or a page of the app.
//!
//! The terminals that are not in view stay attached in their docks, and the screens that the owner
//! left stay for a while (`Shell::screens`), so a text that the owner typed is still there.

use std::cell::Cell;
use std::collections::BTreeSet;
use std::rc::Rc;

use agentsi_proto::activity_api::{ActivityOpen, ActivityOpenParams};
use agentsi_proto::terminal_api::{Create, CreateParams};
use agentsi_proto::threads_api::{ThreadsCreate, ThreadsCreateParams};
use agentsi_ui::kit;
use gpui_kit::component::Placement;
use gpui_kit::component::dock::{DockArea, DockEvent, DockPlacement, PanelId, panel_handle};
use gpui_kit::*;

use super::{DOCK_VERSION, Shell};
use crate::alerts::{AlertTarget, Alerts};
use crate::grid::{self, GridId, Hidden};
use crate::layout::CentreSave;
use crate::model::ProductRef;
use crate::palette::Opened;
use crate::pane::TerminalPanel;
use crate::screens::{Place, ScreenKind, ScreenPanel, ScreenSpec};
use crate::sidebar::Here;

/// The screens that the shell keeps after the owner left them, with the ones in view.
const KEPT: usize = 12;

/// What the centre shows.
#[derive(Clone, Default)]
pub enum Centre {
    #[default]
    Nothing,
    Terminals(GridId),
    Screen(Entity<ScreenPanel>),
}

/// The terminals of one project.
pub(super) struct Grid {
    pub dock: Entity<DockArea>,
    _subscription: Subscription,
}

impl Grid {
    fn new(id: &GridId, window: &mut Window, cx: &mut Context<Shell>) -> Grid {
        let shared = Rc::new(Cell::new(false));
        let dock = grid::dock(id, DOCK_VERSION, shared.clone(), window, cx);
        let subscription = cx.subscribe_in(
            &dock,
            window,
            move |this, dock, e: &DockEvent, window, cx| {
                if matches!(e, DockEvent::LayoutChanged) {
                    grid::cap_zones(dock, window, cx);
                    shared.set(grid::zones(dock.read(cx)).len() > 1);
                    this.grids_changed(cx);
                }
            },
        );
        Grid {
            dock,
            _subscription: subscription,
        }
    }
}

impl Shell {
    /// The dock of grid `id`, made on first use.
    pub(super) fn grid(
        &mut self,
        id: &GridId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<DockArea> {
        if !self.grids.contains_key(id) {
            let grid = Grid::new(id, window, cx);
            self.grids.insert(id.clone(), grid);
        }
        self.grids[id].dock.clone()
    }

    /// The dock in view.
    pub fn dock(&self) -> Option<Entity<DockArea>> {
        match &self.centre {
            Centre::Terminals(id) => self.grids.get(id).map(|g| g.dock.clone()),
            _ => None,
        }
    }

    /// The panel of terminal `id`, when a dock has it.
    pub(super) fn terminal_panel(&self, id: &str, cx: &App) -> Option<Entity<TerminalPanel>> {
        self.terminal_panels()
            .into_iter()
            .find(|p| p.read(cx).is(id) && self.grid_of(p.entity_id(), cx).is_some())
    }

    pub(super) fn terminal_panels(&self) -> Vec<Entity<TerminalPanel>> {
        self.open
            .borrow()
            .terminals
            .iter()
            .filter_map(WeakEntity::upgrade)
            .collect()
    }

    /// The grid whose dock holds the panel `id`.
    pub(super) fn grid_of(&self, id: EntityId, cx: &App) -> Option<GridId> {
        let panel = PanelId::from(id);
        self.grids
            .iter()
            .find(|(_, g)| g.dock.read(cx).panel(panel).is_some())
            .map(|(id, _)| id.clone())
    }

    /// Records the terminals of the docks that do not show, for `grid::hidden`.
    fn mark_hidden(&self, cx: &mut App) {
        let hidden: BTreeSet<PanelId> = self
            .grids
            .iter()
            .filter(|(id, _)| !matches!(&self.centre, Centre::Terminals(shown) if shown == *id))
            .flat_map(|(_, g)| grid::zones(g.dock.read(cx)))
            .flat_map(|z| z.panels)
            .collect();
        cx.set_global(Hidden(hidden));
    }

    /// Tells the terminal in view of each zone of `dock` that it shows or hides.
    fn tell_shown(dock: &Entity<DockArea>, shown: bool, window: &mut Window, cx: &mut App) {
        let views: Vec<_> = {
            let d = dock.read(cx);
            grid::zones(d)
                .into_iter()
                .filter_map(|z| d.panel(z.shown()?).cloned())
                .collect()
        };
        for v in views {
            v.set_active(shown, window, cx);
        }
    }

    /// A dock changed: the sidebar marks another terminal, and the layout saves.
    pub(super) fn grids_changed(&mut self, cx: &mut Context<Self>) {
        self.mark_hidden(cx);
        self.sync_here(cx);
        self.schedule_save(cx);
        cx.notify();
    }

    /// Marks the row of what the centre shows: with several terminals, the one that the owner
    /// used last.
    pub(super) fn sync_here(&mut self, cx: &mut Context<Self>) {
        let here = match &self.centre {
            Centre::Nothing => Here::Nothing,
            Centre::Screen(p) => match (p.read(cx).kind, p.read(cx).arg.clone()) {
                (ScreenKind::Desk, Some(thread)) => Here::Chat(thread),
                (ScreenKind::Settings, _) => Here::Settings,
                _ => Here::Nothing,
            },
            Centre::Terminals(_) => self
                .terminal_in_view(cx)
                .map_or(Here::Nothing, |p| Here::Terminal(p.read(cx).id.clone())),
        };
        self.sidebar.update(cx, |s, cx| s.set_here(here, cx));
    }

    /// The terminal of the dock in view that the owner used last, else the one of the first zone.
    pub(super) fn terminal_in_view(&self, cx: &App) -> Option<Entity<TerminalPanel>> {
        let dock = self.dock()?;
        let shown: Vec<PanelId> = grid::zones(dock.read(cx))
            .iter()
            .filter_map(grid::Zone::shown)
            .collect();
        let mut panels: Vec<_> = self
            .terminal_panels()
            .into_iter()
            .filter_map(|p| {
                let at = shown
                    .iter()
                    .position(|id| *id == PanelId::from(p.entity_id()))?;
                Some((std::cmp::Reverse(p.read(cx).last_use), at, p))
            })
            .collect();
        panels.sort_by_key(|(last, at, _)| (*last, *at));
        panels.into_iter().next().map(|(_, _, p)| p)
    }

    /// Makes `product` the active one. The core then looks at its repo on GitHub.
    pub(super) fn activate(
        &mut self,
        product: &ProductRef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.core.read(cx).active.as_ref() == Some(product) || !self.has_product(product, cx) {
            return;
        }
        self.core.update(cx, |s, cx| {
            s.active = Some(product.clone());
            cx.notify();
        });
        self.look_at(product, cx);
        self.follow_product(product, window, cx);
        self.schedule_save(cx);
    }

    /// The core looks at the repo of `product` on GitHub, and at the place of its folders.
    pub(super) fn look_at(&self, product: &ProductRef, cx: &mut Context<Self>) {
        let (core, product) = (self.core.clone(), product.id.clone());
        let call = core
            .read(cx)
            .link
            .call::<ActivityOpen>(&ActivityOpenParams {
                product: product.clone(),
            });
        cx.spawn(async move |_, cx| {
            if let Ok(r) = call.await {
                core.update(cx, |s, cx| {
                    // The answer has the state of before. An event can be here already.
                    s.github.entry(product).or_insert(r.github);
                    cx.notify();
                });
            }
            crate::model::read_folders(&core, cx).await;
        })
        .detach();
    }

    /// Shows `next` in place of what the centre shows. That stays as it is.
    pub(super) fn show(&mut self, next: Centre, window: &mut Window, cx: &mut Context<Self>) {
        let same = match (&self.centre, &next) {
            (Centre::Terminals(a), Centre::Terminals(b)) => a == b,
            (Centre::Screen(a), Centre::Screen(b)) => a == b,
            (Centre::Nothing, Centre::Nothing) => true,
            _ => false,
        };
        let product = match &next {
            Centre::Terminals(id) => id.product().cloned(),
            Centre::Screen(p) if !p.read(cx).kind.of_no_product() => Some(ProductRef {
                id: p.read(cx).product.clone(),
            }),
            _ => None,
        };
        if let Some(p) = &product {
            self.activate(p, window, cx);
        }
        self.uncover_centre(window, cx);
        if !same {
            let old = std::mem::replace(&mut self.centre, next.clone());
            self.mark_hidden(cx);
            match old {
                Centre::Terminals(id) => {
                    if let Some(g) = self.grids.get(&id) {
                        Self::tell_shown(&g.dock.clone(), false, window, cx);
                    }
                }
                Centre::Screen(p) => p.update(cx, |p, cx| p.set_shown(false, cx)),
                Centre::Nothing => {}
            }
            match &next {
                Centre::Terminals(_) => {
                    if let Some(dock) = self.dock() {
                        Self::tell_shown(&dock, true, window, cx);
                    }
                }
                Centre::Screen(p) => p.update(cx, |p, cx| p.set_shown(true, cx)),
                Centre::Nothing => {}
            }
        }
        if let Some(p) = product.filter(|p| self.has_product(p, cx)) {
            let last = match &next {
                Centre::Screen(s) => Last::Chat(s.read(cx).arg.clone().unwrap_or_default()),
                _ => Last::Terminals,
            };
            let chat = matches!(&next, Centre::Screen(s) if s.read(cx).kind != ScreenKind::Desk);
            if !chat {
                self.last.insert(p, last);
            }
        }
        self.sync_here(cx);
        // A press on a row of an open sidebar chose what to see, so the sidebar gives the room.
        self.folded_open = false;
        self.schedule_save(cx);
        cx.notify();
    }

    /// The focus goes to what the centre shows.
    pub(super) fn focus_centre(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = match &self.centre {
            Centre::Screen(p) => Some(p.focus_handle(cx)),
            Centre::Terminals(_) => self.terminal_in_view(cx).map(|p| p.focus_handle(cx)),
            Centre::Nothing => None,
        };
        window.focus(focus.as_ref().unwrap_or(&self.focus), cx);
    }

    /// Shows `product` as the owner left it: a conversation, or its terminals. The first time it
    /// shows the newest conversation.
    pub fn select_product(
        &mut self,
        product: &ProductRef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.has_product(product, cx) {
            return;
        }
        let grid = GridId::Project(product.clone());
        match self.last.get(product).cloned() {
            Some(Last::Terminals) if self.has_terminals(&grid, cx) => {
                self.show(Centre::Terminals(grid), window, cx);
                self.focus_centre(window, cx);
            }
            Some(Last::Chat(id)) if self.core.read(cx).chats.get(&id).is_some() => {
                self.show_screen(ScreenSpec::chat(&product.id, &id), window, cx)
            }
            _ => self.show_screen(ScreenSpec::desk(&product.id), window, cx),
        }
    }

    /// The dock of `id` holds a terminal.
    fn has_terminals(&self, id: &GridId, cx: &App) -> bool {
        self.grids
            .get(id)
            .is_some_and(|g| !g.dock.read(cx).is_empty(DockPlacement::Center, cx))
    }

    /// Opens `spec` in its place. A screen that is open already shows as the owner left it.
    pub fn show_screen(
        &mut self,
        mut spec: ScreenSpec,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !spec.is_whole() {
            return;
        }
        if spec.kind == ScreenKind::Desk && spec.arg.is_none() {
            let product = ProductRef {
                id: spec.product.clone(),
            };
            let newest = {
                let core = self.core.read(cx);
                core.chats
                    .of(&product.id, false)
                    .first()
                    .map(|t| t.id.clone())
            };
            match newest {
                Some(id) => spec.arg = Some(id),
                None => return self.new_chat(&product, window, cx),
            }
        }
        let git_at = spec.take_git_at();
        let section = spec.settings_section();
        if spec.kind == ScreenKind::Settings {
            spec.arg = None;
        }
        let panel = self.screen(spec.clone(), window, cx);
        if let Some(s) = section {
            panel.update(cx, |p, cx| p.open_settings_section(s, cx));
        }
        if let (Some(at), Some(git)) = (git_at, panel.read(cx).git()) {
            git.update(cx, |g, cx| g.open_at(at, cx));
        }
        panel.update(cx, |p, cx| p.follow_arg(cx));
        match spec.kind.place() {
            Place::Centre => self.show(Centre::Screen(panel.clone()), window, cx),
            Place::Detail => self.show_detail(panel.clone(), cx),
        }
        match panel.read(cx).files() {
            Some(files) => files.update(cx, |f, cx| f.take_focus(window, cx)),
            None => window.focus(&panel.focus_handle(cx), cx),
        }
        if let Some(target) = Opened::screen(&spec) {
            self.opened(target, cx);
        }
    }

    /// The screen of `spec`, from the kept ones or a new one.
    pub(super) fn screen(
        &mut self,
        spec: ScreenSpec,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<ScreenPanel> {
        if let Some(at) = self.screens.iter().position(|p| p.read(cx).is(&spec)) {
            let panel = self.screens.remove(at);
            self.screens.insert(0, panel.clone());
            return panel;
        }
        let core = self.core.clone();
        let panel = cx.new(|cx| ScreenPanel::new(spec, core, window, cx));
        self.screens.insert(0, panel.clone());
        // The oldest one out of view goes.
        if self.screens.len() > KEPT
            && let Some(at) = self
                .screens
                .iter()
                .rposition(|p| !p.read(cx).shown && *p != panel)
        {
            self.screens.remove(at);
        }
        panel
    }

    /// Makes a conversation in `product` and opens it. The core gives an empty one again, so
    /// empty conversations do not pile up.
    pub fn new_chat(&mut self, product: &ProductRef, window: &mut Window, cx: &mut Context<Self>) {
        self.activate(product, window, cx);
        let core = self.core.clone();
        let call = core
            .read(cx)
            .link
            .call::<ThreadsCreate>(&ThreadsCreateParams {
                product: product.id.clone(),
                agent: None,
            });
        cx.spawn_in(window, async move |this, cx| {
            let result = call.await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(r) => {
                    let spec = ScreenSpec::chat(&r.thread.product, &r.thread.id);
                    core.update(cx, |s, cx| {
                        s.chats.put(r.thread);
                        cx.notify();
                    });
                    this.show_screen(spec, window, cx);
                }
                Err(e) => this.failed("No new chat", &e.to_string(), cx),
            });
        })
        .detach();
    }

    /// The folder and the product of a new terminal. With no product, or a product whose
    /// folder is gone, the terminal opens in the home folder.
    fn terminal_place(&self, active: Option<ProductRef>, cx: &App) -> (String, Option<String>) {
        let home = std::env::var("HOME").unwrap_or_else(|_| "/".into());
        let Some(active) = active else {
            return (home, None);
        };
        let dir = self
            .folder_of(&active, cx)
            .filter(|d| std::path::Path::new(d).is_dir())
            .unwrap_or(home);
        (dir, Some(active.id))
    }

    /// A new terminal in the folder of the active product.
    pub fn open_terminal(
        &mut self,
        argv: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let active = self.core.read(cx).active.clone();
        self.open_terminal_in(active, argv, window, cx);
    }

    /// A new terminal in the folder of `product`.
    pub fn open_terminal_in(
        &mut self,
        product: Option<ProductRef>,
        argv: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (cwd, product) = self.terminal_place(product, cx);
        self.create_terminal(cwd, argv, product, None, window, cx)
    }

    /// `terminal.create`, then a panel attached to it. With `beside`, the panel sits in a new
    /// zone at that side of the panel `beside.0`.
    #[allow(clippy::too_many_arguments)]
    pub fn create_terminal(
        &mut self,
        cwd: String,
        argv: Vec<String>,
        product: Option<String>,
        beside: Option<(PanelId, Placement)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let core = self.core.clone();
        let created = core.read(cx).link.call::<Create>(&CreateParams {
            cwd,
            argv,
            env: Default::default(),
            product: product.clone(),
            cols: None,
            rows: None,
            scrollback_bytes: Some(crate::terminal_settings::scrollback_bytes(cx) as u64),
        });
        let grid = GridId::of(product.map(|id| ProductRef { id }));
        cx.spawn_in(window, async move |this, cx| {
            let created = created.await;
            let _ = this.update_in(cx, |this, window, cx| match created {
                Ok(info) => {
                    let id = info.id.clone();
                    core.update(cx, |s, cx| {
                        s.put(info);
                        cx.notify();
                    });
                    let panel = this.add_terminal(grid, id, window, cx);
                    if let Some((other, placement)) = beside {
                        let new = PanelId::from(panel.entity_id());
                        this.place_beside(new, other, placement, window, cx);
                    }
                }
                Err(e) => this.failed("No new terminal", &e.to_string(), cx),
            });
        })
        .detach();
    }

    /// Moves panel `new` into a new zone at the `placement` side of the zone of `other`. With
    /// `MAX_ZONES` zones already, `new` stays where it is and a notice says why.
    pub fn place_beside(
        &mut self,
        new: PanelId,
        other: PanelId,
        placement: Placement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dock) = self.dock() else {
            return;
        };
        if grid::zones(dock.read(cx)).len() >= grid::MAX_ZONES {
            self.notice("At most four terminals show side by side.", cx);
            return;
        }
        let node = dock
            .read(cx)
            .layout(DockPlacement::Center)
            .and_then(|tree| tree.find_panel_node(other));
        if let Some(node) = node {
            dock.update(cx, |d, cx| d.split_at(node, new, placement, window, cx));
        }
    }

    /// Adds a panel for terminal `id` to the dock of `grid`, in the zone that the owner used last,
    /// and shows it.
    pub fn add_terminal(
        &mut self,
        grid: GridId,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<TerminalPanel> {
        let dock = self.grid(&grid, window, cx);
        self.show(Centre::Terminals(grid), window, cx);
        let used = self
            .terminal_in_view(cx)
            .map(|p| PanelId::from(p.entity_id()));
        let core = self.core.clone();
        let bench = self.bench.clone().filter(|b| b.kind().pane_records());
        let probe = self.plan.as_ref().and_then(|p| p.probe.clone());
        let panel = cx.new(|cx| TerminalPanel::new(id, core, bench, probe, window, cx));
        self.open.borrow_mut().terminals.push(panel.downgrade());
        let new = PanelId::from(panel.entity_id());
        dock.update(cx, |d, cx| {
            let handle = panel_handle(panel.clone());
            d.add_panel_view(handle, DockPlacement::Center, None, window, cx)
        });
        let zones = grid::zones(dock.read(cx));
        let zone_of = |p: PanelId| zones.iter().find(|z| z.panels.contains(&p));
        if let Some(to) = used.and_then(zone_of)
            && !to.panels.contains(&new)
        {
            let target = gpui_kit::component::dock::InsertTarget::Tabs {
                node: to.node,
                ix: Some(to.panels.len()),
                activate: true,
            };
            dock.update(cx, |d, cx| d.move_panel(new, target, window, cx));
        }
        window.focus(&panel.focus_handle(cx), cx);
        self.grids_changed(cx);
        panel
    }

    /// Shows grid `id` with the panels of `grid` in it, for a bench.
    pub fn show_layout(
        &mut self,
        id: GridId,
        grid: gpui_kit::component::dock::DockLayout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dock = self.grid(&id, window, cx);
        self.show(Centre::Terminals(id), window, cx);
        dock.update(cx, |d, cx| d.set_center(grid, window, cx));
    }

    /// Shows terminal `id` and gives it the focus. A terminal with no panel gets one that attaches
    /// to it.
    pub fn focus_terminal(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(center) = Alerts::try_get(cx) {
            let target = AlertTarget::Pane { id: id.into() };
            center.update(cx, |c, cx| c.opened(&target, cx));
        }
        if let Some(panel) = self.terminal_panel(id, cx) {
            let Some(grid) = self.grid_of(panel.entity_id(), cx) else {
                return;
            };
            self.show(Centre::Terminals(grid), window, cx);
            if let Some(dock) = self.dock() {
                let panel = PanelId::from(panel.entity_id());
                dock.update(cx, |d, cx| d.select_panel(panel, window, cx));
            }
            window.focus(&panel.focus_handle(cx), cx);
            self.grids_changed(cx);
            return;
        }
        let core = self.core.read(cx);
        let Some(product) = core.terminals.get(id).map(|t| t.product.clone()) else {
            return;
        };
        let grid = GridId::of(product.map(|id| ProductRef { id }));
        self.add_terminal(grid, id.to_string(), window, cx);
    }

    /// The terminal with the keyboard focus, else the one in view that the owner used last: the
    /// palette takes the focus while it is open.
    pub(super) fn focused_terminal(
        &self,
        window: &Window,
        cx: &App,
    ) -> Option<Entity<TerminalPanel>> {
        let mut panels = self.terminal_panels().into_iter();
        panels
            .find(|p| p.focus_handle(cx).contains_focused(window, cx))
            .or_else(|| self.terminal_in_view(cx))
    }

    /// The screens that are open: the ones in view, and the ones that the shell keeps.
    pub(super) fn open_screens(&self) -> Vec<Entity<ScreenPanel>> {
        self.screens.clone()
    }

    /// The header over the centre.
    pub(super) fn centre_header(
        &self,
        sidebar_shown: bool,
        cx: &mut Context<Self>,
    ) -> Option<kit::Header> {
        let core = self.core.read(cx);
        let mut project = core.active.clone();
        let (title, status) = match &self.centre {
            Centre::Nothing => ("AgentSI".to_string(), None),
            Centre::Screen(p) => {
                let p = p.read(cx);
                match p.kind {
                    ScreenKind::Desk => {
                        let row = p.arg.as_deref().and_then(|id| core.chats.get(id));
                        let title = row.map_or_else(|| "Chat".into(), crate::chats::title);
                        (title, row.and_then(crate::chats::work))
                    }
                    // A page of the app has its own title, so its header is only for the button of
                    // a closed sidebar.
                    kind => {
                        if sidebar_shown && kind == ScreenKind::Settings {
                            return None;
                        }
                        project = None;
                        (kind.title(None), None)
                    }
                }
            }
            Centre::Terminals(id) => {
                project = id.product().cloned();
                let several = self
                    .dock()
                    .is_some_and(|d| grid::zones(d.read(cx)).len() > 1);
                let shown = self.terminal_in_view(cx).filter(|_| !several);
                match shown {
                    Some(p) => {
                        let id = &p.read(cx).id;
                        let state = core.terminals.get(id).and_then(crate::pane::work);
                        (crate::pane::title(core, id), state)
                    }
                    None => ("Terminals".to_string(), None),
                }
            }
        };
        let mut header = kit::Header::new(title);
        if !sidebar_shown {
            header = header.lead(Self::button(
                "open-sidebar",
                kit::Icon::Sidebar,
                "Open the sidebar",
                cx,
                |this, window, cx| this.toggle_sidebar(window, cx),
            ));
            // The list is out of view, so its count stays here.
            let needs = self.sidebar.read(cx).needs(cx).len();
            if needs > 0 {
                let me = cx.weak_entity();
                header = header.lead(
                    kit::Button::quiet("needs", needs.to_string())
                        .with_icon(kit::Icon::NeedsYou)
                        .small()
                        .on_press(move |window, cx| {
                            let _ = me.update(cx, |this, cx| this.toggle_sidebar(window, cx));
                        }),
                );
            }
        }
        if let Some(work) = status.filter(|_| core.is_up()) {
            header = header.status(work);
        }
        let Some(p) = project.filter(|p| core.product(&p.id).is_some()) else {
            return Some(header);
        };
        let name = core
            .product(&p.id)
            .map(|x| x.name.clone())
            .unwrap_or_default();
        let git = crate::git_marks::of_product(core, &p.id, cx).map(crate::git_marks::meta);
        header = header.meta(match git {
            Some(git) => format!("{name} · {git}"),
            None => name.clone(),
        });
        let me = cx.weak_entity();
        let menu = crate::menus::DETAILS.into_iter().fold(
            kit::Menu::new("open-detail", "Details"),
            |menu, (cmd, label)| {
                let (me, target) = (me.clone(), crate::menus::Target::Product(p.clone()));
                menu.item(kit::MenuItem::new(label, move |window, cx| {
                    let _ = me.update(cx, |this, cx| {
                        this.run_menu(target.clone(), cmd, window, cx)
                    });
                }))
            },
        );
        if matches!(self.centre, Centre::Terminals(_)) {
            header = header.action(Self::button(
                "new-terminal",
                kit::Icon::Add,
                "New terminal",
                cx,
                |this, window, cx| this.open_terminal(super::shell_argv(cx), window, cx),
            ));
        }
        Some(header.menu(menu))
    }

    /// A button with an icon that calls the shell.
    pub(super) fn button(
        id: &'static str,
        icon: kit::Icon,
        name: &'static str,
        cx: &Context<Self>,
        f: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> kit::Button {
        let me = cx.weak_entity();
        kit::Button::icon(id, icon, name).on_press(move |window, cx| {
            let _ = me.update(cx, |this, cx| f(this, window, cx));
        })
    }

    pub(super) fn save_centre(&self, cx: &App) -> Option<CentreSave> {
        match &self.centre {
            Centre::Nothing => None,
            Centre::Terminals(id) => Some(CentreSave::Terminals { space: id.key() }),
            Centre::Screen(p) => Some(CentreSave::Screen {
                screen: p.read(cx).spec(),
            }),
        }
    }
}

/// What the centre showed last of a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Last {
    Chat(String),
    Terminals,
}
