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
