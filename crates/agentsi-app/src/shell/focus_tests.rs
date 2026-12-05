//! The focused product over the real shell, with a fake core: a terminal of product b that gets
//! the focus from each source (the main area, the Products pane, the top bar, the palette, a
//! pinned terminal) shows the space of b once, and Files and Alerts follow b.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{TestAppContext, VisualTestContext};

use super::tests::{
    Fixture, at, click, fixture, folder, redraw, terminal, top_bar_mode, with_tabs,
};
use super::{FocusedProduct, PaneRef, Persist};
use crate::actions;
use crate::alerts::{Alerts, Name};
use crate::model::ProductRef;

type Events = Rc<RefCell<Vec<Option<ProductRef>>>>;

fn product(id: &str) -> ProductRef {
    ProductRef {
        host: None,
        id: id.into(),
    }
}

/// An alert of terminal `id` of `product`.
fn raise(cx: &mut VisualTestContext, id: &str, product: &str) {
    let n: agentsi_proto::rpc::Notification = serde_json::from_value(serde_json::json!({
        "jsonrpc": "2.0", "method": "terminal.state",
        "params": {"id": id, "state": "error"}
    }))
    .unwrap();
    let product = product.to_string();
    cx.update(|_, cx| {
        let center = Alerts::try_get(cx).expect("the fixture installs the center");
        center.update(cx, |c, cx| {
            c.take(
                None,
                &n,
                &|_| Name {
                    title: "zsh".into(),
                    product: Some(product.clone()),
                },
                cx,
            )
        });
    });
    redraw(cx);
}

/// The rows of the alert log.
fn alert_rows(cx: &mut VisualTestContext) -> usize {
    (0..10)
        .take_while(|i| at(cx, &format!("alert-row-{i}")).is_some())
        .count()
}

/// The space of a with t1-a and t2-a, one alert of a and two of b in the open Alerts pane, and
/// the events of the focused product from here on.
fn setup<'a>(
    cx: &'a mut TestAppContext,
    name: &str,
) -> (Fixture, &'a mut VisualTestContext, Events) {
    let dir = folder(name);
    let (f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    f.core.update(cx, |s, cx| {
        let mut b = s.product("b").cloned().unwrap();
        b.path = Some("/w/b".into());
        let a = s.product("a").cloned().unwrap();
        s.set_products(vec![a, b], cx);
        s.put(terminal("t4-b", "b", "zsh"));
    });
    with_tabs(&f, cx);
    raise(cx, "t1-a", "a");
    raise(cx, "t3-b", "b");
    raise(cx, "t4-b", "b");
    cx.dispatch_action(actions::ShowAlerts);
    redraw(cx);
    let events: Events = Rc::default();
    let seen = events.clone();
    cx.update(|_, cx| {
        cx.subscribe(&f.shell, move |_, e: &FocusedProduct, _| {
            seen.borrow_mut().push(e.0.clone())
        })
        .detach()
    });
    (f, cx, events)
}

/// Shows the space of a again and forgets the events.
fn back_to_a(f: &Fixture, cx: &mut VisualTestContext, events: &Events) {
    f.shell.update_in(cx, |s, window, cx| {
        s.select_product(&product("a"), window, cx)
    });
    redraw(cx);
    events.borrow_mut().clear();
}

/// One event for b, Files on the folder of b, and only the two alerts of b until "All products"
/// is on.
fn follows_b(f: &Fixture, cx: &mut VisualTestContext, events: &Events) {
    assert_eq!(*events.borrow(), [Some(product("b"))], "one event");
    let tree = f
        .shell
        .read_with(cx, |s, cx| s.sidebar.read(cx).files.clone());
    let shown = tree.read_with(cx, |t, _| t.product().cloned());
    assert_eq!(shown, Some(product("b")), "Files shows the folder of b");
    assert_eq!(alert_rows(cx), 2, "only the alerts of b");
    click(cx, "alerts-all-switch");
    assert_eq!(alert_rows(cx), 3, "All products shows each alert");
    click(cx, "alerts-all-switch");
    assert_eq!(alert_rows(cx), 2);
}

#[gpui::test]
fn a_terminal_of_b_focused_from_the_main_area_focuses_b(cx: &mut TestAppContext) {
    let (f, cx, events) = setup(cx, "focus-main");
    assert_eq!(alert_rows(cx), 1, "the focused product a has one alert");
    // A row of the Agents page asks for the terminal through the shell.
    cx.update(|_, cx| {
        crate::nav::Terminals::focus(
            cx,
            PaneRef {
                host: None,
                id: "t3-b".into(),
            },
        )
    });
    redraw(cx);
    follows_b(&f, cx, &events);
}

#[gpui::test]
fn a_terminal_of_b_focused_from_the_products_pane_focuses_b(cx: &mut TestAppContext) {
    let (f, cx, events) = setup(cx, "focus-list");
    click(cx, "tree-row:product-b-pane-t3-b");
    follows_b(&f, cx, &events);
}

#[gpui::test]
fn product_b_picked_in_the_top_bar_focuses_b(cx: &mut TestAppContext) {
    let (f, cx, events) = setup(cx, "focus-top-bar");
    top_bar_mode(cx);
    events.borrow_mut().clear();
    // The pick of the product select.
    f.shell.update_in(cx, |s, window, cx| {
        s.select_product(&product("b"), window, cx)
    });
    redraw(cx);
    follows_b(&f, cx, &events);
}

#[gpui::test]
fn a_terminal_of_b_picked_in_the_palette_focuses_b(cx: &mut TestAppContext) {
    let (f, cx, events) = setup(cx, "focus-palette");
    click(cx, "tree-row:product-b-pane-t3-b");
    back_to_a(&f, cx, &events);
    cx.dispatch_action(actions::TogglePalette);
    redraw(cx);
    let state = f
        .shell
        .read_with(cx, |s, _| s.palette.as_ref().unwrap().state.clone());
    let query = "zsh \u{b7} b";
    state.update_in(cx, |s, window, cx| {
        s.set_query(query.to_string(), window, cx)
    });
    redraw(cx);
    let found = f.shell.read_with(cx, |s, cx| {
        crate::palette::items(query, s, cx)
            .into_iter()
            .map(|i| i.label.to_string())
            .collect::<Vec<_>>()
    });
    assert_eq!(found, [query], "the tab of t3-b");
    cx.simulate_keystrokes("enter");
    redraw(cx);
    follows_b(&f, cx, &events);
}

#[gpui::test]
fn a_pinned_terminal_of_b_focuses_b(cx: &mut TestAppContext) {
    let (f, cx, events) = setup(cx, "focus-pinned");
    click(cx, "tree-row:product-b-pane-t3-b");
    f.shell
        .update_in(cx, |s, window, cx| s.set_pin("t3-b", true, window, cx));
    back_to_a(&f, cx, &events);
    click(cx, "tree-row:pinned-pane-t3-b");
    follows_b(&f, cx, &events);
}

#[gpui::test]
fn files_open_reads_the_folder_of_the_focused_product(cx: &mut TestAppContext) {
    let (mut f, cx, _) = setup(cx, "focus-files");
    cx.dispatch_action(actions::ShowFiles);
    redraw(cx);
    let _ = crate::model::two_cores::methods(&mut f.core_end);
    f.shell.update_in(cx, |s, window, cx| {
        s.select_product(&product("b"), window, cx)
    });
    redraw(cx);
    assert_eq!(
        super::tests::calls(&mut f.core_end, "files.list", 1),
        1,
        "the tree reads the top folder of b"
    );
    let tree = f
        .shell
        .read_with(cx, |s, cx| s.sidebar.read(cx).files.clone());
    let list: agentsi_proto::files_api::FilesListResult = serde_json::from_value(serde_json::json!({
        "path": "", "truncated": false, "entries": [{"name": "src", "kind": "folder", "size": 0, "modified": 0}]
    }))
    .unwrap();
    tree.update(cx, |t, cx| {
        t.loaded(&product("b"), String::new(), Ok(list), cx)
    });
    redraw(cx);
    assert!(
        at(cx, "file-row:src").is_some(),
        "the tree draws the folder of b"
    );
}

#[gpui::test]
fn files_saved_open_reads_the_folder_of_the_restored_product(cx: &mut TestAppContext) {
    let dir = folder("files-restore");
    let (layout_file, look_file) = (dir.join("layout.json"), dir.join("look.toml"));
    let with_path = |f: &Fixture, cx: &mut VisualTestContext| {
        f.core.update(cx, |s, cx| {
            let mut b = s.product("b").cloned().unwrap();
            b.path = Some("/w/b".into());
            let a = s.product("a").cloned().unwrap();
            s.set_products(vec![a, b], cx);
        });
    };
    {
        let (f, cx) = super::tests::fixture(cx, Persist::File(layout_file.clone()), &look_file);
        with_path(&f, cx);
        cx.dispatch_action(actions::ShowFiles);
        f.shell.update_in(cx, |s, window, cx| {
            s.select_product(&product("b"), window, cx)
        });
        redraw(cx);
        f.shell.read_with(cx, |s, cx| s.save_now(&layout_file, cx));
    }
    let (mut f, cx) = super::tests::fixture(cx, Persist::File(layout_file), &look_file);
    with_path(&f, cx);
    let _ = crate::model::two_cores::methods(&mut f.core_end);
    f.shell.update_in(cx, |s, window, cx| s.restore(window, cx));
    redraw(cx);
    assert_eq!(
        super::tests::calls(&mut f.core_end, "files.list", 1),
        1,
        "the tree reads the top folder of b"
    );
}
