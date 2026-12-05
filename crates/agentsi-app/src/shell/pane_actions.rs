//! The panes in the window: the top row, their stacks in the two columns, and the resize and
//! the move of a pane with the pointer.
//!
//! A drag moves a value only while it moves, and the layout file is written once, at the end of
//! the drag. The content of each pane is a cached view, so a change in one pane does not draw
//! the others.

use agentsi_ui::components::PaneTab;
use agentsi_ui::style::StyleExt as _;
use agentsi_ui::tokens::{accent, control, line, radius, shadow, size, space, surface, text};
use gpui_kit::base::InteractiveElementExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::resizable::{HandleEdge, resize_handle};
use gpui_kit::component::{IconName, Selectable as _, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::Shell;
use crate::alerts::Alerts;
use crate::panes::{Drop, PaneKind, Panes, Pointer, ShownStack, Side};

/// What the pointer does to the panes now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Gesture {
    /// A column edge or a split moves. The end of the drag saves the layout.
    Resize,
    /// A pane moves, and drops at `to`. `None` is a drop that changes nothing.
    Move { pane: PaneKind, to: Option<Drop> },
}

/// The drag of the inner edge of a column: the edge to the dock.
#[derive(Clone, Copy)]
pub(super) struct ColumnEdge(Side);

/// The drag of the edge after the shown stack `n` of a column.
#[derive(Clone, Copy)]
pub(super) struct SplitEdge {
    side: Side,
    n: usize,
}

/// The drag of a pane by its header or its tab.
#[derive(Clone, Copy)]
pub(super) struct DraggedPane(PaneKind);

impl Render for ColumnEdge {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

impl Render for SplitEdge {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

impl Render for DraggedPane {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .pad_x(space(3))
            .py(space(1))
            .rounded(radius::md())
            .shadow(shadow::md())
            .bg(surface::overlay())
            .text_size(size::sm())
            .text_color(text::primary())
            .child(self.0.name())
    }
}

/// The line of a split drop, across a column at the top or the bottom of a stack.
fn drop_line(id: String, end: bool, active: bool) -> Div {
    div()
        .debug_selector(move || id)
        .absolute()
        .left_0()
        .right_0()
        .h(control::DROP_LINE)
        .when(end, |el| el.bottom_0())
        .when(!end, |el| el.top_0())
        .bg(if active {
            accent::base()
        } else {
            line::strong()
        })
}

/// The test selector of the drop target of `drop`: a line for a split, an outline for a join.
pub(super) fn drop_selector(drop: Drop) -> String {
    match drop {
        Drop::Join(k) => format!("drop-join:{}", k.word()),
        Drop::Split { side, before } => format!(
            "drop-line:{}:{}",
            side.word(),
            before.map_or("end", PaneKind::word)
        ),
    }
}

impl Shell {
    /// Takes the new panes: the file tree reads while it shows, the log counts its alerts as
    /// seen when it comes in sight, a tree out of sight gives the focus back, and the layout
    /// saves.
    pub(super) fn set_panes(&mut self, panes: Panes, window: &mut Window, cx: &mut Context<Self>) {
        if panes == self.panes {
            return;
        }
        let before = std::mem::replace(&mut self.panes, panes);
        let files = self.panes.is_shown(PaneKind::Files);
        if before.is_shown(PaneKind::Files) != files {
            let tree = self.sidebar.read(cx).files.clone();
            tree.update(cx, |t, cx| t.set_shown(files, cx));
        }
        if self.panes.is_shown(PaneKind::Alerts)
            && !before.is_shown(PaneKind::Alerts)
            && let Some(center) = Alerts::try_get(cx)
        {
            center.update(cx, |c, cx| c.mark_seen(cx));
        }
        let hid = |k| before.is_shown(k) && !self.panes.is_shown(k);
        let sidebar = self.sidebar.read(cx);
        let lost_focus = (hid(PaneKind::Products) && sidebar.products_focused(window, cx))
            || (hid(PaneKind::Files) && sidebar.files.read(cx).has_focus(window, cx));
        self.sidebar.update(cx, |s, cx| {
            s.set_products_shown(self.panes.is_shown(PaneKind::Products), cx)
        });
        if lost_focus {
            self.refocus(window, cx);
        }
        self.schedule_save(cx);
        cx.notify();
    }

    pub(super) fn toggle_pane(
        &mut self,
        kind: PaneKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut panes = self.panes.clone();
        panes.toggle(kind);
        self.set_panes(panes, window, cx);
    }

    pub(super) fn toggle_collapsed(
        &mut self,
        side: Side,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut panes = self.panes.clone();
        panes.toggle_collapsed(side);
        self.set_panes(panes, window, cx);
    }

    /// A click on an icon of a rail: the column expands with that pane in front.
    fn expand_to(&mut self, kind: PaneKind, window: &mut Window, cx: &mut Context<Self>) {
        let mut panes = self.panes.clone();
        panes.expand_to(kind);
        self.set_panes(panes, window, cx);
    }

    pub(super) fn toggle_all_panes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut panes = self.panes.clone();
        panes.toggle_all();
        self.set_panes(panes, window, cx);
    }

    /// A click on a tab of a stack: its pane comes to the front.
    fn front_pane(&mut self, kind: PaneKind, window: &mut Window, cx: &mut Context<Self>) {
        let mut panes = self.panes.clone();
        panes.bring_to_front(kind);
        self.set_panes(panes, window, cx);
    }

    /// Opens the Files pane in front of its stack and puts the focus in the tree.
    pub(super) fn show_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut panes = self.panes.clone();
        panes.set_open(PaneKind::Files, true);
        self.set_panes(panes, window, cx);
        let tree = self.sidebar.read(cx).files.clone();
        tree.update(cx, |t, cx| t.take_focus(window, cx));
    }

    fn drag_column(
        &mut self,
        side: Side,
        at: Point<Pixels>,
        window: Bounds<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.gesture = Some(Gesture::Resize);
        let (size, window_size) = match side {
            Side::Left => (at.x - window.left(), window.size.width),
            Side::Right => (window.right() - at.x, window.size.width),
        };
        if self
            .panes
            .set_size(side, f32::from(size), f32::from(window_size))
        {
            cx.notify();
        }
    }

    fn drag_split(
        &mut self,
        edge: SplitEdge,
        at: Point<Pixels>,
        column: Bounds<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.gesture = Some(Gesture::Resize);
        let (at, length) = (at.y - column.top(), column.size.height);
        if self
            .panes
            .drag_split(edge.side, edge.n, f32::from(at), f32::from(length))
        {
            cx.notify();
        }
    }

    fn start_move(&mut self, pane: PaneKind, cx: &mut Context<Self>) {
        self.gesture = Some(Gesture::Move { pane, to: None });
        // Before the key bindings: an input or a menu with the focus would keep Escape. The
        // focused terminal must not get it either, or it would stop the program in it.
        let shell = cx.weak_entity();
        self.escape = Some(cx.intercept_keystrokes(move |e, window, cx| {
            if e.keystroke.key == "escape"
                && shell
                    .update(cx, |s, cx| s.cancel_move(window, cx))
                    .unwrap_or(false)
            {
                cx.stop_propagation();
            }
        }));
        cx.notify();
    }

    /// The pointer of a pane drag is at `at` in the window `window`. Over a column the pane goes
    /// to that column, else to the column of the nearest edge of the window.
    fn drag_pane(
        &mut self,
        pane: PaneKind,
        at: Point<Pixels>,
        window: Bounds<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some(Gesture::Move { to, .. }) = self.gesture else {
            return;
        };
        let left = self.panes.shown_width(Side::Left, window.size.width);
        let right = self.panes.shown_width(Side::Right, window.size.width);
        let side = if left > Pixels::ZERO && at.x < window.left() + left {
            Side::Left
        } else if right > Pixels::ZERO && at.x > window.right() - right {
            Side::Right
        } else if at.x - window.left() <= window.right() - at.x {
            Side::Left
        } else {
            Side::Right
        };
        let top = window.top() + control::TOOLBAR_HEIGHT;
        let pointer = Pointer {
            along: f32::from(at.y - top),
        };
        let length = window.size.height - control::TOOLBAR_HEIGHT;
        let drop = self.panes.place_at(
            pane,
            side,
            pointer,
            f32::from(length),
            f32::from(control::height_sm()),
        );
        let new = (!self.panes.is_same_place(pane, drop)).then_some(drop);
        if new != to {
            self.gesture = Some(Gesture::Move { pane, to: new });
            cx.notify();
        }
    }

    /// The pointer went up: a resize saves, and a move drops its pane.
    fn end_gesture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.escape = None;
        match self.gesture.take() {
            None => {}
            Some(Gesture::Resize) => self.schedule_save(cx),
            Some(Gesture::Move { pane, to }) => {
                if let Some(drop) = to {
                    let mut panes = self.panes.clone();
                    panes.move_to(pane, drop);
                    self.set_panes(panes, window, cx);
                }
                cx.notify();
            }
        }
    }

    /// Escape during a move: the drag ends and nothing changes.
    fn cancel_move(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !matches!(self.gesture, Some(Gesture::Move { .. })) {
            return false;
        }
        self.gesture = None;
        self.escape = None;
        cx.stop_active_drag(window);
        cx.notify();
        true
    }

    /// The listeners of the gestures, on the root of the window.
    pub(super) fn pane_listeners(
        &self,
        el: Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        el.on_drag_move::<ColumnEdge>(cx.listener(|this, e: &DragMoveEvent<ColumnEdge>, _, cx| {
            let side = e.drag(cx).0;
            this.drag_column(side, e.event.position, e.bounds, cx)
        }))
        .on_drag_move::<DraggedPane>(cx.listener(|this, e: &DragMoveEvent<DraggedPane>, _, cx| {
            let pane = e.drag(cx).0;
            this.drag_pane(pane, e.event.position, e.bounds, cx)
        }))
        // One of the two runs for each release: the root is under the pointer or it is not.
        .capture_any_mouse_up(cx.listener(|this, e: &MouseUpEvent, window, cx| {
            if e.button == MouseButton::Left {
                this.end_gesture(window, cx)
            }
        }))
        .on_mouse_up_out(
            MouseButton::Left,
            cx.listener(|this, _, window, cx| this.end_gesture(window, cx)),
        )
    }

    pub(super) fn top_row(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let menu = crate::top_row::AppMenu {
            panes: self.panes.clone(),
            navigation: crate::appearance::Navigation::get(cx),
            unseen: Alerts::try_get(cx).map_or(0, |c| c.read(cx).unseen()),
            context: self.focus.clone(),
        };
        let top_bar = self.top_bar(window, cx);
        crate::top_row::top_row(top_bar, menu, cx)
    }

    fn moving(&self) -> Option<(PaneKind, Option<Drop>)> {
        match self.gesture {
            Some(Gesture::Move { pane, to }) => Some((pane, to)),
            _ => None,
        }
    }

    /// The drop lines of the empty columns during a move, at the top edges of the dock.
    pub(super) fn empty_column_drops(&self) -> Vec<Div> {
        let Some((_, to)) = self.moving() else {
            return Vec::new();
        };
        Side::ALL
            .into_iter()
            .filter(|s| self.panes.column(*s).is_empty())
            .map(|side| {
                let drop = Drop::Split { side, before: None };
                let active = to == Some(drop);
                div()
                    .absolute()
                    .top_0()
                    .w(control::PANE_COLUMN_MIN)
                    .h(control::DROP_LINE)
                    .when(side == Side::Left, |el| el.left_0())
                    .when(side == Side::Right, |el| el.right_0())
                    .child(drop_line(drop_selector(drop), false, active))
            })
            .collect()
    }

    /// A column with its shown stacks top to bottom, or `None` when it has none: it then takes
    /// no room.
    pub(super) fn pane_column(
        &self,
        side: Side,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let stacks = self.panes.column(side);
        if stacks.is_empty() {
            return None;
        }
        if self.panes.is_collapsed(side) {
            return Some(self.rail(side, &stacks, cx));
        }
        let last = stacks.len() - 1;
        let frames: Vec<AnyElement> = stacks
            .iter()
            .enumerate()
            .map(|(i, s)| self.stack_frame(side, i, s, i == last, cx))
            .collect();
        let inside = match side {
            Side::Left => HandleEdge::Trailing,
            Side::Right => HandleEdge::Leading,
        };
        let edge = resize_handle::<ColumnEdge, ColumnEdge>(
            ElementId::Name(format!("pane-edge-{}", side.word()).into()),
            Axis::Horizontal,
        )
        .inside(inside)
        .debug_selector(move || format!("pane-edge:{}", side.word()))
        .on_drag(ColumnEdge(side), |d, _, _, cx| cx.new(|_| *d))
        .on_double_click(cx.listener(move |this, _, _, cx| {
            if this.panes.reset_size(side) {
                this.schedule_save(cx);
                cx.notify();
            }
        }));
        let viewport = window.viewport_size();
        Some(
            div()
                .id(ElementId::Name(
                    format!("pane-column-{}", side.word()).into(),
                ))
                .debug_selector(move || format!("pane-column:{}", side.word()))
                .relative()
                .flex()
                .flex_col()
                .flex_none()
                .h_full()
                .w(self.panes.shown_width(side, viewport.width))
                .bg(surface::base())
                .on_drag_move::<SplitEdge>(cx.listener(
                    move |this, e: &DragMoveEvent<SplitEdge>, _, cx| {
                        let edge = *e.drag(cx);
                        if edge.side == side {
                            this.drag_split(edge, e.event.position, e.bounds, cx)
                        }
                    },
                ))
                .children(frames)
                .child(edge)
                .into_any_element(),
        )
    }

    /// A collapsed column: one icon for each open pane, in stack order, and the expand button.
    fn rail(&self, side: Side, stacks: &[ShownStack], cx: &mut Context<Self>) -> AnyElement {
        let icons: Vec<AnyElement> = stacks
            .iter()
            .flat_map(|s| s.tabs.iter().map(move |k| (*k, *k == s.front)))
            .map(|(kind, front)| {
                Button::new(ElementId::Name(format!("rail-{}", kind.word()).into()))
                    .icon(pane_icon(kind))
                    .ghost()
                    .small()
                    .tab_stop(false)
                    .selected(front)
                    .tooltip(kind.name())
                    .debug_selector(move || format!("rail:{}", kind.word()))
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.expand_to(kind, window, cx)),
                    )
                    .into_any_element()
            })
            .collect();
        div()
            .id(ElementId::Name(format!("pane-rail-{}", side.word()).into()))
            .debug_selector(move || format!("pane-rail:{}", side.word()))
            .flex()
            .flex_col()
            .flex_none()
            .items_center()
            .gap(space(1))
            .py(space(2))
            .h_full()
            .w(control::RAIL_WIDTH)
            .bg(PaneTab::strip())
            .children(icons)
            .child(div().flex_1())
            .child(self.collapse_button(side, true, cx))
            .into_any_element()
    }

    /// The button that collapses a column to its rail, or expands the rail.
    fn collapse_button(&self, side: Side, collapsed: bool, cx: &mut Context<Self>) -> AnyElement {
        let icon = match (side, collapsed) {
            (Side::Left, false) | (Side::Right, true) => IconName::PanelLeftClose,
            (Side::Left, true) | (Side::Right, false) => IconName::PanelRightClose,
        };
        let verb = if collapsed { "Expand" } else { "Collapse" };
        Button::new(ElementId::Name(format!("collapse-{}", side.word()).into()))
            .icon(icon)
            .ghost()
            .xsmall()
            .tab_stop(false)
            .tooltip(format!("{verb} the {} sidebar", side.word()))
            .debug_selector(move || format!("collapse:{}", side.word()))
            .on_click(
                cx.listener(move |this, _, window, cx| this.toggle_collapsed(side, window, cx)),
            )
            .into_any_element()
    }

    /// The tab strip of a stack: one tab for each pane, also for a stack of one pane, with the
    /// one in front joined to the pane body. A tab drags its pane; a click brings it to front.
    fn stack_header(
        &self,
        stack: &ShownStack,
        collapse: Option<Side>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tabs: Vec<AnyElement> = stack
            .tabs
            .iter()
            .map(|&kind| {
                let front = kind == stack.front;
                self.pane_handle(kind, div().h_full().min_w_0(), cx)
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.front_pane(kind, window, cx)),
                    )
                    .child(
                        div()
                            .h_full()
                            .debug_selector(move || {
                                let state = if front { "front" } else { "back" };
                                format!("pane-tab:{}:{state}", kind.word())
                            })
                            .child(PaneTab::new(kind.name(), front)),
                    )
                    .into_any_element()
            })
            .collect();
        div()
            .flex()
            .flex_none()
            .items_end()
            .h(control::height_sm())
            .pt(space(1))
            .pad_x(space(1))
            .gap(space(1))
            .bg(PaneTab::strip())
            .children(tabs)
            .when_some(collapse, |el, side| {
                el.child(div().flex_1()).child(
                    div()
                        .self_center()
                        .child(self.collapse_button(side, false, cx)),
                )
            })
            .into_any_element()
    }

    /// `el` as the handle of `kind`: a drag on it moves the pane.
    fn pane_handle(&self, kind: PaneKind, el: Div, cx: &mut Context<Self>) -> Stateful<Div> {
        let shell = cx.entity().downgrade();
        el.id(ElementId::Name(
            format!("pane-header-{}", kind.word()).into(),
        ))
        .debug_selector(move || format!("pane-header:{}", kind.word()))
        .cursor_grab()
        .on_drag(DraggedPane(kind), move |d, _, _, cx| {
            let _ = shell.update(cx, |s, cx| s.start_move(d.0, cx));
            cx.new(|_| *d)
        })
    }

    /// The content of an open pane. Each pane that gets content adds its view here.
    fn pane_content(&self, kind: PaneKind, cx: &mut Context<Self>) -> AnyElement {
        let view: AnyView = match kind {
            PaneKind::Products => self.sidebar.clone().into(),
            PaneKind::Files => self.sidebar.read(cx).files.clone().into(),
            PaneKind::Alerts => self.alert_log.clone().into(),
        };
        view.cached(StyleRefinement::default().flex_1().min_h_0().w_full())
            .into_any_element()
    }

    /// One shown stack: its header, the cached content of the pane in front, the drop targets
    /// of a move, and the edge to the next stack.
    fn stack_frame(
        &self,
        side: Side,
        n: usize,
        stack: &ShownStack,
        last: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let front = stack.front;
        let mut frame = div()
            .debug_selector(move || format!("pane:{}", front.word()))
            .relative()
            .flex()
            .flex_col()
            .flex_basis(Pixels::ZERO)
            .w_full()
            .min_h(control::PANE_MIN_HEIGHT)
            .child(self.stack_header(stack, (n == 0).then_some(side), cx))
            .child(self.pane_content(front, cx));
        frame.style().flex_grow = Some(stack.share);
        // The line before a later stack takes no room, so the lengths follow the shares.
        if n > 0 {
            frame = frame.child(div().absolute().top_0().left_0().right_0());
        }
        if let Some((moved, to)) = self.moving() {
            let before = Drop::Split {
                side,
                before: Some(front),
            };
            if !self.panes.is_same_place(moved, before) {
                frame = frame.child(drop_line(drop_selector(before), false, to == Some(before)));
            }
            let end = Drop::Split { side, before: None };
            if last && !self.panes.is_same_place(moved, end) {
                frame = frame.child(drop_line(drop_selector(end), true, to == Some(end)));
            }
            let join = Drop::Join(front);
            if to == Some(join) {
                frame = frame.child(
                    div()
                        .debug_selector(move || drop_selector(join))
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .border_2()
                        .border_color(accent::base()),
                );
            }
        }
        if !last {
            frame = frame.child(
                resize_handle::<SplitEdge, SplitEdge>(
                    ElementId::Name(format!("pane-split-{}", front.word()).into()),
                    Axis::Vertical,
                )
                .inside(HandleEdge::Trailing)
                .debug_selector(move || format!("pane-split:{}", front.word()))
                .on_drag(SplitEdge { side, n }, |d, _, _, cx| cx.new(|_| *d)),
            );
        }
        frame.into_any_element()
    }
}

/// The icon of a pane on a rail.
fn pane_icon(kind: PaneKind) -> IconName {
    match kind {
        PaneKind::Products => IconName::LayoutDashboard,
        PaneKind::Files => IconName::Folder,
        PaneKind::Alerts => IconName::Bell,
    }
}
