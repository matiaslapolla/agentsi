//! The pinned terminals in both modes of the terminal navigation, over the real shell and
//! sidebar with a fake core: the Pinned section in sidebar mode, the first tabs of the top bar
//! in top bar mode.

use gpui::{TestAppContext, VisualTestContext};

use super::tests::{
    Fixture, active_tab, at, click, fixture, folder, redraw, top_bar_mode, with_tabs,
};
use super::{PaneRef, Persist};
use crate::menus::{Cmd, Target};
use crate::model::ProductRef;
use crate::tabs::SpaceId;

fn product(id: &str) -> ProductRef {
    ProductRef {
        host: None,
        id: id.into(),
    }
}

fn select(f: &Fixture, cx: &mut VisualTestContext, id: &str) {
    f.shell.update_in(cx, |s, window, cx| {
        s.select_product(&product(id), window, cx)
    });
    redraw(cx);
}

fn pin(f: &Fixture, cx: &mut VisualTestContext, id: &str) {
    let pane = Target::Pane(PaneRef {
        host: None,
        id: id.into(),
    });
    f.shell.update_in(cx, |s, window, cx| {
        s.run_menu(pane, Cmd::PinTab, window, cx)
    });
    redraw(cx);
}

fn shown(f: &Fixture, cx: &mut VisualTestContext) -> SpaceId {
    f.shell.read_with(cx, |s, _| s.shown_space().clone())
}

/// t1-a and t2-a have tabs in the space of a, t3-b has a tab in the space of b, and a shows.
fn three_tabs(f: &Fixture, cx: &mut VisualTestContext) {
    select(f, cx, "a");
    with_tabs(f, cx);
    f.shell.update_in(cx, |s, window, cx| {
        s.focus_terminal(None, "t3-b", window, cx)
    });
    redraw(cx);
    select(f, cx, "a");
}

fn top(cx: &mut VisualTestContext, name: &str) -> gpui::Pixels {
    at(cx, name)
        .unwrap_or_else(|| panic!("{name} is drawn"))
        .origin
        .y
}

fn left(cx: &mut VisualTestContext, name: &str) -> gpui::Pixels {
    at(cx, name)
        .unwrap_or_else(|| panic!("{name} is drawn"))
        .origin
        .x
}

#[gpui::test]
fn the_pinned_section_comes_first_and_a_click_shows_the_space_of_another_product(
    cx: &mut TestAppContext,
) {
    let dir = folder("pinned_section");
    let (f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    three_tabs(&f, cx);
    assert!(
        at(cx, "pinned-header").is_none(),
        "no section while none is pinned"
    );
    pin(&f, cx, "t3-b");
    pin(&f, cx, "t2-a");
    assert_eq!(shown(&f, cx), SpaceId::Product(product("a")));

    let header = top(cx, "pinned-header");
    let b = top(cx, "tree-row:pinned-pane-t3-b");
    let a = top(cx, "tree-row:pinned-pane-t2-a");
    assert!(header < b && b < a, "the pin order");
    assert!(a < top(cx, "tree-row:product-a"), "the section comes first");

    click(cx, "tree-row:pinned-pane-t3-b");
    assert_eq!(shown(&f, cx), SpaceId::Product(product("b")));
    assert_eq!(active_tab(&f, cx), "terminal:t3-b");
    let focused = f.shell.update_in(cx, |s, window, cx| {
        s.focused_terminal(window, cx)
            .map(|p| p.read(cx).id.clone())
    });
    assert_eq!(focused.as_deref(), Some("t3-b"));
    // The terminal did not move: the space of a keeps its tabs.
    let rows = f.shell.read_with(cx, |s, cx| s.tab_rows(cx));
    assert_eq!(rows[&SpaceId::Product(product("a"))].len(), 3);

    // Top bar mode draws no Pinned section in the Products pane.
    top_bar_mode(cx);
    assert!(at(cx, "pinned-header").is_none());
}

#[gpui::test]
fn the_pinned_terminals_follow_the_product_select_in_the_top_bar_and_stay_after_a_product_change(
    cx: &mut TestAppContext,
) {
    let dir = folder("pinned_top_bar");
    let (f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    top_bar_mode(cx);
    three_tabs(&f, cx);
    pin(&f, cx, "t3-b");
    pin(&f, cx, "t2-a");

    let check = |cx: &mut VisualTestContext| {
        let (b, a) = (left(cx, "pinned-tab:t3-b"), left(cx, "pinned-tab:t2-a"));
        assert!(b < a, "the pin order");
        assert!(left(cx, "product-select") < b, "after the product select");
        assert!(at(cx, "pinned-tab:t1-a").is_none());
    };
    check(cx);
    select(&f, cx, "b");
    assert_eq!(shown(&f, cx), SpaceId::Product(product("b")));
    check(cx);

    click(cx, "pinned-tab:t2-a");
    assert_eq!(shown(&f, cx), SpaceId::Product(product("a")));
    assert_eq!(active_tab(&f, cx), "terminal:t2-a");
}
