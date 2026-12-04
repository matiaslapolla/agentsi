//! The Meetings pane: the running meeting and the minutes of the active product.
//! Spec: `docs/specs/agentsi-meetings-pane.md`.
//!
//! From the top: the live row while a meeting of the product runs, the start row, and the
//! minutes list. A row opens its screen in the dock: the Meeting, Minute or Call screen.

use agentsi_proto::meeting_api::{MeetingStart, MeetingStartParams, MeetingStartResult};
use agentsi_ui::components::{Button, ListRow, status_tag};
use agentsi_ui::style::StyleExt as _;
use agentsi_ui::tokens::{Status, line, size, space, text};
use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::link::CallError;
use crate::minutes_list::MinutesList;
use crate::model::{CoreEvent, CoreState, Cores, ProductRef};
use crate::nav::{Nav, ScreenRequest};
use crate::screens::meeting::{LiveMeeting, meeting_name, take_start_reply};
use crate::screens::parts::notice;

pub struct MeetingsPane {
    cores: Cores,
    /// The active product and its core.
    shown: Option<(ProductRef, Entity<CoreState>)>,
    /// Made when the pane first has a product.
    list: Option<Entity<MinutesList>>,
    input: Entity<InputState>,
    /// The product and the name of the meeting that this pane started and that has no reply
    /// yet.
    starting: Option<(ProductRef, String)>,
    /// A failed `meeting.start`.
    message: Option<String>,
    /// Redraws the pane when the meetings of the shown core change.
    _feed: Option<Subscription>,
    _subscriptions: Vec<Subscription>,
}

impl MeetingsPane {
    pub fn new(cores: Cores, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Ask the roles"));
        let mut subscriptions = vec![
            cx.observe(&cores.local, |this, _, cx| this.follow(cx)),
            cx.subscribe(&input, |this, _, e: &InputEvent, cx| {
                if let InputEvent::PressEnter { .. } = e {
                    this.start(cx);
                }
            }),
        ];
        // A change of the data of a core, also a new minutes or a clear, reads the list again.
        for core in cores.all() {
            subscriptions.push(cx.subscribe(core, |this, core, e: &CoreEvent, cx| {
                if *e != CoreEvent::Products {
                    this.reload_on(&core, cx);
                }
            }));
        }
        let mut pane = MeetingsPane {
            cores,
            shown: None,
            list: None,
            input,
            starting: None,
            message: None,
            _feed: None,
            _subscriptions: subscriptions,
        };
        pane.follow(cx);
        pane
    }

    /// Shows the active product, when it changed.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let active = self.cores.local.read(cx).active.clone();
        let next = active.and_then(|p| Some((self.cores.of(p.host.as_deref())?.clone(), p)));
        if next.as_ref().map(|(_, p)| p) == self.shown.as_ref().map(|(p, _)| p) {
            return;
        }
        self.message = None;
        self._feed = None;
        self.shown = None;
        if let Some((core, product)) = next {
            self._feed = core
                .read(cx)
                .meetings
                .clone()
                .map(|feed| cx.observe(&feed, |_, _, cx| cx.notify()));
            match self.list.clone() {
                Some(list) => list.update(cx, |l, cx| l.show(&product.id, &core, cx)),
                None => {
                    let (id, list_core) = (product.id.clone(), core.clone());
                    self.list = Some(cx.new(|cx| MinutesList::new(id, list_core, cx)));
                }
            }
            self.shown = Some((product, core));
        }
        cx.notify();
    }

    fn reload_on(&mut self, core: &Entity<CoreState>, cx: &mut Context<Self>) {
        let shows = self
            .shown
            .as_ref()
            .is_some_and(|(_, c)| c.entity_id() == core.entity_id());
        if shows && let Some(list) = &self.list {
            list.update(cx, |l, cx| l.reload(cx));
        }
    }

    /// The meeting of the shown product, while it runs.
    fn live(&self, cx: &App) -> Option<LiveMeeting> {
        let (product, core) = self.shown.as_ref()?;
        let feed = core.read(cx).meetings.as_ref()?.read(cx);
        feed.0.live(&product.id).filter(|r| r.running()).cloned()
    }

    /// A meeting of the shown product runs, or waits for the reply of its start.
    fn busy(&self, cx: &App) -> bool {
        let product = self.shown.as_ref().map(|(p, _)| p);
        self.live(cx).is_some()
            || self
                .starting
                .as_ref()
                .is_some_and(|(p, _)| Some(p) == product)
    }

    /// `meeting.start` with the question of the start row, on the shown product.
    fn start(&mut self, cx: &mut Context<Self>) {
        let Some((product, core)) = self.shown.clone() else {
            return;
        };
        let question = self.input.read(cx).value().trim().to_string();
        if question.is_empty() {
            self.message = Some("Write the question first.".into());
            cx.notify();
            return;
        }
        if self.busy(cx) {
            return;
        }
        let name = meeting_name(&product.id);
        let call = core
            .read(cx)
            .link
            .call::<MeetingStart>(&MeetingStartParams {
                product: product.id.clone(),
                question,
                meeting: Some(name.clone()),
                ..MeetingStartParams::default()
            });
        self.starting = Some((product.clone(), name.clone()));
        self.message = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = call.await;
            let _ = this.update(cx, |this, cx| {
                this.start_replied(&product, &core, &name, result, cx)
            });
        })
        .detach();
    }

    fn start_replied(
        &mut self,
        product: &ProductRef,
        core: &Entity<CoreState>,
        name: &str,
        result: Result<MeetingStartResult, CallError>,
        cx: &mut Context<Self>,
    ) {
        if self.starting.as_ref().is_some_and(|(_, n)| n == name) {
            self.starting = None;
        }
        let error = take_start_reply(core, &product.id, name, result, cx);
        if self.shown.as_ref().is_some_and(|(p, _)| p == product) {
            self.message = error;
        }
        cx.notify();
    }

    fn live_row(
        &self,
        run: &LiveMeeting,
        product: &ProductRef,
        core: &Entity<CoreState>,
    ) -> impl IntoElement {
        let title = if run.question.is_empty() {
            "Meeting".to_string()
        } else {
            run.question.clone()
        };
        let (core, id) = (core.clone(), product.id.clone());
        div().pad_x(space(1)).child(
            ListRow::new("meetings-live", title)
                .meta(run.stage.clone())
                .trailing(status_tag("running", Status::Info))
                .on_click(move |_, _, cx| Nav::open(cx, &core, ScreenRequest::meeting(&id))),
        )
    }

    fn start_row(&self, busy: bool, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(space(1))
            .p(space(2))
            .border_b_1()
            .border_color(line::border())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(space(2))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&self.input).small()),
                    )
                    .child(
                        Button::new("meetings-start")
                            .primary()
                            .small()
                            .label("Start")
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, _, cx| this.start(cx))),
                    ),
            )
            .when_some(self.message.clone(), |el, m| {
                el.child(
                    div()
                        .text_size(size::sm())
                        .text_color(text::secondary())
                        .child(m),
                )
            })
    }
}

impl Render for MeetingsPane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div()
            .debug_selector(|| "meetings-pane".into())
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full();
        let (Some((product, core)), Some(list)) = (self.shown.clone(), self.list.clone()) else {
            return root.child(notice("Pick a product to see its meetings.", None));
        };
        let live = self.live(cx);
        let busy = self.busy(cx);
        root.when_some(live, |el, run| {
            el.child(
                div()
                    .flex_none()
                    .py(space(1))
                    .border_b_1()
                    .border_color(line::border())
                    .child(self.live_row(&run, &product, &core)),
            )
        })
        .child(self.start_row(busy, cx))
        .child(list)
    }
}

#[cfg(test)]
mod tests {
    use super::MeetingsPane;
    use crate::link::Link;
    use crate::minutes_list::tests::{fill, rows, sent};
    use crate::model::{CoreEvent, CoreState, Cores, ProductRef};
    use crate::nav::{Nav, ScreenRequest};
    use crate::screens::meeting::{MeetingFeed, Meetings};
    use agentsi_proto::Event as _;
    use agentsi_proto::meeting_api::{MeetingProgress, MeetingProgressParams, MeetingStartResult};
    use agentsi_proto::rpc::{Notification, V2};
    use gpui::{AppContext as _, Entity, TestAppContext, VisualTestContext};
    use serde_json::json;
    use std::os::unix::net::UnixStream;
    use std::sync::Arc;

    struct Ui<'a> {
        pane: Entity<MeetingsPane>,
        core: Entity<CoreState>,
        feed: Entity<MeetingFeed>,
        /// The other end of the link of the local core.
        other: UnixStream,
        cx: &'a mut VisualTestContext,
    }

    fn product(id: &str) -> ProductRef {
        ProductRef {
            host: None,
            id: id.into(),
        }
    }

    /// A pane on one local core with no reader thread: a test hands each reply to the pane.
    fn ui(cx: &mut TestAppContext) -> Ui<'_> {
        cx.update(agentsi_ui::init);
        let (end, other) = UnixStream::pair().unwrap();
        let feed = cx.new(|_| MeetingFeed(Meetings::default()));
        let core = cx.new(|_| CoreState {
            meetings: Some(feed.clone()),
            active: Some(product("alpha")),
            ..CoreState::new(Arc::new(Link::for_tests(end)))
        });
        let cores = Cores::new(core.clone());
        let (pane, cx) = cx.add_window_view(|window, cx| MeetingsPane::new(cores, window, cx));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        Ui {
            pane,
            core,
            feed,
            other,
            cx,
        }
    }

    impl Ui<'_> {
        fn list(&mut self) -> Entity<crate::minutes_list::MinutesList> {
            self.pane.read_with(self.cx, |p, _| p.list.clone().unwrap())
        }

        fn methods(&mut self) -> Vec<String> {
            std::iter::from_fn(|| sent(&mut self.other))
                .map(|r| r["method"].as_str().unwrap().to_string())
                .collect()
        }

        fn progress(&mut self, meeting: &str, stage: &str, phase: &str) {
            let params = MeetingProgressParams {
                meeting: meeting.into(),
                product: "alpha".into(),
                stage: stage.into(),
                phase: phase.into(),
                note: Some("Why now?".into()),
                ..MeetingProgressParams::default()
            };
            let n = Notification {
                jsonrpc: V2,
                method: MeetingProgress::NAME.into(),
                params: serde_json::to_value(&params).unwrap(),
            };
            self.feed.update(self.cx, |f, cx| {
                f.0.apply(&n);
                cx.notify();
            });
            self.cx.update(|window, cx| window.draw(cx).clear(cx));
        }

        fn ask(&mut self, question: &str) {
            let question = question.to_string();
            self.pane.update_in(self.cx, |p, window, cx| {
                p.input
                    .update(cx, |i, cx| i.set_value(question, window, cx));
                p.start(cx);
            });
        }
    }

    #[gpui::test]
    fn the_pane_reads_the_minutes_of_the_active_product_and_follows_a_new_one(
        cx: &mut TestAppContext,
    ) {
        let mut ui = ui(cx);
        let first = sent(&mut ui.other).expect("a minutes.list");
        assert_eq!(first["method"], "minutes.list");
        assert_eq!(first["params"]["product"], "alpha");
        let list = ui.list();
        fill(&list, rows(2), ui.cx);
        assert_eq!(list.read_with(ui.cx, |l, _| l.count()), 2);

        ui.core.update(ui.cx, |c, cx| {
            c.active = Some(product("beta"));
            cx.notify();
        });
        ui.cx.run_until_parked();
        let read = std::iter::from_fn(|| sent(&mut ui.other))
            .find(|r| r["method"] == "minutes.list")
            .expect("a minutes.list of beta");
        assert_eq!(read["params"]["product"], "beta");
        list.read_with(ui.cx, |l, _| {
            assert_eq!(l.product(), "beta");
            assert_eq!(l.count(), 0, "the rows of alpha are gone");
        });
    }

    #[gpui::test]
    fn a_click_on_a_minutes_row_opens_its_minute_screen(cx: &mut TestAppContext) {
        let (nav, mut requests) = Nav::channel();
        cx.update(|cx| cx.set_global(nav));
        let mut ui = ui(cx);
        let list = ui.list();
        fill(&list, rows(2), ui.cx);
        let row = ui.cx.debug_bounds("list-row:minutes-row-1").expect("a row");
        ui.cx.simulate_click(
            row.origin + gpui::point(gpui::Pixels::from(4.), gpui::Pixels::from(4.)),
            gpui::Modifiers::none(),
        );
        assert_eq!(
            requests.try_recv().unwrap(),
            ScreenRequest::minute("alpha", "m1")
        );
        assert!(requests.try_recv().is_err());
    }

    #[gpui::test]
    fn a_running_meeting_shows_its_phase_in_the_live_row_and_a_click_opens_it(
        cx: &mut TestAppContext,
    ) {
        let (nav, mut requests) = Nav::channel();
        cx.update(|cx| cx.set_global(nav));
        let mut ui = ui(cx);
        assert!(ui.cx.debug_bounds("list-row:meetings-live").is_none());
        ui.progress("m1", "start", "start");
        ui.progress("m1", "index", "start");
        let row = ui
            .cx
            .debug_bounds("list-row:meetings-live")
            .expect("a live row");
        let meta = ui.pane.read_with(ui.cx, |p, cx| p.live(cx).unwrap().stage);
        assert_eq!(meta, "Reading the product");
        ui.cx.simulate_click(row.center(), gpui::Modifiers::none());
        assert_eq!(
            requests.try_recv().unwrap(),
            ScreenRequest::meeting("alpha")
        );

        ui.progress("m1", "done", "end");
        assert!(ui.cx.debug_bounds("list-row:meetings-live").is_none());
    }

    #[gpui::test]
    fn the_start_row_starts_a_meeting_with_the_question_and_waits_while_it_runs(
        cx: &mut TestAppContext,
    ) {
        let mut ui = ui(cx);
        ui.methods();
        ui.ask("  Why now?  ");
        let req = sent(&mut ui.other).expect("a meeting.start");
        assert_eq!(req["method"], "meeting.start");
        assert_eq!(req["params"]["product"], "alpha");
        assert_eq!(req["params"]["question"], "Why now?");
        assert!(req["params"].get("roles").is_none());
        let name = req["params"]["meeting"].as_str().unwrap().to_string();
        assert!(name.starts_with("app-alpha-"), "{name}");
        assert!(ui.pane.read_with(ui.cx, |p, cx| p.busy(cx)));

        // A second start waits for the first meeting.
        ui.ask("Again?");
        assert!(ui.methods().is_empty());

        ui.progress(&name, "start", "start");
        let reply = MeetingStartResult {
            meeting: name.clone(),
            minutes: json!({"id": "2026-a"}),
            usage: Vec::new(),
            total_cost_usd: 0.0,
        };
        let (alpha, core) = (product("alpha"), ui.core.clone());
        ui.pane.update(ui.cx, |p, cx| {
            p.start_replied(&alpha, &core, &name, Ok(reply), cx)
        });
        ui.pane.read_with(ui.cx, |p, cx| {
            assert!(p.message.is_none());
            assert!(!p.busy(cx), "the reply ended the meeting");
        });
    }

    #[gpui::test]
    fn an_empty_question_starts_nothing(cx: &mut TestAppContext) {
        let mut ui = ui(cx);
        ui.methods();
        ui.ask("   ");
        assert!(ui.methods().is_empty());
        ui.pane.read_with(ui.cx, |p, _| {
            assert_eq!(p.message.as_deref(), Some("Write the question first."));
        });
    }

    #[gpui::test]
    fn a_clear_of_older_minutes_removes_their_rows_on_the_next_read(cx: &mut TestAppContext) {
        let mut ui = ui(cx);
        ui.methods();
        let list = ui.list();
        // The seeded minutes: m0 to m3. The clear before a date deletes m2 and m3.
        fill(&list, rows(4), ui.cx);
        ui.methods();
        ui.core
            .update(ui.cx, |_, cx| cx.emit(CoreEvent::DataChanged));
        ui.cx.run_until_parked();
        assert_eq!(
            ui.methods().first().map(String::as_str),
            Some("minutes.list")
        );
        fill(&list, rows(2), ui.cx);
        let ids = list.read_with(ui.cx, |l, _| crate::minutes_list::tests::ids(l));
        assert_eq!(ids, ["m0", "m1"]);
    }
}
