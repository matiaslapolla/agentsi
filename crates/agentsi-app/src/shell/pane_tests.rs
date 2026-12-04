//! The pane bar, the stacks in the three columns, the resize and the move of the panes, over
//! the real shell with a fake core.

use gpui::{
    Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point, TestAppContext,
    VisualTestContext,
};

use super::Persist;
use super::pane_actions::drop_selector;
use super::tests::{Fixture, at, click, fixture, folder, redraw};
use crate::alerts::{Alerts, Name};
use crate::layout;
use crate::panes::{Drop, PaneKind, Panes, Side};
use agentsi_ui::tokens::control;

const P: PaneKind = PaneKind::Products;
const F: PaneKind = PaneKind::Files;
const A: PaneKind = PaneKind::Alerts;
const T: PaneKind = PaneKind::Tickets;

fn panes(f: &Fixture, cx: &mut VisualTestContext) -> Panes {
    f.shell.read_with(cx, |s, _| s.panes.clone())
}

/// Changes the panes as a gesture would.
fn change(f: &Fixture, cx: &mut VisualTestContext, edit: impl FnOnce(&mut Panes)) {
    f.shell.update_in(cx, |s, window, cx| {
        let mut p = s.panes.clone();
        edit(&mut p);
        s.set_panes(p, window, cx);
    });
    redraw(cx);
}

/// The panes in front of the shown stacks of a column.
fn fronts(f: &Fixture, cx: &mut VisualTestContext, side: Side) -> Vec<PaneKind> {
    panes(f, cx)
        .column(side)
        .into_iter()
        .map(|s| s.front)
        .collect()
}

fn split(side: Side, before: Option<PaneKind>) -> Drop {
    Drop::Split { side, before }
}

fn bounds(cx: &mut VisualTestContext, name: &str) -> gpui::Bounds<Pixels> {
    at(cx, name).unwrap_or_else(|| panic!("{name} is drawn"))
}

/// The toggle of `kind`, open or hidden, whichever is drawn.
fn toggle_state(cx: &mut VisualTestContext, kind: PaneKind) -> &'static str {
    let open = at(cx, &format!("pane-toggle:{}:open", kind.word())).is_some();
    let hidden = at(cx, &format!("pane-toggle:{}:hidden", kind.word())).is_some();
    match (open, hidden) {
        (true, false) => "open",
        (false, true) => "hidden",
        _ => panic!("one toggle of {kind:?} is drawn"),
    }
}

fn click_toggle(cx: &mut VisualTestContext, kind: PaneKind) {
    let state = toggle_state(cx, kind);
    click(cx, &format!("pane-toggle:{}:{state}", kind.word()));
}

/// Presses at `from`, moves past the drag threshold, then to `to`, and releases there unless
/// `release` is false.
fn drag_to(cx: &mut VisualTestContext, from: Point<Pixels>, to: Point<Pixels>, release: bool) {
    let held = MouseButton::Left;
    cx.simulate_mouse_down(from, held, Modifiers::none());
    cx.simulate_mouse_move(
        Point::new(from.x, from.y + Pixels::from(8.)),
        held,
        Modifiers::none(),
    );
    redraw(cx);
    cx.simulate_mouse_move(to, held, Modifiers::none());
    redraw(cx);
    if release {
        cx.simulate_mouse_up(to, held, Modifiers::none());
        redraw(cx);
    }
}

fn double_click(cx: &mut VisualTestContext, at: Point<Pixels>) {
    for count in [1, 2] {
        cx.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::none(),
            click_count: count,
            first_mouse: false,
        });
        cx.simulate_event(MouseUpEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::none(),
            click_count: count,
        });
    }
    redraw(cx);
}

#[gpui::test]
fn the_toggles_are_bright_for_open_panes_and_muted_for_hidden_ones(cx: &mut TestAppContext) {
    let dir = folder("panes-toggles");
    let (f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    redraw(cx);
    let bar = bounds(cx, "pane-bar");
    assert_eq!(bar.size.height, control::TOOLBAR_HEIGHT);
    assert_eq!(bar.size.width, control::WINDOW_WIDTH);
    assert_eq!(toggle_state(cx, P), "open");
    for k in &PaneKind::ALL[1..] {
        assert_eq!(toggle_state(cx, *k), "hidden", "{k:?}");
    }
    let order: Vec<_> = PaneKind::ALL
        .iter()
        .map(|k| {
            let name = format!("pane-toggle:{}:{}", k.word(), toggle_state(cx, *k));
            bounds(cx, &name).left()
        })
        .collect();
    assert!(
        order.windows(2).all(|w| w[0] < w[1]),
        "Products, Files, Alerts, Agents, Meetings, Tickets"
    );

    click_toggle(cx, F);
    assert_eq!(toggle_state(cx, F), "open");
    assert!(panes(&f, cx).is_open(F));
    assert!(at(cx, "pane:files").is_some());
    assert_eq!(toggle_state(cx, P), "open", "Products is open behind Files");
    click_toggle(cx, P);
    assert_eq!(toggle_state(cx, P), "hidden");
    assert!(at(cx, "pane:products").is_none());
    assert!(at(cx, "tree-row:product-a").is_none());

    // The palette action of each pane does the same.
    for (kind, action) in [
        (
            P,
            Box::new(crate::actions::ToggleProducts) as Box<dyn gpui::Action>,
        ),
        (F, Box::new(crate::actions::ToggleFiles)),
        (A, Box::new(crate::actions::ShowAlerts)),
    ] {
        let was = panes(&f, cx).is_open(kind);
        cx.update(|window, cx| window.dispatch_action(action.boxed_clone(), cx));
        redraw(cx);
        assert_eq!(panes(&f, cx).is_open(kind), !was, "{kind:?}");
        let want = if was { "hidden" } else { "open" };
        assert_eq!(toggle_state(cx, kind), want, "{kind:?}");
        assert_eq!(at(cx, &format!("pane:{}", kind.word())).is_some(), !was);
    }
}

#[gpui::test]
fn files_opens_as_a_tab_of_the_stack_of_products_and_a_click_on_a_tab_brings_it_to_the_front(
    cx: &mut TestAppContext,
) {
    let dir = folder("panes-both");
    let (f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    f.core.update(cx, |s, cx| {
        let mut a = s.product("a").cloned().unwrap();
        a.path = Some("/w/a".into());
        let b = s.product("b").cloned().unwrap();
        s.set_products(vec![a, b], cx);
    });
    assert!(
        at(cx, "pane-tab:products:front").is_none(),
        "one pane shows no tab row"
    );
    click_toggle(cx, F);
    assert!(at(cx, "pane:files").is_some());
    assert!(at(cx, "pane:products").is_none());
    assert!(at(cx, "pane-tab:files:front").is_some());
    assert!(at(cx, "pane-tab:products:back").is_some());
    let tree = f
        .shell
        .read_with(cx, |s, cx| s.sidebar.read(cx).files.clone());
    let names = tree.read_with(cx, |t, cx| t.shown_names(cx));
    assert_eq!(
        names,
        ["Reading…"],
        "the tree in sight reads the active product"
    );
    click(cx, "pane-header:products");
    assert!(at(cx, "pane:products").is_some());
    assert!(at(cx, "tree-row:product-a").is_some());
    assert!(at(cx, "pane-tab:products:front").is_some());
    assert_eq!(panes(&f, cx).open(), [P, F]);
}

#[gpui::test]
fn the_meetings_pane_is_hidden_at_first_and_its_toggle_shows_its_content(cx: &mut TestAppContext) {
    let dir = folder("panes-meetings");
    let (_f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    assert_eq!(toggle_state(cx, PaneKind::Meetings), "hidden");
    assert!(at(cx, "meetings-pane").is_none());
    click_toggle(cx, PaneKind::Meetings);
    assert_eq!(toggle_state(cx, PaneKind::Meetings), "open");
    assert!(at(cx, "meetings-pane").is_some());
    // "Toggle Meetings" hides it and shows it again.
    for want in ["hidden", "open"] {
        cx.dispatch_action(crate::actions::ToggleMeetings);
        redraw(cx);
        assert_eq!(toggle_state(cx, PaneKind::Meetings), want);
        assert_eq!(at(cx, "meetings-pane").is_some(), want == "open");
    }
}

#[gpui::test]
fn the_new_panes_open_with_an_empty_state(cx: &mut TestAppContext) {
    let dir = folder("panes-empty");
    let (_f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    for kind in [PaneKind::Agents, PaneKind::Tickets] {
        click_toggle(cx, kind);
        assert_eq!(toggle_state(cx, kind), "open", "{kind:?}");
        assert!(
            at(cx, &format!("pane-empty:{}", kind.word())).is_some(),
            "{kind:?}"
        );
    }
}

#[gpui::test]
fn with_all_panes_hidden_the_dock_takes_the_full_width_and_toggle_all_brings_them_back(
    cx: &mut TestAppContext,
) {
    let dir = folder("panes-all");
    let (f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    click_toggle(cx, A);
    let dock = bounds(cx, "dock-area");
    assert_eq!(dock.left(), control::PANE_COLUMN_WIDTH);
    assert_eq!(
        dock.right(),
        control::WINDOW_WIDTH - control::PANE_COLUMN_WIDTH
    );
    cx.dispatch_action(crate::actions::ToggleAllPanes);
    redraw(cx);
    assert!(panes(&f, cx).open().is_empty());
    assert_eq!(toggle_state(cx, P), "hidden");
    assert_eq!(toggle_state(cx, A), "hidden");
    assert!(at(cx, "pane-column:left").is_none());
    let dock = bounds(cx, "dock-area");
    assert_eq!(dock.left(), Pixels::ZERO);
    assert_eq!(dock.size.width, control::WINDOW_WIDTH);
    assert_eq!(dock.top(), control::TOOLBAR_HEIGHT);
    cx.dispatch_action(crate::actions::ToggleAllPanes);
    redraw(cx);
    assert_eq!(panes(&f, cx).open(), [P, A], "the same panes come back");
}

#[gpui::test]
fn a_column_edge_resizes_within_its_limits_saves_at_the_end_and_a_double_click_resets(
    cx: &mut TestAppContext,
) {
    let dir = folder("panes-width");
    let file = dir.join("layout.json");
    let _ = std::fs::remove_file(&file);
    let (f, cx) = fixture(cx, Persist::File(file.clone()), &dir.join("look.toml"));
    f.shell.update(cx, |s, _| s.restored = true);
    redraw(cx);
    let width = |cx: &mut VisualTestContext| bounds(cx, "pane-column:left").size.width;
    assert_eq!(width(cx), control::PANE_COLUMN_WIDTH);
    let y = Pixels::from(400.);
    let edge = |cx: &mut VisualTestContext| Point::new(bounds(cx, "pane-edge:left").center().x, y);
    let from = edge(cx);
    drag_to(cx, from, Point::new(Pixels::from(400.), y), false);
    assert_eq!(width(cx), Pixels::from(400.));
    assert!(
        f.shell.read_with(cx, |s, _| s.save.is_none()),
        "no save while the edge moves"
    );
    cx.simulate_mouse_up(
        Point::new(Pixels::from(400.), y),
        MouseButton::Left,
        Modifiers::none(),
    );
    redraw(cx);
    assert!(
        f.shell.read_with(cx, |s, _| s.save.is_some()),
        "the end saves"
    );
    for (to, want) in [(40., 180.), (1000., 640.)] {
        let from = edge(cx);
        drag_to(cx, from, Point::new(Pixels::from(to), y), true);
        assert_eq!(width(cx), Pixels::from(want), "a drag to {to}");
    }
    let at = edge(cx);
    double_click(cx, at);
    assert_eq!(width(cx), control::PANE_COLUMN_WIDTH);
}

#[gpui::test]
fn the_edge_between_two_panes_resizes_them_and_keeps_each_at_its_minimum(cx: &mut TestAppContext) {
    let dir = folder("panes-split");
    let (f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    change(&f, cx, |p| {
        p.set_open(F, true);
        p.move_to(F, split(Side::Left, None));
    });
    let column = bounds(cx, "pane-column:left");
    let split = bounds(cx, "pane-split:products").center();
    let x = split.x;
    drag_to(
        cx,
        split,
        Point::new(x, column.top() + Pixels::from(200.)),
        true,
    );
    let (p, fl) = (bounds(cx, "pane:products"), bounds(cx, "pane:files"));
    assert!((f32::from(p.size.height) - 200.).abs() < 1., "{p:?}");
    assert!((f32::from(p.size.height + fl.size.height - column.size.height)).abs() < 1.);
    for to in [
        column.top() + Pixels::from(5.),
        column.bottom() - Pixels::from(5.),
    ] {
        let from = bounds(cx, "pane-split:products").center();
        drag_to(cx, from, Point::new(x, to), true);
        let (p, fl) = (bounds(cx, "pane:products"), bounds(cx, "pane:files"));
        let low = p.size.height.min(fl.size.height);
        assert!(
            (f32::from(low - control::PANE_MIN_HEIGHT)).abs() < 1.,
            "{p:?} {fl:?}"
        );
    }
    let stacks = panes(&f, cx).column(Side::Left);
    assert!(stacks[0].share > stacks[1].share);
}

#[gpui::test]
fn a_header_drag_splits_and_joins_a_stack_moves_a_pane_to_another_column_and_escape_cancels(
    cx: &mut TestAppContext,
) {
    let dir = folder("panes-move");
    let (f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    click_toggle(cx, F);
    assert_eq!(fronts(&f, cx, Side::Left), [F]);
    // The tab of Files to the lower half of its stack: a new stack under it.
    let column = bounds(cx, "pane-column:left");
    let from = bounds(cx, "pane-header:files").center();
    let low = Point::new(column.center().x, column.bottom() - Pixels::from(40.));
    drag_to(cx, from, low, false);
    let end = split(Side::Left, None);
    assert!(at(cx, &drop_selector(end)).is_some());
    let right_end = split(Side::Right, None);
    assert!(
        at(cx, &drop_selector(right_end)).is_some(),
        "the empty right column has its line at the window edge"
    );
    assert!(at(cx, &drop_selector(split(Side::Bottom, None))).is_some());
    cx.simulate_mouse_up(low, MouseButton::Left, Modifiers::none());
    redraw(cx);
    assert_eq!(fronts(&f, cx, Side::Left), [P, F]);
    assert!(at(cx, &drop_selector(right_end)).is_none(), "the lines go");
    let (products, files) = (bounds(cx, "pane:products"), bounds(cx, "pane:files"));
    assert!(products.bottom() <= files.top());

    // Files onto the header of Products: the two join one stack again.
    let from = bounds(cx, "pane-header:files").center();
    let header = bounds(cx, "pane-header:products").center();
    drag_to(cx, from, header, false);
    assert!(
        at(cx, &drop_selector(Drop::Join(P))).is_some(),
        "the outline of the stack"
    );
    cx.simulate_mouse_up(header, MouseButton::Left, Modifiers::none());
    redraw(cx);
    let left = panes(&f, cx).column(Side::Left);
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].tabs, [P, F]);
    assert_eq!(left[0].front, F);

    // Products to the right edge of the window.
    let from = bounds(cx, "pane-header:products").center();
    let edge = Point::new(control::WINDOW_WIDTH - Pixels::from(4.), Pixels::from(300.));
    drag_to(cx, from, edge, true);
    assert_eq!(fronts(&f, cx, Side::Left), [F]);
    assert_eq!(fronts(&f, cx, Side::Right), [P]);
    assert_eq!(
        bounds(cx, "pane-column:right").right(),
        control::WINDOW_WIDTH
    );

    // Escape during a drag changes nothing.
    let before = panes(&f, cx);
    let from = bounds(cx, "pane-header:files").center();
    drag_to(cx, from, edge, false);
    let right_end = split(Side::Right, None);
    assert!(at(cx, &drop_selector(right_end)).is_some());
    cx.simulate_mouse_down(edge, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(edge, MouseButton::Right, Modifiers::none());
    redraw(cx);
    assert!(
        at(cx, &drop_selector(right_end)).is_some(),
        "another button does not end the drag"
    );
    assert_eq!(panes(&f, cx), before);
    cx.simulate_keystrokes("escape");
    redraw(cx);
    assert!(at(cx, &drop_selector(right_end)).is_none());
    cx.simulate_mouse_up(edge, MouseButton::Left, Modifiers::none());
    redraw(cx);
    assert_eq!(panes(&f, cx), before);
}

#[gpui::test]
fn the_panes_survive_a_restart_and_an_old_layout_gives_the_default_panes(cx: &mut TestAppContext) {
    let dir = folder("panes-restart");
    let (file, look) = (dir.join("layout.json"), dir.join("look.toml"));
    let _ = std::fs::remove_file(&file);
    let saved = {
        let (f, cx) = fixture(cx, Persist::File(file.clone()), &look);
        f.shell.update(cx, |s, _| s.restored = true);
        // Files stacks with Products.
        click_toggle(cx, F);
        // Alerts to the bottom column.
        click_toggle(cx, A);
        let from = bounds(cx, "pane-header:alerts").center();
        let low = Point::new(
            Pixels::from(640.),
            control::WINDOW_HEIGHT - Pixels::from(6.),
        );
        drag_to(cx, from, low, true);
        assert_eq!(fronts(&f, cx, Side::Bottom), [A]);
        // Both resize.
        let edge = bounds(cx, "pane-edge:bottom").center();
        drag_to(cx, edge, Point::new(edge.x, Pixels::from(500.)), true);
        let edge = bounds(cx, "pane-edge:left").center();
        drag_to(cx, edge, Point::new(Pixels::from(320.), edge.y), true);
        f.shell.read_with(cx, |s, cx| s.save_now(&file, cx));
        panes(&f, cx)
    };
    assert_eq!(saved.column(Side::Left)[0].tabs, [P, F]);
    assert_eq!(saved.size(Side::Left), 320.);
    assert_eq!(saved.size(Side::Bottom), 320.);
    let (f, cx) = fixture(cx, Persist::File(file.clone()), &look);
    f.shell.update_in(cx, |s, window, cx| s.restore(window, cx));
    redraw(cx);
    assert_eq!(panes(&f, cx), saved);
    assert_eq!(
        bounds(cx, "pane-column:left").size.width,
        Pixels::from(320.)
    );
    assert_eq!(
        bounds(cx, "pane-column:bottom").size.height,
        Pixels::from(320.)
    );

    // A file of version 3 goes to the backup, and the panes are the default.
    let old = r#"{"version": 3, "sidebar_mode": "files"}"#;
    std::fs::write(&file, old).unwrap();
    let (f, cx) = fixture(cx, Persist::File(file.clone()), &look);
    f.shell.update_in(cx, |s, window, cx| s.restore(window, cx));
    redraw(cx);
    assert_eq!(panes(&f, cx), Panes::default());
    assert_eq!(
        std::fs::read_to_string(dir.join(layout::BACKUP)).unwrap(),
        old
    );
    assert_eq!(toggle_state(cx, P), "open");
    assert_eq!(toggle_state(cx, F), "hidden");
}

#[gpui::test]
fn the_panes_and_the_dock_do_not_overlap_at_three_widths_with_the_bottom_column_open(
    cx: &mut TestAppContext,
) {
    let dir = folder("panes-widths");
    let (f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    change(&f, cx, |p| {
        p.set_open(F, true);
        p.move_to(F, split(Side::Left, None));
        p.set_open(A, true);
        p.set_open(T, true);
        p.move_to(T, split(Side::Bottom, None));
    });
    let names = [
        "pane:products",
        "pane:files",
        "pane:alerts",
        "pane:tickets",
        "dock-area",
    ];
    for width in [800., 1280., 2560.] {
        let window = Pixels::from(width);
        cx.simulate_resize(gpui::size(window, control::WINDOW_HEIGHT));
        redraw(cx);
        let drawn: Vec<_> = names.iter().map(|n| (*n, bounds(cx, n))).collect();
        for (i, (a, ab)) in drawn.iter().enumerate() {
            assert!(ab.right() <= window, "{a} fits at {width}");
            for (b, bb) in &drawn[i + 1..] {
                // A shared edge is not an overlap: half a pixel of rounding is not either.
                let ab = ab.dilate(Pixels::from(-0.5));
                assert!(!ab.intersects(bb), "{a} {ab:?} and {b} {bb:?} at {width}");
            }
        }
        let dock = bounds(cx, "dock-area");
        assert!(
            dock.size.width >= control::DOCK_MIN_WIDTH,
            "{dock:?} at {width}"
        );
        let bottom = bounds(cx, "pane-column:bottom");
        assert!(
            dock.bottom() <= bottom.top(),
            "the dock is above the bottom column"
        );
    }
}

#[gpui::test]
fn the_alerts_toggle_counts_the_unseen_alerts_also_when_the_pane_is_hidden(
    cx: &mut TestAppContext,
) {
    let dir = folder("panes-count");
    let (f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    let raise = |cx: &mut VisualTestContext| {
        let n: agentsi_proto::rpc::Notification = serde_json::from_value(serde_json::json!({
            "jsonrpc": "2.0", "method": "terminal.state",
            "params": {"id": "t1-a", "state": "error"}
        }))
        .unwrap();
        cx.update(|_, cx| {
            let center = Alerts::try_get(cx).unwrap();
            center.update(cx, |c, cx| {
                c.take(
                    None,
                    &n,
                    &|_| Name {
                        title: "claude".into(),
                        product: Some("a".into()),
                    },
                    cx,
                )
            });
        });
        redraw(cx);
    };
    assert!(at(cx, "pane-toggle-count:alerts:1").is_none());
    raise(cx);
    assert_eq!(toggle_state(cx, A), "hidden");
    assert!(at(cx, "pane-toggle-count:alerts:1").is_some());
    click_toggle(cx, A);
    assert!(
        at(cx, "pane-toggle-count:alerts:1").is_none(),
        "the open log counts its alerts as seen"
    );
    assert!(at(cx, "alert-row-0").is_some());
    click_toggle(cx, A);
    assert!(!panes(&f, cx).is_open(A));
}

gpui::actions!(pane_tests, [EscapeHeard]);

#[gpui::test]
fn escape_during_a_drag_reaches_no_key_binding(cx: &mut TestAppContext) {
    let dir = folder("panes-escape");
    let (_f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    let heard = std::rc::Rc::new(std::cell::Cell::new(0));
    cx.update(|_, cx| {
        cx.bind_keys([gpui::KeyBinding::new("escape", EscapeHeard, None)]);
        let heard = heard.clone();
        cx.on_action(move |_: &EscapeHeard, _| heard.set(heard.get() + 1));
    });
    cx.simulate_keystrokes("escape");
    assert_eq!(
        heard.get(),
        1,
        "the test binding hears an Escape out of a drag"
    );
    let from = bounds(cx, "pane-header:products").center();
    let edge = Point::new(control::WINDOW_WIDTH - Pixels::from(4.), Pixels::from(300.));
    drag_to(cx, from, edge, false);
    cx.simulate_keystrokes("escape");
    redraw(cx);
    assert_eq!(heard.get(), 1, "the Escape of a drag ends the drag only");
    cx.simulate_mouse_up(edge, MouseButton::Left, Modifiers::none());
}

#[gpui::test]
fn hiding_one_tree_keeps_the_focus_in_the_other(cx: &mut TestAppContext) {
    let dir = folder("panes-focus");
    let (f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    // The tree draws only for a product with a folder.
    f.core.update(cx, |s, cx| {
        let mut a = s.product("a").cloned().unwrap();
        a.path = Some("/work/a".into());
        let b = s.product("b").cloned().unwrap();
        s.set_products(vec![a, b], cx);
    });
    let a = crate::model::ProductRef {
        id: "a".into(),
        host: None,
    };
    f.shell
        .update_in(cx, |s, window, cx| s.select_product(&a, window, cx));
    cx.dispatch_action(crate::actions::ShowFiles);
    redraw(cx);
    let files_focused = |f: &Fixture, cx: &mut VisualTestContext| {
        f.shell.update_in(cx, |s, window, cx| {
            s.sidebar.read(cx).files.read(cx).has_focus(window, cx)
        })
    };
    assert!(files_focused(&f, cx));
    cx.dispatch_action(crate::actions::ToggleProducts);
    redraw(cx);
    assert_eq!(panes(&f, cx).open(), [F]);
    assert!(files_focused(&f, cx), "the tree in sight keeps the focus");
    cx.dispatch_action(crate::actions::ToggleFiles);
    redraw(cx);
    assert!(!files_focused(&f, cx), "a hidden tree gives the focus back");
}

#[gpui::test]
fn the_notices_stay_in_sight_with_the_products_pane_hidden(cx: &mut TestAppContext) {
    let dir = folder("panes-notices");
    let (f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    f.core.update(cx, |c, cx| {
        c.notices.push("The saved layout was not read.".into());
        cx.notify();
    });
    redraw(cx);
    let in_pane = bounds(cx, "sidebar-notices");
    assert!(in_pane.right() <= bounds(cx, "pane-column:left").right());
    cx.dispatch_action(crate::actions::ToggleProducts);
    redraw(cx);
    assert!(at(cx, "sidebar").is_none());
    let under_dock = bounds(cx, "sidebar-notices");
    let dock = bounds(cx, "dock-area");
    assert!(
        under_dock.left() >= dock.left() && under_dock.bottom() <= dock.bottom(),
        "{under_dock:?} in {dock:?}"
    );
}
