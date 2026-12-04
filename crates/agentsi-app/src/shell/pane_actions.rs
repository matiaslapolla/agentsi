//! The panes in the window: their toggles, their stacks in the three columns, and the resize
//! and the move of a pane with the pointer.
//!
//! A drag moves a value only while it moves, and the layout file is written once, at the end of
//! the drag. The content of each pane is a cached view, so a change in one pane does not draw
//! the others.

use agentsi_ui::style::StyleExt as _;
use agentsi_ui::tokens::{accent, control, line, radius, size, space, surface, text, weight};
use gpui_kit::base::InteractiveElementExt as _;
use gpui_kit::component::resizable::{HandleEdge, resize_handle};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::Shell;
use crate::alerts::Alerts;
use crate::pane_bar::{self, OnToggle};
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
            .border_1()
            .border_color(line::strong())
            .bg(surface::overlay())
            .text_size(size::sm())
            .text_color(text::primary())
            .child(self.0.name())
    }
}

/// The line of a split drop: across a side column at the start or the end of a stack, and down
/// the bottom column at the left or the right of a stack.
fn drop_line(id: String, side: Side, end: bool, active: bool) -> Div {
    div()
        .debug_selector(move || id)
        .absolute()
        .map(|el| match side {
            Side::Bottom => el
                .top_0()
                .bottom_0()
                .w(control::DROP_LINE)
                .when(end, |el| el.right_0())
                .when(!end, |el| el.left_0()),
            Side::Left | Side::Right => el
                .left_0()
                .right_0()
                .h(control::DROP_LINE)
                .when(end, |el| el.bottom_0())
                .when(!end, |el| el.top_0()),
        })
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

/// The content of a pane that has none yet.
fn empty_pane(kind: PaneKind, what: &'static str) -> AnyElement {
    div()
        .debug_selector(move || format!("pane-empty:{}", kind.word()))
        .flex()
        .flex_1()
        .min_h_0()
        .w_full()
        .items_center()
        .justify_center()
        .p(space(4))
        .text_size(size::sm())
        .text_color(text::tertiary())
        .child(what)
        .into_any_element()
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
        let tickets = self.panes.is_shown(PaneKind::Tickets);
        if before.is_shown(PaneKind::Tickets) != tickets {
            self.tickets_pane
                .update(cx, |t, cx| t.set_shown(tickets, cx));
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
            || (hid(PaneKind::Files) && sidebar.files.read(cx).has_focus(window, cx))
            || (hid(PaneKind::Tickets) && self.tickets_pane.read(cx).has_focus(window, cx));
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
            Side::Bottom => (window.bottom() - at.y, window.size.height),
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
        let (at, length) = match edge.side {
            Side::Bottom => (at.x - column.left(), column.size.width),
            Side::Left | Side::Right => (at.y - column.top(), column.size.height),
        };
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
        let bottom = self.panes.shown_height(window.size.height);
        let side = if left > Pixels::ZERO && at.x < window.left() + left {
            Side::Left
        } else if right > Pixels::ZERO && at.x > window.right() - right {
            Side::Right
        } else if bottom > Pixels::ZERO && at.y > window.bottom() - bottom {
            Side::Bottom
        } else {
            [
                (Side::Left, at.x - window.left()),
                (Side::Right, window.right() - at.x),
                (Side::Bottom, window.bottom() - at.y),
            ]
            .into_iter()
            .min_by(|a, b| f32::from(a.1).total_cmp(&f32::from(b.1)))
            .map_or(Side::Left, |(side, _)| side)
        };
        let (pointer, length) = match side {
            Side::Bottom => {
                let top = window.bottom() - bottom;
                let start = window.left() + left;
                let pointer = Pointer {
                    along: f32::from(at.x - start),
                    across: f32::from(at.y - top),
                };
                (pointer, window.size.width - left - right)
            }
            Side::Left | Side::Right => {
                let top = window.top() + control::TOOLBAR_HEIGHT;
                let pointer = Pointer {
                    along: f32::from(at.y - top),
                    across: 0.,
                };
                (pointer, window.size.height - control::TOOLBAR_HEIGHT)
            }
        };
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

    pub(super) fn pane_bar(&self, cx: &mut Context<Self>) -> Div {
        let shell = cx.entity().downgrade();
        let on_toggle: OnToggle = std::rc::Rc::new(move |kind, window, cx| {
            let _ = shell.update(cx, |s, cx| s.toggle_pane(kind, window, cx));
        });
        let unseen = Alerts::try_get(cx).map_or(0, |c| c.read(cx).unseen());
        pane_bar::pane_bar(&self.panes, unseen, on_toggle, cx)
    }

    fn moving(&self) -> Option<(PaneKind, Option<Drop>)> {
        match self.gesture {
            Some(Gesture::Move { pane, to }) => Some((pane, to)),
            _ => None,
        }
    }

    /// The drop lines of the empty columns during a move, at the edges of the dock: at the top
    /// of an empty side column, and across the bottom of the dock for an empty bottom column.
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
                match side {
                    Side::Bottom => div()
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .h(control::DROP_LINE)
                        .child(drop_line(drop_selector(drop), Side::Left, false, active)),
                    Side::Left | Side::Right => div()
                        .absolute()
                        .top_0()
                        .w(control::PANE_COLUMN_MIN)
                        .h(control::DROP_LINE)
                        .when(side == Side::Left, |el| el.left_0())
                        .when(side == Side::Right, |el| el.right_0())
                        .child(drop_line(drop_selector(drop), side, false, active)),
                }
            })
            .collect()
    }

    /// A column with its shown stacks, or `None` when it has none: it then takes no room. A side
    /// column stacks them top to bottom, and the bottom column left to right.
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
        let last = stacks.len() - 1;
        let frames: Vec<AnyElement> = stacks
            .iter()
            .enumerate()
            .map(|(i, s)| self.stack_frame(side, i, s, i == last, cx))
            .collect();
        let (axis, inside) = match side {
            Side::Left => (Axis::Horizontal, HandleEdge::Trailing),
            Side::Right => (Axis::Horizontal, HandleEdge::Leading),
            Side::Bottom => (Axis::Vertical, HandleEdge::Leading),
        };
        let edge = resize_handle::<ColumnEdge, ColumnEdge>(
            ElementId::Name(format!("pane-edge-{}", side.word()).into()),
            axis,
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
                .flex_none()
                .bg(surface::base())
                .border_color(line::border())
                .map(|el| match side {
                    Side::Left => el
                        .flex_col()
                        .h_full()
                        .w(self.panes.shown_width(side, viewport.width))
                        .border_r_1(),
                    Side::Right => el
                        .flex_col()
                        .h_full()
                        .w(self.panes.shown_width(side, viewport.width))
                        .border_l_1(),
                    Side::Bottom => el
                        .flex_row()
                        .w_full()
                        .h(self.panes.shown_height(viewport.height))
                        .border_t_1(),
                })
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

    /// The header of a stack. A stack of one pane shows the name of its pane, and a stack of
    /// more shows a tab for each, with the one in front marked. A header or a tab drags its pane.
    fn stack_header(&self, stack: &ShownStack, cx: &mut Context<Self>) -> AnyElement {
        let row = div()
            .flex()
            .flex_none()
            .items_center()
            .h(control::height_sm())
            .border_b_1()
            .border_color(line::border())
            .text_size(size::xs())
            .font_weight(weight::SEMIBOLD);
        if let [kind] = stack.tabs.as_slice() {
            return self
                .pane_handle(*kind, row.pad_x(space(3)).text_color(text::tertiary()), cx)
                .child(kind.name())
                .into_any_element();
        }
        let tabs: Vec<AnyElement> = stack
            .tabs
            .iter()
            .map(|&kind| {
                let front = kind == stack.front;
                let tab = div()
                    .flex()
                    .items_center()
                    .h_full()
                    .pad_x(space(3))
                    .text_color(if front {
                        text::primary()
                    } else {
                        text::tertiary()
                    })
                    .when(front, |el| el.border_b_2().border_color(accent::base()));
                self.pane_handle(kind, tab, cx)
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.front_pane(kind, window, cx)),
                    )
                    .child(
                        div()
                            .debug_selector(move || {
                                let state = if front { "front" } else { "back" };
                                format!("pane-tab:{}:{state}", kind.word())
                            })
                            .child(kind.name()),
                    )
                    .into_any_element()
            })
            .collect();
        row.children(tabs).into_any_element()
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
            PaneKind::Tickets => self.tickets_pane.clone().into(),
            PaneKind::Agents => return empty_pane(kind, "The agent trees show here."),
            PaneKind::Meetings => {
                return empty_pane(kind, "The running meeting and the minutes show here.");
            }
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
            .map(|el| match side {
                Side::Bottom => el.h_full().min_w(control::PANE_COLUMN_MIN),
                Side::Left | Side::Right => el.w_full().min_h(control::PANE_MIN_HEIGHT),
            })
            .child(self.stack_header(stack, cx))
            .child(self.pane_content(front, cx));
        frame.style().flex_grow = Some(stack.share);
        // The line before a later stack takes no room, so the lengths follow the shares.
        if n > 0 {
            frame = frame.child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .border_color(line::border())
                    .map(|el| match side {
                        Side::Bottom => el.bottom_0().border_l_1(),
                        Side::Left | Side::Right => el.right_0().border_t_1(),
                    }),
            );
        }
        if let Some((moved, to)) = self.moving() {
            let before = Drop::Split {
                side,
                before: Some(front),
            };
            if !self.panes.is_same_place(moved, before) {
                frame = frame.child(drop_line(
                    drop_selector(before),
                    side,
                    false,
                    to == Some(before),
                ));
            }
            let end = Drop::Split { side, before: None };
            if last && !self.panes.is_same_place(moved, end) {
                frame = frame.child(drop_line(drop_selector(end), side, true, to == Some(end)));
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
            let axis = match side {
                Side::Bottom => Axis::Horizontal,
                Side::Left | Side::Right => Axis::Vertical,
            };
            frame = frame.child(
                resize_handle::<SplitEdge, SplitEdge>(
                    ElementId::Name(format!("pane-split-{}", front.word()).into()),
                    axis,
                )
                .inside(HandleEdge::Trailing)
                .debug_selector(move || format!("pane-split:{}", front.word()))
                .on_drag(SplitEdge { side, n }, |d, _, _, cx| cx.new(|_| *d)),
            );
        }
        frame.into_any_element()
    }
}
