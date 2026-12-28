//! The sidebar: Search, what needs the owner, the projects with their conversations and terminals,
//! and the settings. Each part is one stop of the Tab key, and the arrows move in the list.
//!
//! The sidebar only shows and asks. It sends a [`Pick`], and the shell does it. It draws again
//! when the core state, the shown thing or a choice of the owner here changes, and never by time.

use std::collections::{BTreeMap, BTreeSet};

use agentsi_proto::activity_api::{ActivityFact, CiState};
use agentsi_proto::desk_api::ProductInfo;
use agentsi_proto::threads_api::ThreadView;
use agentsi_ui::kit::{self, Icon, Row, Work};
use gpui_kit::*;

use crate::actions::OpenContextMenu;
use crate::chats;
use crate::format;
use crate::keys;
use crate::menus::{self, Target};
use crate::model::{CoreState, LinkState, ProductRef};
use crate::needs::{self, Dismissed, Need};
use crate::pane::{self, AttentionProbe, Marker};
use crate::shell::PaneRef;

/// The conversations of a project that show before "Show more".
const CHATS: usize = 5;
/// The items of "Needs you" that show before "Show more".
const NEEDS: usize = 6;

/// What the owner chose in the sidebar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pick {
    Search,
    Settings,
    AddProject,
    Need(Need),
    Project(ProductRef),
    NewChat(ProductRef),
    Chat(ProductRef, String),
    Terminal(String),
}

/// The owner opened, closed or moved a project: the layout keeps it.
pub struct Arranged;

/// What the centre shows, for the selected row.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Here {
    #[default]
    Nothing,
    Chat(String),
    Terminal(String),
    Settings,
}

pub struct Sidebar {
    core: Entity<CoreState>,
    here: Here,
    /// The projects that the owner opened or closed. One that is not here is open.
    tree: BTreeMap<String, bool>,
    order: Vec<String>,
    /// The projects whose archive shows, and the ones with all their conversations.
    archive: BTreeSet<String>,
    all_chats: BTreeSet<String>,
    all_needs: bool,
    dismissed: Dismissed,
    list: FocusHandle,
    /// Times the paint of a mark, for the attention bench.
    probe: Option<AttentionProbe>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<Pick> for Sidebar {}
impl EventEmitter<Arranged> for Sidebar {}

/// The projects in the order of the owner: the ones that it names, and then the others.
pub fn arranged<'a>(products: &'a [ProductInfo], order: &[String]) -> Vec<&'a ProductInfo> {
    let mut out: Vec<&ProductInfo> = products.iter().collect();
    out.sort_by_key(|p| {
        order
            .iter()
            .position(|id| *id == p.id)
            .unwrap_or(usize::MAX)
    });
    out
}

impl Sidebar {
    pub fn new(
        core: Entity<CoreState>,
        probe: Option<AttentionProbe>,
        cx: &mut Context<Self>,
    ) -> Self {
        let subscriptions = vec![
            cx.observe(&core, |_, _, cx| cx.notify()),
            // The rows show the keys in effect.
            cx.observe_global::<keys::Keys>(|_, cx| cx.notify()),
        ];
        Sidebar {
            core,
            here: Here::Nothing,
            tree: BTreeMap::new(),
            order: Vec::new(),
            archive: BTreeSet::new(),
            all_chats: BTreeSet::new(),
            all_needs: false,
            dismissed: Dismissed::default(),
            list: cx.focus_handle(),
            probe,
            _subscriptions: subscriptions,
        }
    }

    pub fn set_here(&mut self, here: Here, cx: &mut Context<Self>) {
        if self.here != here {
            self.here = here;
            cx.notify();
        }
    }

    pub fn tree(&self) -> &BTreeMap<String, bool> {
        &self.tree
    }

    pub fn order(&self) -> &[String] {
        &self.order
    }

    pub fn arrange(
        &mut self,
        tree: BTreeMap<String, bool>,
        order: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        (self.tree, self.order) = (tree, order);
        cx.notify();
    }

    pub fn is_open(&self, product: &str) -> bool {
        self.tree.get(product).copied().unwrap_or(true)
    }

    pub fn set_open(&mut self, product: &str, open: bool, cx: &mut Context<Self>) {
        if self.is_open(product) != open {
            self.tree.insert(product.to_string(), open);
            cx.emit(Arranged);
            cx.notify();
        }
    }

    /// Moves `product` one place up or down.
    pub fn shift(&mut self, product: &str, up: bool, cx: &mut Context<Self>) {
        let core = self.core.read(cx);
        let mut order: Vec<String> = arranged(&core.products, &self.order)
            .into_iter()
            .map(|p| p.id.clone())
            .collect();
        let Some(at) = order.iter().position(|id| id == product) else {
            return;
        };
        let to = if up { at.checked_sub(1) } else { Some(at + 1) };
        if let Some(to) = to.filter(|to| *to < order.len()) {
            order.swap(at, to);
            self.order = order;
            cx.emit(Arranged);
            cx.notify();
        }
    }

    /// Shows or hides the archive of `product`.
    pub fn toggle_archive(&mut self, product: &str, cx: &mut Context<Self>) {
        if !self.archive.remove(product) {
            self.archive.insert(product.to_string());
            self.set_open(product, true, cx);
        }
        cx.notify();
    }

    pub fn needs(&self, cx: &App) -> Vec<Need> {
        needs::list(self.core.read(cx), &self.dismissed)
    }

    pub fn dismiss(&mut self, need: &Need, cx: &mut Context<Self>) {
        self.dismissed.add(self.core.read(cx), need);
        cx.notify();
    }

    /// The focus handle of the list.
    pub fn list_focus(&self) -> FocusHandle {
        self.list.clone()
    }

    /// Sends `pick` when the owner opens the row.
    fn picks(row: Row, pick: Pick, cx: &mut Context<Self>) -> Row {
        let me = cx.weak_entity();
        row.on_open(move |_, cx| {
            let _ = me.update(cx, |_, cx| cx.emit(pick.clone()));
        })
    }

    fn does(
        cx: &mut Context<Self>,
        f: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> impl Fn(&mut Window, &mut App) + 'static {
        let me = cx.weak_entity();
        move |_, cx| {
            let _ = me.update(cx, |this, cx| f(this, cx));
        }
    }

    fn need_rows(&self, needs: &[Need], cx: &mut Context<Self>) -> Vec<Row> {
        if needs.is_empty() {
            return Vec::new();
        }
        let mut rows = vec![Row::heading("needs", "Needs you").note(needs.len().to_string())];
        let shown = if self.all_needs { needs.len() } else { NEEDS };
        for need in needs.iter().take(shown) {
            let core = self.core.read(cx);
            let project = need.product.as_deref().and_then(|p| core.product(p));
            let detail = match project {
                Some(p) => format!("{} · {}", need.why.word(), p.name),
                None => need.why.word().to_string(),
            };
            let target = Target::Need(need.id.clone());
            let row = Row::new(SharedString::from(need.id.clone()), one_line(&need.title))
                .status(need.why.work())
                .detail(detail)
                .stale(!core.is_up())
                .on_menu(move |at, _, cx| menus::request(cx, target.clone(), at));
            rows.push(Self::picks(row, Pick::Need(need.clone()), cx));
        }
        if needs.len() > NEEDS {
            let all = self.all_needs;
            rows.push(
                more_row("needs-more", needs.len() - NEEDS, all).on_open(Self::does(
                    cx,
                    move |this, cx| {
                        this.all_needs = !all;
                        cx.notify();
                    },
                )),
            );
        }
        rows
    }

    fn project_rows(
        &self,
        at: usize,
        p: &ProductInfo,
        needs: &[Need],
        cx: &mut Context<Self>,
    ) -> Vec<Row> {
        let product = ProductRef { id: p.id.clone() };
        let open = self.is_open(&p.id);
        let core = self.core.read(cx);
        let up = core.is_up();
        let line = core.lines.get(&p.id).filter(|l| !l.text.is_empty());
        let mut detail = line.map(|l| one_line(&l.text));
        if let Some(CiState::Failed) = core.lines.get(&p.id).and_then(|l| l.ci)
            && line.is_none_or(|l| l.fact != ActivityFact::Failed)
        {
            detail = Some(match detail {
                Some(d) => format!("Checks failed · {d}"),
                None => "Checks failed".into(),
            });
        }
        // What waits for the owner wins over the line, which can be 15 s old.
        let asks = needs
            .iter()
            .find(|n| n.product.as_ref() == Some(&p.id))
            .map(|n| n.why.work())
            .filter(|w| matches!(w, Work::NeedsYou | Work::Failed));
        let works = line.is_some_and(|l| l.fact == ActivityFact::Working);
        let status = asks.or(works.then_some(Work::Running)).filter(|_| up);
        let chats: Vec<ThreadView> = core.chats.of(&p.id, false).into_iter().cloned().collect();
        let archive: Vec<ThreadView> = core.chats.of(&p.id, true).into_iter().cloned().collect();
        let terminals: Vec<String> = core
            .terminals
            .values()
            .filter(|t| t.product.as_ref() == Some(&p.id))
            .map(|t| t.id.clone())
            .collect();
        // The row of what the centre shows is hidden: its project stands for it.
        let holds =
            |rows: &[ThreadView]| rows.iter().any(|t| self.here == Here::Chat(t.id.clone()));
        let inside = holds(&chats)
            || holds(&archive)
            || terminals
                .iter()
                .any(|t| self.here == Here::Terminal(t.clone()));

        let id = |part: &str| SharedString::from(format!("{part}:{}", p.id));
        let (id_toggle, target) = (p.id.clone(), Target::Product(product.clone()));
        let mut row = Row::new(id("project"), p.name.clone())
            .selected(!open && inside)
            .stale(!up)
            .branch(
                open,
                Self::does(cx, move |this, cx| {
                    let open = this.is_open(&id_toggle);
                    this.set_open(&id_toggle, !open, cx)
                }),
            )
            .action(Icon::Add, "New chat", {
                let new = product.clone();
                Self::does(cx, move |_, cx| cx.emit(Pick::NewChat(new.clone())))
            })
            .on_menu(move |at, _, cx| menus::request(cx, target.clone(), at));
        if let Some(d) = detail {
            row = row.detail(d);
        }
        row = match status {
            Some(w) => row.status(w),
            None => row.icon(Icon::Folder),
        };
        if let Some(key) = crate::actions::product_id(at).map(|id| keys::text(cx, id)) {
            row = row.note(key);
        }
        let mut rows = vec![Self::picks(row, Pick::Project(product.clone()), cx)];
        if !open {
            return rows;
        }

        let all = self.all_chats.contains(&p.id);
        // The open conversation shows also when newer ones push it down.
        let mut shown = if all { chats.len() } else { CHATS };
        if let Some(i) = chats
            .iter()
            .position(|t| self.here == Here::Chat(t.id.clone()))
        {
            shown = shown.max(i + 1);
        }
        for t in chats.iter().take(shown) {
            rows.push(self.chat_row(&product, t, up, cx));
        }
        if chats.len() > CHATS && (all || shown < chats.len()) {
            let project = p.id.clone();
            rows.push(
                more_row(id("chats-more"), chats.len() - shown.min(chats.len()), all)
                    .depth(1)
                    .on_open(Self::does(cx, move |this, cx| {
                        if !this.all_chats.remove(&project) {
                            this.all_chats.insert(project.clone());
                        }
                        cx.notify();
                    })),
            );
        }
        if chats.is_empty() {
            let row = Row::new(id("new-chat"), "New chat")
                .depth(1)
                .icon(Icon::Add);
            rows.push(Self::picks(row, Pick::NewChat(product.clone()), cx));
        }
        for t in &terminals {
            rows.push(self.terminal_row(t, 1, cx));
        }
        if !archive.is_empty() {
            let showing = self.archive.contains(&p.id);
            let toggle = || {
                let project = p.id.clone();
                move |this: &mut Self, cx: &mut Context<Self>| this.toggle_archive(&project, cx)
            };
            rows.push(
                Row::new(id("archive"), "Archived chats")
                    .depth(1)
                    .note(archive.len().to_string())
                    .branch(showing, Self::does(cx, toggle()))
                    .on_open(Self::does(cx, toggle())),
            );
            if showing {
                for t in &archive {
                    rows.push(self.chat_row(&product, t, up, cx).depth(2));
                }
            }
        }
        rows
    }

    fn chat_row(
        &self,
        product: &ProductRef,
        t: &ThreadView,
        up: bool,
        cx: &mut Context<Self>,
    ) -> Row {
        let target = Target::Chat(product.clone(), t.id.clone());
        let row = Row::new(
            SharedString::from(format!("chat:{}", t.id)),
            chats::title(t),
        )
        .depth(1)
        .note(format::when(&t.updated_at))
        .selected(self.here == Here::Chat(t.id.clone()))
        .stale(!up)
        .on_menu(move |at, _, cx| menus::request(cx, target.clone(), at));
        let row = match chats::work(t).filter(|_| up) {
            Some(work) => row.status(work),
            None => row.icon(Icon::Message),
        };
        Self::picks(row, Pick::Chat(product.clone(), t.id.clone()), cx)
    }

    fn terminal_row(&self, id: &str, level: usize, cx: &mut Context<Self>) -> Row {
        let core = self.core.read(cx);
        let up = core.is_up();
        let target = Target::Pane(PaneRef { id: id.into() });
        let mut row = Row::new(
            SharedString::from(format!("terminal:{id}")),
            pane::title(core, id),
        )
        .depth(level)
        .selected(self.here == Here::Terminal(id.into()))
        .stale(!up)
        .on_menu(move |at, _, cx| menus::request(cx, target.clone(), at));
        let term = core.terminals.get(id);
        row = match term.and_then(pane::work).filter(|_| up) {
            Some(work) => row.status(work),
            None => row.icon(Icon::Terminal),
        };
        let agents = core.agents.get(id).map_or(0, Vec::len);
        if term.is_some_and(|t| !t.running) {
            row = row.note("Ended");
        } else if agents > 0 {
            let s = if agents == 1 { "" } else { "s" };
            row = row.note(format!("{agents} agent{s}"));
        }
        Self::picks(row, Pick::Terminal(id.into()), cx)
    }

    /// The rows of the list, from the top.
    fn rows(&self, cx: &mut Context<Self>) -> Vec<Row> {
        let needs = self.needs(cx);
        let mut rows = self.need_rows(&needs, cx);
        let core = self.core.read(cx);
        let products: Vec<ProductInfo> = arranged(&core.products, &self.order)
            .into_iter()
            .cloned()
            .collect();
        let read = core.products_read;
        let loose: Vec<String> = core
            .terminals
            .values()
            .filter(|t| t.product.as_ref().is_none_or(|p| core.product(p).is_none()))
            .map(|t| t.id.clone())
            .collect();
        rows.push(Row::heading("projects", "Projects"));
        for (at, p) in products.iter().enumerate() {
            rows.extend(self.project_rows(at, p, &needs, cx));
        }
        // At the first start the centre has the one button.
        if read && !(products.is_empty() && loose.is_empty()) {
            let add = Row::new("add-project", "Add a project").icon(Icon::Add);
            rows.push(Self::picks(add, Pick::AddProject, cx));
        }
        if !loose.is_empty() {
            rows.push(Row::heading("loose", "Other terminals"));
            for id in &loose {
                rows.push(self.terminal_row(id, 0, cx));
            }
        }
        rows
    }
}

/// A title on one line: a decision can have several.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn more_row(id: impl Into<ElementId>, hidden: usize, all: bool) -> Row {
    let words = if all {
        "Show less".to_string()
    } else {
        format!("Show {hidden} more")
    };
    Row::new(id, words).icon(Icon::More)
}

impl Render for Sidebar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.rows(cx);
        let waits = self.probe.clone().filter(|_| !self.needs(cx).is_empty());
        let core = self.core.read(cx);
        let failed = core.products_error.clone().filter(|_| core.is_up());
        let loading = !core.products_read && core.link_state == LinkState::Connecting;
        let search = Row::new("search", "Search")
            .icon(Icon::Search)
            .note(keys::text(cx, keys::PALETTE));
        let settings = Row::new("settings", "Settings")
            .icon(Icon::Settings)
            .selected(self.here == Here::Settings);
        kit::layout::canvas()
            .flex_col()
            .size_full()
            .min_h_0()
            .debug_selector(|| "sidebar".into())
            .children(waits.map(|p| p.element(Marker::Product)))
            .child(kit::layout::side_part().child(Self::picks(search, Pick::Search, cx)))
            .children(loading.then(|| {
                kit::layout::side_part()
                    .flex_1()
                    .child(kit::Notice::loading(
                        "projects-load",
                        "Loading the projects",
                    ))
            }))
            .children((!loading).then(|| {
                kit::layout::side_part().flex_1().min_h_0().child(
                    kit::Rows::new("sidebar-list", "Projects")
                        .scrolls()
                        .focus(&self.list)
                        .menu_action(Box::new(OpenContextMenu))
                        .rows(rows),
                )
            }))
            .children(
                failed.map(|why| {
                    kit::layout::side_part().child(kit::layout::said(Work::Failed, why))
                }),
            )
            .child(kit::layout::side_part().child(Self::picks(settings, Pick::Settings, cx)))
    }
}

#[cfg(test)]
mod tests {
    use super::{arranged, one_line};
    use agentsi_proto::desk_api::ProductInfo;

    #[test]
    fn the_projects_follow_the_order_of_the_owner_and_a_new_one_comes_last() {
        let products: Vec<ProductInfo> = ["a", "b", "c", "d"]
            .map(|id| ProductInfo {
                id: id.into(),
                name: id.into(),
                path: None,
                archived: false,
            })
            .into();
        let order = |ids: &[&str]| {
            let ids: Vec<String> = ids.iter().map(|s| s.to_string()).collect();
            arranged(&products, &ids)
                .iter()
                .map(|p| p.id.as_str())
                .collect::<String>()
        };
        assert_eq!(order(&[]), "abcd");
        assert_eq!(order(&["c", "gone", "a"]), "cabd");
    }

    #[test]
    fn a_title_of_several_lines_shows_on_one() {
        assert_eq!(one_line("Ship it?\n\n  Now."), "Ship it? Now.");
    }
}
