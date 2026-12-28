//! The filters and the words of the ticket and story lists.

use agentsi_proto::story_api::Story;
use agentsi_proto::ticket_api::{AuthorBy, Ticket, TicketKind, TicketState};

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

#[cfg(test)]
pub(crate) mod tests {
    // No glob import: `super` brings `gpui::test` in as `test`, and `#[test]` then loops.
    use super::{
        AuthorBy, Filters, StateFilter, Ticket, TicketKind, TicketState, format, meta, story_meta,
        visible,
    };
    use agentsi_proto::story_api::Story;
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
    }
}
