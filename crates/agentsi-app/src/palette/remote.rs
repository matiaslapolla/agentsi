//! What the core finds for the search: one call for each group. An answer for an earlier query is
//! dropped, and what an earlier query found stays only while its title has the new words.

use std::time::Duration;

use agentsi_proto::files_api::{FilesFind, FilesFindParams};
use agentsi_proto::search_api::{SearchFind, SearchFindParams, SearchHit, SearchKind};
use agentsi_proto::threads_api::{FoundThread, ThreadsSearch, ThreadsSearchParams};
use gpui_kit::*;

use super::matches;
use crate::link::CallError;
use crate::model::ProductRef;
use crate::shell::Shell;

/// The pause in the typing before the core looks.
pub const FIND_DELAY: Duration = Duration::from_millis(150);
/// The most results of one group.
const LIMIT: u32 = 50;
/// The letters before the core looks in the files: one letter fits nearly each file.
const FILE_LETTERS: usize = 2;

/// What one call found.
#[derive(Debug)]
pub struct Group<T> {
    pub hits: Vec<T>,
    waits: bool,
    error: Option<String>,
}

impl<T> Default for Group<T> {
    fn default() -> Self {
        Group {
            hits: Vec::new(),
            waits: false,
            error: None,
        }
    }
}

impl<T> Group<T> {
    fn ask(&mut self, keep: impl Fn(&T) -> bool) {
        self.hits.retain(keep);
        self.waits = true;
        self.error = None;
    }

    fn take(&mut self, result: Result<Vec<T>, CallError>) {
        self.waits = false;
        match result {
            Ok(hits) => self.hits = hits,
            Err(e) => {
                self.hits.clear();
                self.error = Some(e.to_string());
            }
        }
    }
}

#[derive(Default)]
pub struct Remote {
    pub chats: Group<FoundThread>,
    pub minutes: Group<SearchHit>,
    pub stories: Group<SearchHit>,
    pub tickets: Group<SearchHit>,
    pub files: Group<String>,
    /// The project of the files.
    pub product: Option<ProductRef>,
    /// Counts the queries.
    serial: u64,
    wait: Option<Task<()>>,
}

impl Remote {
    fn hits(&mut self, kind: SearchKind) -> &mut Group<SearchHit> {
        match kind {
            SearchKind::Minutes => &mut self.minutes,
            SearchKind::Story => &mut self.stories,
            SearchKind::Ticket => &mut self.tickets,
        }
    }

    pub fn waits(&self) -> bool {
        self.chats.waits
            || self.minutes.waits
            || self.stories.waits
            || self.tickets.waits
            || self.files.waits
    }

    /// A line for each group that failed.
    pub fn notes(&self) -> Vec<String> {
        [
            ("chats", &self.chats.error),
            ("meetings", &self.minutes.error),
            ("stories", &self.stories.error),
            ("tickets", &self.tickets.error),
            ("files", &self.files.error),
        ]
        .into_iter()
        .filter_map(|(name, e)| Some(format!("The {name} were not searched: {}", e.as_ref()?)))
        .collect()
    }
}

impl Shell {
    /// Asks the core for the query of the open search, after a pause. A new key drops the request
    /// that waits.
    pub(super) fn search_core(&mut self, cx: &mut Context<Self>) {
        let active = self.core.read(cx).active.clone();
        let Some(p) = self.palette.as_mut() else {
            return;
        };
        let query = p.query.trim().to_string();
        let serial = p.remote.serial + 1;
        if query.is_empty() {
            p.remote = Remote {
                serial,
                ..Remote::default()
            };
            return;
        }
        let r = &mut p.remote;
        r.serial = serial;
        let none: &[&str] = &[];
        r.chats
            .ask(|t| matches(t.thread.title.as_deref().unwrap_or_default(), none, &query));
        for kind in SearchKind::ALL {
            r.hits(kind)
                .ask(|h| matches(&h.title, &[h.id.as_str()], &query));
        }
        if r.product != active {
            r.files.hits.clear();
        }
        r.product = active.clone();
        let files = active.filter(|_| query.chars().count() >= FILE_LETTERS);
        if files.is_some() {
            r.files.ask(|path| matches(path, none, &query));
        } else {
            r.files = Group::default();
        }
        r.wait = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FIND_DELAY).await;
            let _ = this.update(cx, |this, cx| this.ask_core(serial, query, files, cx));
        }));
    }

    /// Sends one call for each group. Each answer shows when it comes.
    fn ask_core(
        &self,
        serial: u64,
        query: String,
        files: Option<ProductRef>,
        cx: &mut Context<Self>,
    ) {
        let link = self.core.read(cx).link.clone();
        let chats = link.call::<ThreadsSearch>(&ThreadsSearchParams {
            query: query.clone(),
            product: None,
            limit: Some(LIMIT),
        });
        self.settle(serial, chats, cx, |r, a| r.chats.take(a.map(|a| a.threads)));
        for kind in SearchKind::ALL {
            let call = link.call::<SearchFind>(&SearchFindParams {
                kind,
                query: query.clone(),
                product: None,
                limit: Some(LIMIT),
            });
            self.settle(serial, call, cx, move |r, a| {
                r.hits(kind).take(a.map(|a| a.hits))
            });
        }
        if let Some(product) = files {
            let call = link.call::<FilesFind>(&FilesFindParams {
                product: product.id,
                query,
                limit: Some(LIMIT as usize),
            });
            self.settle(serial, call, cx, |r, a| r.files.take(a.map(|a| a.paths)));
        }
    }

    fn settle<T: 'static>(
        &self,
        serial: u64,
        call: impl Future<Output = Result<T, CallError>> + 'static,
        cx: &mut Context<Self>,
        take: impl FnOnce(&mut Remote, Result<T, CallError>) + 'static,
    ) {
        cx.spawn(async move |this, cx| {
            let answer = call.await;
            let _ = this.update(cx, |this, cx| {
                let open = this.palette.as_mut().map(|p| &mut p.remote);
                if let Some(r) = open.filter(|r| r.serial == serial) {
                    take(r, answer);
                    cx.notify();
                }
            });
        })
        .detach();
    }
}
