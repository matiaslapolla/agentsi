//! The terminals of one project, side by side: one dock for each project, and one for the
//! terminals of no project.
//!
//! A dock splits into at most [`MAX_ZONES`] zones. A zone shows one terminal under a thin header,
//! and keeps the others that the owner opened in it, so they stay attached. The sidebar chooses
//! what a zone shows. The dock of `gpui-component` does the split, the resize and the move, and
//! this module replaces only its tab bar.

use std::cell::Cell;
use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::Arc;

use agentsi_ui::kit::{self, layout as kit_layout};
use gpui_kit::base::ResizeHandleContext;
use gpui_kit::component::dock::{
    BasePanelView, DockArea, DockAreaRenderer, DockContext, DockPlacement, DockSkin, DropIndicator,
    InsertTarget, NodeId, PaneRef as Node, PanelHandle, PanelId, PanelState, PanelView,
    TabGroupContext, TabGroupRenderer,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::layout;
use crate::menus::{self, Cmd, Target};
use crate::model::ProductRef;
use crate::shell::PaneRef;

/// The most terminals of a project that show at once.
pub const MAX_ZONES: usize = 4;

/// Whose terminals a grid has: the ones of a project, or the ones of no project.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GridId {
    NoProject,
    Project(ProductRef),
}

impl GridId {
    /// The key of the grid in the saved layout.
    pub fn key(&self) -> String {
        match self {
            GridId::NoProject => layout::NO_PROJECT.to_string(),
            GridId::Project(p) => p.id.clone(),
        }
    }

    pub fn from_key(key: &str) -> GridId {
        match key {
            layout::NO_PROJECT | "" => GridId::NoProject,
            k => GridId::Project(ProductRef { id: k.to_string() }),
        }
    }

    pub fn of(product: Option<ProductRef>) -> GridId {
        product.map_or(GridId::NoProject, GridId::Project)
    }

    pub fn product(&self) -> Option<&ProductRef> {
        match self {
            GridId::NoProject => None,
            GridId::Project(p) => Some(p),
        }
    }
}

/// The terminals of the grids that do not show. A dock tells its panels that they show also when
/// its grid does not, for example after a load, so a panel asks here first.
#[derive(Default)]
pub struct Hidden(pub BTreeSet<PanelId>);

impl Global for Hidden {}

/// True when the panel of entity `id` is in a grid that does not show.
pub fn hidden(id: EntityId, cx: &App) -> bool {
    cx.try_global::<Hidden>()
        .is_some_and(|h| h.0.contains(&PanelId::from(id)))
}

/// One zone of a dock: its node and its panels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Zone {
    pub node: NodeId,
    pub panels: Vec<PanelId>,
    /// The index of the panel on screen.
    pub active: usize,
}

impl Zone {
    pub fn shown(&self) -> Option<PanelId> {
        self.panels.get(self.active).copied()
    }
}

pub fn zones(dock: &DockArea) -> Vec<Zone> {
    let mut out = Vec::new();
    if let Some(tree) = dock.layout(DockPlacement::Center) {
        tree.root().walk(&mut |n| {
            if let Node::Tabs { panels, active_ix } = n.kind() {
                out.push(Zone {
                    node: n.id(),
                    panels: panels.to_vec(),
                    active: active_ix,
                });
            }
        });
    }
    out
}

/// Joins each zone past [`MAX_ZONES`], the last one first, into the zone before it. The dock makes
/// a zone on a drop at the edge of a zone before the app can refuse it.
pub fn cap_zones(dock: &Entity<DockArea>, window: &mut Window, cx: &mut App) {
    // Each move takes one panel out of the last zone, so the count of panels bounds the loop.
    let panels: usize = zones(dock.read(cx)).iter().map(|z| z.panels.len()).sum();
    for _ in 0..panels {
        let all = zones(dock.read(cx));
        if all.len() <= MAX_ZONES {
            return;
        }
        let (last, into) = (&all[all.len() - 1], &all[all.len() - 2]);
        let Some(&panel) = last.panels.first() else {
            return;
        };
        let target = InsertTarget::Tabs {
            node: into.node,
            ix: Some(into.panels.len()),
            activate: true,
        };
        dock.update(cx, |d, cx| d.move_panel(panel, target, window, cx));
    }
}

/// A dock with the headers of this module. `shared` is true while it has several zones.
pub fn dock(
    id: &GridId,
    version: usize,
    shared: Rc<Cell<bool>>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<DockArea> {
    let mut skin = None;
    let name = format!("agentsi-{}", id.key());
    let dock = cx.new(|cx| {
        let inner = DockSkin::new(cx);
        skin = Some(inner.clone());
        DockArea::new(name, Some(version), window, cx)
            .with_renderer(Rc::new(Skin { inner, shared }))
    });
    skin.expect("the constructor ran")
        .set_close_button_visible(true, cx);
    dock
}

/// The skin of `gpui-component`, with another header for a zone.
struct Skin {
    inner: Rc<DockSkin>,
    shared: Rc<Cell<bool>>,
}

impl DockAreaRenderer for Skin {
    fn frame(&self, window: &mut Window, cx: &mut App) -> Stateful<Div> {
        self.inner.frame(window, cx)
    }

    fn split_frame(
        &self,
        node: NodeId,
        axis: Axis,
        window: &mut Window,
        cx: &mut App,
    ) -> Stateful<Div> {
        self.inner.split_frame(node, axis, window, cx)
    }

    fn center_frame(&self, window: &mut Window, cx: &mut App) -> Stateful<Div> {
        self.inner.center_frame(window, cx)
    }

    fn render_split_handle(
        &self,
        handle: &ResizeHandleContext,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        self.inner.render_split_handle(handle, window, cx)
    }

    fn render_dock(
        &self,
        dock: &DockContext,
        content: AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        self.inner.render_dock(dock, content, window, cx)
    }

    fn build_placeholder(
        &self,
        state: &PanelState,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Arc<dyn BasePanelView>> {
        self.inner.build_placeholder(state, window, cx)
    }

    fn tab_group_renderer(&self) -> Rc<dyn TabGroupRenderer> {
        Rc::new(Zones {
            inner: self.inner.tab_group_renderer(),
            shared: self.shared.clone(),
        })
    }
}

struct Zones {
    inner: Rc<dyn TabGroupRenderer>,
    shared: Rc<Cell<bool>>,
}

impl TabGroupRenderer for Zones {
    fn frame(&self, group: &TabGroupContext, window: &mut Window, cx: &mut App) -> Stateful<Div> {
        self.inner.frame(group, window, cx)
    }

    fn content_frame(
        &self,
        group: &TabGroupContext,
        window: &mut Window,
        cx: &mut App,
    ) -> Stateful<Div> {
        self.inner.content_frame(group, window, cx)
    }

    fn render_active_panel(
        &self,
        panel: AnyView,
        group: &TabGroupContext,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        self.inner.render_active_panel(panel, group, window, cx)
    }

    fn render_drop_indicator(
        &self,
        indicator: DropIndicator,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        self.inner.render_drop_indicator(indicator, window, cx)
    }

    fn render_empty(
        &self,
        group: &TabGroupContext,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        self.inner.render_empty(group, window, cx)
    }

    /// One terminal alone has its title in the header of the centre.
    fn render_tab_bar(
        &self,
        group: &TabGroupContext,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        if !self.shared.get() {
            return div()
                .debug_selector(|| "zone-header:none".into())
                .into_any_element();
        }
        zone_header(group, window, cx)
    }
}

/// The title of the terminal of a zone. A drag of it moves the terminal, and a right press opens
/// its menu.
fn zone_header(group: &TabGroupContext, window: &mut Window, cx: &mut App) -> AnyElement {
    let ix = group.active_ix();
    let header = kit_layout::zone_line()
        .id("zone-header")
        .debug_selector(|| "zone-header".into());
    let Some(panel) = group.panels().get(ix).cloned() else {
        return header.into_any_element();
    };
    let id = panel.panel_id(cx);
    let target =
        layout::terminal_of(&panel.dump(cx)).map(|id| Target::Pane(PaneRef { id: id.to_string() }));
    let handle = PanelHandle::of(&panel);
    let title = handle.map(|h| h.title(window, cx));
    let drag = group
        .is_draggable()
        .then(|| group.drag_panel(ix, cx))
        .flatten();
    let preview = handle.map(PanelHandle::panel);
    let menu = target.clone();
    header
        .child(div().flex_1().min_w_0().overflow_hidden().children(title))
        .when_some(menu, |el, target| {
            el.child(
                div()
                    .id("more")
                    .debug_selector(move || format!("zone-more:{}", id.as_u64()))
                    .child(kit::Button::icon("zone-more", kit::Icon::More, "More").small())
                    .on_click(move |e, _, cx| menus::request(cx, target.clone(), e.position())),
            )
        })
        .children(target.clone().map(|target| {
            div()
                .debug_selector(move || format!("zone-close:{}", id.as_u64()))
                .child(
                    kit::Button::icon("zone-close", kit::Icon::Close, "Close")
                        .small()
                        // The shell asks first when a program runs.
                        .on_press(move |_, cx| menus::run(cx, target.clone(), Cmd::ClosePane)),
                )
        }))
        .when_some(target, |el, target| {
            el.on_mouse_down(MouseButton::Right, move |e, _, cx| {
                menus::request(cx, target.clone(), e.position)
            })
        })
        .when_some(drag.zip(preview), |el, (drag, panel)| {
            el.on_drag(drag, move |drag, offset, _, cx| {
                cx.stop_propagation();
                drag.set_drag_offset(offset);
                drag.set_preview_size(kit_layout::preview_size());
                let panel = panel.clone();
                cx.new(|_| Preview { panel })
            })
        })
        .into_any_element()
}

/// What follows the pointer while a terminal moves.
struct Preview {
    panel: Arc<dyn PanelView>,
}

impl Render for Preview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        kit_layout::preview().child(self.panel.title(window, cx))
    }
}
