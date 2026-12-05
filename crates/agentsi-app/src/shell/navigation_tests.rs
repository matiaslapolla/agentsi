//! The two modes of the terminal navigation over the real shell, with a fake core.
//!
//! In sidebar mode the Products pane lists the terminals. In top bar mode the top bar holds the
//! product select, the pinned terminals and the open things of the focused product, and the
//! Products pane lists no terminal. In both modes a zone draws a thin header only when the space
//! has two zones or more.

use gpui::TestAppContext;

use super::Persist;
use super::tests::{
    active_tab, at, click, fixture, folder, redraw, tab_of, top_bar_mode, with_tabs,
};
use crate::appearance::Navigation;

#[gpui::test]
fn the_navigation_shows_the_terminals_in_the_sidebar_or_in_the_top_bar_and_no_zone_has_a_tab_bar(
    cx: &mut TestAppContext,
) {
    let dir = folder("navigation");
    let (f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    with_tabs(&f, cx);
    f.shell.update_in(cx, |s, window, cx| {
        s.show_screen(crate::screens::ScreenSpec::tickets("a"), window, cx);
        s.set_pin("t1-a", true, window, cx);
    });
    redraw(cx);
    let (t1, t2) = (tab_of(&f, "t1-a", cx), tab_of(&f, "t2-a", cx));

    // Sidebar mode, the default: terminal rows, no zone header with one zone, no tab bar and no
    // top bar.
    assert!(at(cx, "tree-row:product-a-pane-t2-a").is_some());
    assert!(at(cx, "split-header").is_none(), "one zone has no header");
    assert!(
        at(cx, "pane-notice").is_none(),
        "a terminal draws no header row"
    );
    assert!(at(cx, "top-row").is_some());
    assert!(
        at(cx, "tab-bar-end").is_none(),
        "no tab bar in sidebar mode"
    );
    assert!(at(cx, "top-bar").is_none());
    assert!(at(cx, &t2).is_none());

    // Top bar mode, with no restart: the select, the pinned terminal, then the open things of
    // the focused product. No zone draws a tab bar.
    top_bar_mode(cx);
    let bar = at(cx, "top-bar").expect("the top bar");
    let row = at(cx, "top-row").expect("the top row");
    assert!(
        row.contains(&bar.center()),
        "the top bar is in the top row, not a second row"
    );
    assert!(
        at(cx, "pane-notice").is_none(),
        "a terminal draws no header row"
    );
    let select = at(cx, "product-select").expect("the product select");
    let pinned = at(cx, "pinned-tab:t1-a").expect("the pinned terminal");
    let open = at(cx, &t2).expect("the open terminal of the focused product");
    let tickets = f.shell.read_with(cx, |s, cx| {
        s.open_screens(cx)
            .into_iter()
            .find(|p| p.read(cx).kind == crate::screens::ScreenKind::Tickets)
            .map(|p| gpui_kit::component::dock::PanelId::from(p.entity_id()).as_u64())
            .expect("the Tickets page")
    });
    let page = at(cx, &format!("tab:{tickets}")).expect("the open page of the focused product");
    for b in [select, pinned, open, page] {
        assert!(bar.contains(&b.center()), "{b:?} is in the top bar");
    }
    assert!(select.right() <= pinned.left(), "the select comes first");
    assert!(
        pinned.right() <= open.left(),
        "the pinned terminal comes before the open things"
    );
    assert!(
        at(cx, &t1).is_none(),
        "a pinned tab shows once, with the pinned terminals"
    );
    assert!(at(cx, "split-header").is_none(), "one zone has no header");
    assert!(at(cx, "tab-bar-end").is_none(), "no zone has a tab bar");
    assert!(
        at(cx, "tree-row:product-a-pane-t2-a").is_none(),
        "the tree lists no terminal row in top bar mode"
    );
    assert!(at(cx, "tree-row:product-a-story-S1").is_some());
    // A click on an open thing of the top bar shows it.
    click(cx, &t2);
    assert_eq!(active_tab(&f, cx), "terminal:t2-a");

    // Back to sidebar mode.
    cx.update(|_, cx| Navigation::Sidebar.apply(cx));
    redraw(cx);
    assert!(at(cx, "tree-row:product-a-pane-t2-a").is_some());
    assert!(at(cx, "top-bar").is_none());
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

/// The zones of the shown space.
fn zones(f: &super::tests::Fixture, cx: &mut gpui::VisualTestContext) -> usize {
    f.shell
        .read_with(cx, |s, cx| crate::tabs::bars(s.dock.read(cx)).len())
}

#[gpui::test]
fn a_page_splits_right_from_its_menu_and_a_fifth_zone_is_refused(cx: &mut TestAppContext) {
    use super::tests::{four_tabs, panel_of};
    use crate::menus::{Cmd, Target};
    use crate::screens::{ScreenKind, ScreenSpec};
    use gpui_kit::component::Placement;
    use gpui_kit::component::dock::PanelId;
    let dir = folder("zones");
    let (f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    // t1-a, t2-a, t3-b and the Meetings page of a, in one zone.
    four_tabs(&f, cx);
    assert_eq!(zones(&f, cx), 1);
    let minutes = f.shell.read_with(cx, |s, cx| {
        s.open_screens(cx)
            .into_iter()
            .find(|p| p.read(cx).kind == ScreenKind::Minutes)
            .map(|p| PanelId::from(p.entity_id()))
            .expect("the Meetings page")
    });
    // "Split right" in the menu of the page moves it to a zone of its own.
    f.shell.update_in(cx, |s, window, cx| {
        s.run_menu(Target::Tab(minutes), Cmd::SplitRight, window, cx)
    });
    redraw(cx);
    assert_eq!(zones(&f, cx), 2);
    assert!(at(cx, "split-header").is_some(), "two zones have headers");
    // Back to one zone: the header goes at once.
    f.shell
        .update_in(cx, |s, window, cx| s.close_tabs(vec![minutes], window, cx));
    redraw(cx);
    assert_eq!(zones(&f, cx), 1);
    assert!(at(cx, "split-header").is_none(), "one zone has no header");
    f.shell.update_in(cx, |s, window, cx| {
        s.show_screen(ScreenSpec::minutes("a"), window, cx)
    });
    redraw(cx);
    let minutes = f.shell.read_with(cx, |s, cx| {
        s.open_screens(cx)
            .into_iter()
            .find(|p| p.read(cx).kind == ScreenKind::Minutes)
            .map(|p| PanelId::from(p.entity_id()))
            .expect("the Meetings page")
    });
    f.shell.update_in(cx, |s, window, cx| {
        s.run_menu(Target::Tab(minutes), Cmd::SplitRight, window, cx)
    });
    redraw(cx);
    assert_eq!(zones(&f, cx), 2);
    let (t1, t2, t3) = (
        panel_of(&f, "t1-a", cx),
        panel_of(&f, "t2-a", cx),
        panel_of(&f, "t3-b", cx),
    );
    f.shell.update_in(cx, |s, window, cx| {
        s.place_beside(t2, t1, Placement::Bottom, window, cx);
        s.place_beside(t3, minutes, Placement::Bottom, window, cx);
    });
    redraw(cx);
    assert_eq!(zones(&f, cx), 4);

    // A fifth zone from a split is refused, with a notice.
    f.shell.update_in(cx, |s, window, cx| {
        s.show_screen(ScreenSpec::tickets("a"), window, cx)
    });
    redraw(cx);
    let tickets = f.shell.read_with(cx, |s, cx| {
        s.open_screens(cx)
            .into_iter()
            .find(|p| p.read(cx).kind == ScreenKind::Tickets)
            .map(|p| PanelId::from(p.entity_id()))
            .expect("the Tickets page")
    });
    f.shell.update_in(cx, |s, window, cx| {
        s.place_beside(tickets, t1, Placement::Right, window, cx)
    });
    redraw(cx);
    assert_eq!(zones(&f, cx), 4, "the split is refused");
    assert!(f.core.read_with(cx, |s, _| {
        s.notices.iter().any(|n| n.contains("four zones at most"))
    }));

    // A fifth zone from a drop on a zone edge joins the zone before it.
    f.shell.update_in(cx, |s, window, cx| {
        let node = crate::tabs::bars(s.dock.read(cx))[0].node;
        s.dock.update(cx, |d, cx| {
            d.move_panel(
                tickets,
                gpui_kit::component::dock::InsertTarget::Split {
                    node,
                    placement: gpui_kit::base::Placement::Right,
                    size: None,
                },
                window,
                cx,
            )
        });
    });
    redraw(cx);
    assert_eq!(zones(&f, cx), 4, "the dock keeps four zones");
    let open = f.shell.read_with(cx, |s, cx| {
        crate::tabs::bars(s.dock.read(cx))
            .iter()
            .any(|b| b.panels.contains(&tickets))
    });
    assert!(open, "the page stays open");
}

#[gpui::test]
fn the_item_rows_of_a_product_sit_indented_with_a_guide_line_under_the_arrow(
    cx: &mut TestAppContext,
) {
    let dir = folder("nesting");
    let (f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    with_tabs(&f, cx);
    redraw(cx);
    let product = at(cx, "tree-row:product-a").expect("the product row");
    let item = at(cx, "tree-row:product-a-story-S1").expect("an item row");
    let line = at(cx, "nested-line").expect("the guide line");
    assert!(item.left() > product.left(), "the item rows are indented");
    assert!(
        line.left() > product.left() && line.right() <= item.left(),
        "the line sits in the indent: {line:?} {item:?}"
    );
    assert!(line.top() >= product.bottom() && line.bottom() >= item.bottom() - item.size.height);
}
