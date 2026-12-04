//! The Tickets pane: the open tickets and the stories of the active product, beside the
//! terminals. It reads only while it shows, and again when the active product changes and on
//! `data.changed` of kind `tickets` or `stories` of its product. A row opens the Ticket or the
//! Story screen in the dock. Spec: `docs/specs/agentsi-tickets-pane.md`.

use std::collections::BTreeSet;

use agentsi_proto::Event as _;
use agentsi_proto::events::{DataChanged, Lagged};
use agentsi_proto::rpc::Notification;
use agentsi_proto::story_api::{Story, StoryList, StoryListParams};
use agentsi_proto::ticket_api::{
    Ticket, TicketAdd, TicketAddParams, TicketKind, TicketList, TicketListParams, TicketState,
};
use agentsi_ui::components::{Button, GroupHeader};
use agentsi_ui::style::StyleExt as _;
use agentsi_ui::tokens::{size, space, text, weight};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::format;
use crate::menus::{self, Target};
use crate::model::{CoreEvent, CoreState, Cores, DeskNotice, ProductRef};
use crate::nav::{Nav, ScreenRequest};
use crate::panes::TicketsSection;
use crate::screens::minutes::cursor_after;
use crate::screens::parts::{Flash, Load, flash_line, notice};
use crate::screens::ticket::owner;
use crate::screens::ticket_rows::{RowWidth, story_row, ticket_row};

/// The most tickets that one read returns.
const LIMIT: u32 = 200;

/// The owner opened or closed a section: the layout saves.
pub struct SectionsChanged;

/// A row of the pane, in the order that the cursor walks: an index into the tickets or the
/// stories.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Row {
    Ticket(usize),
    Story(usize),
}

pub struct TicketsPane {
    cores: Cores,
    product: Option<ProductRef>,
    shown: bool,
    /// The open and waiting tickets, in the order of `ticket.list`.
    tickets: Load<Vec<Ticket>>,
    stories: Load<Vec<Story>>,
    closed: BTreeSet<TicketsSection>,
    cursor: usize,
    input: Option<Entity<InputState>>,
    busy: bool,
    flash: Option<Flash>,
    rows: RowWidth,
    scroll: ScrollHandle,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<SectionsChanged> for TicketsPane {}

impl TicketsPane {
    /// A hidden pane of the active product of the local core. It reads on `set_shown`.
    pub fn new(cores: Cores, cx: &mut Context<Self>) -> Self {
        let mut subscriptions =
            vec![
                cx.observe(&cores.local, |this: &mut TicketsPane, core, cx| {
                    let active = core.read(cx).active.clone();
                    if active != this.product {
                        this.set_product(active, cx);
                    }
                }),
            ];
        for core in cores.all() {
            subscriptions.push(
                cx.subscribe(core, |this: &mut TicketsPane, core, e: &DeskNotice, cx| {
                    this.notice(&core, &e.0, cx)
                }),
            );
            subscriptions.push(cx.subscribe(
                core,
                |this: &mut TicketsPane, core, e: &CoreEvent, cx| {
                    if *e == CoreEvent::Up && this.is_mine(&core, cx) {
                        this.reload(cx);
                    }
                },
            ));
        }
        let product = cores.local.read(cx).active.clone();
        TicketsPane {
            cores,
            product,
            shown: false,
            tickets: Load::Loading,
            stories: Load::Loading,
            closed: BTreeSet::new(),
            cursor: 0,
            input: None,
            busy: false,
            flash: None,
            rows: RowWidth::default(),
            scroll: ScrollHandle::new(),
            focus: cx.focus_handle().tab_stop(true),
            _subscriptions: subscriptions,
        }
    }

    /// The pane came in sight or went out of it. In sight it reads at once: it heard no change
    /// while it was hidden.
    pub fn set_shown(&mut self, shown: bool, cx: &mut Context<Self>) {
        if shown == self.shown {
            return;
        }
        self.shown = shown;
        if shown {
            self.reload(cx);
        }
    }

    /// The product that the pane shows: the active product.
    pub fn product(&self) -> Option<&ProductRef> {
        self.product.as_ref()
    }

    /// Puts the focus in the add field.
    pub fn focus_add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.input(window, cx);
        input.update(cx, |i, cx| i.focus(window, cx));
    }

    pub fn has_focus(&self, window: &Window, cx: &App) -> bool {
        self.focus.contains_focused(window, cx)
            || self
                .input
                .as_ref()
                .is_some_and(|i| i.focus_handle(cx).contains_focused(window, cx))
    }

    pub fn closed(&self) -> Vec<TicketsSection> {
        self.closed.iter().copied().collect()
    }

    pub fn set_closed(&mut self, closed: &[TicketsSection], cx: &mut Context<Self>) {
        self.closed = closed.iter().copied().collect();
        self.cursor = 0;
        cx.notify();
    }

    fn toggle_section(&mut self, section: TicketsSection, cx: &mut Context<Self>) {
        if !self.closed.remove(&section) {
            self.closed.insert(section);
        }
        self.cursor = self.cursor.min(self.walk().len().saturating_sub(1));
        cx.emit(SectionsChanged);
        cx.notify();
    }

    fn set_product(&mut self, product: Option<ProductRef>, cx: &mut Context<Self>) {
        self.product = product;
        self.tickets = Load::Loading;
        self.stories = Load::Loading;
        self.cursor = 0;
        self.flash = None;
        self.reload(cx);
        cx.notify();
    }

    /// The core of the host of `core` holds the product of the pane.
    fn is_mine(&self, core: &Entity<CoreState>, cx: &App) -> bool {
        self.product
            .as_ref()
            .is_some_and(|p| core.read(cx).remote == p.host)
    }

    fn notice(&mut self, core: &Entity<CoreState>, n: &Notification, cx: &mut Context<Self>) {
        if !self.is_mine(core, cx) {
            return;
        }
        if n.method == Lagged::NAME {
            self.reload(cx);
            return;
        }
        let Some(changed) = n.parse::<DataChanged>() else {
            return;
        };
        if self.product.as_ref().map(|p| &p.id) != Some(&changed.product) {
            return;
        }
        match changed.kind.as_str() {
            "tickets" => self.read_tickets(cx),
            "stories" => self.read_stories(cx),
            _ => {}
        }
    }

    /// The product of the pane and the core of its host.
    fn target(&self) -> Option<(ProductRef, Entity<CoreState>)> {
        let p = self.product.clone()?;
        let core = self.cores.of(p.host.as_deref())?.clone();
        Some((p, core))
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        self.read_tickets(cx);
        self.read_stories(cx);
    }

    fn read_tickets(&mut self, cx: &mut Context<Self>) {
        if !self.shown {
            return;
        }
        let Some((product, core)) = self.target() else {
            return;
        };
        let call = core.read(cx).link.call::<TicketList>(&TicketListParams {
            product: product.id.clone(),
            states: Some(vec![TicketState::Open, TicketState::Waiting]),
            limit: Some(LIMIT),
            ..TicketListParams::default()
        });
        cx.spawn(async move |this, cx| {
            let result = call.await.map(|r| r.tickets).map_err(|e| e.to_string());
            let _ = this.update(cx, |this, cx| this.loaded_tickets(&product, result, cx));
        })
        .detach();
    }

    fn read_stories(&mut self, cx: &mut Context<Self>) {
        if !self.shown {
            return;
        }
        let Some((product, core)) = self.target() else {
            return;
        };
        let call = core.read(cx).link.call::<StoryList>(&StoryListParams {
            product: product.id.clone(),
            include_archived: false,
        });
        cx.spawn(async move |this, cx| {
            let result = call.await.map(|r| r.stories).map_err(|e| e.to_string());
            let _ = this.update(cx, |this, cx| this.loaded_stories(&product, result, cx));
        })
        .detach();
    }

    /// The answer of `ticket.list`. An answer for a product that is no longer active is dropped.
    fn loaded_tickets(
        &mut self,
        product: &ProductRef,
        result: Result<Vec<Ticket>, String>,
        cx: &mut Context<Self>,
    ) {
        if self.product.as_ref() != Some(product) {
            return;
        }
        self.tickets.settle(result);
        self.cursor = self.cursor.min(self.walk().len().saturating_sub(1));
        cx.notify();
    }

    fn loaded_stories(
        &mut self,
        product: &ProductRef,
        result: Result<Vec<Story>, String>,
        cx: &mut Context<Self>,
    ) {
        if self.product.as_ref() != Some(product) {
            return;
        }
        self.stories.settle(result);
        self.cursor = self.cursor.min(self.walk().len().saturating_sub(1));
        cx.notify();
    }

    fn tickets(&self) -> &[Ticket] {
        match &self.tickets {
            Load::Ready(rows) => rows,
            _ => &[],
        }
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

    /// The rows of the open sections, in the order that the cursor walks.
    fn walk(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        if !self.closed.contains(&TicketsSection::Tickets) {
            rows.extend((0..self.tickets().len()).map(Row::Ticket));
        }
        if !self.closed.contains(&TicketsSection::Planning) {
            rows.extend(self.planning().into_iter().map(Row::Story));
        }
        rows
    }

    /// Opens the Ticket or the Story screen of `row` in the space of the product.
    fn open(&self, row: Row, cx: &App) {
        let Some((product, core)) = self.target() else {
            return;
        };
        let request = match row {
            Row::Ticket(i) => self
                .tickets()
                .get(i)
                .map(|t| ScreenRequest::ticket(&product.id, &t.id)),
            Row::Story(i) => self
                .stories()
                .get(i)
                .map(|s| ScreenRequest::story(&product.id, &s.id)),
        };
        if let Some(request) = request {
            Nav::open(cx, &core, request);
        }
    }

    fn open_page(&self, cx: &App) {
        if let Some((product, core)) = self.target() {
            Nav::open(cx, &core, ScreenRequest::tickets(&product.id));
        }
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

    /// Adds a note with the author `owner` to the product of the pane.
    fn add(&mut self, title: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some((product, core)) = self.target() else {
            return;
        };
        if title.is_empty() {
            self.flash = Some(Flash::Failed("Write the title of the ticket first.".into()));
            cx.notify();
            return;
        }
        let call = core.read(cx).link.call::<TicketAdd>(&TicketAddParams {
            product: product.id.clone(),
            kind: TicketKind::Note,
            title,
            body: None,
            assignee: None,
            links: None,
            scope: None,
            objective: None,
            author: owner(),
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
                this.read_tickets(cx);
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
                self.open(*row, cx);
            }
            cx.stop_propagation();
        } else if let Some(to) = cursor_after(&k.key, self.cursor, walk.len()) {
            self.cursor = to;
            cx.stop_propagation();
            cx.notify();
        }
    }

    fn section_header(
        &self,
        section: TicketsSection,
        count: usize,
        cx: &mut Context<Self>,
    ) -> GroupHeader {
        let (word, name) = match section {
            TicketsSection::Tickets => ("tickets", "Tickets"),
            TicketsSection::Planning => ("planning", "Planning"),
        };
        GroupHeader::new(
            ElementId::Name(format!("tickets-pane-section-{word}").into()),
            name,
        )
        .collapsed(self.closed.contains(&section))
        .count(count)
        .on_click(cx.listener(move |this, _, _, cx| this.toggle_section(section, cx)))
    }

    /// A line in place of the rows of a section that has none to show.
    fn quiet<T>(load: &Load<Vec<T>>, empty: bool, what: &str, none: &str) -> Option<Div> {
        let line = match load {
            Load::Loading => format!("Reading the {what}…"),
            Load::Failed(e) => e.clone(),
            Load::Ready(_) if empty => none.to_string(),
            Load::Ready(_) => return None,
        };
        Some(
            div()
                .pad_x(space(3))
                .py(space(1))
                .text_size(size::sm())
                .text_color(text::tertiary())
                .child(line),
        )
    }
}

impl Render for TicketsPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div()
            .debug_selector(|| "tickets-pane".into())
            .size_full()
            .flex()
            .flex_col()
            .min_h_0();
        let Some((product, _)) = self.target() else {
            return root
                .child(notice("Select a product", None))
                .into_any_element();
        };
        let input = self.input(window, cx);
        let now = format::now_secs();
        let fit = self.rows.fit();
        let focused = self.focus.is_focused(window);
        let walk = self.walk();
        let name = self
            .cores
            .of(product.host.as_deref())
            .and_then(|c| c.read(cx).product(&product.id).map(|p| p.name.clone()))
            .unwrap_or_else(|| product.id.clone());
        let header = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(space(2))
            .pad_x(space(3))
            .py(space(2))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(size::sm())
                    .font_weight(weight::SEMIBOLD)
                    .text_color(text::primary())
                    .child(name),
            )
            .child(
                div().flex_none().child(
                    Button::new("tickets-pane-page")
                        .small()
                        .ghost()
                        .label("Open page")
                        .on_click(cx.listener(|this, _, _, cx| this.open_page(cx))),
                ),
            );
        let add = div()
            .flex()
            .flex_none()
            .flex_col()
            .gap(space(2))
            .pad_x(space(3))
            .pb(space(2))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(space(2))
                    .child(div().flex_1().min_w_0().child(Input::new(&input)))
                    .child(
                        div().flex_none().child(
                            Button::new("tickets-pane-add")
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
                    ),
            )
            .when_some(self.flash.as_ref(), |el, f| el.child(flash_line(f)));

        let mut list = div()
            .relative()
            .flex()
            .flex_col()
            .gap(space(1))
            .p(space(1))
            .child(self.rows.probe(cx.entity_id()));
        let planning = self.planning();
        list = list.child(self.section_header(TicketsSection::Tickets, self.tickets().len(), cx));
        if !self.closed.contains(&TicketsSection::Tickets) {
            list = list.children(Self::quiet(
                &self.tickets,
                self.tickets().is_empty(),
                "tickets",
                "No open tickets.",
            ));
            for (i, t) in self.tickets().iter().enumerate() {
                let at = walk.iter().position(|r| *r == Row::Ticket(i));
                let Some(at) = at else {
                    continue;
                };
                let target = Target::Ticket(product.clone(), t.id.clone(), t.state);
                let row = ticket_row(("tickets-pane-ticket", i), t, now, fit)
                    .selected(self.cursor == at)
                    .focused(self.cursor == at && focused)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.cursor = at;
                        window.focus(&this.focus, cx);
                        this.open(Row::Ticket(i), cx);
                        cx.notify();
                    }));
                list = list.child(
                    div()
                        .pad_x(space(1))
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
                );
            }
        }
        list = list.child(self.section_header(TicketsSection::Planning, planning.len(), cx));
        if !self.closed.contains(&TicketsSection::Planning) {
            list = list.children(Self::quiet(
                &self.stories,
                planning.is_empty(),
                "stories",
                "No open stories.",
            ));
            for i in planning {
                let Some(s) = self.stories().get(i) else {
                    continue;
                };
                let Some(at) = walk.iter().position(|r| *r == Row::Story(i)) else {
                    continue;
                };
                let row = story_row(("tickets-pane-story", i), s, fit)
                    .selected(self.cursor == at)
                    .focused(self.cursor == at && focused)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.cursor = at;
                        window.focus(&this.focus, cx);
                        this.open(Row::Story(i), cx);
                        cx.notify();
                    }));
                list = list.child(div().pad_x(space(1)).child(row));
            }
        }
        root.child(header)
            .child(add)
            .child(
                div()
                    .id("tickets-pane-body")
                    .track_focus(&self.focus)
                    .key_context("TicketsPane")
                    .on_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| this.key_down(e, cx)))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(list),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests;
