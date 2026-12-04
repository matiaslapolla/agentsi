use std::os::unix::net::UnixStream;
use std::sync::Arc;

use agentsi_proto::desk_api::ProductInfo;
use agentsi_proto::rpc::{Notification, V2};
use agentsi_proto::story_api::Story;
use agentsi_proto::ticket_api::Ticket;
use futures::channel::mpsc::UnboundedReceiver;
use gpui::{TestAppContext, VisualTestContext};
use gpui_kit::{AppContext as _, Entity};
use serde_json::{Value, json};

// No glob import: `super` brings `gpui::test` in as `test`, and `#[test]` then loops.
use super::{DeskNotice, ProductRef, TicketsPane};
use crate::link::Link;
use crate::link::tests::FakeCore;
use crate::model::{CoreState, Cores};
use crate::nav::{Nav, ScreenRequest};

struct Ui<'a> {
    pane: Entity<TicketsPane>,
    core: Entity<CoreState>,
    fake: FakeCore,
    opened: UnboundedReceiver<ScreenRequest>,
    cx: &'a mut VisualTestContext,
}

fn product(id: &str) -> ProductRef {
    ProductRef {
        host: None,
        id: id.into(),
    }
}

fn ticket(product: &str, id: &str) -> Ticket {
    serde_json::from_value(json!({
        "product": product, "id": id, "scope": null, "kind": "todo", "state": "open",
        "title": format!("Title {id}"), "body": "", "waiting_on": null, "assignee": null,
        "author": {"by": "session", "id": ""}, "updated_by": {"by": "session", "id": ""},
        "links": [], "objective": null,
        "created_at": "2026-11-01T10:00:00.000Z", "updated_at": "2026-11-09T10:00:00.000Z",
        "closed_at": null
    }))
    .unwrap()
}

fn story(id: &str, status: &str) -> Story {
    serde_json::from_value(json!({
        "id": id, "type": "task", "slug": id, "title": format!("Story {id}"),
        "owner_role": "dev", "status": status, "approval": "approved", "proposed_by": "pm",
        "created_at": "2026-10-01T10:00:00.000Z", "updated_at": "2026-10-01T10:00:00.000Z"
    }))
    .unwrap()
}

fn changed(product: &str, kind: &str) -> Notification {
    Notification {
        jsonrpc: V2,
        method: "data.changed".into(),
        params: json!({"product": product, "kind": kind}),
    }
}

/// A hidden Tickets pane over a fake core with the products `a` and `b`, `a` active.
fn ui(cx: &mut TestAppContext) -> Ui<'_> {
    cx.update(agentsi_ui::init);
    let (nav, opened) = Nav::channel();
    cx.update(|cx| cx.set_global(nav));
    let (end, other) = UnixStream::pair().unwrap();
    let core = cx.new(|_| CoreState::new(Arc::new(Link::for_tests(end))));
    core.update(cx, |s, cx| {
        let info = |id: &str| ProductInfo {
            id: id.into(),
            name: id.to_uppercase(),
            path: None,
            archived: false,
        };
        s.set_products(vec![info("a"), info("b")], cx);
        s.active = Some(product("a"));
    });
    let (pane, cx) = {
        let cores = Cores::new(core.clone());
        cx.add_window_view(|_, cx| TicketsPane::new(cores, cx))
    };
    Ui {
        pane,
        core,
        fake: FakeCore(other),
        opened,
        cx,
    }
}

impl Ui<'_> {
    fn draw(&mut self) {
        self.cx.run_until_parked();
        self.cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    fn no_request(&mut self) -> bool {
        self.fake.0.set_nonblocking(true).unwrap();
        let none = agentsi_proto::frame::read_frame(&mut self.fake.0).is_err();
        self.fake.0.set_nonblocking(false).unwrap();
        none
    }

    /// The method and the product of each request that the pane sent.
    fn requests(&mut self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        self.fake.0.set_nonblocking(true).unwrap();
        while let Ok(Some(f)) = agentsi_proto::frame::read_frame(&mut self.fake.0) {
            let r: Value = serde_json::from_slice(&f.payload).unwrap();
            out.push((
                r["method"].as_str().unwrap_or_default().to_string(),
                r["params"]["product"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
            ));
        }
        self.fake.0.set_nonblocking(false).unwrap();
        out
    }

    fn show(&mut self) {
        self.pane.update(self.cx, |p, cx| p.set_shown(true, cx));
        self.draw();
    }

    fn activate(&mut self, id: &str) {
        let id = id.to_string();
        self.core.update(self.cx, |s, cx| {
            s.active = Some(product(&id));
            cx.notify();
        });
        self.draw();
    }

    fn load(&mut self, id: &str, tickets: Vec<Ticket>, stories: Vec<Story>) {
        let p = product(id);
        self.pane.update(self.cx, |pane, cx| {
            pane.loaded_tickets(&p, Ok(tickets), cx);
            pane.loaded_stories(&p, Ok(stories), cx);
        });
        self.draw();
    }

    fn ticket_ids(&mut self) -> Vec<String> {
        self.pane.read_with(self.cx, |p, _| {
            p.tickets().iter().map(|t| t.id.clone()).collect()
        })
    }

    fn press(&mut self, keys: &str) {
        self.pane
            .update_in(self.cx, |p, window, cx| window.focus(&p.focus, cx));
        self.draw();
        self.cx.simulate_keystrokes(keys);
        self.draw();
    }
}

const READS_A: [(&str, &str); 2] = [("ticket.list", "a"), ("story.list", "a")];

fn owned(reads: &[(&str, &str)]) -> Vec<(String, String)> {
    reads
        .iter()
        .map(|(m, p)| (m.to_string(), p.to_string()))
        .collect()
}

#[gpui::test]
fn the_hidden_pane_reads_nothing_and_reads_when_it_shows(cx: &mut TestAppContext) {
    let mut ui = ui(cx);
    ui.draw();
    ui.activate("b");
    ui.activate("a");
    let core = ui.core.clone();
    core.update(ui.cx, |_, cx| cx.emit(DeskNotice(changed("a", "tickets"))));
    assert!(ui.no_request(), "a hidden pane sends no ticket.list");
    ui.show();
    assert_eq!(ui.requests(), owned(&READS_A));
}

#[gpui::test]
fn a_product_change_shows_the_tickets_of_the_new_product(cx: &mut TestAppContext) {
    let mut ui = ui(cx);
    ui.show();
    assert_eq!(ui.requests(), owned(&READS_A));
    ui.load("a", vec![ticket("a", "C001")], vec![]);
    assert_eq!(ui.ticket_ids(), ["C001"]);
    ui.activate("b");
    assert_eq!(
        ui.requests(),
        owned(&[("ticket.list", "b"), ("story.list", "b")])
    );
    assert!(ui.ticket_ids().is_empty(), "the rows of a go with a");
    // A late answer for a is dropped.
    ui.load("a", vec![ticket("a", "C002")], vec![]);
    assert!(ui.ticket_ids().is_empty());
    ui.load("b", vec![ticket("b", "B001")], vec![]);
    assert_eq!(ui.ticket_ids(), ["B001"]);
    assert!(
        ui.cx
            .debug_bounds("list-row:tickets-pane-ticket-0")
            .is_some()
    );
}

#[gpui::test]
fn data_changed_of_the_product_reads_again_and_shows_the_new_ticket(cx: &mut TestAppContext) {
    let mut ui = ui(cx);
    ui.show();
    ui.requests();
    ui.load("a", vec![], vec![]);
    let core = ui.core.clone();
    core.update(ui.cx, |_, cx| cx.emit(DeskNotice(changed("a", "tickets"))));
    assert_eq!(ui.requests(), owned(&[("ticket.list", "a")]));
    core.update(ui.cx, |_, cx| cx.emit(DeskNotice(changed("a", "stories"))));
    assert_eq!(ui.requests(), owned(&[("story.list", "a")]));
    // Another product and another kind read nothing.
    core.update(ui.cx, |_, cx| cx.emit(DeskNotice(changed("b", "tickets"))));
    core.update(ui.cx, |_, cx| cx.emit(DeskNotice(changed("a", "minutes"))));
    assert!(ui.no_request());
    ui.load("a", vec![ticket("a", "C009")], vec![]);
    assert!(
        ui.cx
            .debug_bounds("list-row:tickets-pane-ticket-0")
            .is_some()
    );
}

#[gpui::test]
fn enter_opens_the_ticket_screen_of_a_ticket_row_and_the_story_screen_of_a_story_row(
    cx: &mut TestAppContext,
) {
    let mut ui = ui(cx);
    ui.show();
    ui.requests();
    ui.load(
        "a",
        vec![ticket("a", "C001")],
        vec![story("S1", "implemented"), story("S2", "not_implemented")],
    );
    ui.press("enter");
    assert_eq!(
        ui.opened.try_recv().unwrap(),
        ScreenRequest::ticket("a", "C001")
    );
    ui.press("down enter");
    assert_eq!(
        ui.opened.try_recv().unwrap(),
        ScreenRequest::story("a", "S2"),
        "the implemented story is not in Planning"
    );
    assert_eq!(
        ui.pane.read_with(ui.cx, |p, _| p.cursor),
        1,
        "the cursor stays"
    );
}
