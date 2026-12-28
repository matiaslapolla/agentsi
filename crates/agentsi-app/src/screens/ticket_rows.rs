//! The filters and the words of the ticket and story lists, and the old rows that the front desk
//! still draws. The Tickets and Stories screens draw their own rows with the kit, so the old rows
//! go when the desk moves.
//!
//! At each width an old row keeps its title on one line with an ellipsis. When the row has no
//! room, the meta goes first, then the tags, so that the title keeps at least `TITLE_MIN`
//! characters.

use std::cell::Cell;
use std::rc::Rc;

use agentsi_proto::story_api::Story;
use agentsi_proto::ticket_api::{AuthorBy, Ticket, TicketKind, TicketState};
use agentsi_ui::components::{ListRow, Tag, neutral_tag, status_tag};
use agentsi_ui::tokens::{Status, control, size, space};
use gpui_kit::*;

use crate::format;

/// A done ticket stays on the list this long.
const DONE_DAYS: i64 = 14;
const DAY: i64 = 86_400;

/// Which states the list shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StateFilter {
    /// Open, Waiting, and Done of the last 14 days.
    #[default]
    Active,
    Only(TicketState),
}

impl StateFilter {
    pub fn next(self) -> StateFilter {
        match self {
            StateFilter::Active => StateFilter::Only(TicketState::Open),
            StateFilter::Only(TicketState::Open) => StateFilter::Only(TicketState::Waiting),
            StateFilter::Only(TicketState::Waiting) => StateFilter::Only(TicketState::Done),
            StateFilter::Only(TicketState::Done) => StateFilter::Only(TicketState::Dropped),
            StateFilter::Only(TicketState::Dropped) => StateFilter::Active,
        }
    }

    pub fn label(self) -> String {
        match self {
            StateFilter::Active => "State: active".into(),
            StateFilter::Only(s) => format!("State: {}", s.as_str()),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filters {
    pub kind: Option<TicketKind>,
    pub state: StateFilter,
    pub assignee: Option<String>,
    pub author: Option<AuthorBy>,
}

/// The groups of the list, each with the indexes of its tickets, in the order of the list.
/// A group with no ticket is left out.
pub fn visible(tickets: &[Ticket], f: &Filters, now: i64) -> Vec<(TicketState, Vec<usize>)> {
    TicketState::ALL
        .into_iter()
        .filter_map(|state| {
            let rows: Vec<usize> = tickets
                .iter()
                .enumerate()
                .filter(|(_, t)| t.state == state)
                .filter(|(_, t)| match f.state {
                    StateFilter::Active => match state {
                        TicketState::Dropped => false,
                        TicketState::Done => t
                            .closed_at
                            .as_deref()
                            .or(Some(&t.updated_at))
                            .and_then(format::unix_secs)
                            .is_none_or(|c| c >= now - DONE_DAYS * DAY),
                        _ => true,
                    },
                    StateFilter::Only(only) => only == state,
                })
                .filter(|(_, t)| f.kind.is_none_or(|k| t.kind == k))
                .filter(|(_, t)| {
                    f.assignee
                        .as_ref()
                        .is_none_or(|a| t.assignee.as_ref() == Some(a))
                })
                .filter(|(_, t)| f.author.is_none_or(|a| t.author.by == a))
                .map(|(i, _)| i)
                .collect();
            (!rows.is_empty()).then_some((state, rows))
        })
        .collect()
}

/// The line under the title of a row: id, author, assignee, link count and age.
pub fn meta(t: &Ticket, now: i64) -> String {
    let mut parts = vec![
        t.id.clone(),
        format!("by {}", super::ticket::who(&t.author)),
    ];
    if let Some(a) = &t.assignee {
        parts.push(format!("for {a}"));
    }
    if !t.links.is_empty() {
        parts.push(format!(
            "{} link{}",
            t.links.len(),
            if t.links.len() == 1 { "" } else { "s" }
        ));
    }
    parts.push(format::ago(&t.updated_at, now));
    parts.join(" · ")
}

fn kind_tag(kind: TicketKind) -> Tag {
    neutral_tag(kind.as_str())
}

/// The tag of the state of a ticket, with the wait target while it waits.
fn state_tag(t: &Ticket) -> Tag {
    match t.state {
        TicketState::Open => status_tag("open", Status::Info),
        TicketState::Waiting => status_tag(
            match &t.waiting_on {
                Some(w) => format!("waiting on {w}"),
                None => "waiting".into(),
            },
            Status::Warn,
        ),
        TicketState::Done => status_tag("done", Status::Ok),
        TicketState::Dropped => neutral_tag("dropped"),
    }
}

/// Where a story is, in words: its session state while it has a session, else its status or
/// approval. A story that the owner rejected has the status `discarded`.
pub fn story_state(s: &Story) -> String {
    if let Some(session) = &s.session {
        return format!("session {}", session.state);
    }
    match (s.status.as_str(), s.approval.as_str()) {
        ("implemented", _) => "implemented".into(),
        ("discarded", _) => "rejected".into(),
        (_, "approved") => "approved".into(),
        (_, "changes_requested") => "changes requested".into(),
        (_, approval) => approval.into(),
    }
}

/// The tag of a story on the front desk.
pub fn story_tag(s: &Story) -> Tag {
    let status = match (&s.session, s.status.as_str(), s.approval.as_str()) {
        (Some(x), ..) if x.state == "ready" => Some(Status::Ok),
        (Some(x), ..) if x.state == "failed" => Some(Status::Danger),
        (Some(_), ..) => Some(Status::Info),
        (None, "implemented", _) => Some(Status::Ok),
        (None, "discarded", _) => None,
        (None, _, "approved") => Some(Status::Info),
        (None, _, "changes_requested") => Some(Status::Warn),
        (None, ..) => None,
    };
    match status {
        Some(status) => status_tag(story_state(s), status),
        None => neutral_tag(story_state(s)),
    }
}

/// The line under the title of a row: id, type, owner and the archive mark.
pub fn story_meta(s: &Story) -> String {
    let mut parts = vec![
        s.id.clone(),
        s.kind.clone(),
        format!("owner {}", s.owner_role),
    ];
    if s.archived == Some(true) {
        parts.push("archived".into());
    }
    parts.join(" · ")
}

/// The fewest characters of the title that a row keeps beside its tags.
const TITLE_MIN: f32 = 12.;
/// The meta shows only when its line holds this many characters.
const META_MIN: f32 = 24.;
/// The width of an average character, as a part of the text size.
const CHAR_EM: f32 = 0.6;

/// The parts of a row that its width leaves room for. The title always shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fit {
    pub meta: bool,
    pub tags: bool,
}

impl Fit {
    pub const ALL: Fit = Fit {
        meta: true,
        tags: true,
    };
}

/// The parts of a row `width` px wide: the meta goes first, then the tags.
pub fn fit(width: Pixels) -> Fit {
    let text = f32::from(width) - 2. * f32::from(space(4));
    let beside_tags = text - f32::from(space(3)) - f32::from(control::TRAILING_MAX);
    let tags = beside_tags >= TITLE_MIN * CHAR_EM * f32::from(size::sm());
    let meta = tags && beside_tags >= META_MIN * CHAR_EM * f32::from(size::xs());
    Fit { meta, tags }
}

/// The width that a list of rows had in its last frame. Until the first frame the rows show
/// all their parts.
#[derive(Clone, Default)]
pub struct RowWidth(Rc<Cell<Option<Pixels>>>);

impl RowWidth {
    pub fn fit(&self) -> Fit {
        self.0.get().map_or(Fit::ALL, fit)
    }

    /// A canvas over the list that notes its width. When the fit changes, `view` draws again
    /// after this frame: a view cannot be marked dirty while it draws.
    pub fn probe(&self, view: EntityId) -> impl IntoElement {
        let width = self.0.clone();
        canvas(
            move |bounds, _, cx| {
                let before = width.get().map_or(Fit::ALL, fit);
                width.set(Some(bounds.size.width));
                if fit(bounds.size.width) != before {
                    cx.defer(move |cx| cx.notify(view));
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }
}

/// The row of a ticket: its title, and its meta and tags as `fit` leaves room for them.
pub fn ticket_row(id: impl Into<ElementId>, t: &Ticket, now: i64, fit: Fit) -> ListRow {
    let row = ListRow::new(id, t.title.clone());
    let row = if fit.meta {
        row.meta(meta(t, now))
    } else {
        row
    };
    if !fit.tags {
        return row;
    }
    let tags = format!("ticket-tags:{}", t.id);
    row.trailing(
        div()
            .debug_selector(move || tags)
            .flex()
            .min_w_0()
            .gap(space(2))
            .child(kind_tag(t.kind))
            .child(state_tag(t)),
    )
}

#[cfg(test)]
pub(crate) mod tests {
    // No glob import: `super` brings `gpui::test` in as `test`, and `#[test]` then loops.
    use super::{
        AuthorBy, Filters, Fit, RowWidth, StateFilter, Ticket, TicketKind, TicketState, fit,
        format, meta, story_meta, story_tag, ticket_row, visible,
    };
    use agentsi_proto::story_api::Story;
    use agentsi_ui::tokens::control;
    use gpui::{Pixels, TestAppContext, VisualTestContext};
    use gpui_kit::{Context, IntoElement, ParentElement as _, Render, Styled as _, Window, div};
    use serde_json::json;

    fn ticket(id: &str, state: &str, kind: &str, closed: Option<&str>, by: &str) -> Ticket {
        serde_json::from_value(json!({
            "product": "demo", "id": id, "scope": null, "kind": kind, "state": state,
            "title": format!("Title {id}"), "body": "", "waiting_on": null, "assignee": null,
            "author": {"by": by, "id": ""}, "updated_by": {"by": by, "id": ""},
            "links": [], "objective": null,
            "created_at": "2026-11-01T10:00:00.000Z", "updated_at": "2026-11-09T10:00:00.000Z",
            "closed_at": closed
        }))
        .unwrap()
    }

    fn now() -> i64 {
        format::unix_secs("2026-11-09T12:00:00.000Z").unwrap()
    }

    pub(crate) fn all() -> Vec<Ticket> {
        vec![
            ticket("C001", "open", "todo", None, "owner"),
            ticket("C002", "waiting", "question", None, "session"),
            ticket(
                "C003",
                "done",
                "note",
                Some("2026-11-05T10:00:00.000Z"),
                "owner",
            ),
            ticket(
                "C004",
                "done",
                "note",
                Some("2026-10-01T10:00:00.000Z"),
                "owner",
            ),
            ticket(
                "C005",
                "dropped",
                "note",
                Some("2026-11-08T10:00:00.000Z"),
                "owner",
            ),
        ]
    }

    #[test]
    fn the_default_list_hides_old_done_and_dropped_tickets() {
        let groups = visible(&all(), &Filters::default(), now());
        assert_eq!(
            groups,
            vec![
                (TicketState::Open, vec![0]),
                (TicketState::Waiting, vec![1]),
                (TicketState::Done, vec![2]),
            ]
        );
    }

    #[test]
    fn a_state_filter_shows_that_state_only_and_dropped_has_its_filter() {
        let f = |state| Filters {
            state: StateFilter::Only(state),
            ..Filters::default()
        };
        assert_eq!(
            visible(&all(), &f(TicketState::Dropped), now()),
            vec![(TicketState::Dropped, vec![4])]
        );
        assert_eq!(
            visible(&all(), &f(TicketState::Done), now()),
            vec![(TicketState::Done, vec![2, 3])]
        );
    }

    #[test]
    fn the_filters_by_kind_assignee_and_author_narrow_the_list() {
        let by_kind = Filters {
            kind: Some(TicketKind::Question),
            ..Filters::default()
        };
        assert_eq!(
            visible(&all(), &by_kind, now()),
            vec![(TicketState::Waiting, vec![1])]
        );
        let by_author = Filters {
            author: Some(AuthorBy::Session),
            ..Filters::default()
        };
        assert_eq!(
            visible(&all(), &by_author, now()),
            vec![(TicketState::Waiting, vec![1])]
        );
        let mut tickets = all();
        tickets[0].assignee = Some("claude".into());
        let by_assignee = Filters {
            assignee: Some("claude".into()),
            ..Filters::default()
        };
        assert_eq!(
            visible(&tickets, &by_assignee, now()),
            vec![(TicketState::Open, vec![0])]
        );
    }

    #[test]
    fn a_row_shows_the_id_the_author_the_assignee_the_links_and_the_age() {
        let mut t = ticket("C001", "open", "todo", None, "session");
        t.author.id = "3f2a".into();
        t.assignee = Some("claude".into());
        t.links.push(agentsi_proto::ticket_api::Link {
            kind: agentsi_proto::ticket_api::LinkType::Commit,
            reference: "1a2b".into(),
        });
        let line = meta(&t, now());
        assert!(
            line.starts_with("C001 · by session 3f2a · for claude · 1 link · "),
            "{line}"
        );
    }

    fn story() -> Story {
        serde_json::from_value(serde_json::json!({
            "id": "S001", "type": "story", "slug": "a", "title": "A", "owner_role": "dev",
            "status": "not_implemented", "approval": "approved", "proposed_by": "pm",
            "created_at": "2026-10-01T10:00:00.000Z", "updated_at": "2026-10-01T10:00:00.000Z"
        }))
        .unwrap()
    }

    #[test]
    fn a_story_row_shows_the_id_the_owner_and_the_archive_mark() {
        let mut s = story();
        assert_eq!(story_meta(&s), "S001 · story · owner dev");
        s.archived = Some(true);
        assert_eq!(story_meta(&s), "S001 · story · owner dev · archived");
        let _ = story_tag(&s);
    }

    #[test]
    fn a_narrower_row_drops_the_meta_first_then_the_tags() {
        let fits: Vec<Fit> = [180., 300., 360., 640.]
            .into_iter()
            .map(|w| fit(Pixels::from(w)))
            .collect();
        assert_eq!(
            fits.iter().map(|f| (f.meta, f.tags)).collect::<Vec<_>>(),
            [(false, false), (false, true), (false, true), (true, true)]
        );
    }

    /// One ticket row in a box of `width` px, as a list draws it.
    struct Probe {
        width: Pixels,
        ticket: Ticket,
        rows: RowWidth,
    }

    impl Render for Probe {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .relative()
                .w(self.width)
                .child(self.rows.probe(cx.entity_id()))
                .child(ticket_row("probe", &self.ticket, now(), self.rows.fit()))
        }
    }

    fn draw(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    #[gpui::test]
    fn a_long_title_stays_on_one_line_inside_its_row_at_three_widths(cx: &mut TestAppContext) {
        cx.update(agentsi_ui::init);
        let mut t = ticket("C001", "waiting", "question", None, "session");
        t.title = "x".repeat(120);
        t.waiting_on = Some("a long answer from the owner".into());
        for width in [f32::from(control::PANE_COLUMN_MIN), 360., 640.] {
            let width = Pixels::from(width);
            let (_, cx) = cx.add_window_view(|_, _| Probe {
                width,
                ticket: t.clone(),
                rows: RowWidth::default(),
            });
            draw(cx);
            draw(cx);
            let row = cx.debug_bounds("list-row:probe").expect("the row is drawn");
            let text = cx
                .debug_bounds("list-row:probe:text")
                .expect("the text is drawn");
            let title = cx.debug_bounds("list-row-title").expect("the title");
            assert!(row.right() <= width, "the row fits at {width:?}");
            for (name, b) in [("text", text), ("title", title)] {
                assert!(
                    b.left() >= row.left() && b.right() <= row.right(),
                    "the {name} {b:?} is inside the row {row:?} at {width:?}"
                );
                assert!(
                    b.top() >= row.top() && b.bottom() <= row.bottom(),
                    "the {name} {b:?} is inside the row {row:?} at {width:?}"
                );
            }
            assert!(
                title.size.height < row.size.height / 1.5,
                "the title is one line at {width:?}"
            );
            match cx.debug_bounds("ticket-tags:C001") {
                Some(tags) => {
                    assert!(
                        !tags.intersects(&text),
                        "the tags overlap the text at {width:?}"
                    );
                    assert!(tags.right() <= row.right(), "the tags fit at {width:?}");
                }
                None => assert!(!fit(width).tags, "the tags show at {width:?}"),
            }
        }
    }
}
