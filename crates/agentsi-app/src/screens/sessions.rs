//! The sessions of Claude Code and Codex that the owner started outside AgentSI, in the folders
//! of a project. A session goes on as a copy in a terminal of the app, or in itself when the
//! owner says so. What a session says is only text here.

use agentsi_proto::agents_api::ProviderId;
use agentsi_proto::sessions_api::{
    LocalSession, SESSIONS_MAX, SESSIONS_PAGE, SessionsList, SessionsListParams,
    SessionsListResult, SessionsResume, SessionsResumeParams,
};
use agentsi_ui::kit::{
    Button, Gap, Header, Icon, Notice, Row, Rows, Scroller, Text, Tone, Work, layout,
};
use gpui_kit::*;

use super::detail::{self, Fetch, Room};
use super::git::press;
use super::parts::first_screen_ready;
use crate::format;
use crate::model::CoreState;
use crate::nav::Terminals;
use crate::shell::PaneRef;

/// One session: the program and its id.
type Key = (ProviderId, String);

fn key(s: &LocalSession) -> Key {
    (s.provider.id, s.id.clone())
}

pub struct SessionsScreen {
    product: String,
    core: Entity<CoreState>,
    data: Fetch<SessionsListResult>,
    selected: Option<Key>,
    /// More sessions load.
    more: bool,
    /// Why the next page did not come.
    more_failed: Option<String>,
    /// A terminal opens.
    opening: bool,
    refused: Option<String>,
    room: Room,
    focus: FocusHandle,
}

impl SessionsScreen {
    pub fn new(product: String, core: Entity<CoreState>, cx: &mut Context<Self>) -> Self {
        SessionsScreen {
            product,
            core,
            data: Fetch::default(),
            selected: None,
            more: false,
            more_failed: None,
            opening: false,
            refused: None,
            room: Room::default(),
            focus: cx.focus_handle(),
        }
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    /// The core sends no event for these files, so the list reads them each time that it opens.
    pub fn show(&mut self, shown: bool, cx: &mut Context<Self>) {
        if shown {
            self.reload(cx);
        }
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let have = self.data.value().map_or(0, |d| d.sessions.len() as u32);
        self.read(None, have.clamp(SESSIONS_PAGE, SESSIONS_MAX), cx);
    }

    fn read(&mut self, before: Option<String>, limit: u32, cx: &mut Context<Self>) {
        let first = before.is_none();
        let call = self
            .core
            .read(cx)
            .link
            .call::<SessionsList>(&SessionsListParams {
                product: self.product.clone(),
                before,
                limit: Some(limit),
            });
        self.more = !first;
        self.more_failed = None;
        cx.spawn(async move |this, cx| {
            let result = call.await.map_err(|e| e.said());
            let _ = this.update(cx, |this, cx| {
                this.more = false;
                if first {
                    this.listed(result, cx)
                } else {
                    this.added(result, cx)
                }
            });
        })
        .detach();
    }

    pub fn listed(&mut self, result: Result<SessionsListResult, String>, cx: &mut Context<Self>) {
        self.data.settle(result);
        if self.chosen().is_none() {
            self.selected = None;
        }
        first_screen_ready();
        cx.notify();
    }

    /// The next page. One that fails leaves "Show more" as it was.
    fn added(&mut self, result: Result<SessionsListResult, String>, cx: &mut Context<Self>) {
        match (result, self.data.value().cloned()) {
            (Ok(page), Some(mut all)) => {
                let known: Vec<Key> = all.sessions.iter().map(key).collect();
                let new = page.sessions.into_iter();
                all.sessions
                    .extend(new.filter(|s| !known.contains(&key(s))));
                all.next = page.next;
                self.data.settle(Ok(all));
            }
            (Err(e), _) => self.more_failed = Some(e),
            _ => {}
        }
        cx.notify();
    }

    fn chosen(&self) -> Option<&LocalSession> {
        let selected = self.selected.as_ref()?;
        let sessions = &self.data.value()?.sessions;
        sessions.iter().find(|s| key(s) == *selected)
    }

    fn select(&mut self, session: Key, cx: &mut Context<Self>) {
        self.selected = Some(session);
        self.refused = None;
        cx.notify();
    }

    /// Goes on with the chosen session in a new terminal: as a copy, or in the session itself.
    pub fn resume(&mut self, same: bool, cx: &mut Context<Self>) {
        let Some(s) = self.chosen().filter(|s| s.problem.is_none()) else {
            return;
        };
        if self.opening {
            return;
        }
        let params = SessionsResumeParams {
            product: self.product.clone(),
            provider: s.provider.id,
            id: s.id.clone(),
            same,
            cols: None,
            rows: None,
        };
        let core = self.core.clone();
        let call = core.read(cx).link.call::<SessionsResume>(&params);
        self.opening = true;
        self.refused = None;
        cx.spawn(async move |this, cx| {
            let result = call.await;
            let _ = this.update(cx, |this, cx| {
                this.opening = false;
                match result {
                    Ok(info) => {
                        let id = info.id.clone();
                        core.update(cx, |s, cx| {
                            s.put(info);
                            cx.notify();
                        });
                        Terminals::focus(cx, PaneRef { id });
                    }
                    Err(e) => this.refused = Some(e.said()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn row(&self, i: usize, s: &LocalSession, cx: &mut Context<Self>) -> Row {
        let untitled = || "No title".to_string();
        let mut row = Row::new(("session", i), s.title.clone().unwrap_or_else(untitled))
            .selected(self.selected.as_ref() == Some(&key(s)))
            .note(format::when(&s.at));
        row = match &s.problem {
            Some(why) => row
                .icon(Icon::Failed)
                .tone(Tone::Quiet)
                .detail(format!("Cannot be resumed. {why}")),
            None => {
                let mut about = vec![s.provider.name.clone()];
                about.extend(s.branch.clone());
                row.icon(Icon::Terminal).detail(about.join(" · "))
            }
        };
        let k = key(s);
        row.on_open(press(cx, move |this: &mut Self, _, cx| {
            this.select(k.clone(), cx)
        }))
    }

    /// What the owner can do with the chosen session.
    fn chosen_part(&self, cx: &mut Context<Self>) -> Option<Div> {
        let s = self.chosen()?;
        let mut part =
            layout::panel(Gap::Small)
                .flex_none()
                .debug_selector(|| "session-chosen".into())
                .children(self.room.tall().then(|| {
                    Text::ui(s.title.clone().unwrap_or_else(|| "No title".into())).strong()
                }));
        let mut facts = vec![s.provider.name.clone()];
        facts.extend(s.branch.as_ref().map(|b| format!("on {b}")));
        facts.extend(s.folder.as_deref().map(format::short_home));
        part = part.child(Text::meta(facts.join(" · ")));
        if let Some(why) = &s.problem {
            let text = format!("This session cannot be resumed. {why}");
            return Some(part.child(layout::said(Work::Failed, text)));
        }
        let copy = press(cx, |this: &mut Self, _, cx| this.resume(false, cx));
        let same = press(cx, |this: &mut Self, _, cx| this.resume(true, cx));
        Some(
            part.child(
                layout::line(Gap::Small)
                    .child(
                        Button::primary("session-copy", "Resume a copy")
                            .loading(self.opening)
                            .on_press(copy),
                    )
                    .child(
                        Button::secondary("session-same", "Go on in the same session")
                            .disabled(self.opening)
                            .on_press(same),
                    ),
            )
            .child(Text::meta(
                "A copy leaves the session as it is. Close the session in its own terminal before you go on in it.",
            ))
            .children(
                self.refused
                    .clone()
                    .map(|why| layout::said(Work::Failed, why)),
            ),
        )
    }

    fn list(&self, data: &SessionsListResult, cx: &mut Context<Self>) -> Div {
        let mut rows: Vec<Row> = data
            .sessions
            .iter()
            .enumerate()
            .map(|(i, s)| self.row(i, s, cx))
            .collect();
        if let Some(next) = data.next.clone() {
            let row = Row::new("sessions-more", "Show more")
                .icon(Icon::More)
                .loading(self.more)
                .on_open(press(cx, move |this: &mut Self, _, cx| {
                    this.read(Some(next.clone()), SESSIONS_PAGE, cx);
                    cx.notify();
                }));
            rows.push(match &self.more_failed {
                Some(why) => row.detail(format!("They did not load. {why}")),
                None => row,
            });
        }
        let list = Rows::new("sessions", "Local sessions")
            .focus(&self.focus)
            .rows(rows);
        if self.room.tall() {
            layout::rest().child(layout::edge().h_full().child(list.scrolls()))
        } else {
            layout::edge().child(list)
        }
    }
}

impl Render for SessionsScreen {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let again = || press(cx, |this: &mut Self, _, cx| this.reload(cx));
        let refresh = Button::icon(
            "sessions-refresh",
            Icon::TryAgain,
            "Read the sessions again",
        )
        .on_press(again());
        let root = detail::frame()
            .child(self.room.measure(cx.entity_id()))
            .child(Header::new("Local sessions").action(refresh));
        let Some(data) = self.data.value() else {
            let notice = detail::not_loaded(&self.data, "the sessions", again());
            return root.child(layout::rest().track_focus(&self.focus).child(notice));
        };
        let stale = detail::stale(&self.data, &self.core, cx, again());
        let notes = (stale.is_some() || !data.problems.is_empty()).then(|| {
            layout::panel(Gap::Small)
                .flex_none()
                .children(stale)
                .children(
                    data.problems
                        .iter()
                        .map(|p| layout::said(Work::Failed, p.clone())),
                )
        });
        if data.sessions.is_empty() {
            let empty: Notice = detail::empty(
                "No session of Claude Code or Codex is in the folders of this project.",
                Button::secondary("sessions-look", "Look again").on_press(again()),
            );
            return root
                .children(notes)
                .child(layout::rest().track_focus(&self.focus).child(empty));
        }
        let chosen = self.chosen_part(cx);
        let list = self.list(data, cx);
        let chosen = chosen.map(|part| div().flex_none().child(layout::separator()).child(part));
        if self.room.tall() {
            return root.children(notes).child(list).children(chosen);
        }
        // With large text or in a low panel, all of it scrolls. The choice comes first.
        let all = layout::column(Gap::Small)
            .children(chosen)
            .child(list)
            .children(notes);
        root.child(layout::rest().child(Scroller::new("sessions-page", "Local sessions", all)))
    }
}

#[cfg(test)]
mod tests {
    use agentsi_proto::sessions_api::SessionsListResult;
    use gpui::TestAppContext;
    use gpui_kit::component::Root;
    use gpui_kit::{App, AppContext as _};
    use serde_json::{Value, json};

    use super::SessionsScreen;
    use crate::model::test_core::{received, test_core};

    fn session(id: &str, provider: &str, title: Option<&str>, problem: Option<&str>) -> Value {
        let name = if provider == "codex" {
            "OpenAI Codex (Experimental)"
        } else {
            "Claude"
        };
        json!({"id": id, "title": title, "at": "2026-12-22T09:00:00Z",
            "provider": {"id": provider, "name": name, "experimental": provider == "codex"},
            "folder": "/home/ana/code/lumen", "branch": "fix/retry", "problem": problem})
    }

    fn page(sessions: Vec<Value>, next: Option<&str>, problems: &[&str]) -> SessionsListResult {
        serde_json::from_value(json!({"sessions": sessions, "next": next, "problems": problems}))
            .unwrap()
    }

    #[gpui::test]
    fn a_copy_is_the_first_choice_and_a_session_with_a_problem_does_not_run(
        cx: &mut TestAppContext,
    ) {
        let mut t = test_core(cx);
        cx.update(agentsi_ui::init);
        let screen = cx.new(|cx| SessionsScreen::new("demo".into(), t.core.clone(), cx));
        let view = screen.clone();
        // The root gives the Tab key.
        let (_, cx) = cx.add_window_view(|window, cx| Root::new(view, window, cx));
        let all = vec![
            session("a", "claude", Some("Fix the retry"), None),
            session("b", "codex", Some("Try it"), None),
            session("c", "claude", None, Some("Its file is empty.")),
        ];
        screen.update(cx, |s, cx| s.listed(Ok(page(all, Some("p2"), &[])), cx));
        cx.run_until_parked();
        // The refresh button, the list, and then the buttons of the chosen session.
        cx.simulate_keystrokes("tab tab down enter");
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        screen.read_with(cx, |s, _| assert_eq!(s.chosen().unwrap().id, "b"));
        cx.simulate_keystrokes("tab enter");
        // A press on a button ends when the key goes up.
        let keystroke = gpui::Keystroke::parse("enter").unwrap();
        cx.simulate_event(gpui::KeyUpEvent { keystroke });
        cx.run_until_parked();
        let sent = received(&mut t.sent);
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert_eq!(sent[0]["method"], "sessions.resume");
        assert_eq!(
            sent[0]["params"],
            json!({"product": "demo", "provider": "codex", "id": "b", "same": false})
        );
        // While it opens, a second press asks nothing.
        screen.update(cx, |s, cx| s.resume(true, cx));
        assert!(received(&mut t.sent).is_empty());
        screen.update(cx, |s, cx| {
            s.opening = false;
            s.resume(true, cx)
        });
        assert_eq!(received(&mut t.sent)[0]["params"]["same"], true);
        screen.update(cx, |s, cx| {
            s.opening = false;
            s.select(
                (agentsi_proto::agents_api::ProviderId::Claude, "c".into()),
                cx,
            );
            s.resume(false, cx)
        });
        assert!(received(&mut t.sent).is_empty());
    }

    #[gpui::test]
    fn the_next_page_comes_below_and_an_open_list_reads_again(cx: &mut TestAppContext) {
        let mut t = test_core(cx);
        cx.update(agentsi_ui::init);
        let core = t.core.clone();
        let (screen, cx) = cx.add_window_view(|_, cx| SessionsScreen::new("demo".into(), core, cx));
        assert!(received(&mut t.sent).is_empty(), "it reads when it opens");
        screen.update(cx, |s, cx| s.show(true, cx));
        assert_eq!(received(&mut t.sent)[0]["params"]["limit"], 50);
        let one = |id| session(id, "claude", Some(id), None);
        screen.update(cx, |s, cx| {
            s.listed(Ok(page(vec![one("a")], Some("p2"), &[])), cx);
            s.added(Ok(page(vec![one("a"), one("b")], None, &[])), cx);
            let data = s.data.value().unwrap();
            assert_eq!((data.sessions.len(), &data.next), (2, &None));
        });
    }

    #[test]
    #[ignore = "writes images"]
    fn shots_of_sessions() {
        let view = |result: Option<Result<SessionsListResult, String>>,
                    choose: Option<usize>,
                    cx: &mut App| {
            let (core, end) = crate::shots::core(cx);
            let screen = cx.new(|cx| {
                let mut s = SessionsScreen::new("lumen".into(), core, cx);
                if let Some(r) = result {
                    let key = r
                        .as_ref()
                        .ok()
                        .zip(choose)
                        .map(|(r, i)| super::key(&r.sessions[i]));
                    s.listed(r, cx);
                    s.selected = key;
                }
                s
            });
            (screen.into(), end)
        };
        let some = || {
            page(
                vec![
                    session("a", "claude", Some("Fix the retry of the queue"), None),
                    session(
                        "b",
                        "codex",
                        Some(
                            "Why does the nightly export of the invoices of the northern region take four hours",
                        ),
                        None,
                    ),
                    session(
                        "c",
                        "claude",
                        None,
                        Some("Its folder /home/ana/old is not there any more."),
                    ),
                    session(
                        "d",
                        "claude",
                        Some("<a href=\"https://example.com\">Press</a>"),
                        None,
                    ),
                ],
                Some("n"),
                &["AgentSI cannot read the Codex session 0199: Codex compressed its file."],
            )
        };
        crate::shots::take("sessions", |_, cx| view(Some(Ok(some())), Some(1), cx));
        crate::shots::take("sessions-problem", |_, cx| {
            view(Some(Ok(some())), Some(2), cx)
        });
        crate::shots::take("sessions-loading", |_, cx| view(None, None, cx));
        crate::shots::take("sessions-empty", |_, cx| {
            view(Some(Ok(page(vec![], None, &[]))), None, cx)
        });
        crate::shots::take("sessions-failed", |_, cx| {
            view(
                Some(Err("The core did not answer in time.".into())),
                None,
                cx,
            )
        });
    }
}
