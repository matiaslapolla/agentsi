//! The thin header of a zone and the top bar.
//!
//! Each zone of the dock draws only a thin header with the title of the open thing that it
//! shows, to drag it, close it and open its menu, in both modes of "Terminal navigation"
//! (`appearance::Navigation`). A zone has no tab bar: the Products pane, the top bar and the
//! palette choose what it shows.
//!
//! `DockSkin` of `gpui-component` draws the zones. The public `DockAreaRenderer` and
//! `TabGroupRenderer` traits let the app wrap the skin and replace only the tab bar with the
//! header. Everything else (the frame, the content, the drop outline, the split handles, the
//! dock) stays the skin's, so no part of `dock/` is copied.
//!
//! In top bar mode the top bar above the dock holds the product select, the pinned terminals of
//! every product, then one tab for each open thing of the focused product.

use std::rc::Rc;
use std::sync::Arc;

use agentsi_ui::style::StyleExt as _;
use agentsi_ui::tokens::label::Hue;
use agentsi_ui::tokens::{accent, control, radius, shadow, space, surface, text};
use gpui_kit::base::ResizeHandleContext;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dock::{
    BasePanelView, DockArea, DockAreaRenderer, DockContext, DockSkin, DropIndicator, NodeId,
    PanelHandle, PanelId, PanelState, TabGroupContext, TabGroupRenderer,
};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{IconName, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::layout;
use crate::menus::{self, Target};
use crate::model::ProductRef;
use crate::shell::PaneRef;
use crate::tabs::TabGroups;

/// The size that a drag reports for its preview, so a drop outline knows where to start.
fn preview_size() -> Size<Pixels> {
    size(space(24), control::height_md())
}

/// A dock area that wears `DockSkin` and draws a thin header over each zone. `tabs` knows the
/// pinned tabs, which close only from their menu.
pub fn dock_area(
    id: impl Into<SharedString>,
    version: Option<usize>,
    tabs: Entity<TabGroups>,
    window: &mut Window,
    cx: &mut App,
) -> (Entity<DockArea>, Rc<DockSkin>) {
    let mut skin = None;
    let area = cx.new(|cx| {
        let inner = DockSkin::new(cx);
        skin = Some(inner.clone());
        let grouped = GroupedSkin { inner, tabs };
        DockArea::new(id, version, window, cx).with_renderer(Rc::new(grouped))
    });
    (area, skin.expect("the constructor ran"))
}

struct GroupedSkin {
    inner: Rc<DockSkin>,
    tabs: Entity<TabGroups>,
}

impl DockAreaRenderer for GroupedSkin {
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
        Rc::new(GroupedTabs {
            inner: self.inner.tab_group_renderer(),
            tabs: self.tabs.clone(),
        })
    }
}

struct GroupedTabs {
    inner: Rc<dyn TabGroupRenderer>,
    tabs: Entity<TabGroups>,
}

impl TabGroupRenderer for GroupedTabs {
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

    fn render_tab_bar(
        &self,
        group: &TabGroupContext,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        self.split_header(group, window, cx)
    }
}

/// The preview that follows the pointer while a tab is dragged.
struct TabPreview {
    panel: Arc<dyn gpui_kit::component::dock::PanelView>,
}

impl Render for TabPreview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("drag-tab")
            .pad_x(space(3))
            .py(space(1))
            .max_w(space(48))
            .overflow_hidden()
            .whitespace_nowrap()
            .shadow(shadow::md())
            .rounded(radius::md())
            .bg(surface::overlay())
            .text_color(text::primary())
            .opacity(0.75)
            .child(self.panel.title(window, cx))
    }
}

/// The object of the context menu of a tab: the terminal behind a terminal tab, else the tab.
fn target_of(panel: &Arc<dyn BasePanelView>, cx: &App) -> Target {
    let state = panel.dump(cx);
    match layout::terminal_of(&state) {
        Some(id) => Target::Pane(PaneRef {
            host: layout::host_of(&state).map(String::from),
            id: id.to_string(),
        }),
        None => Target::Tab(panel.panel_id(cx)),
    }
}

fn title_of(panel: &Arc<dyn BasePanelView>, window: &mut Window, cx: &mut App) -> AnyElement {
    match PanelHandle::of(panel) {
        Some(h) => match h.tab_name(cx) {
            Some(name) => name.into_any_element(),
            None => h.title(window, cx),
        },
        None => SharedString::from(panel.panel_name(cx)).into_any_element(),
    }
}

/// What a pick in the product select of the top bar does.
pub type OnPick = Rc<dyn Fn(&ProductRef, &mut Window, &mut App)>;

/// What a click on a pinned terminal of the top bar does, with its terminal id.
pub type OnPinned = Rc<dyn Fn(&str, &mut Window, &mut App)>;

/// One pinned terminal of the top bar: the color of its product, then `mark`, the mark of its tab.
pub fn pinned_tab(id: &str, hue: Option<Hue>, mark: AnyElement, on_click: OnPinned) -> AnyElement {
    let selector = format!("pinned-tab:{id}");
    let id = id.to_string();
    div()
        .id(SharedString::from(selector.clone()))
        .debug_selector(move || selector)
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .h_full()
        .pad_x(space(2))
        .cursor_pointer()
        .hover(|style| style.bg(surface::overlay()))
        .when_some(hue, |el, hue| {
            el.child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .bottom_0()
                    .w(control::COLOR_BAR)
                    .bg(hue.color()),
            )
        })
        .child(mark)
        .on_click(move |_, window, cx| on_click(&id, window, cx))
        .into_any_element()
}

/// What a click on an open thing of the top bar does, with its tab.
pub type OnTab = Rc<dyn Fn(PanelId, &mut Window, &mut App)>;

/// One open thing of the focused product in the top bar: the title of its panel, marked when the
/// dock displays it, and a close button unless `closable` is false. A right click opens its menu.
pub fn open_tab(
    panel: &Arc<dyn BasePanelView>,
    displayed: bool,
    closable: bool,
    on_click: OnTab,
    on_close: OnTab,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let id = panel.panel_id(cx);
    let target = target_of(panel, cx);
    div()
        .id(ElementId::Name(format!("top-tab-{}", id.as_u64()).into()))
        .debug_selector(move || format!("tab:{}", id.as_u64()))
        .flex()
        .flex_none()
        .items_center()
        .h_full()
        .max_w(space(48))
        .pad_x(space(2))
        .gap(space(1))
        .overflow_hidden()
        .whitespace_nowrap()
        .cursor_pointer()
        .text_size(agentsi_ui::tokens::size::xs())
        .text_color(if displayed {
            text::primary()
        } else {
            text::secondary()
        })
        .when(displayed, |el| el.border_b_2().border_color(accent::base()))
        .hover(|style| style.bg(surface::overlay()))
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .child(title_of(panel, window, cx)),
        )
        .when(closable, |el| {
            el.child(
                Button::new(("close-tab", id.as_u64() as usize))
                    .icon(IconName::Close)
                    .xsmall()
                    .ghost()
                    .tab_stop(false)
                    .debug_selector(move || format!("tab-close:{}", id.as_u64()))
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        on_close(id, window, cx);
                    }),
            )
        })
        .on_mouse_down(MouseButton::Right, move |e, _, cx| {
            menus::request(cx, target.clone(), e.position)
        })
        .on_click(move |_, window, cx| on_click(id, window, cx))
        .into_any_element()
}

/// The top bar of top bar mode, in the top row: the product select, the pinned terminals,
/// `open`, the open things of the focused product, then the new terminal button that acts on
/// `shell`. `products` are in the order of the Products
/// pane, with their names.
pub fn top_bar(
    pinned: Vec<AnyElement>,
    open: Vec<AnyElement>,
    products: Vec<(ProductRef, String)>,
    active: Option<ProductRef>,
    on_pick: OnPick,
    shell: FocusHandle,
) -> Div {
    let label = active
        .as_ref()
        .and_then(|a| products.iter().find(|(p, _)| p == a))
        .map_or_else(|| "No product".to_string(), |(_, name)| name.clone());
    let products = Rc::new(products);
    div()
        .debug_selector(|| "top-bar".into())
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .h_full()
        .gap(space(1))
        .child(
            Button::new("product-select")
                .label(label)
                .icon(IconName::ChevronsUpDown)
                .xsmall()
                .ghost()
                .tab_stop(false)
                .debug_selector(|| "product-select".into())
                .dropdown_menu(move |menu, _, _| {
                    products.iter().fold(menu, |menu, (product, name)| {
                        let (product, on_pick) = (product.clone(), on_pick.clone());
                        let checked = active.as_ref() == Some(&product);
                        menu.item(
                            PopupMenuItem::new(name.clone())
                                .checked(checked)
                                .on_click(move |_, window, cx| on_pick(&product, window, cx)),
                        )
                    })
                }),
        )
        .children(pinned)
        .child(
            div()
                .id("top-bar-open")
                .flex()
                .flex_1()
                .min_w_0()
                .h_full()
                .overflow_x_scroll()
                .children(open),
        )
        .child(
            Button::new("top-bar-new")
                .icon(IconName::Plus)
                .xsmall()
                .ghost()
                .tab_stop(false)
                .debug_selector(|| "top-bar-new".into())
                .tooltip("New terminal")
                .on_click(move |_, window, cx| {
                    shell.dispatch_action(&crate::actions::NewTerminal, window, cx)
                }),
        )
}

impl GroupedTabs {
    /// The thin header of a zone beside another zone: the title of the tab on screen, a drag
    /// that moves the tab, its menu on a right click, and its close button. A main area of one
    /// zone draws no header: the top bar or the Products pane names what it shows.
    fn split_header(
        &self,
        group: &TabGroupContext,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        if self.tabs.read(cx).zones() < 2 {
            return div()
                .debug_selector(|| "split-header:none".into())
                .into_any_element();
        }
        let ix = group.active_ix();
        let header = div()
            .id("split-header")
            .debug_selector(|| "split-header".into())
            .flex()
            .flex_none()
            .items_center()
            .w_full()
            .h(control::height_sm())
            .pad_x(space(2))
            .gap(space(1))
            .bg(surface::base())
            .text_size(agentsi_ui::tokens::size::xs())
            .text_color(text::secondary());
        let Some(panel) = group.panels().get(ix).cloned() else {
            return header.into_any_element();
        };
        let id = panel.panel_id(cx);
        let closable = !self.tabs.read(cx).is_pinned(id) && group.is_panel_closable(id, cx);
        let drag = group
            .is_draggable()
            .then(|| group.drag_panel(ix, cx))
            .flatten();
        let preview = PanelHandle::of(&panel).map(PanelHandle::panel);
        header
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .child(title_of(&panel, window, cx)),
            )
            .when(closable, |el| {
                el.child(
                    Button::new("close-split")
                        .icon(IconName::Close)
                        .xsmall()
                        .ghost()
                        .tab_stop(false)
                        .debug_selector(move || format!("split-close:{}", id.as_u64()))
                        .on_click({
                            let group = group.clone();
                            move |_, window, cx| {
                                cx.stop_propagation();
                                group.close(id, window, cx);
                            }
                        }),
                )
            })
            .on_mouse_down(MouseButton::Right, {
                let panel = panel.clone();
                move |e, _, cx| menus::request(cx, target_of(&panel, cx), e.position)
            })
            .when_some(drag, |el, drag| {
                el.on_drag(drag, move |drag, offset, _, cx| {
                    cx.stop_propagation();
                    drag.set_drag_offset(offset);
                    drag.set_preview_size(preview_size());
                    let panel = preview.clone().expect("a panel with a handle");
                    cx.new(|_| TabPreview { panel })
                })
            })
            .into_any_element()
    }
}
