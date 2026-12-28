//! The stories of a product (U23) as a list, archived ones included. The list takes
//! focus as one element: the arrow keys move a cursor and `Enter` opens the story of
//! the cursor, as on the minutes screen.

use agentsi_proto::story_api::{
    ProductParams, Story, StoryList, StoryListParams, StoryNew, StoryNewParams, StorySuggest,
};
use agentsi_ui::kit::{Button, Choice, Dialog, Field, Gap, Header, Line, Notice, Row, layout};
use gpui_kit::component::input::InputEvent;
use gpui_kit::*;

use super::detail::{self, Fetch};
use super::minutes::cursor_after;
use super::parts::{Flash, first_screen_ready};
use super::ticket::flash_note;
use super::ticket_rows::{story_meta, story_state};
use crate::model::CoreState;
use crate::nav::{Nav, ScreenRequest};

/// The types of a new story. The first leaves the choice to the PM.
const TYPES: [(&str, Option<&str>); 3] = [
    ("The PM picks", None),
    ("Story", Some("story")),
    ("Task", Some("task")),
];

/// The form "New story".
struct NewStory {
    text: Line,
    kind: usize,
    /// The owner pressed the button, and the cost waits for the Confirm.
    confirm: bool,
    _enter: Subscription,
}

pub struct StoriesScreen {
    product: String,
    core: Entity<CoreState>,
    data: Fetch<Vec<Story>>,
    scroll: UniformListScrollHandle,
    cursor: usize,
    focus: FocusHandle,
    /// Set by the menu and the palette: the next draw opens the form "New story".
    want_form: bool,
    form: Option<NewStory>,
    /// The owner clicked "Suggest" and the screen waits for the Confirm.
    suggest_confirm: bool,
    /// A model call runs.
    busy: bool,
    flash: Option<Flash>,
}

impl StoriesScreen {
    pub fn new(product: String, core: Entity<CoreState>, cx: &mut Context<Self>) -> Self {
        let mut screen = StoriesScreen {
            product,
            core,
            data: Fetch::default(),
            scroll: UniformListScrollHandle::new(),
            cursor: 0,
            focus: cx.focus_handle().tab_stop(true),
            want_form: false,
            form: None,
            suggest_confirm: false,
            busy: false,
            flash: None,
        };
        screen.reload(cx);
        screen
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    /// Opens the form "New story" on the next draw.
    pub fn new_story(&mut self, cx: &mut Context<Self>) {
        self.want_form = true;
        cx.notify();
    }

    fn close_form(&mut self, cx: &mut Context<Self>) {
        self.want_form = false;
        self.form = None;
        cx.notify();
    }

    fn ensure_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.want_form || self.form.is_some() {
            return;
        }
        let text = agentsi_ui::kit::line("Describe the story. The PM shapes it.", window, cx);
        let enter = cx.subscribe(&text, |this, _, e: &InputEvent, cx| match e {
            InputEvent::PressEnter { .. } => this.submit_form(cx),
            InputEvent::Change => cx.notify(),
            _ => {}
        });
        let focus = text.focus_handle(cx);
        window.defer(cx, move |window, cx| window.focus(&focus, cx));
        self.form = Some(NewStory {
            text,
            kind: 0,
            confirm: false,
            _enter: enter,
        });
    }

    /// The first call asks for the Confirm, because the PM calls the model. The second one
    /// writes. With no text there is nothing to do.
    fn submit_form(&mut self, cx: &mut Context<Self>) {
        let Some(form) = &mut self.form else {
            return;
        };
        let text = form.text.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        if !form.confirm {
            form.confirm = true;
            cx.notify();
            return;
        }
        let kind = TYPES[form.kind].1.map(String::from);
        let call = self.core.read(cx).link.call::<StoryNew>(&StoryNewParams {
            product: self.product.clone(),
            text,
            kind,
            minutes: None,
        });
        self.close_form(cx);
        self.propose(call, cx);
    }

    /// `story.suggest`: the first click asks for the Confirm, the second one calls the PM.
    pub fn suggest(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        if !self.suggest_confirm {
            self.suggest_confirm = true;
            cx.notify();
            return;
        }
        self.run_suggest(cx);
    }

    /// Calls the PM at once: the Confirm came from the menu or from the click above.
    pub fn run_suggest(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.suggest_confirm = false;
        let call = self
            .core
            .read(cx)
            .link
            .call::<StorySuggest>(&ProductParams {
                product: self.product.clone(),
            });
        self.propose(call, cx);
    }

    fn propose(
        &mut self,
        call: impl std::future::Future<
            Output = Result<agentsi_proto::story_api::StoryProposeResult, crate::link::CallError>,
        > + 'static,
        cx: &mut Context<Self>,
    ) {
        self.busy = true;
        self.flash = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = call.await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                this.flash = Some(match result {
                    Ok(r) => {
                        let ids: Vec<_> = r.stories.iter().map(|s| s.id.as_str()).collect();
                        Flash::Done(format!("Proposed: {}.", ids.join(", ")))
                    }
                    Err(e) => Flash::Failed(e.to_string()),
                });
                this.reload(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let call = self.core.read(cx).link.call::<StoryList>(&StoryListParams {
            product: self.product.clone(),
            include_archived: true,
        });
        cx.spawn(async move |this, cx| {
            let result = call.await.map(|r| r.stories).map_err(|e| e.to_string());
            let _ = this.update(cx, |this, cx| {
                this.data.settle(result);
                this.cursor = this.cursor.min(this.rows().len().saturating_sub(1));
                first_screen_ready();
                cx.notify();
            });
        })
        .detach();
    }

    fn rows(&self) -> &[Story] {
        self.data.value().map_or(&[], Vec::as_slice)
    }

    fn open(&self, row: usize, cx: &App) {
        if let Some(s) = self.rows().get(row) {
            Nav::open(cx, ScreenRequest::story(&self.product, &s.id));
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
}

impl StoriesScreen {
    fn form_view(&self, form: &NewStory, cx: &mut Context<Self>) -> Div {
        let (kind, submit, cancel, escape) = (cx.entity(), cx.entity(), cx.entity(), cx.entity());
        let empty = form.text.read(cx).value().trim().is_empty();
        layout::panel(Gap::Small)
            .debug_selector(|| "form:stories-new".into())
            .child(
                Field::line("stories-new-text", "Text", &form.text)
                    .on_cancel(move |_, cx| escape.update(cx, |this, cx| this.close_form(cx))),
            )
            .child(Choice::one_of(
                "stories-new-type",
                "Type",
                TYPES.map(|t| t.0),
                form.kind,
                move |i, _, cx| {
                    kind.update(cx, |this, cx| {
                        if let Some(form) = &mut this.form {
                            form.kind = i;
                        }
                        cx.notify();
                    })
                },
            ))
            .child(
                layout::line(Gap::Small)
                    .child(
                        Button::primary("stories-new-submit", "Shape the story")
                            .disabled(empty)
                            .on_press(move |_, cx| {
                                submit.update(cx, |this, cx| this.submit_form(cx))
                            }),
                    )
                    .child(
                        Button::secondary("stories-new-cancel", "Cancel").on_press(move |_, cx| {
                            cancel.update(cx, |this, cx| this.close_form(cx))
                        }),
                    ),
            )
    }

    /// The two costs of this screen ask here before the PM calls the model.
    fn cost_dialogs(&self, cx: &mut Context<Self>) -> [Dialog; 2] {
        let suggest = {
            let (go, cancel, close) = (cx.entity(), cx.entity(), cx.entity());
            let stop = |entity: Entity<Self>| {
                move |_: &mut Window, cx: &mut App| {
                    entity.update(cx, |this, cx| {
                        this.suggest_confirm = false;
                        cx.notify();
                    })
                }
            };
            Dialog::new("stories-suggest", "Suggest stories", self.suggest_confirm)
                .text("The PM proposes up to 3 stories. It calls the model, which costs money.")
                .action(
                    Button::secondary("stories-suggest-cancel", "Cancel").on_press(stop(cancel)),
                )
                .action(
                    Button::primary("stories-suggest-go", "Suggest")
                        .on_press(move |_, cx| go.update(cx, |this, cx| this.suggest(cx))),
                )
                .on_close(stop(close))
        };
        let new = {
            let (go, cancel, close) = (cx.entity(), cx.entity(), cx.entity());
            let stop = |entity: Entity<Self>| {
                move |_: &mut Window, cx: &mut App| {
                    entity.update(cx, |this, cx| {
                        if let Some(form) = &mut this.form {
                            form.confirm = false;
                        }
                        cx.notify();
                    })
                }
            };
            let open = self.form.as_ref().is_some_and(|f| f.confirm);
            Dialog::new("stories-new-cost", "Shape the story", open)
                .text("The PM calls the model, which costs money.")
                .action(Button::secondary("stories-new-no", "Cancel").on_press(stop(cancel)))
                .action(
                    Button::primary("stories-new-yes", "Confirm")
                        .on_press(move |_, cx| go.update(cx, |this, cx| this.submit_form(cx))),
                )
                .on_close(stop(close))
        };
        [suggest, new]
    }

    fn list(&self, shows: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let count = self.rows().len();
        layout::rest()
            .id("stories-body")
            .track_focus(&self.focus)
            .key_context("StoriesList")
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| this.key_down(e, cx)))
            .child(
                uniform_list(
                    "stories-list",
                    count,
                    cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                        range
                            .filter_map(|i| {
                                let s = this.rows().get(i)?;
                                let entity = cx.entity();
                                let (id, product) = (s.id.clone(), this.product.clone());
                                let row = Row::new(("stories-row", i), s.title.clone())
                                    .detail(format!("{} · {}", story_state(s), story_meta(s)))
                                    .selected(this.cursor == i)
                                    .cursor(shows && this.cursor == i)
                                    .on_open(move |window, cx| {
                                        entity.update(cx, |this, cx| {
                                            this.cursor = i;
                                            window.focus(&this.focus, cx);
                                            Nav::open(cx, ScreenRequest::story(&product, &id));
                                            cx.notify();
                                        })
                                    });
                                Some(layout::inset().w_full().child(row))
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .track_scroll(&self.scroll)
                .flex_1()
                .min_h_0(),
            )
    }
}

impl Render for StoriesScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ensure_form(window, cx);
        let count = self.rows().len();
        let open = self
            .rows()
            .iter()
            .filter(|s| s.status == "not_implemented" && s.archived != Some(true))
            .count();
        let (new, suggest) = (cx.entity(), cx.entity());
        let mut header = Header::new("Stories");
        if self.data.value().is_some() {
            header = header.meta(format!("{count} stories · {open} open"));
        }
        let header = header
            .action(
                Button::secondary("stories-new", "New story")
                    .small()
                    .on_press(move |_, cx| new.update(cx, |this, cx| this.new_story(cx))),
            )
            .action(
                Button::secondary("stories-suggest", "Suggest")
                    .small()
                    .loading(self.busy)
                    .on_press(move |_, cx| suggest.update(cx, |this, cx| this.suggest(cx))),
            );
        let form = self.form.as_ref().map(|f| self.form_view(f, cx));
        let flash = self
            .flash
            .as_ref()
            .map(|f| layout::inset().child(flash_note(f)));
        let entity = cx.entity();
        let retry =
            move |_: &mut Window, cx: &mut App| entity.update(cx, |this, cx| this.reload(cx));
        let body = match self.data.value() {
            None if self.data.error().is_some() => Notice::error(
                "stories-error",
                "The stories did not load",
                format!(
                    "{} Stories can be off in the setup of the project.",
                    self.data.error().unwrap_or_default()
                ),
                retry.clone(),
            )
            .into_any_element(),
            None => detail::not_loaded(&self.data, "the stories", retry.clone()).into_any_element(),
            Some(rows) if rows.is_empty() => {
                let new = cx.entity();
                detail::empty(
                    "No stories for this project yet.",
                    Button::secondary("stories-first", "Write a story")
                        .on_press(move |_, cx| new.update(cx, |this, cx| this.new_story(cx))),
                )
                .into_any_element()
            }
            Some(_) => {
                let shows = self.focus.is_focused(window) && window.last_input_was_keyboard();
                self.list(shows, cx).into_any_element()
            }
        };
        let stale = detail::stale(&self.data, &self.core, cx, retry);
        detail::frame()
            .child(header)
            .children(stale.map(|n| layout::inset().child(n)))
            .children(form)
            .children(flash)
            .child(layout::rest().child(body))
            .children(self.cost_dialogs(cx))
    }
}

#[cfg(test)]
mod tests {
    fn request(other: &mut std::os::unix::net::UnixStream) -> Option<serde_json::Value> {
        other.set_nonblocking(true).unwrap();
        let f = agentsi_proto::frame::read_frame(other).ok().flatten()?;
        serde_json::from_slice(&f.payload).ok()
    }

    fn screen(
        cx: &mut gpui::TestAppContext,
    ) -> (
        gpui::Entity<super::StoriesScreen>,
        std::os::unix::net::UnixStream,
        &mut gpui::VisualTestContext,
    ) {
        use gpui_kit::AppContext as _;
        cx.update(agentsi_ui::init);
        let (end, mut other) = std::os::unix::net::UnixStream::pair().unwrap();
        let core = cx.new(|_| {
            crate::model::CoreState::new(std::sync::Arc::new(crate::link::Link::for_tests(end)))
        });
        let (screen, cx) =
            cx.add_window_view(|_, cx| super::StoriesScreen::new("demo".into(), core, cx));
        assert_eq!(request(&mut other).unwrap()["method"], "story.list");
        (screen, other, cx)
    }

    #[gpui::test]
    fn new_story_takes_a_text_and_a_type_and_asks_one_confirm_before_the_call(
        cx: &mut gpui::TestAppContext,
    ) {
        let (screen, mut other, cx) = screen(cx);
        screen.update(cx, |s, cx| s.new_story(cx));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("form:stories-new").is_some());
        let text = screen.read_with(cx, |s, _| s.form.as_ref().unwrap().text.clone());
        text.update_in(cx, |t, w, cx| t.set_value("Add a login", w, cx));
        screen.update(cx, |s, cx| {
            s.form.as_mut().unwrap().kind = 2;
            s.submit_form(cx);
        });
        assert!(request(&mut other).is_none(), "the first click only asks");
        screen.update(cx, |s, cx| s.submit_form(cx));
        let r = request(&mut other).expect("story.new");
        assert_eq!(r["method"], "story.new");
        assert_eq!(
            r["params"],
            serde_json::json!({"product": "demo", "text": "Add a login", "type": "task"})
        );
        assert!(screen.read_with(cx, |s, _| s.form.is_none()));
    }

    #[gpui::test]
    fn suggest_asks_one_confirm_then_calls_story_suggest(cx: &mut gpui::TestAppContext) {
        let (screen, mut other, cx) = screen(cx);
        screen.update(cx, |s, cx| s.suggest(cx));
        assert!(request(&mut other).is_none());
        screen.update(cx, |s, cx| s.suggest(cx));
        let r = request(&mut other).expect("story.suggest");
        assert_eq!(r["method"], "story.suggest");
        assert_eq!(r["params"], serde_json::json!({"product": "demo"}));
    }

    #[::core::prelude::v1::test]
    #[ignore = "writes images"]
    fn shots_of_work_stories() {
        use gpui_kit::AppContext as _;
        fn story(id: &str, title: &str, approval: &str) -> agentsi_proto::story_api::Story {
            serde_json::from_value(serde_json::json!({
                "id": id, "type": "story", "slug": "a", "title": title, "owner_role": "dev",
                "status": "not_implemented", "approval": approval, "proposed_by": "pm",
                "created_at": "2026-10-01T10:00:00.000Z", "updated_at": "2026-10-01T10:00:00.000Z"
            }))
            .unwrap()
        }
        let some = || {
            let mut out = vec![story(
                "S001",
                &"Filter the mail of the team by the project that it is about ".repeat(2),
                "pending",
            )];
            out.extend((2..40).map(|i| story(&format!("S{i:03}"), "Send a reminder", "approved")));
            out
        };
        fn view(
            data: Vec<Result<Vec<agentsi_proto::story_api::Story>, String>>,
            form: bool,
            cx: &mut gpui_kit::App,
        ) -> (gpui_kit::AnyView, std::os::unix::net::UnixStream) {
            let (core, end) = crate::shots::core(cx);
            let screen = cx.new(|cx| super::StoriesScreen::new("demo".into(), core, cx));
            screen.update(cx, |s, cx| {
                for d in data {
                    s.data.settle(d);
                }
                if form {
                    s.new_story(cx);
                }
            });
            (screen.into(), end)
        }
        crate::shots::take("stories", |_, cx| view(vec![Ok(some())], false, cx));
        crate::shots::take("stories-form", |_, cx| view(vec![Ok(some())], true, cx));
        crate::shots::take("stories-loading", |_, cx| view(vec![], false, cx));
        crate::shots::take("stories-empty", |_, cx| view(vec![Ok(vec![])], false, cx));
        crate::shots::take("stories-error", |_, cx| {
            view(vec![Err("The core did not answer.".into())], false, cx)
        });
        crate::shots::take("stories-stale", |_, cx| {
            view(
                vec![Ok(some()), Err("The core did not answer.".into())],
                false,
                cx,
            )
        });
    }
}
