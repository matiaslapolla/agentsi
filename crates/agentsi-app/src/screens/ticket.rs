//! One ticket: its fields, its body as Markdown, its links, and the actions that its state
//! permits. The same rules and the same core calls serve the ticket menu (`Op`, `allowed`).

use agentsi_proto::ticket_api::{
    Author, AuthorBy, Link, LinkType, PromoteTo, Ticket, TicketGet, TicketGetParams, TicketKind,
    TicketMove, TicketMoveParams, TicketPromote, TicketPromoteParams, TicketState, TicketUpdate,
    TicketUpdateParams,
};
use agentsi_ui::kit::{
    Badge, Button, Choice, Dialog, Field, Gap, Header, Line, Section, Text, Tone, layout,
};
use futures::FutureExt as _;
use futures::future::LocalBoxFuture;
use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::component::text::TextViewState;
use gpui_kit::*;

use super::detail::{self, Fetch};
use super::parts::{Flash, first_screen_ready};
use crate::format::moment;
use crate::menus::{self, Target};
use crate::model::{CoreState, ProductRef};
use crate::nav::{Nav, ScreenRequest};

/// The owner as a writer. The core fills in the name of the owner block.
pub fn owner() -> Author {
    Author {
        by: AuthorBy::Owner,
        id: String::new(),
    }
}

/// What a ticket menu or a button asks of the state of a ticket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    Done,
    Wait,
    Drop,
    Reopen,
    PromoteStory,
    PromoteDecision,
}

/// The move table of the spec: Wait only from `open`, Reopen from each other state, and the
/// rest only from an open state.
pub fn allowed(state: TicketState, act: Act) -> bool {
    match act {
        Act::Wait => state == TicketState::Open,
        Act::Reopen => state != TicketState::Open,
        Act::Done | Act::Drop | Act::PromoteStory | Act::PromoteDecision => state.is_open(),
    }
}

/// A write that the owner asks of one ticket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    Move(TicketState, Option<String>),
    Promote(PromoteTo),
}

/// Sends `op` to the core of `core` as the owner. The result is the line to show.
pub fn run(
    core: &Entity<CoreState>,
    cx: &App,
    product: &str,
    id: &str,
    op: Op,
) -> LocalBoxFuture<'static, Result<String, String>> {
    let link = core.read(cx).link.clone();
    let (product, id) = (product.to_string(), id.to_string());
    match op {
        Op::Move(state, waiting_on) => {
            let call = link.call::<TicketMove>(&TicketMoveParams {
                product,
                id,
                state,
                waiting_on,
                by: owner(),
            });
            async move {
                call.await
                    .map(|r| format!("{} is {}.", r.ticket.id, r.ticket.state.as_str()))
                    .map_err(|e| e.to_string())
            }
            .boxed_local()
        }
        Op::Promote(to) => {
            let call = link.call::<TicketPromote>(&TicketPromoteParams {
                product,
                id,
                to,
                by: owner(),
            });
            async move {
                call.await
                    .map(|r| {
                        let made = match (&r.story, r.decision) {
                            (Some(s), _) => format!("story {}", s.id),
                            (_, Some(d)) => format!("decision {d}"),
                            _ => "a record".into(),
                        };
                        format!("{} became {made}.", r.ticket.id)
                    })
                    .map_err(|e| e.to_string())
            }
            .boxed_local()
        }
    }
}

/// `owner Matias` or `session 3f2a`.
pub fn who(a: &Author) -> String {
    if a.id.is_empty() {
        a.by.as_str().to_string()
    } else {
        format!("{} {}", a.by.as_str(), a.id)
    }
}

/// What a click on a link does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkAction {
    Screen(ScreenRequest),
    Url(String),
    Copy(String),
}

pub fn link_action(product: &str, link: &Link) -> LinkAction {
    let r = link.reference.as_str();
    match link.kind {
        LinkType::Story => LinkAction::Screen(ScreenRequest::story(product, r)),
        LinkType::Minutes => LinkAction::Screen(ScreenRequest::minute(product, r)),
        LinkType::Priority => LinkAction::Screen(ScreenRequest::minute(
            product,
            r.split_once('#').map_or(r, |(id, _)| id),
        )),
        LinkType::Ticket => LinkAction::Screen(ScreenRequest::ticket(product, r)),
        LinkType::Decision => LinkAction::Screen(ScreenRequest::desk(product)),
        LinkType::Url => LinkAction::Url(r.to_string()),
        LinkType::Commit | LinkType::Path | LinkType::Issue => LinkAction::Copy(r.to_string()),
    }
}

/// The owner edits these fields.
struct Edit {
    title: Line,
    body: Entity<TextareaState>,
    kind: TicketKind,
    assignee: Option<String>,
}

pub struct TicketScreen {
    product: String,
    id: String,
    core: Entity<CoreState>,
    data: Fetch<Ticket>,
    page: Option<Entity<TextViewState>>,
    edit: Option<Edit>,
    /// The line "Waiting on" after a click on Wait.
    waiting: Option<Line>,
    confirm_story: bool,
    busy: bool,
    flash: Option<Flash>,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl TicketScreen {
    pub fn new(
        product: String,
        id: String,
        core: Entity<CoreState>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut screen = TicketScreen {
            product,
            id,
            core,
            data: Fetch::default(),
            page: None,
            edit: None,
            waiting: None,
            confirm_story: false,
            busy: false,
            flash: None,
            focus: cx.focus_handle(),
            _subscriptions: Vec::new(),
        };
        screen.reload(cx);
        screen
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    pub fn ticket(&self) -> Option<&Ticket> {
        self.data.value()
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let call = self.core.read(cx).link.call::<TicketGet>(&TicketGetParams {
            product: self.product.clone(),
            id: self.id.clone(),
        });
        cx.spawn(async move |this, cx| {
            let result = call.await.map_err(|e| e.to_string());
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(r) => {
                        match &this.page {
                            Some(page) => {
                                page.update(cx, |p, cx| p.set_text(&r.markdown_body(), cx))
                            }
                            None => {
                                this.page = Some(
                                    cx.new(|cx| TextViewState::markdown(&r.markdown_body(), cx)),
                                )
                            }
                        }
                        this.data.settle(Ok(r.ticket));
                    }
                    Err(e) => this.data.settle(Err(e)),
                }
                first_screen_ready();
                cx.notify();
            });
        })
        .detach();
    }

    /// Sends one move or promote. A refusal shows its message and its hint.
    pub fn apply(&mut self, op: Op, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let done = run(&self.core, cx, &self.product, &self.id, op);
        self.send(done, cx);
    }

    fn send(
        &mut self,
        done: LocalBoxFuture<'static, Result<String, String>>,
        cx: &mut Context<Self>,
    ) {
        self.busy = true;
        self.flash = None;
        self.confirm_story = false;
        self.waiting = None;
        cx.spawn(async move |this, cx| {
            let result = done.await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                this.flash = Some(match result {
                    Ok(m) => Flash::Done(m),
                    Err(e) => Flash::Failed(e),
                });
                this.reload(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Starts an action. Wait asks for its target, and Promote to story asks one Confirm.
    pub fn act(&mut self, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        let Some(t) = self.ticket() else { return };
        if !allowed(t.state, act) {
            return;
        }
        self.flash = None;
        match act {
            Act::Done => self.apply(Op::Move(TicketState::Done, None), cx),
            Act::Drop => self.apply(Op::Move(TicketState::Dropped, None), cx),
            Act::Reopen => self.apply(Op::Move(TicketState::Open, None), cx),
            Act::PromoteDecision => self.apply(Op::Promote(PromoteTo::Decision), cx),
            Act::PromoteStory => {
                self.confirm_story = true;
                cx.notify();
            }
            Act::Wait => {
                let input = agentsi_ui::kit::line("A person or a thing", window, cx);
                self._subscriptions.push(cx.subscribe(
                    &input,
                    |this, input, e: &InputEvent, cx| {
                        if let InputEvent::PressEnter { .. } = e {
                            let target = input.read(cx).value().trim().to_string();
                            this.wait_on(target, cx);
                        }
                    },
                ));
                let focus = input.focus_handle(cx);
                window.defer(cx, move |window, cx| window.focus(&focus, cx));
                self.waiting = Some(input);
                cx.notify();
            }
        }
    }

    fn wait_on(&mut self, target: String, cx: &mut Context<Self>) {
        if target.is_empty() {
            self.flash = Some(Flash::Failed(
                "Write who or what the ticket waits on.".into(),
            ));
            cx.notify();
        } else {
            self.apply(Op::Move(TicketState::Waiting, Some(target)), cx);
        }
    }

    pub fn start_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(t) = self.ticket().cloned() else {
            return;
        };
        let title = cx.new(|cx| {
            let mut s = InputState::new(window, cx);
            s.set_value(t.title.clone(), window, cx);
            s
        });
        let body = cx.new(|cx| {
            let mut s = TextareaState::new(window, cx);
            s.set_value(t.body.clone(), window, cx);
            s
        });
        self.edit = Some(Edit {
            title,
            body,
            kind: t.kind,
            assignee: t.assignee.clone().filter(|a| a == "owner" || a == "claude"),
        });
        cx.notify();
    }

    fn save_edit(&mut self, cx: &mut Context<Self>) {
        let Some(e) = self.edit.take() else { return };
        let Some(t) = self.ticket() else { return };
        let title = e.title.read(cx).value().trim().to_string();
        if title.is_empty() {
            self.flash = Some(Flash::Failed("The title cannot be empty.".into()));
            self.edit = Some(e);
            cx.notify();
            return;
        }
        let body = e.body.read(cx).value().to_string();
        let params = TicketUpdateParams {
            product: self.product.clone(),
            id: self.id.clone(),
            title: (title != t.title).then_some(title),
            body: (body != t.body).then_some(body),
            kind: (e.kind != t.kind).then_some(e.kind),
            assignee: (e.assignee != t.assignee).then(|| e.assignee.clone().unwrap_or_default()),
            links: None,
            scope: None,
            objective: None,
            by: owner(),
        };
        let call = self.core.read(cx).link.call::<TicketUpdate>(&params);
        let id = self.id.clone();
        self.send(
            async move {
                call.await
                    .map(|_| format!("Saved {id}."))
                    .map_err(|e| e.to_string())
            }
            .boxed_local(),
            cx,
        );
    }

    fn open_link(&self, link: &Link, cx: &mut Context<Self>) {
        match link_action(&self.product, link) {
            LinkAction::Screen(r) => Nav::open(cx, r),
            LinkAction::Url(u) => cx.open_url(&u),
            LinkAction::Copy(c) => cx.write_to_clipboard(ClipboardItem::new_string(c)),
        }
    }
}

/// The text of the Markdown view: the body, or a line when there is none.
trait BodyText {
    fn markdown_body(&self) -> String;
}

impl BodyText for agentsi_proto::ticket_api::TicketGetResult {
    fn markdown_body(&self) -> String {
        if self.ticket.body.trim().is_empty() {
            "_No text._".into()
        } else {
            self.ticket.body.clone()
        }
    }
}

fn act_label(act: Act) -> &'static str {
    match act {
        Act::Done => "Done",
        Act::Wait => "Wait",
        Act::Drop => "Drop",
        Act::Reopen => "Reopen",
        Act::PromoteStory => "Promote to story",
        Act::PromoteDecision => "Promote to decision",
    }
}

/// The line that says what the last write did.
pub fn flash_note(flash: &Flash) -> Text {
    match flash {
        Flash::Done(m) => Text::ui(m.clone()).tone(Tone::Ok),
        Flash::Failed(m) => Text::ui(m.clone()).tone(Tone::Danger),
    }
}

fn state_word(t: &Ticket) -> String {
    match (&t.state, &t.waiting_on) {
        (TicketState::Waiting, Some(w)) => format!("waiting on {w}"),
        (state, _) => state.as_str().into(),
    }
}

fn state_tone(state: TicketState) -> Tone {
    match state {
        TicketState::Waiting => Tone::Warn,
        TicketState::Done => Tone::Ok,
        TicketState::Open | TicketState::Dropped => Tone::Quiet,
    }
}

impl TicketScreen {
    fn actions(&self, t: &Ticket, cx: &mut Context<Self>) -> Div {
        let busy = self.busy;
        let entity = cx.entity();
        let buttons = [
            Act::Done,
            Act::Wait,
            Act::Drop,
            Act::Reopen,
            Act::PromoteStory,
            Act::PromoteDecision,
        ];
        layout::line(Gap::Small)
            .children(
                buttons
                    .into_iter()
                    .filter(|a| allowed(t.state, *a))
                    .map(|a| {
                        let id = ("ticket-act", a as usize);
                        let b = match a {
                            Act::Done => Button::primary(id, act_label(a)),
                            Act::Drop => Button::danger(id, act_label(a)),
                            _ => Button::secondary(id, act_label(a)),
                        };
                        let entity = entity.clone();
                        b.disabled(busy).on_press(move |window, cx| {
                            entity.update(cx, |this, cx| this.act(a, window, cx))
                        })
                    }),
            )
            .child(
                Button::secondary("ticket-edit", "Edit")
                    .disabled(busy || self.edit.is_some())
                    .on_press(move |window, cx| {
                        entity.update(cx, |this, cx| this.start_edit(window, cx))
                    }),
            )
    }

    fn wait_line(&self, input: &Line, cx: &mut Context<Self>) -> Div {
        let entity = cx.entity();
        let (go, cancel, value) = (entity.clone(), entity, input.clone());
        layout::column(Gap::Small)
            .child(
                Field::line("ticket-wait", "Waiting on", input).on_cancel(move |_, cx| {
                    cancel.update(cx, |this, cx| {
                        this.waiting = None;
                        cx.notify();
                    })
                }),
            )
            .child(layout::line(Gap::Small).child(
                Button::primary("ticket-wait-go", "Wait").on_press(move |_, cx| {
                    let target = value.read(cx).value().trim().to_string();
                    go.update(cx, |this, cx| this.wait_on(target, cx));
                }),
            ))
    }

    fn details(&self, t: &Ticket) -> Section {
        let mut s = Section::new("Details")
            .fact(
                "Assignee",
                t.assignee.clone().unwrap_or_else(|| "none".into()),
            )
            .fact("Author", who(&t.author))
            .fact("Last write", who(&t.updated_by));
        if let Some(on) = t
            .waiting_on
            .as_ref()
            .filter(|_| t.state == TicketState::Waiting)
        {
            s = s.fact("Waiting on", on.clone());
        }
        if let Some(scope) = &t.scope {
            s = s.fact("Scope", scope.clone());
        }
        if let Some(objective) = &t.objective {
            s = s.fact("Objective", objective.clone());
        }
        s = s
            .fact("Created", moment(&t.created_at))
            .fact("Updated", moment(&t.updated_at));
        if let Some(closed) = &t.closed_at {
            s = s.fact("Closed", moment(closed));
        }
        s
    }

    fn links(&self, t: &Ticket, cx: &mut Context<Self>) -> Option<Section> {
        if t.links.is_empty() {
            return None;
        }
        let entity = cx.entity();
        Some(
            Section::new("Links")
                .count(t.links.len())
                .child(
                    layout::line(Gap::Small).children(t.links.iter().enumerate().map(|(i, l)| {
                        let (link, entity) = (l.clone(), entity.clone());
                        Button::quiet(
                            ("ticket-link", i),
                            format!("{} {}", l.kind.as_str(), l.reference),
                        )
                        .on_press(move |_, cx| {
                            entity.update(cx, |this, cx| this.open_link(&link, cx))
                        })
                    })),
                ),
        )
    }

    fn edit_form(&self, e: &Edit, cx: &mut Context<Self>) -> Div {
        let entity = cx.entity();
        let kinds = TicketKind::ALL;
        let chosen = kinds.iter().position(|k| *k == e.kind).unwrap_or(0);
        let who = [None, Some("owner"), Some("claude")];
        let assigned = who
            .iter()
            .position(|a| *a == e.assignee.as_deref())
            .unwrap_or(0);
        let (kind, assignee, save, cancel, escape) = (
            entity.clone(),
            entity.clone(),
            entity.clone(),
            entity.clone(),
            entity,
        );
        let drop_edit = |entity: Entity<Self>| {
            move |_: &mut Window, cx: &mut App| {
                entity.update(cx, |this, cx| {
                    this.edit = None;
                    cx.notify();
                })
            }
        };
        layout::column(Gap::Medium)
            .child(Field::line("ticket-edit-title", "Title", &e.title).on_cancel(drop_edit(escape)))
            .child(Field::area("ticket-edit-body", "Text", &e.body))
            .child(Choice::one_of(
                "ticket-edit-kind",
                "Kind",
                kinds.map(|k| k.as_str()),
                chosen,
                move |i, _, cx| {
                    kind.update(cx, |this, cx| {
                        if let (Some(e), Some(k)) = (&mut this.edit, kinds.get(i)) {
                            e.kind = *k;
                        }
                        cx.notify();
                    })
                },
            ))
            .child(Choice::one_of(
                "ticket-edit-who",
                "Assignee",
                ["Unassigned", "owner", "claude"],
                assigned,
                move |i, _, cx| {
                    assignee.update(cx, |this, cx| {
                        if let (Some(e), Some(a)) = (&mut this.edit, who.get(i)) {
                            e.assignee = a.map(String::from);
                        }
                        cx.notify();
                    })
                },
            ))
            .child(
                layout::line(Gap::Small)
                    .child(
                        Button::primary("ticket-save", "Save")
                            .disabled(self.busy)
                            .on_press(move |_, cx| save.update(cx, |this, cx| this.save_edit(cx))),
                    )
                    .child(
                        Button::secondary("ticket-edit-cancel", "Cancel")
                            .on_press(drop_edit(cancel)),
                    ),
            )
    }

    /// Promote to story costs money, so it asks first.
    fn story_dialog(&self, cx: &mut Context<Self>) -> Dialog {
        let entity = cx.entity();
        let (go, cancel, close) = (entity.clone(), entity.clone(), entity);
        let stop = |entity: Entity<Self>| {
            move |_: &mut Window, cx: &mut App| {
                entity.update(cx, |this, cx| {
                    this.confirm_story = false;
                    cx.notify();
                })
            }
        };
        Dialog::new(
            "ticket-story",
            format!("Promote {} to a story", self.id),
            self.confirm_story,
        )
        .text(
            "The PM shapes a story from the title and the text, which costs money. \
             The ticket becomes done.",
        )
        .action(Button::secondary("ticket-story-cancel", "Cancel").on_press(stop(cancel)))
        .action(
            Button::primary("ticket-story-confirm", "Promote").on_press(move |_, cx| {
                go.update(cx, |this, cx| this.apply(Op::Promote(PromoteTo::Story), cx))
            }),
        )
        .on_close(stop(close))
    }

    fn page(&self, t: &Ticket, cx: &mut Context<Self>) -> Div {
        let entity = cx.entity();
        let body = match &self.page {
            _ if self.edit.is_some() => None,
            _ if t.body.trim().is_empty() => Some(
                detail::empty(
                    "This ticket has no text.",
                    Button::secondary("ticket-write", "Write the text").on_press(
                        move |window, cx| entity.update(cx, |this, cx| this.start_edit(window, cx)),
                    ),
                )
                .into_any_element(),
            ),
            Some(page) => Some(detail::markdown(page).into_any_element()),
            None => None,
        };
        layout::column(Gap::Wide)
            .child(
                layout::column(Gap::Small)
                    .child(Text::title(t.title.clone()))
                    .child(
                        layout::line(Gap::Small)
                            .child(Text::mono(t.id.clone()))
                            .child(Badge::new(t.kind.as_str()))
                            .child(Badge::new(state_word(t)).tone(state_tone(t.state))),
                    ),
            )
            .child(self.actions(t, cx))
            .children(self.waiting.as_ref().map(|input| self.wait_line(input, cx)))
            .children(self.flash.as_ref().map(flash_note))
            .children(self.edit.as_ref().map(|e| self.edit_form(e, cx)))
            .child(self.details(t))
            .children(self.links(t, cx))
            .children(body.map(|body| Section::new("Text").child(body)))
    }
}

impl Render for TicketScreen {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let menu = self.ticket().map(|t| {
            Target::Ticket(
                ProductRef {
                    id: self.product.clone(),
                },
                t.id.clone(),
                t.state,
            )
        });
        let entity = cx.entity();
        let retry =
            move |_: &mut Window, cx: &mut App| entity.update(cx, |this, cx| this.reload(cx));
        let root = detail::frame()
            .track_focus(&self.focus)
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |_, e: &MouseDownEvent, _, cx| {
                    if let Some(target) = &menu {
                        menus::request(cx, target.clone(), e.position);
                    }
                }),
            )
            .child(Header::new(format!("Ticket {}", self.id)));
        let Some(t) = self.data.value() else {
            return root.child(detail::not_loaded(&self.data, "the ticket", retry));
        };
        let stale = detail::stale(&self.data, &self.core, cx, retry);
        let page = self.page(t, cx);
        root.children(stale.map(|n| layout::inset().child(n)))
            .child(detail::body("ticket-scroll", "Ticket", page))
            .child(self.story_dialog(cx))
    }
}

#[cfg(test)]
mod tests {
    // No glob import: `super` brings `gpui::test` in as `test`, and `#[test]` then loops.
    use super::{
        Act, Author, AuthorBy, Link, LinkAction, LinkType, Op, PromoteTo, ScreenRequest,
        TicketState, allowed, link_action, owner, who,
    };

    fn link(kind: LinkType, r: &str) -> Link {
        Link {
            kind,
            reference: r.into(),
        }
    }

    #[test]
    fn the_move_table_decides_which_actions_are_on() {
        use Act::*;
        let on = |s| {
            [Done, Wait, Drop, Reopen, PromoteStory, PromoteDecision]
                .into_iter()
                .filter(|a| allowed(s, *a))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            on(TicketState::Open),
            [Done, Wait, Drop, PromoteStory, PromoteDecision]
        );
        assert_eq!(
            on(TicketState::Waiting),
            [Done, Drop, Reopen, PromoteStory, PromoteDecision]
        );
        assert_eq!(on(TicketState::Done), [Reopen]);
        assert_eq!(on(TicketState::Dropped), [Reopen]);
    }

    #[test]
    fn a_link_opens_its_screen_the_browser_or_the_clipboard() {
        assert_eq!(
            link_action("demo", &link(LinkType::Story, "S014")),
            LinkAction::Screen(ScreenRequest::story("demo", "S014"))
        );
        assert_eq!(
            link_action("demo", &link(LinkType::Priority, "m1#2")),
            LinkAction::Screen(ScreenRequest::minute("demo", "m1"))
        );
        assert_eq!(
            link_action("demo", &link(LinkType::Ticket, "C007")),
            LinkAction::Screen(ScreenRequest::ticket("demo", "C007"))
        );
        assert_eq!(
            link_action("demo", &link(LinkType::Decision, "42")),
            LinkAction::Screen(ScreenRequest::desk("demo"))
        );
        assert_eq!(
            link_action("demo", &link(LinkType::Url, "https://x.dev")),
            LinkAction::Url("https://x.dev".into())
        );
        assert_eq!(
            link_action("demo", &link(LinkType::Commit, "1a2b3c4")),
            LinkAction::Copy("1a2b3c4".into())
        );
    }

    #[test]
    fn a_writer_shows_its_kind_and_its_id() {
        assert_eq!(who(&owner()), "owner");
        let s = Author {
            by: AuthorBy::Session,
            id: "3f2a".into(),
        };
        assert_eq!(who(&s), "session 3f2a");
    }

    use crate::link::Link as CoreLink;
    use crate::screens::detail::Fetch;
    use agentsi_proto::ticket_api::Ticket;
    use gpui::TestAppContext;
    use gpui_kit::AppContext as _;
    use std::sync::Arc;

    fn sent(other: &mut std::os::unix::net::UnixStream) -> Option<serde_json::Value> {
        other.set_nonblocking(true).unwrap();
        let frame = agentsi_proto::frame::read_frame(other).ok().flatten()?;
        serde_json::from_slice(&frame.payload).ok()
    }

    fn ticket(state: &str) -> Ticket {
        serde_json::from_value(serde_json::json!({
            "product": "demo", "id": "C001", "scope": null, "kind": "todo", "state": state,
            "title": "Install the bundle", "body": "Steps\n\n- one", "waiting_on": null,
            "assignee": "claude", "author": {"by": "session", "id": "3f2a"},
            "updated_by": {"by": "owner", "id": "Matias"},
            "links": [{"type": "story", "ref": "S014"}], "objective": null,
            "created_at": "2026-11-09T10:00:00.000Z", "updated_at": "2026-11-09T11:00:00.000Z",
            "closed_at": null
        }))
        .unwrap()
    }

    #[gpui::test]
    fn the_screen_draws_each_state_and_its_actions_send_the_writes_as_the_owner(
        cx: &mut TestAppContext,
    ) {
        cx.update(agentsi_ui::init);
        let (end, mut other) = std::os::unix::net::UnixStream::pair().unwrap();
        let core = cx.new(|_| crate::model::CoreState::new(Arc::new(CoreLink::for_tests(end))));
        let (screen, cx) = cx.add_window_view(|_, cx| {
            super::TicketScreen::new("demo".into(), "C001".into(), core, cx)
        });
        let read = sent(&mut other).unwrap();
        assert_eq!(read["method"], "ticket.get");
        assert_eq!(read["params"]["id"], "C001");
        for result in [
            None,
            Some(Err("gone".to_string())),
            Some(Ok(ticket("open"))),
            Some(Ok(ticket("waiting"))),
            Some(Ok(ticket("done"))),
            Some(Err("gone".to_string())),
        ] {
            screen.update(cx, |s, cx| {
                if let Some(result) = result {
                    s.data.settle(result);
                }
                cx.notify();
            });
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }
        assert!(
            screen.read_with(cx, |s, _| s.ticket().is_some()),
            "a failed reload keeps the old ticket"
        );
        screen.update(cx, |s, _| s.data.settle(Ok(ticket("open"))));
        // Promote to story spends money: it asks and sends nothing before the Confirm.
        screen.update_in(cx, |s, window, cx| s.act(Act::PromoteStory, window, cx));
        assert!(sent(&mut other).is_none());
        screen.update(cx, |s, cx| s.apply(Op::Promote(PromoteTo::Story), cx));
        let promote = sent(&mut other).expect("a request");
        assert_eq!(promote["method"], "ticket.promote");
        assert_eq!(promote["params"]["to"], "story");
        assert_eq!(promote["params"]["by"]["by"], "owner");
        // Drop is not on for a done ticket: the action sends nothing.
        screen.update(cx, |s, _| {
            s.busy = false;
            s.data = Fetch::default();
            s.data.settle(Ok(ticket("done")));
        });
        screen.update_in(cx, |s, window, cx| s.act(Act::Drop, window, cx));
        assert!(sent(&mut other).is_none());
        screen.update_in(cx, |s, window, cx| s.act(Act::Reopen, window, cx));
        let reopen = sent(&mut other).expect("a request");
        assert_eq!(reopen["method"], "ticket.move");
        assert_eq!(reopen["params"]["state"], "open");
    }

    #[test]
    #[ignore = "writes images"]
    fn shots_of_work_ticket() {
        fn view(
            data: Vec<Result<Ticket, String>>,
            then: impl FnOnce(
                &mut super::TicketScreen,
                &mut gpui_kit::Window,
                &mut gpui_kit::Context<super::TicketScreen>,
            ),
            window: &mut gpui_kit::Window,
            cx: &mut gpui_kit::App,
        ) -> (gpui_kit::AnyView, std::os::unix::net::UnixStream) {
            let (core, end) = crate::shots::core(cx);
            let screen =
                cx.new(|cx| super::TicketScreen::new("demo".into(), "C001".into(), core, cx));
            screen.update(cx, |s, cx| {
                for d in data {
                    if let Ok(t) = &d {
                        let body = t.body.clone();
                        s.page = Some(cx.new(|cx| {
                            gpui_kit::component::text::TextViewState::markdown(&body, cx)
                        }));
                    }
                    s.data.settle(d);
                }
                then(s, window, cx);
            });
            (screen.into(), end)
        }
        let long = || {
            let mut t = ticket("waiting");
            t.title = "Install the bundle on each machine of the team before the release".into();
            t.waiting_on = Some("an answer from the owner".into());
            t.body = "Steps to take:\n\n- one\n- two\n\n```sh\nmake install && make check --all-of-the-targets\n```\n\n"
                .to_string()
                + &"A long paragraph that wraps in a narrow panel. ".repeat(20);
            t
        };
        crate::shots::take("ticket", |w, cx| {
            view(vec![Ok(long())], |_, _, _| {}, w, cx)
        });
        crate::shots::take("ticket-empty", |w, cx| {
            let mut t = ticket("open");
            t.body = String::new();
            view(vec![Ok(t)], |_, _, _| {}, w, cx)
        });
        crate::shots::take("ticket-error", |w, cx| {
            view(vec![Err("No ticket C001.".into())], |_, _, _| {}, w, cx)
        });
        crate::shots::take("ticket-stale", |w, cx| {
            view(
                vec![Ok(ticket("done")), Err("The core did not answer.".into())],
                |_, _, _| {},
                w,
                cx,
            )
        });
        crate::shots::take("ticket-edit", |w, cx| {
            view(
                vec![Ok(ticket("open"))],
                |s, w, cx| s.start_edit(w, cx),
                w,
                cx,
            )
        });
        crate::shots::take("ticket-confirm", |w, cx| {
            view(
                vec![Ok(ticket("open"))],
                |s, w, cx| s.act(Act::PromoteStory, w, cx),
                w,
                cx,
            )
        });
    }
}
