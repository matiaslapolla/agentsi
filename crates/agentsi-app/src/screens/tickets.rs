//! The Tickets page of a product: Open, Waiting, and Done of the last 14 days, then the Planning
//! section with the stories that are not implemented. Dropped shows only with its filter. The
//! list takes focus as one element: the arrow keys move a cursor over the tickets and the
//! stories, and `Enter` opens the Ticket or the Story screen of the cursor. An add field at the
//! top makes a ticket. The whole page is one column that scrolls, so it works in a narrow panel.

use agentsi_proto::story_api::{Story, StoryList, StoryListParams};
use agentsi_proto::ticket_api::{
    Author, AuthorBy, Ticket, TicketAdd, TicketAddParams, TicketKind, TicketList, TicketListParams,
    TicketState,
};
use agentsi_ui::kit::{Button, Choice, Field, Gap, Header, Line, Row, Section, Text, Tone, layout};
use gpui_kit::component::input::InputEvent;
use gpui_kit::*;

use super::detail::{self, Fetch};
use super::minutes::cursor_after;
use super::parts::{Flash, first_screen_ready};
use super::ticket::{flash_note, owner};
use super::ticket_rows::{Filters, StateFilter, meta, story_meta, story_state, visible};
use crate::format;
use crate::menus::{self, Target};
use crate::model::{CoreState, ProductRef};
use crate::nav::{Nav, ScreenRequest};

/// The most tickets that one read returns.
const LIMIT: u32 = 200;

fn next_kind(k: Option<TicketKind>) -> Option<TicketKind> {
    match k {
        None => Some(TicketKind::Note),
        Some(TicketKind::Note) => Some(TicketKind::Todo),
        Some(TicketKind::Todo) => Some(TicketKind::Question),
        Some(TicketKind::Question) => None,
    }
}

fn next_assignee(a: &Option<String>) -> Option<String> {
    match a.as_deref() {
        None => Some("owner".into()),
        Some("owner") => Some("claude".into()),
        _ => None,
    }
}

fn next_author(a: Option<AuthorBy>) -> Option<AuthorBy> {
    match a {
        None => Some(AuthorBy::Owner),
        Some(AuthorBy::Owner) => Some(AuthorBy::Agent),
        Some(AuthorBy::Agent) => Some(AuthorBy::Session),
        Some(AuthorBy::Session) => None,
    }
}

fn group_name(s: TicketState) -> &'static str {
    match s {
        TicketState::Open => "Open",
        TicketState::Waiting => "Waiting",
        TicketState::Done => "Done",
        TicketState::Dropped => "Dropped",
    }
}

/// A row of the page, in the order that the cursor walks: an index into the tickets or the
/// stories.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Item {
    Ticket(usize),
    Story(usize),
}

pub struct TicketsScreen {
    product: String,
    core: Entity<CoreState>,
    data: Fetch<Vec<Ticket>>,
    stories: Fetch<Vec<Story>>,
    filters: Filters,
    cursor: usize,
    add_kind: TicketKind,
    input: Option<Line>,
    busy: bool,
    flash: Option<Flash>,
    scroll: ScrollHandle,
    /// The cursor moved with a key: the next draw brings its row into view.
    follow: bool,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl TicketsScreen {
    pub fn new(product: String, core: Entity<CoreState>, cx: &mut Context<Self>) -> Self {
        let mut screen = TicketsScreen {
            product,
            core,
            data: Fetch::default(),
            stories: Fetch::default(),
            filters: Filters::default(),
            cursor: 0,
            add_kind: TicketKind::Note,
            input: None,
            busy: false,
            flash: None,
            scroll: ScrollHandle::new(),
            follow: false,
            focus: cx.focus_handle().tab_stop(true),
            _subscriptions: Vec::new(),
        };
        screen.reload(cx);
        screen
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let call = self
            .core
            .read(cx)
            .link
            .call::<TicketList>(&TicketListParams {
                product: self.product.clone(),
                states: Some(TicketState::ALL.to_vec()),
                limit: Some(LIMIT),
                ..TicketListParams::default()
            });
        cx.spawn(async move |this, cx| {
            let result = call.await.map(|r| r.tickets).map_err(|e| e.to_string());
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                this.data.settle(result);
                this.cursor = this.cursor.min(this.walk().len().saturating_sub(1));
                first_screen_ready();
                cx.notify();
            });
        })
        .detach();
        self.read_stories(cx);
    }

    fn read_stories(&mut self, cx: &mut Context<Self>) {
        let call = self.core.read(cx).link.call::<StoryList>(&StoryListParams {
            product: self.product.clone(),
            include_archived: false,
        });
        cx.spawn(async move |this, cx| {
            let result = call.await.map(|r| r.stories).map_err(|e| e.to_string());
            let _ = this.update(cx, |this, cx| {
                this.stories.settle(result);
                this.cursor = this.cursor.min(this.walk().len().saturating_sub(1));
                cx.notify();
            });
        })
        .detach();
    }

    fn stories(&self) -> &[Story] {
        self.stories.value().map_or(&[], Vec::as_slice)
    }

    /// The stories of the Planning section: not implemented and not archived.
    fn planning(&self) -> Vec<usize> {
        self.stories()
            .iter()
            .enumerate()
            .filter(|(_, s)| s.status == "not_implemented" && s.archived != Some(true))
            .map(|(i, _)| i)
            .collect()
    }

    fn tickets(&self) -> &[Ticket] {
        self.data.value().map_or(&[], Vec::as_slice)
    }

    fn groups(&self) -> Vec<(TicketState, Vec<usize>)> {
        visible(self.tickets(), &self.filters, format::now_secs())
    }

    /// The rows in the order that the cursor walks: the tickets, then the Planning stories.
    fn walk(&self) -> Vec<Item> {
        self.groups()
            .into_iter()
            .flat_map(|(_, rows)| rows)
            .map(Item::Ticket)
            .chain(self.planning().into_iter().map(Item::Story))
            .collect()
    }

    /// The ticket under the cursor.
    pub fn cursor_ticket(&self) -> Option<&Ticket> {
        match self.walk().get(self.cursor)? {
            Item::Ticket(at) => self.tickets().get(*at),
            Item::Story(_) => None,
        }
    }

    /// Opens the Ticket or the Story screen of `row`.
    fn open_row(&self, row: Item, cx: &App) {
        let request = match row {
            Item::Ticket(i) => self
                .tickets()
                .get(i)
                .map(|t| ScreenRequest::ticket(&self.product, &t.id)),
            Item::Story(i) => self
                .stories()
                .get(i)
                .map(|s| ScreenRequest::story(&self.product, &s.id)),
        };
        if let Some(request) = request {
            Nav::open(cx, request);
        }
    }

    fn target_of(&self, t: &Ticket) -> Target {
        Target::Ticket(
            ProductRef {
                id: self.product.clone(),
            },
            t.id.clone(),
            t.state,
        )
    }

    fn input(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Line {
        if let Some(input) = &self.input {
            return input.clone();
        }
        let input = agentsi_ui::kit::line("A new ticket…", window, cx);
        self._subscriptions.push(cx.subscribe_in(
            &input,
            window,
            |this, input, e: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = e {
                    let title = input.read(cx).value().trim().to_string();
                    this.add(title, window, cx);
                }
            },
        ));
        self.input = Some(input.clone());
        input
    }

    fn add_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title = self
            .input
            .as_ref()
            .map(|i| i.read(cx).value().trim().to_string())
            .unwrap_or_default();
        self.add(title, window, cx);
    }

    pub fn add(&mut self, title: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        if title.is_empty() {
            self.flash = Some(Flash::Failed("Write the title of the ticket first.".into()));
            cx.notify();
            return;
        }
        let call = self.core.read(cx).link.call::<TicketAdd>(&TicketAddParams {
            product: self.product.clone(),
            kind: self.add_kind,
            title,
            body: None,
            assignee: None,
            links: None,
            scope: None,
            objective: None,
            author: Author { ..owner() },
        });
        self.busy = true;
        self.flash = None;
        cx.spawn_in(window, async move |this, cx| {
            let result = call.await.map_err(|e| e.to_string());
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(r) => {
                        this.flash = Some(Flash::Done(format!("Added {}.", r.ticket.id)));
                        if let Some(input) = &this.input {
                            input.update(cx, |i, cx| i.set_value("", window, cx));
                        }
                    }
                    Err(e) => this.flash = Some(Flash::Failed(e)),
                }
                this.reload(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn key_down(&mut self, e: &KeyDownEvent, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        if k.modifiers.modified() {
            return;
        }
        let walk = self.walk();
        if k.key == "enter" {
            if let Some(row) = walk.get(self.cursor) {
                self.open_row(*row, cx);
            }
            cx.stop_propagation();
        } else if let Some(to) = cursor_after(&k.key, self.cursor, walk.len()) {
            self.cursor = to;
            self.follow = true;
            cx.stop_propagation();
            cx.notify();
        }
    }

    fn filter_button(
        &self,
        id: &'static str,
        label: String,
        on: bool,
        cx: &mut Context<Self>,
        change: impl Fn(&mut Filters) + 'static,
    ) -> Button {
        let entity = cx.entity();
        let b = if on {
            Button::secondary(id, label)
        } else {
            Button::quiet(id, label)
        };
        b.small().on_press(move |_, cx| {
            entity.update(cx, |this, cx| {
                change(&mut this.filters);
                this.cursor = 0;
                cx.notify();
            })
        })
    }

    fn add_form(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let input = self.input(window, cx);
        let chosen = TicketKind::ALL
            .iter()
            .position(|k| *k == self.add_kind)
            .unwrap_or(0);
        let (kinds, add) = (cx.entity(), cx.entity());
        layout::column(Gap::Small)
            .child(Field::line("tickets-add-title", "New ticket", &input))
            .child(Choice::one_of(
                "tickets-add-kind",
                "Kind",
                TicketKind::ALL.map(TicketKind::as_str),
                chosen,
                move |i, _, cx| {
                    kinds.update(cx, |this, cx| {
                        if let Some(k) = TicketKind::ALL.get(i) {
                            this.add_kind = *k;
                        }
                        cx.notify();
                    })
                },
            ))
            .child(
                layout::line(Gap::Small).child(
                    Button::primary("tickets-add", "Add")
                        .disabled(self.busy)
                        .on_press(move |window, cx| {
                            add.update(cx, |this, cx| this.add_typed(window, cx))
                        }),
                ),
            )
    }

    fn filters_line(&self, cx: &mut Context<Self>) -> Div {
        let f = &self.filters;
        layout::line(Gap::Tight)
            .child(self.filter_button(
                "tickets-f-kind",
                format!("Kind: {}", f.kind.map_or("any", TicketKind::as_str)),
                f.kind.is_some(),
                cx,
                |f| f.kind = next_kind(f.kind),
            ))
            .child(self.filter_button(
                "tickets-f-state",
                f.state.label(),
                f.state != StateFilter::Active,
                cx,
                |f| f.state = f.state.next(),
            ))
            .child(self.filter_button(
                "tickets-f-assignee",
                format!("For: {}", f.assignee.as_deref().unwrap_or("anyone")),
                f.assignee.is_some(),
                cx,
                |f| f.assignee = next_assignee(&f.assignee),
            ))
            .child(self.filter_button(
                "tickets-f-author",
                format!("By: {}", f.author.map_or("anyone", AuthorBy::as_str)),
                f.author.is_some(),
                cx,
                |f| f.author = next_author(f.author),
            ))
    }

    /// The row of the ticket `i`, the row `at` of the walk.
    fn ticket_item(&self, i: usize, at: usize, shows: bool, cx: &mut Context<Self>) -> Option<Div> {
        let t = self.tickets().get(i)?;
        let mut line = meta(t, format::now_secs());
        // The state is the group of the row. Only the target of a wait adds to it.
        if let Some(w) = t
            .waiting_on
            .as_ref()
            .filter(|_| t.state == TicketState::Waiting)
        {
            line = format!("waiting on {w} · {line}");
        }
        let entity = cx.entity();
        let id = t.id.clone();
        let target = self.target_of(t);
        let row = Row::new(("tickets-row", at), t.title.clone())
            .detail(line)
            .badge(t.kind.as_str(), Tone::Quiet)
            .selected(self.cursor == at)
            .cursor(shows)
            .on_open(move |window, cx| {
                entity.update(cx, |this, cx| {
                    this.cursor = at;
                    window.focus(&this.focus, cx);
                    Nav::open(cx, ScreenRequest::ticket(&this.product, &id));
                    cx.notify();
                })
            });
        let selector = format!("tickets-ticket-{at}");
        Some(
            div()
                .debug_selector(move || selector)
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                        this.cursor = at;
                        window.focus(&this.focus, cx);
                        menus::request(cx, target.clone(), e.position);
                        cx.notify();
                    }),
                )
                .child(row),
        )
    }

    fn story_item(&self, i: usize, at: usize, shows: bool, cx: &mut Context<Self>) -> Option<Div> {
        let story = self.stories().get(i)?;
        let entity = cx.entity();
        let row = Row::new(("tickets-story", i), story.title.clone())
            .detail(format!("{} · {}", story_state(story), story_meta(story)))
            .selected(self.cursor == at)
            .cursor(shows)
            .on_open(move |window, cx| {
                entity.update(cx, |this, cx| {
                    this.cursor = at;
                    window.focus(&this.focus, cx);
                    this.open_row(Item::Story(i), cx);
                    cx.notify();
                })
            });
        let selector = format!("tickets-planning-{i}");
        Some(div().debug_selector(move || selector).child(row))
    }

    /// The list, one child for each line, and the place of the row of the cursor in it.
    fn list(&self, shown: bool, cx: &mut Context<Self>) -> (Vec<AnyElement>, Option<usize>) {
        let mut out: Vec<AnyElement> = Vec::new();
        let mut cursor_at = None;
        let mut at = 0usize;
        for (state, rows) in self.groups() {
            out.push(
                layout::inset()
                    .child(Section::new(group_name(state)).count(rows.len()))
                    .into_any_element(),
            );
            for i in rows {
                if self.cursor == at {
                    cursor_at = Some(out.len());
                }
                out.extend(
                    self.ticket_item(i, at, shown && self.cursor == at, cx)
                        .map(IntoElement::into_any_element),
                );
                at += 1;
            }
        }
        if at == 0 {
            let filtered = self.filters != Filters::default();
            let entity = cx.entity();
            let button = if filtered {
                Button::secondary("tickets-all", "Show all").on_press(move |_, cx| {
                    entity.update(cx, |this, cx| {
                        this.filters = Filters::default();
                        cx.notify();
                    })
                })
            } else {
                Button::secondary("tickets-write", "Write a ticket").on_press(move |window, cx| {
                    entity.update(cx, |this, cx| {
                        let focus = this.input(window, cx).focus_handle(cx);
                        window.focus(&focus, cx);
                    })
                })
            };
            out.push(detail::empty("No tickets here.", button).into_any_element());
        }
        let planning = self.planning();
        out.push(
            layout::inset()
                .debug_selector(|| "tickets-planning".into())
                .child(Section::new("Planning").count(planning.len()))
                .into_any_element(),
        );
        let quiet = match (self.stories.value(), self.stories.error()) {
            (_, Some(e)) => Some(e.to_string()),
            (None, None) => Some("Reading the stories…".to_string()),
            (Some(_), None) if planning.is_empty() => Some("No open stories.".to_string()),
            _ => None,
        };
        out.extend(quiet.map(|line| layout::inset().child(Text::meta(line)).into_any_element()));
        for i in planning {
            if self.cursor == at {
                cursor_at = Some(out.len());
            }
            out.extend(
                self.story_item(i, at, shown && self.cursor == at, cx)
                    .map(IntoElement::into_any_element),
            );
            at += 1;
        }
        if self.tickets().len() >= LIMIT as usize {
            out.push(
                layout::inset()
                    .child(Text::meta(format!("Only the first {LIMIT} tickets show.")))
                    .into_any_element(),
            );
        }
        (out, cursor_at)
    }
}

impl Render for TicketsScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let total = self.tickets().iter().filter(|t| t.state.is_open()).count();
        let header = Header::new("Tickets");
        let header = if self.data.value().is_some() {
            header.meta(format!("{total} open"))
        } else {
            header
        };
        let entity = cx.entity();
        let retry =
            move |_: &mut Window, cx: &mut App| entity.update(cx, |this, cx| this.reload(cx));
        let root = detail::frame().child(header);
        if self.data.value().is_none() {
            let notice = detail::not_loaded(&self.data, "the tickets", retry);
            return root.child(layout::rest().track_focus(&self.focus).child(notice));
        }
        let stale = detail::stale(&self.data, &self.core, cx, retry);
        let form = self.add_form(window, cx);
        let filters = self.filters_line(cx);
        let shown = self.focus.is_focused(window) && window.last_input_was_keyboard();
        let (list, cursor_at) = self.list(shown, cx);
        let above = 2 + usize::from(self.flash.is_some());
        if std::mem::take(&mut self.follow)
            && let Some(row) = cursor_at
        {
            self.scroll.scroll_to_item(above + row);
        }
        let body = layout::panel(Gap::Tight)
            .id("tickets-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(form)
            .child(filters)
            .children(self.flash.as_ref().map(flash_note))
            .children(list);
        root.children(stale.map(|n| layout::inset().child(n)))
            .child(
                layout::rest()
                    .id("tickets-body")
                    .track_focus(&self.focus)
                    .key_context("TicketsList")
                    .on_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| this.key_down(e, cx)))
                    .child(body),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::TicketKind;
    use crate::link::Link;
    use crate::screens::detail::Fetch;
    use crate::screens::ticket_rows::tests::all;
    use gpui::TestAppContext;
    use gpui_kit::AppContext as _;
    use std::sync::Arc;

    fn sent(other: &mut std::os::unix::net::UnixStream) -> Option<serde_json::Value> {
        other.set_nonblocking(true).unwrap();
        let frame = agentsi_proto::frame::read_frame(other).ok().flatten()?;
        serde_json::from_slice(&frame.payload).ok()
    }

    #[gpui::test]
    fn the_screen_draws_in_each_state_and_adds_a_ticket_as_the_owner(cx: &mut TestAppContext) {
        cx.update(agentsi_ui::init);
        let (end, mut other) = std::os::unix::net::UnixStream::pair().unwrap();
        let core = cx.new(|_| crate::model::CoreState::new(Arc::new(Link::for_tests(end))));
        let (screen, cx) =
            cx.add_window_view(|_, cx| super::TicketsScreen::new("demo".into(), core, cx));
        let read = sent(&mut other).unwrap();
        assert_eq!(read["method"], "ticket.list");
        assert_eq!(read["params"]["product"], "demo");
        let stories = sent(&mut other).unwrap();
        assert_eq!(stories["method"], "story.list");
        assert_eq!(stories["params"]["product"], "demo");
        for result in [
            None,
            Some(Err("no core".to_string())),
            Some(Ok(vec![])),
            Some(Ok(all())),
            Some(Err("no core".to_string())),
        ] {
            screen.update(cx, |s, cx| {
                if let Some(result) = result {
                    s.data.settle(result);
                }
                cx.notify();
            });
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }
        screen.update(cx, |s, _| s.add_kind = TicketKind::Todo);
        screen.update_in(cx, |s, window, cx| {
            s.add("Try the tracker".into(), window, cx)
        });
        let add = sent(&mut other).expect("a request");
        assert_eq!(add["method"], "ticket.add");
        assert_eq!(add["params"]["kind"], "todo");
        assert_eq!(add["params"]["title"], "Try the tracker");
        assert_eq!(add["params"]["author"]["by"], "owner");
        // A second add waits for the first.
        screen.update_in(cx, |s, window, cx| s.add("Again".into(), window, cx));
        assert!(sent(&mut other).is_none());
        // An empty title sends nothing.
        screen.update(cx, |s, _| s.busy = false);
        screen.update_in(cx, |s, window, cx| s.add(String::new(), window, cx));
        assert!(sent(&mut other).is_none());
    }

    #[gpui::test]
    fn enter_opens_the_ticket_of_a_ticket_row_and_the_story_of_a_planning_row(
        cx: &mut TestAppContext,
    ) {
        use crate::nav::{Nav, ScreenRequest};
        use serde_json::json;
        cx.update(agentsi_ui::init);
        let (nav, mut opened) = Nav::channel();
        cx.update(|cx| cx.set_global(nav));
        let (end, _other) = std::os::unix::net::UnixStream::pair().unwrap();
        let core = cx.new(|_| crate::model::CoreState::new(Arc::new(Link::for_tests(end))));
        let (screen, cx) =
            cx.add_window_view(|_, cx| super::TicketsScreen::new("demo".into(), core, cx));
        let ticket: super::Ticket = serde_json::from_value(json!({
            "product": "demo", "id": "C001", "scope": null, "kind": "todo", "state": "open",
            "title": "Title C001", "body": "", "waiting_on": null, "assignee": null,
            "author": {"by": "session", "id": ""}, "updated_by": {"by": "session", "id": ""},
            "links": [], "objective": null,
            "created_at": "2026-11-01T10:00:00.000Z", "updated_at": "2026-11-09T10:00:00.000Z",
            "closed_at": null
        }))
        .unwrap();
        let story = |id: &str, status: &str| -> super::Story {
            serde_json::from_value(json!({
                "id": id, "type": "task", "slug": id, "title": format!("Story {id}"),
                "owner_role": "dev", "status": status, "approval": "approved",
                "proposed_by": "pm", "created_at": "2026-10-01T10:00:00.000Z",
                "updated_at": "2026-10-01T10:00:00.000Z"
            }))
            .unwrap()
        };
        screen.update(cx, |s, cx| {
            s.data = Fetch::default();
            s.data.settle(Ok(vec![ticket]));
            s.stories.settle(Ok(vec![
                story("S1", "implemented"),
                story("S2", "not_implemented"),
            ]));
            cx.notify();
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("tickets-planning").is_some());
        assert!(cx.debug_bounds("tickets-planning-1").is_some());
        assert!(
            cx.debug_bounds("tickets-planning-0").is_none(),
            "the implemented story is not in Planning"
        );
        screen.update_in(cx, |s, window, cx| window.focus(&s.focus, cx));
        cx.simulate_keystrokes("enter");
        assert_eq!(
            opened.try_recv().unwrap(),
            ScreenRequest::ticket("demo", "C001")
        );
        cx.simulate_keystrokes("down enter");
        assert_eq!(
            opened.try_recv().unwrap(),
            ScreenRequest::story("demo", "S2")
        );
        assert!(
            screen.read_with(cx, |s, _| s.cursor_ticket().is_none()),
            "a story row has no ticket"
        );
    }

    #[test]
    #[ignore = "writes images"]
    fn shots_of_work_tickets() {
        fn view(
            data: Vec<Result<Vec<super::Ticket>, String>>,
            cx: &mut gpui_kit::App,
        ) -> (gpui_kit::AnyView, std::os::unix::net::UnixStream) {
            let (core, end) = crate::shots::core(cx);
            let screen = cx.new(|cx| super::TicketsScreen::new("demo".into(), core, cx));
            screen.update(cx, |s, _| {
                for d in data {
                    s.data.settle(d);
                }
                s.stories.settle(Ok(Vec::new()));
            });
            (screen.into(), end)
        }
        let long = || {
            let mut t = all();
            t[0].title = "A very long title of a ticket that goes on and on, and more".repeat(3);
            t[1].waiting_on = Some("an answer from the owner about the release".into());
            t[1].assignee = Some("claude".into());
            t
        };
        crate::shots::take("tickets", |_, cx| view(vec![Ok(long())], cx));
        crate::shots::take("tickets-loading", |_, cx| view(vec![], cx));
        crate::shots::take("tickets-empty", |_, cx| view(vec![Ok(vec![])], cx));
        crate::shots::take("tickets-error", |_, cx| {
            view(vec![Err("The core did not answer.".into())], cx)
        });
        crate::shots::take("tickets-stale", |_, cx| {
            view(vec![Ok(all()), Err("The core did not answer.".into())], cx)
        });
    }
}
