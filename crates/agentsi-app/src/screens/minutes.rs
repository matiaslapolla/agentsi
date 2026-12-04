//! The Meetings page (the screen of kind `Minutes`): a toolbar with the count of the minutes, the
//! live row while a meeting of the product runs, the start row of a new meeting, and the minutes
//! list of `minutes_list.rs`. A row opens its Meeting, Minute or Call screen in the dock.

use agentsi_proto::meeting_api::{MeetingStart, MeetingStartParams, MeetingStartResult};
use agentsi_ui::components::{Button, ListRow, status_tag};
use agentsi_ui::style::StyleExt as _;
use agentsi_ui::tokens::{Status, control, line, size, space, surface, text, weight};
use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::link::CallError;
use crate::minutes_list::MinutesList;
pub use crate::minutes_list::cursor_after;
use crate::model::CoreState;
use crate::nav::{Nav, ScreenRequest};
use crate::screens::meeting::{LiveMeeting, meeting_name, take_start_reply};

pub struct MinutesScreen {
    product: String,
    core: Entity<CoreState>,
    list: Entity<MinutesList>,
    /// Made at the first draw: an input needs the window.
    input: Option<Entity<InputState>>,
    /// The name of the meeting that this page started and that has no reply yet.
    starting: Option<String>,
    /// A failed `meeting.start`.
    message: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl MinutesScreen {
    pub fn new(product: String, core: Entity<CoreState>, cx: &mut Context<Self>) -> Self {
        let list = {
            let (product, core) = (product.clone(), core.clone());
            cx.new(|cx| MinutesList::new(product, core, cx))
        };
        let mut subscriptions = vec![cx.observe(&list, |_, _, cx| cx.notify())];
        // The live row follows the meetings of the core.
        if let Some(feed) = core.read(cx).meetings.clone() {
            subscriptions.push(cx.observe(&feed, |_, _, cx| cx.notify()));
        }
        MinutesScreen {
            product,
            core,
            list,
            input: None,
            starting: None,
            message: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.list.read(cx).focus_handle()
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.list.update(cx, |l, cx| l.reload(cx));
    }

    fn input(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        if let Some(input) = &self.input {
            return input.clone();
        }
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Ask the roles"));
        self._subscriptions
            .push(cx.subscribe(&input, |this, _, e: &InputEvent, cx| {
                if let InputEvent::PressEnter { .. } = e {
                    this.start(cx);
                }
            }));
        self.input = Some(input.clone());
        input
    }

    /// The meeting of the product, while it runs.
    fn live(&self, cx: &App) -> Option<LiveMeeting> {
        let feed = self.core.read(cx).meetings.as_ref()?.read(cx);
        feed.0.live(&self.product).filter(|r| r.running()).cloned()
    }

    /// A meeting of the product runs, or waits for the reply of its start.
    fn busy(&self, cx: &App) -> bool {
        self.live(cx).is_some() || self.starting.is_some()
    }

    /// `meeting.start` with the question of the start row.
    fn start(&mut self, cx: &mut Context<Self>) {
        let question = self
            .input
            .as_ref()
            .map(|i| i.read(cx).value().trim().to_string())
            .unwrap_or_default();
        if question.is_empty() {
            self.message = Some("Write the question first.".into());
            cx.notify();
            return;
        }
        if self.busy(cx) {
            return;
        }
        let name = meeting_name(&self.product);
        let call = self
            .core
            .read(cx)
            .link
            .call::<MeetingStart>(&MeetingStartParams {
                product: self.product.clone(),
                question,
                meeting: Some(name.clone()),
                ..MeetingStartParams::default()
            });
        self.starting = Some(name.clone());
        self.message = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = call.await;
            let _ = this.update(cx, |this, cx| this.start_replied(&name, result, cx));
        })
        .detach();
    }

    fn start_replied(
        &mut self,
        name: &str,
        result: Result<MeetingStartResult, CallError>,
        cx: &mut Context<Self>,
    ) {
        if self.starting.as_deref() == Some(name) {
            self.starting = None;
        }
        self.message = take_start_reply(&self.core, &self.product, name, result, cx);
        cx.notify();
    }

    fn live_row(&self, run: &LiveMeeting) -> impl IntoElement {
        let title = if run.question.is_empty() {
            "Meeting".to_string()
        } else {
            run.question.clone()
        };
        let (core, id) = (self.core.clone(), self.product.clone());
        div()
            .flex_none()
            .py(space(1))
            .pad_x(space(3))
            .border_b_1()
            .border_color(line::border())
            .child(
                ListRow::new("meetings-live", title)
                    .meta(run.stage.clone())
                    .trailing(status_tag("running", Status::Info))
                    .on_click(move |_, _, cx| Nav::open(cx, &core, ScreenRequest::meeting(&id))),
            )
    }

    fn start_row(&self, input: &Entity<InputState>, busy: bool, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(space(1))
            .p(space(4))
            .border_b_1()
            .border_color(line::border())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(space(2))
                    .child(div().flex_1().min_w_0().child(Input::new(input).small()))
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

impl Render for MinutesScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let input = self.input(window, cx);
        let count = self.list.read(cx).count();
        let live = self.live(cx);
        let busy = self.busy(cx);
        div()
            .debug_selector(|| "meetings-page".into())
            .size_full()
            .flex()
            .flex_col()
            .bg(surface::panel())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(space(3))
                    .h(control::TOOLBAR_HEIGHT)
                    .flex_none()
                    .pad_x(space(4))
                    .border_b_1()
                    .border_color(line::border())
                    .child(
                        div()
                            .text_size(size::md())
                            .font_weight(weight::SEMIBOLD)
                            .text_color(text::primary())
                            .child("Meetings"),
                    )
                    .child(
                        div()
                            .text_size(size::sm())
                            .text_color(text::tertiary())
                            .child(format!("{count} meetings")),
                    ),
            )
            .when_some(live, |el, run| el.child(self.live_row(&run)))
            .child(self.start_row(&input, busy, cx))
            .child(self.list.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::MinutesScreen;
    use crate::link::Link;
    use crate::minutes_list::tests::{fill, rows, sent};
    use crate::model::{CoreEvent, CoreState};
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
        screen: Entity<MinutesScreen>,
        core: Entity<CoreState>,
        feed: Entity<MeetingFeed>,
        /// The other end of the link of the core.
        other: UnixStream,
        cx: &'a mut VisualTestContext,
    }

    /// The Meetings page of `alpha` on one core with no reader thread: a test hands each reply
    /// to the page.
    fn ui(cx: &mut TestAppContext) -> Ui<'_> {
        cx.update(agentsi_ui::init);
        let (end, other) = UnixStream::pair().unwrap();
        let feed = cx.new(|_| MeetingFeed(Meetings::default()));
        let core = cx.new(|_| CoreState {
            meetings: Some(feed.clone()),
            ..CoreState::new(Arc::new(Link::for_tests(end)))
        });
        let page_core = core.clone();
        let (screen, cx) =
            cx.add_window_view(|_, cx| MinutesScreen::new("alpha".into(), page_core, cx));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        Ui {
            screen,
            core,
            feed,
            other,
            cx,
        }
    }

    impl Ui<'_> {
        fn list(&mut self) -> Entity<crate::minutes_list::MinutesList> {
            self.screen.read_with(self.cx, |s, _| s.list.clone())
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
            self.screen.update_in(self.cx, |s, window, cx| {
                let input = s.input(window, cx);
                input.update(cx, |i, cx| i.set_value(question, window, cx));
                s.start(cx);
            });
        }
    }

    #[gpui::test]
    fn the_page_reads_the_minutes_of_its_product(cx: &mut TestAppContext) {
        let mut ui = ui(cx);
        let first = sent(&mut ui.other).expect("a minutes.list");
        assert_eq!(first["method"], "minutes.list");
        assert_eq!(first["params"]["product"], "alpha");
        let list = ui.list();
        fill(&list, rows(2), ui.cx);
        assert_eq!(list.read_with(ui.cx, |l, _| l.count()), 2);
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
        let meta = ui
            .screen
            .read_with(ui.cx, |s, cx| s.live(cx).unwrap().stage);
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
        assert!(ui.screen.read_with(ui.cx, |s, cx| s.busy(cx)));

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
        ui.screen
            .update(ui.cx, |s, cx| s.start_replied(&name, Ok(reply), cx));
        ui.screen.read_with(ui.cx, |s, cx| {
            assert!(s.message.is_none());
            assert!(!s.busy(cx), "the reply ended the meeting");
        });
    }

    #[gpui::test]
    fn an_empty_question_starts_nothing(cx: &mut TestAppContext) {
        let mut ui = ui(cx);
        ui.methods();
        ui.ask("   ");
        assert!(ui.methods().is_empty());
        ui.screen.read_with(ui.cx, |s, _| {
            assert_eq!(s.message.as_deref(), Some("Write the question first."));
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
        ui.screen.update(ui.cx, |s, cx| s.reload(cx));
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
