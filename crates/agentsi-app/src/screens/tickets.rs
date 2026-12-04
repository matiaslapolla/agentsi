//! The Tickets page of a product: Open, Waiting, and Done of the last 14 days, then the Planning
//! section with the stories that are not implemented. Dropped shows only with its filter. The
//! list takes focus as one element: the arrow keys move a cursor over the tickets and the
//! stories, and `Enter` opens the Ticket or the Story screen of the cursor. An add field at the
//! top makes a ticket.

use agentsi_proto::story_api::{Story, StoryList, StoryListParams};
use agentsi_proto::ticket_api::{
    Author, AuthorBy, Ticket, TicketAdd, TicketAddParams, TicketKind, TicketList, TicketListParams,
    TicketState,
};
use agentsi_ui::components::Button;
use agentsi_ui::style::StyleExt as _;
use agentsi_ui::tokens::{control, line, size, space, surface, text, weight};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::minutes::cursor_after;
use super::parts::{Flash, Load, first_screen_ready, flash_line, notice};
use super::ticket::owner;
use super::ticket_rows::{Filters, RowWidth, StateFilter, story_row, ticket_row, visible};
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
enum Row {
    Ticket(usize),
    Story(usize),
}

pub struct TicketsScreen {
    product: String,
    core: Entity<CoreState>,
    data: Load<Vec<Ticket>>,
    stories: Load<Vec<Story>>,
    filters: Filters,
    cursor: usize,
    add_kind: TicketKind,
    input: Option<Entity<InputState>>,
    busy: bool,
    flash: Option<Flash>,
    scroll: ScrollHandle,
    rows: RowWidth,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl TicketsScreen {
    pub fn new(product: String, core: Entity<CoreState>, cx: &mut Context<Self>) -> Self {
        let mut screen = TicketsScreen {
            product,
            core,
            data: Load::Loading,
            stories: Load::Loading,
            filters: Filters::default(),
            cursor: 0,
            add_kind: TicketKind::Note,
            input: None,
            busy: false,
            flash: None,
            scroll: ScrollHandle::new(),
            rows: RowWidth::default(),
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
        match &self.stories {
            Load::Ready(rows) => rows,
            _ => &[],
        }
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
        match &self.data {
            Load::Ready(rows) => rows,
            _ => &[],
        }
    }

    fn groups(&self) -> Vec<(TicketState, Vec<usize>)> {
        visible(self.tickets(), &self.filters, format::now_secs())
    }

    /// The rows in the order that the cursor walks: the tickets, then the Planning stories.
    fn walk(&self) -> Vec<Row> {
        self.groups()
            .into_iter()
            .flat_map(|(_, rows)| rows)
            .map(Row::Ticket)
            .chain(self.planning().into_iter().map(Row::Story))
            .collect()
    }

    /// The ticket under the cursor.
    pub fn cursor_ticket(&self) -> Option<&Ticket> {
        match self.walk().get(self.cursor)? {
            Row::Ticket(at) => self.tickets().get(*at),
            Row::Story(_) => None,
        }
    }

    /// Opens the Ticket or the Story screen of `row`.
    fn open_row(&self, row: Row, cx: &App) {
        let request = match row {
            Row::Ticket(i) => self
                .tickets()
                .get(i)
                .map(|t| ScreenRequest::ticket(&self.product, &t.id)),
            Row::Story(i) => self
                .stories()
                .get(i)
                .map(|s| ScreenRequest::story(&self.product, &s.id)),
        };
        if let Some(request) = request {
            Nav::open(cx, &self.core, request);
        }
    }

    fn target_of(&self, t: &Ticket, cx: &App) -> Target {
        Target::Ticket(
            ProductRef {
                host: self.core.read(cx).remote.clone(),
                id: self.product.clone(),
            },
            t.id.clone(),
            t.state,
        )
    }

    fn input(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        if let Some(input) = &self.input {
            return input.clone();
        }
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("A new ticket…"));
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
        let b = Button::new(id).small().label(label);
        let b = if on { b.primary() } else { b.ghost() };
        b.on_click(cx.listener(move |this, _, _, cx| {
            change(&mut this.filters);
            this.cursor = 0;
            cx.notify();
        }))
    }
}

impl Render for TicketsScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let input = self.input(window, cx);
        let now = format::now_secs();
        let groups = self.groups();
        let focused = self.focus.is_focused(window);
        let f = self.filters.clone();
        let total = self.tickets().iter().filter(|t| t.state.is_open()).count();
        let fit = self.rows.fit();
        let mut at = 0usize;
        let mut list = div()
            .relative()
            .flex()
            .flex_col()
            .gap(space(1))
            .p(space(1))
            .child(self.rows.probe(cx.entity_id()));
        for (state, rows) in groups {
            list = list.child(
                div()
                    .pad_x(space(3))
                    .pt(space(3))
                    .text_size(size::sm())
                    .font_weight(weight::SEMIBOLD)
                    .text_color(text::tertiary())
                    .child(format!("{} · {}", group_name(state), rows.len())),
            );
            for i in rows {
                let Some(t) = self.tickets().get(i).cloned() else {
                    continue;
                };
                let row_at = at;
                at += 1;
                let id = t.id.clone();
                let target = self.target_of(&t, cx);
                let row = ticket_row(("tickets-row", row_at), &t, now, fit)
                    .selected(self.cursor == row_at)
                    .focused(self.cursor == row_at && focused)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.cursor = row_at;
                        window.focus(&this.focus, cx);
                        Nav::open(cx, &this.core, ScreenRequest::ticket(&this.product, &id));
                        cx.notify();
                    }));
                list = list.child(
                    div()
                        .pad_x(space(1))
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                                this.cursor = row_at;
                                window.focus(&this.focus, cx);
                                menus::request(cx, target.clone(), e.position);
                                cx.notify();
                            }),
                        )
                        .child(row),
                );
            }
        }
        let planning = self.planning();
        list = list.child(
            div()
                .debug_selector(|| "tickets-planning".into())
                .pad_x(space(3))
                .pt(space(3))
                .text_size(size::sm())
                .font_weight(weight::SEMIBOLD)
                .text_color(text::tertiary())
                .child(format!("Planning · {}", planning.len())),
        );
        let quiet = match &self.stories {
            Load::Loading => Some("Reading the stories…".to_string()),
            Load::Failed(e) => Some(e.clone()),
            Load::Ready(_) if planning.is_empty() => Some("No open stories.".to_string()),
            Load::Ready(_) => None,
        };
        list = list.children(quiet.map(|line| {
            div()
                .pad_x(space(3))
                .py(space(1))
                .text_size(size::sm())
                .text_color(text::tertiary())
                .child(line)
        }));
        for i in planning {
            let Some(story) = self.stories().get(i) else {
                continue;
            };
            let row_at = at;
            at += 1;
            let row = story_row(("tickets-story", i), story, fit)
                .selected(self.cursor == row_at)
                .focused(self.cursor == row_at && focused)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.cursor = row_at;
                    window.focus(&this.focus, cx);
                    this.open_row(Row::Story(i), cx);
                    cx.notify();
                }));
            list = list.child(div().pad_x(space(1)).child(row));
        }
        let body = match &self.data {
            Load::Loading => notice("Reading the tickets…", None).into_any_element(),
            Load::Failed(e) => notice(e.clone(), None).into_any_element(),
            Load::Ready(_) if at == 0 => notice(
                "No tickets here.",
                Some("Write one in the field above, or ask a Claude pane to add one.".into()),
            )
            .into_any_element(),
            Load::Ready(_) => div()
                .id("tickets-scroll")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .child(list)
                .into_any_element(),
        };
        let kinds: Vec<_> = TicketKind::ALL
            .into_iter()
            .enumerate()
            .map(|(i, k)| {
                let b = Button::new(("tickets-add-kind", i))
                    .small()
                    .label(k.as_str());
                let b = if self.add_kind == k {
                    b.primary()
                } else {
                    b.ghost()
                };
                b.on_click(cx.listener(move |this, _, _, cx| {
                    this.add_kind = k;
                    cx.notify();
                }))
            })
            .collect();
        let filter_row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(space(2))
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
            ));
        div()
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
                            .child("Tickets"),
                    )
                    .child(
                        div()
                            .text_size(size::sm())
                            .text_color(text::tertiary())
                            .child(format!("{total} open")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .gap(space(2))
                    .p(space(4))
                    .border_b_1()
                    .border_color(line::border())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(space(2))
                            .child(div().flex_1().min_w_0().child(Input::new(&input)))
                            .children(kinds)
                            .child(
                                Button::new("tickets-add")
                                    .small()
                                    .primary()
                                    .label("Add")
                                    .disabled(self.busy)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        let title = this
                                            .input
                                            .as_ref()
                                            .map(|i| i.read(cx).value().trim().to_string())
                                            .unwrap_or_default();
                                        this.add(title, window, cx);
                                    })),
                            ),
                    )
                    .child(filter_row)
                    .when_some(self.flash.as_ref(), |el, f| el.child(flash_line(f))),
            )
            .child(
                div()
                    .id("tickets-body")
                    .track_focus(&self.focus)
                    .key_context("TicketsList")
                    .on_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| this.key_down(e, cx)))
                    .flex_1()
                    .flex()
                    .flex_col()
                    .min_h_0()
                    .child(body),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::TicketKind;
    use crate::link::Link;
    use crate::screens::parts::Load;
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
        for data in [
            Load::Loading,
            Load::Failed("no core".into()),
            Load::Ready(vec![]),
            Load::Ready(all()),
        ] {
            screen.update(cx, |s, cx| {
                s.data = data;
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
            s.data = Load::Ready(vec![ticket]);
            s.stories = Load::Ready(vec![
                story("S1", "implemented"),
                story("S2", "not_implemented"),
            ]);
            cx.notify();
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("tickets-planning").is_some());
        assert!(cx.debug_bounds("list-row:tickets-story-1").is_some());
        assert!(
            cx.debug_bounds("list-row:tickets-story-0").is_none(),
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
}
