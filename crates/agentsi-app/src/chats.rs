//! The conversations of each project, as the core lists them. `threads.changed` has the whole
//! row, so the app reads the list only at a connection.

use std::collections::BTreeMap;

use agentsi_proto::threads_api::{ThreadState, ThreadView};
use agentsi_ui::kit::Work;

/// The conversations that the app knows, with the archive.
#[derive(Default)]
pub struct Chats(BTreeMap<String, ThreadView>);

impl Chats {
    pub fn replace(&mut self, rows: impl IntoIterator<Item = ThreadView>) {
        self.0 = rows.into_iter().map(|t| (t.id.clone(), t)).collect();
    }

    /// Returns true when the row is new or different.
    pub fn put(&mut self, row: ThreadView) -> bool {
        self.0.insert(row.id.clone(), row.clone()) != Some(row)
    }

    pub fn remove(&mut self, id: &str) -> bool {
        self.0.remove(id).is_some()
    }

    pub fn get(&self, id: &str) -> Option<&ThreadView> {
        self.0.get(id)
    }

    pub fn all(&self) -> impl Iterator<Item = &ThreadView> {
        self.0.values()
    }

    /// The conversations of `product` with the newest message first: the archive, or the others.
    pub fn of(&self, product: &str, archived: bool) -> Vec<&ThreadView> {
        let mut rows: Vec<&ThreadView> = self
            .all()
            .filter(|t| t.product == product && t.archived_at.is_some() == archived)
            .collect();
        rows.sort_by(|a, b| (&b.updated_at, &b.id).cmp(&(&a.updated_at, &a.id)));
        rows
    }
}

/// The name of a conversation. The first message gives it a title.
pub fn title(t: &ThreadView) -> String {
    t.title.clone().unwrap_or_else(|| "New chat".into())
}

/// The state that a row shows. A conversation at rest shows none.
pub fn work(t: &ThreadView) -> Option<Work> {
    if t.permissions > 0 {
        return Some(Work::NeedsYou);
    }
    match t.state {
        ThreadState::Idle => None,
        ThreadState::Waiting
        | ThreadState::Starting
        | ThreadState::Working
        | ThreadState::Stopping => Some(Work::Running),
        ThreadState::Auth => Some(Work::NeedsYou),
        ThreadState::Failed => Some(Work::Failed),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use agentsi_proto::threads_api::ThreadView;
    use serde_json::json;

    use super::{Chats, title};

    pub(crate) fn thread(id: &str, product: &str, state: &str, name: Option<&str>) -> ThreadView {
        serde_json::from_value(json!({
            "id": id, "product": product, "title": name, "state": state,
            "agent": {"id": "pm", "name": "PM", "provider": {"id": "claude", "name": "Claude", "experimental": false},
                "model": null, "effort": null},
            "created_at": "2026-12-28T10:00:00Z", "updated_at": "2026-12-28T10:00:00Z",
            "archived_at": null, "parent": null, "queued": 0, "model": null, "effort": null,
            "permissions": 0, "work": null, "mode": {"now": "read", "can": ["read"], "why": null}}))
        .unwrap()
    }

    #[test]
    fn a_project_lists_its_newest_chat_first_and_the_archive_apart() {
        let mut c = Chats::default();
        let at = |id: &str, time: &str, archived: bool| {
            let mut t = thread(id, "a", "idle", Some(id));
            t.updated_at = time.into();
            t.archived_at = archived.then(|| time.to_string());
            t
        };
        assert!(c.put(at("old", "2026-12-01", false)));
        assert!(!c.put(at("old", "2026-12-01", false)), "the same row");
        c.put(at("new", "2026-12-09", false));
        c.put(at("away", "2026-12-20", true));
        c.put(thread("other", "b", "idle", None));
        let ids = |archived| {
            c.of("a", archived)
                .iter()
                .map(|t| t.id.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(false), ["new", "old"]);
        assert_eq!(ids(true), ["away"]);
        assert_eq!(title(c.get("other").unwrap()), "New chat");
    }
}
