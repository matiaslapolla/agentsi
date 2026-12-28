//! The minutes of a product as a virtual list, read only: the body of the Meetings page. The list takes focus as one element. The arrow keys move a cursor, `Enter`
//! opens the minutes of the cursor, and a row has no focus handle of its own.
//!
//! A row whose minutes have a call shows a play mark, and a click on it opens the Call screen.
//! The list has no field for the call, so it asks `call.get` for the rows in view, once for
//! each row and each read of the list.

use std::collections::{HashMap, HashSet};

use agentsi_proto::call_api::{CallGet, CallGetParams};
use agentsi_proto::desk_api::{self, MinutesListParams, MinutesRow};
use agentsi_ui::bench::Bench;
use agentsi_ui::kit::{Button, Gap, Icon, Row, Tone, layout};
use gpui_kit::*;

use crate::bench::BenchHandle;
use crate::model::CoreState;
use crate::nav::{Nav, ScreenRequest};
use crate::screens::detail::{self, Fetch};
use crate::screens::parts::{CallInfo, Live, first_screen_ready, minutes_meta};

/// The rows that a Page Up or a Page Down moves the cursor.
const PAGE: usize = 10;

pub struct MinutesList {
    product: String,
    core: Entity<CoreState>,
    data: Fetch<Vec<MinutesRow>>,
    scroll: UniformListScrollHandle,
    cursor: usize,
    focus: FocusHandle,
    bench: Option<Bench>,
    /// What `call.get` said for each minutes id. A row without an entry has no play mark.
    calls: HashMap<String, CallInfo>,
    /// The ids that `call.get` was asked for since the last read of the list.
    asked: HashSet<String>,
}

/// Where a key moves the cursor in a list of `len` rows, or `None` when the key is not a move.
pub fn cursor_after(key: &str, cursor: usize, len: usize) -> Option<usize> {
    let last = len.checked_sub(1)?;
    Some(match key {
        "down" => (cursor + 1).min(last),
        "up" => cursor.saturating_sub(1),
        "pagedown" => (cursor + PAGE).min(last),
        "pageup" => cursor.saturating_sub(PAGE),
        "home" => 0,
        "end" => last,
        _ => return None,
    })
}

impl MinutesList {
    pub fn new(product: String, core: Entity<CoreState>, cx: &mut Context<Self>) -> Self {
        let mut list = MinutesList {
            product,
            core,
            data: Fetch::default(),
            scroll: UniformListScrollHandle::new(),
            cursor: 0,
            focus: cx.focus_handle().tab_stop(true),
            bench: cx.try_global::<BenchHandle>().map(|b| b.0.clone()),
            calls: HashMap::new(),
            asked: HashSet::new(),
        };
        let me = cx.weak_entity();
        Live::add_list(cx, me);
        list.reload(cx);
        list
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    /// The count of the rows read.
    pub fn count(&self) -> usize {
        self.rows().len()
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        // A call may have been made or removed: the rows in view ask again.
        self.asked.clear();
        let call = self
            .core
            .read(cx)
            .link
            .call::<desk_api::MinutesList>(&MinutesListParams {
                product: self.product.clone(),
            });
        let (product, core) = (self.product.clone(), self.core.entity_id());
        cx.spawn(async move |this, cx| {
            let result = call.await.map(|r| r.minutes).map_err(|e| e.to_string());
            let _ = this.update(cx, |this, cx| {
                // The list moved to another product while the read ran.
                if this.product != product || this.core.entity_id() != core {
                    return;
                }
                this.data.settle(result);
                this.cursor = this.cursor.min(this.rows().len().saturating_sub(1));
                first_screen_ready();
                cx.notify();
            });
        })
        .detach();
    }

    fn rows(&self) -> &[MinutesRow] {
        self.data.value().map_or(&[], |rows| rows)
    }

    /// Asks `call.get` for the minutes in `range` that it was not asked for yet.
    fn ask_calls(&mut self, range: std::ops::Range<usize>, cx: &mut Context<Self>) {
        let in_view: Vec<String> = self
            .rows()
            .get(range)
            .unwrap_or_default()
            .iter()
            .map(|m| m.id.clone())
            .collect();
        let ids: Vec<String> = in_view
            .into_iter()
            .filter(|id| self.asked.insert(id.clone()))
            .collect();
        if ids.is_empty() {
            return;
        }
        let link = self.core.read(cx).link.clone();
        // Each call goes out now, and the replies come in any order.
        let calls: Vec<_> = ids
            .into_iter()
            .map(|id| {
                let reply = link.call::<CallGet>(&CallGetParams {
                    product: self.product.clone(),
                    minutes_id: id.clone(),
                });
                (id, reply)
            })
            .collect();
        cx.spawn(async move |this, cx| {
            for (id, reply) in calls {
                let result = reply
                    .await
                    .map(|c| CallInfo::from(&c))
                    .map_err(|e| e.to_string());
                let _ = this.update(cx, |this, cx| this.call_loaded(id, result, cx));
            }
        })
        .detach();
    }

    /// Keeps what `call.get` said for one minutes. A minutes with no call, or with an error, has no mark.
    fn call_loaded(
        &mut self,
        id: String,
        result: Result<CallInfo, String>,
        cx: &mut Context<Self>,
    ) {
        let info = result.unwrap_or_default();
        if self.calls.get(&id) != Some(&info) {
            self.calls.insert(id, info);
            cx.notify();
        }
    }

    fn has_call(&self, id: &str) -> bool {
        self.calls.get(id).is_some_and(|c| c.audio)
    }

    fn open(&self, row: usize, cx: &App) {
        if let Some(m) = self.rows().get(row) {
            Nav::open(cx, ScreenRequest::minute(&self.product, &m.id));
        }
    }

    fn key_down(&mut self, e: &KeyDownEvent, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        if k.modifiers.modified() {
            return;
        }
        if k.key == "enter" {
            self.open(self.cursor, cx);
            cx.stop_propagation();
        } else if let Some(to) = cursor_after(&k.key, self.cursor, self.rows().len()) {
            self.cursor = to;
            self.scroll.scroll_to_item(to, ScrollStrategy::Nearest);
            cx.stop_propagation();
            cx.notify();
        }
    }

    fn list(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if let Some(b) = &self.bench {
            let max = self.scroll.0.borrow().base_handle.max_offset().y;
            if let Some(off) = b.scroll_offset(max) {
                self.scroll
                    .0
                    .borrow()
                    .base_handle
                    .set_offset(point(Default::default(), -off));
                window.request_animation_frame();
            }
        }
        let shows = self.focus.is_focused(window) && window.last_input_was_keyboard();
        uniform_list(
            "minutes-list",
            self.rows().len(),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                this.ask_calls(range.clone(), cx);
                range
                    .filter_map(|i| {
                        let m = this.rows().get(i)?;
                        let id = m.id.clone();
                        let product = this.product.clone();
                        let play = this.has_call(&m.id).then(|| {
                            let (product, id) = (product.clone(), id.clone());
                            div()
                                .debug_selector(move || format!("button:minutes-play-{i}"))
                                .flex_none()
                                .child(
                                    Button::icon(("minutes-play", i), Icon::Play, "Listen")
                                        .on_press(move |_, cx| {
                                            Nav::open(cx, ScreenRequest::call(&product, &id));
                                        }),
                                )
                        });
                        let mut row = Row::new(("minutes-row", i), m.question.clone())
                            .detail(minutes_meta(m))
                            .selected(this.cursor == i)
                            .cursor(shows && this.cursor == i);
                        match m.status.as_deref() {
                            Some("valid") => row = row.badge("valid", Tone::Ok),
                            Some("invalid") => row = row.badge("invalid", Tone::Danger),
                            Some(other) => row = row.badge(other.to_string(), Tone::Quiet),
                            None => {}
                        }
                        let me = cx.weak_entity();
                        let row = row.on_open(move |window, cx| {
                            let _ = me.update(cx, |this, cx| {
                                this.cursor = i;
                                window.focus(&this.focus, cx);
                                this.open(i, cx);
                                cx.notify();
                            });
                        });
                        Some(
                            layout::line(Gap::Tight)
                                .flex_nowrap()
                                .w_full()
                                .child(
                                    div()
                                        .debug_selector(move || format!("list-row:minutes-row-{i}"))
                                        .flex_1()
                                        .min_w_0()
                                        .child(row),
                                )
                                .children(play),
                        )
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.scroll)
        .size_full()
        .into_any_element()
    }
}

impl Render for MinutesList {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let retry = {
            let me = cx.weak_entity();
            move |_: &mut Window, cx: &mut App| {
                let _ = me.update(cx, |this, cx| this.reload(cx));
            }
        };
        let stale = detail::stale(&self.data, &self.core, cx, retry.clone());
        let body = match self.data.value() {
            None => detail::not_loaded(&self.data, "the minutes", retry).into_any_element(),
            Some(rows) if rows.is_empty() => {
                let product = self.product.clone();
                detail::empty(
                    "No minutes for this project yet.",
                    agentsi_ui::kit::Button::primary("minutes-start-meeting", "Start a meeting")
                        .on_press(move |_, cx| Nav::open(cx, ScreenRequest::meeting(&product))),
                )
                .into_any_element()
            }
            Some(_) => self.list(window, cx),
        };
        layout::rest()
            .id("minutes-body")
            .track_focus(&self.focus)
            .key_context("MinutesList")
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| this.key_down(e, cx)))
            .children(stale.map(|s| layout::panel(Gap::Small).flex_none().child(s)))
            .child(layout::rest().child(body))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::{CallInfo, MinutesList, MinutesRow, cursor_after};
    use crate::link::Link;
    use crate::model::CoreState;
    use crate::nav::{Nav, ScreenRequest};
    use gpui::{Entity, TestAppContext, VisualTestContext};
    use gpui_kit::AppContext as _;
    use std::sync::Arc;

    #[test]
    fn the_cursor_moves_and_stops_at_the_ends() {
        assert_eq!(cursor_after("down", 0, 3), Some(1));
        assert_eq!(cursor_after("down", 2, 3), Some(2));
        assert_eq!(cursor_after("up", 0, 3), Some(0));
        assert_eq!(cursor_after("up", 2, 3), Some(1));
        assert_eq!(cursor_after("pagedown", 5, 100), Some(15));
        assert_eq!(cursor_after("pagedown", 95, 100), Some(99));
        assert_eq!(cursor_after("pageup", 5, 100), Some(0));
        assert_eq!(cursor_after("home", 40, 100), Some(0));
        assert_eq!(cursor_after("end", 40, 100), Some(99));
    }

    #[test]
    fn a_key_that_is_not_a_move_and_an_empty_list_give_no_cursor() {
        assert_eq!(cursor_after("a", 0, 3), None);
        assert_eq!(cursor_after("enter", 0, 3), None);
        assert_eq!(cursor_after("down", 0, 0), None);
    }

    /// `n` rows `m0`, `m1`… whose question is `Question 0?`, `Question 1?`…
    pub(crate) fn rows(n: usize) -> Vec<MinutesRow> {
        (0..n)
            .map(|i| {
                serde_json::from_str(&format!(
                    r#"{{"id": "m{i}", "question": "Question {i}?", "status": "valid",
                        "created_at": "2026-11-02T10:00:00.000Z", "scope": null,
                        "decisions": {{"pending": 1, "approved": 1, "rejected": 0}},
                        "heard": false}}"#
                ))
                .unwrap()
            })
            .collect()
    }

    /// Puts `rows` in `list` as the reply of a read, and draws.
    pub(crate) fn fill(
        list: &Entity<MinutesList>,
        rows: Vec<MinutesRow>,
        cx: &mut VisualTestContext,
    ) {
        list.update(cx, |l, cx| {
            l.data.settle(Ok(rows));
            cx.notify();
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    /// The ids of the rows read.
    pub(crate) fn ids(list: &MinutesList) -> Vec<String> {
        list.rows().iter().map(|m| m.id.clone()).collect()
    }

    #[::core::prelude::v1::test]
    #[ignore = "writes images"]
    fn shots_of_minutes_list() {
        use crate::screens::minutes::MinutesScreen;
        use crate::shots::{core, take};
        use gpui_kit::AppContext as _;
        let show = |state: &str, setup: fn(&mut MinutesList)| {
            take(state, move |_, cx| {
                let (core, other) = core(cx);
                let screen = cx.new(|cx| MinutesScreen::new("demo".into(), core, cx));
                let list = screen.read(cx).list();
                list.update(cx, |l, _| setup(l));
                (screen.into(), other)
            });
        };
        show("list-loading", |_| {});
        show("list-error", |l| {
            l.data.settle(Err("The core did not answer.".into()));
        });
        show("list-empty", |l| l.data.settle(Ok(Vec::new())));
        show("list-stale", |l| {
            l.data.settle(Ok(rows(3)));
            l.data.settle(Err("The core did not answer.".into()));
        });
        show("list-long", |l| {
            let mut many = rows(500);
            many[0].question = "Why do reminders get lost when the date field stays empty and \
                                nobody looks at the last page of the list?"
                .into();
            many[1].status = Some("invalid".into());
            l.data.settle(Ok(many));
            let call = CallInfo {
                no_script: false,
                audio: true,
                render: None,
            };
            l.calls.insert("m0".into(), call);
        });
    }

    #[gpui::test]
    fn the_list_takes_focus_as_one_element_and_the_arrow_keys_move_its_cursor(
        cx: &mut TestAppContext,
    ) {
        cx.update(agentsi_ui::init);
        let (nav, mut requests) = Nav::channel();
        cx.update(|cx| cx.set_global(nav));
        // The link is never used here: a socket pair with no core behind it.
        let (end, _other) = std::os::unix::net::UnixStream::pair().unwrap();
        let core = cx.new(|_| CoreState::new(Arc::new(Link::for_tests(end))));
        let (list, cx) = cx.add_window_view(|_, cx| MinutesList::new("demo".into(), core, cx));
        fill(&list, rows(50), cx);
        // One Tab reaches the list. Its 50 rows add no tab stop.
        cx.update(|window, cx| window.focus_next(cx));
        assert!(cx.update(|window, cx| list.read(cx).focus_handle().is_focused(window)));
        cx.simulate_keystrokes("down down down");
        assert_eq!(list.read_with(cx, |s, _| s.cursor), 3);
        cx.simulate_keystrokes("pagedown");
        assert_eq!(list.read_with(cx, |s, _| s.cursor), 13);
        cx.simulate_keystrokes("end up");
        assert_eq!(list.read_with(cx, |s, _| s.cursor), 48);
        cx.simulate_keystrokes("home enter");
        assert_eq!(
            requests.try_recv().unwrap(),
            ScreenRequest::minute("demo", "m0")
        );
    }

    #[gpui::test]
    fn the_cursor_of_an_empty_list_does_not_move_and_enter_opens_nothing(cx: &mut TestAppContext) {
        cx.update(agentsi_ui::init);
        let (nav, mut requests) = Nav::channel();
        cx.update(|cx| cx.set_global(nav));
        let (end, _other) = std::os::unix::net::UnixStream::pair().unwrap();
        let core = cx.new(|_| CoreState::new(Arc::new(Link::for_tests(end))));
        let (list, cx) = cx.add_window_view(|_, cx| MinutesList::new("demo".into(), core, cx));
        fill(&list, Vec::new(), cx);
        cx.update(|window, cx| window.focus_next(cx));
        cx.simulate_keystrokes("down end enter");
        assert_eq!(list.read_with(cx, |s, _| s.cursor), 0);
        assert!(requests.try_recv().is_err());
    }

    pub(crate) fn sent(other: &mut std::os::unix::net::UnixStream) -> Option<serde_json::Value> {
        other.set_nonblocking(true).unwrap();
        let frame = agentsi_proto::frame::read_frame(other).ok().flatten()?;
        serde_json::from_slice(&frame.payload).ok()
    }

    #[gpui::test]
    fn a_play_mark_on_a_row_with_a_call_opens_the_call_screen_and_not_the_minutes(
        cx: &mut TestAppContext,
    ) {
        cx.update(agentsi_ui::init);
        let (nav, mut requests) = Nav::channel();
        cx.update(|cx| cx.set_global(nav));
        let (end, mut other) = std::os::unix::net::UnixStream::pair().unwrap();
        let core = cx.new(|_| CoreState::new(Arc::new(Link::for_tests(end))));
        let (list, cx) = cx.add_window_view(|_, cx| MinutesList::new("demo".into(), core, cx));
        assert_eq!(sent(&mut other).unwrap()["method"], "minutes.list");
        fill(&list, rows(3), cx);
        // The rows in view ask for their call, once each.
        for id in ["m0", "m1", "m2"] {
            let request = sent(&mut other).expect("a call.get");
            assert_eq!(request["method"], "call.get");
            assert_eq!(
                request["params"],
                serde_json::json!({"product": "demo", "minutes_id": id})
            );
        }
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(sent(&mut other).is_none());

        // Only m1 has a call.
        let audio = CallInfo {
            audio: true,
            render: None,
            no_script: false,
        };
        list.update(cx, |s, cx| {
            s.call_loaded("m0".into(), Ok(CallInfo::default()), cx);
            s.call_loaded("m1".into(), Ok(audio), cx);
            s.call_loaded("m2".into(), Err("not found".into()), cx);
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("button:minutes-play-0").is_none());
        assert!(cx.debug_bounds("button:minutes-play-2").is_none());
        let mark = cx
            .debug_bounds("button:minutes-play-1")
            .expect("a play mark");
        cx.simulate_click(mark.center(), gpui::Modifiers::none());
        assert_eq!(
            requests.try_recv().unwrap(),
            ScreenRequest::call("demo", "m1")
        );
        assert!(
            requests.try_recv().is_err(),
            "the row did not open the minutes"
        );

        // A click on the row itself still opens the minutes.
        let row = cx.debug_bounds("list-row:minutes-row-1").expect("a row");
        cx.simulate_click(
            row.origin + gpui::point(gpui::Pixels::from(4.), gpui::Pixels::from(4.)),
            gpui::Modifiers::none(),
        );
        assert_eq!(
            requests.try_recv().unwrap(),
            ScreenRequest::minute("demo", "m1")
        );
    }

    #[gpui::test]
    fn a_read_of_the_list_asks_for_the_calls_in_view_again(cx: &mut TestAppContext) {
        cx.update(agentsi_ui::init);
        let (end, mut other) = std::os::unix::net::UnixStream::pair().unwrap();
        let core = cx.new(|_| CoreState::new(Arc::new(Link::for_tests(end))));
        let (list, cx) = cx.add_window_view(|_, cx| MinutesList::new("demo".into(), core, cx));
        fill(&list, rows(1), cx);
        let methods = |other: &mut std::os::unix::net::UnixStream| {
            std::iter::from_fn(|| sent(other))
                .map(|r| r["method"].as_str().unwrap().to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(methods(&mut other), ["minutes.list", "call.get"]);
        list.update(cx, |s, cx| s.reload(cx));
        fill(&list, rows(1), cx);
        assert_eq!(methods(&mut other), ["minutes.list", "call.get"]);
    }
}
