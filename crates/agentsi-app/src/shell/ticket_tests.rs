//! The tracker over the real shell with a fake core: the palette opens the Tickets screen, the
//! key toggles the Tickets pane, and a `data.changed` of kind `tickets` makes the screen read
//! again.

use agentsi_proto::rpc::Notification;
use gpui::{TestAppContext, VisualTestContext};
use serde_json::{Value, json};

use super::Persist;
use super::tests::{Fixture, active_tab, fixture, folder, redraw};
use crate::actions;
use crate::model::{take_event, two_cores::received};
use crate::panes::PaneKind;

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

#[gpui::test]
fn the_key_toggles_the_tickets_pane_which_reads_the_active_product(cx: &mut TestAppContext) {
    let dir = folder("ticket-pane-key");
    let (mut f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    let _ = sent(&mut f);
    let shown = |f: &Fixture, cx: &mut VisualTestContext| {
        f.shell
            .read_with(cx, |s, _| s.panes.is_shown(PaneKind::Tickets))
    };
    cx.simulate_keystrokes("ctrl-shift-i");
    redraw(cx);
    assert!(shown(&f, cx));
    assert_ne!(
        active_tab(&f, cx),
        "screen:tickets",
        "the key opens no screen"
    );
    let s = sent(&mut f);
    let list = s
        .iter()
        .find(|r| r["method"] == "ticket.list")
        .expect("the pane reads the tickets");
    assert_eq!(list["params"]["product"], "a");
    cx.simulate_keystrokes("ctrl-shift-i");
    redraw(cx);
    assert!(!shown(&f, cx));
    changed(cx, &f, "tickets");
    assert!(
        !methods(&sent(&mut f)).contains(&"ticket.list".to_string()),
        "the hidden pane reads nothing"
    );
}

#[gpui::test]
fn new_ticket_puts_the_focus_in_the_add_field_of_the_open_pane(cx: &mut TestAppContext) {
    let dir = folder("ticket-pane-new");
    let (f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    cx.dispatch_action(actions::NewTicket);
    redraw(cx);
    assert!(
        f.shell.read_with(cx, |s, _| s.asking.is_some()),
        "a hidden pane leaves the prompt"
    );
    cx.simulate_keystrokes("escape");
    redraw(cx);
    assert!(f.shell.read_with(cx, |s, _| s.asking.is_none()));
    cx.dispatch_action(actions::ToggleTickets);
    redraw(cx);
    cx.dispatch_action(actions::NewTicket);
    redraw(cx);
    assert!(f.shell.read_with(cx, |s, _| s.asking.is_none()));
    let pane = f.shell.read_with(cx, |s, _| s.tickets_pane.clone());
    assert!(cx.update(|window, cx| pane.read(cx).has_focus(window, cx)));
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
