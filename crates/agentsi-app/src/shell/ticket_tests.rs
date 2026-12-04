//! The pages over the real shell with a fake core: the palette and the keys open the Tickets,
//! Meetings and Agents pages, a page that is open for the same product gets the focus, and a
//! `data.changed` of kind `tickets` makes the Tickets page read again.

use agentsi_proto::rpc::Notification;
use gpui::{TestAppContext, VisualTestContext};
use serde_json::{Value, json};

use super::Persist;
use super::tests::{Fixture, active_tab, at, fixture, folder, redraw, with_tabs};
use crate::actions;
use crate::model::{ProductRef, take_event, two_cores::received};
use crate::screens::{ScreenKind, ScreenSpec};
use crate::tabs::SpaceId;

fn sent(f: &mut Fixture) -> Vec<Value> {
    received(&mut f.core_end)
}

fn methods(sent: &[Value]) -> Vec<String> {
    sent.iter()
        .map(|r| r["method"].as_str().unwrap_or_default().to_string())
        .collect()
}

fn changed(cx: &mut VisualTestContext, f: &Fixture, kind: &str) {
    let n: Notification = serde_json::from_value(json!({
        "jsonrpc": "2.0", "method": "data.changed",
        "params": {"product": "a", "kind": kind}
    }))
    .unwrap();
    let core = f.core.clone();
    take_event(&core, &n, &mut cx.to_async());
    redraw(cx);
}

#[gpui::test]
fn the_palette_opens_the_tickets_of_the_active_product_and_reads_them(cx: &mut TestAppContext) {
    let dir = folder("ticket-palette");
    let (mut f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    let _ = sent(&mut f);
    let entry = actions::ENTRIES
        .iter()
        .find(|e| e.label == "Open the tickets of the active product")
        .expect("the palette entry");
    cx.update(|window, cx| window.dispatch_action((entry.action)(), cx));
    redraw(cx);
    assert_eq!(active_tab(&f, cx), "screen:tickets");
    let s = sent(&mut f);
    let list = s
        .iter()
        .find(|r| r["method"] == "ticket.list")
        .expect("the screen reads the tickets");
    assert_eq!(list["params"]["product"], "a");
}

/// The open screens of `kind` of each product, as `<product>` in the order they opened.
fn pages(f: &Fixture, kind: ScreenKind, cx: &mut VisualTestContext) -> Vec<String> {
    let screens = f.shell.read_with(cx, |s, cx| s.open_screens(cx));
    screens
        .iter()
        .filter_map(|p| p.read_with(cx, |p, _| (p.kind == kind).then(|| p.product.clone())))
        .collect()
}

#[gpui::test]
fn the_key_opens_the_tickets_page_of_the_active_product_and_a_second_press_focuses_it(
    cx: &mut TestAppContext,
) {
    let dir = folder("ticket-page-key");
    let (mut f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    with_tabs(&f, cx);
    let _ = sent(&mut f);
    cx.simulate_keystrokes("ctrl-shift-i");
    redraw(cx);
    assert_eq!(active_tab(&f, cx), "screen:tickets");
    let s = sent(&mut f);
    let list = s
        .iter()
        .find(|r| r["method"] == "ticket.list")
        .expect("the page reads the tickets");
    assert_eq!(list["params"]["product"], "a");
    // Away to a terminal, then the key again: the same tab gets the focus.
    let panel = super::tests::panel_of(&f, "t1-a", cx);
    f.shell
        .update_in(cx, |s, window, cx| s.select_tab(panel, window, cx));
    redraw(cx);
    assert_eq!(active_tab(&f, cx), "terminal:t1-a");
    cx.simulate_keystrokes("ctrl-shift-i");
    redraw(cx);
    assert_eq!(active_tab(&f, cx), "screen:tickets");
    assert_eq!(pages(&f, ScreenKind::Tickets, cx), ["a"]);
}

#[gpui::test]
fn opening_the_tickets_of_a_product_twice_leaves_one_tab_and_another_product_adds_one(
    cx: &mut TestAppContext,
) {
    let dir = folder("ticket-page-once");
    let (f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    for _ in 0..2 {
        f.shell.update_in(cx, |s, window, cx| {
            s.show_screen(ScreenSpec::tickets("a"), window, cx)
        });
        redraw(cx);
    }
    assert_eq!(pages(&f, ScreenKind::Tickets, cx), ["a"]);
    assert_eq!(active_tab(&f, cx), "screen:tickets");
    f.shell.update_in(cx, |s, window, cx| {
        s.show_screen(ScreenSpec::tickets("b"), window, cx)
    });
    redraw(cx);
    assert_eq!(pages(&f, ScreenKind::Tickets, cx), ["a", "b"]);
    assert_eq!(
        f.shell.read_with(cx, |s, _| s.shown_space().clone()),
        SpaceId::Product(ProductRef {
            host: None,
            id: "b".into()
        })
    );
}

#[gpui::test]
fn the_meetings_key_and_the_agents_entry_open_their_pages_once(cx: &mut TestAppContext) {
    let dir = folder("meetings-agents-pages");
    let (f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    for _ in 0..2 {
        cx.simulate_keystrokes("ctrl-shift-g");
        redraw(cx);
    }
    assert_eq!(active_tab(&f, cx), "screen:minutes");
    assert_eq!(pages(&f, ScreenKind::Minutes, cx), ["a"]);
    assert!(at(cx, "meetings-page").is_some());
    let entry = actions::ENTRIES
        .iter()
        .find(|e| e.label == "Open the agents of the active product")
        .expect("the palette entry");
    for _ in 0..2 {
        cx.update(|window, cx| window.dispatch_action((entry.action)(), cx));
        redraw(cx);
    }
    assert_eq!(active_tab(&f, cx), "screen:agents");
    assert_eq!(pages(&f, ScreenKind::Agents, cx), ["a"]);
    assert!(at(cx, "agents-page").is_some());
}

#[gpui::test]
fn new_ticket_asks_the_title_in_a_prompt(cx: &mut TestAppContext) {
    let dir = folder("ticket-new");
    let (f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    cx.dispatch_action(actions::NewTicket);
    redraw(cx);
    assert!(f.shell.read_with(cx, |s, _| s.asking.is_some()));
    cx.simulate_keystrokes("escape");
    redraw(cx);
    assert!(f.shell.read_with(cx, |s, _| s.asking.is_none()));
}

#[gpui::test]
fn a_ticket_change_makes_the_open_screen_read_again(cx: &mut TestAppContext) {
    let dir = folder("ticket-reload");
    let (mut f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    cx.dispatch_action(actions::OpenTickets);
    redraw(cx);
    let _ = sent(&mut f);
    changed(cx, &f, "tickets");
    assert!(methods(&sent(&mut f)).contains(&"ticket.list".to_string()));
}
