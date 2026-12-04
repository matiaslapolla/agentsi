//! The two modes of the terminal navigation over the real shell, with a fake core.
//!
//! In sidebar mode the Products pane lists the terminals and each split draws a thin header. In
//! top bar mode the top bar holds the product select, each split draws its tab bar, and the
//! Products pane lists no terminal.

use gpui::TestAppContext;

use super::Persist;
use super::tests::{at, fixture, folder, redraw, top_bar_mode, with_tabs};
use crate::appearance::Navigation;

#[gpui::test]
fn the_navigation_shows_the_terminals_in_the_sidebar_or_in_the_top_bar_never_in_both(
    cx: &mut TestAppContext,
) {
    let dir = folder("navigation");
    let (f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    with_tabs(&f, cx);

    // Sidebar mode, the default: terminal rows, a thin header, no tab bar and no top bar.
    assert!(at(cx, "tree-row:product-a-pane-t1-a").is_some());
    assert!(at(cx, "split-header").is_some());
    assert!(
        at(cx, "tab-bar-end").is_none(),
        "no tab bar in sidebar mode"
    );
    assert!(at(cx, "top-bar").is_none());

    // Top bar mode, with no restart: the select and the tab bar, and no terminal row.
    top_bar_mode(cx);
    assert!(at(cx, "top-bar").is_some());
    assert!(at(cx, "product-select").is_some());
    assert!(at(cx, "tab-bar-end").is_some(), "the tab bar is drawn");
    assert!(at(cx, "split-header").is_none());
    assert!(
        at(cx, "tree-row:product-a-pane-t1-a").is_none(),
        "the tree lists no terminal row in top bar mode"
    );
    assert!(at(cx, "tree-row:product-a-story-S1").is_some());

    // Back to sidebar mode.
    cx.update(|_, cx| Navigation::Sidebar.apply(cx));
    redraw(cx);
    assert!(at(cx, "tree-row:product-a-pane-t1-a").is_some());
    assert!(at(cx, "tab-bar-end").is_none());
}

#[gpui::test]
fn the_products_list_shows_an_open_terminal_and_an_open_page_and_a_closed_page_goes(
    cx: &mut TestAppContext,
) {
    use crate::screens::{ScreenKind, ScreenSpec};
    use gpui_kit::component::dock::PanelId;
    let dir = folder("sidebar-open-things");
    let (f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    with_tabs(&f, cx);
    for spec in [
        ScreenSpec::tickets("a"),
        ScreenSpec::minutes("a"),
        ScreenSpec::agents("a"),
    ] {
        f.shell
            .update_in(cx, |s, window, cx| s.show_screen(spec, window, cx));
    }
    redraw(cx);
    for row in [
        "tree-row:product-a-pane-t1-a",
        "tree-row:product-a-screen-tickets",
        "tree-row:product-a-screen-minutes",
        "tree-row:product-a-screen-agents",
    ] {
        assert!(at(cx, row).is_some(), "{row} shows");
    }
    let tickets = f.shell.read_with(cx, |s, cx| {
        s.open_screens(cx)
            .into_iter()
            .find(|p| p.read(cx).kind == ScreenKind::Tickets)
            .map(|p| PanelId::from(p.entity_id()))
            .expect("the Tickets page is open")
    });
    f.shell
        .update_in(cx, |s, window, cx| s.close_tabs(vec![tickets], window, cx));
    redraw(cx);
    assert!(
        at(cx, "tree-row:product-a-screen-tickets").is_none(),
        "a closed page has no row"
    );
    assert!(at(cx, "tree-row:product-a-screen-minutes").is_some());
    assert!(at(cx, "tree-row:product-a-pane-t1-a").is_some());
}
