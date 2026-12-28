//! The connection of the window: it reads the core when the link comes up, follows its events, and
//! connects again by itself when the link breaks.
//!
//! The window works with no core. Each call then fails at once, the views keep what they have, and
//! a line over the window says that it can be old.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use agentsi_proto::Event as _;
use agentsi_proto::core_api::{Empty, Subscribe, SubscribeParams, Topic};
use agentsi_proto::desk_api::ProductList;
use agentsi_proto::events::{Lagged, ModelsDone, ModelsError};
use agentsi_proto::ops_api::CoreStatus;
use agentsi_proto::settings_api::SettingsChanged;
use agentsi_proto::terminal_api::{Agents, List};
use agentsi_ui::kit::{self, Work};
use futures::StreamExt as _;
use futures::channel::mpsc;
use futures::future::{Either, select};
use gpui_kit::*;

use super::{Persist, Shell, palette_actions};
use crate::connect::{Dial, Dialed, First, LONG_PAUSE, Line, PAUSES};
use crate::link::{CallError, Link, LinkEvent};
use crate::model::{ChatNotice, CoreState, LinkState, read_chats, read_facts, take_event};
use crate::pane::QUITTING;
use crate::screens::parts::first_screen_ready;
use crate::screens::settings::SettingsFeed;
use crate::shelf::Shelf;

/// The topics that the window follows.
const TOPICS: [Topic; 11] = [
    Topic::Triggers,
    Topic::Terminal,
    Topic::Data,
    Topic::Models,
    Topic::Meeting,
    Topic::Voice,
    Topic::Threads,
    Topic::Activity,
    Topic::Git,
    Topic::Files,
    Topic::Settings,
];

/// The state of the connection, for the line over the window.
#[derive(Default)]
pub(super) struct Connection {
    /// "Try again" sends here.
    again: Option<mpsc::UnboundedSender<()>>,
    /// A try runs that the owner asked for.
    pub trying: bool,
    /// When the link broke, as the owner reads it. `None` before the first connection.
    since: Option<String>,
    /// The number of this connection. A read of an earlier one changes nothing.
    serial: u64,
}

type Events = mpsc::UnboundedReceiver<LinkEvent>;

impl Shell {
    /// Keeps the link up, for the life of the window.
    pub(super) fn keep_connected(
        &mut self,
        line: Line,
        feed: Entity<SettingsFeed>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (again, asked) = mpsc::unbounded();
        self.connection.again = Some(again);
        if matches!(line.first, First::Up(_)) {
            self.connected(window, cx);
        }
        cx.spawn_in(window, async move |this, cx| {
            let Line { dial, first } = line;
            let mut asked = asked;
            let mut events = match first {
                First::Up(events) => Some(events),
                First::Wait(answer) => {
                    let dialed = answer
                        .await
                        .unwrap_or_else(|_| Err("The connection to the core stopped.".into()));
                    Self::dialed(&this, dialed, cx)
                }
                First::Failed(why) => {
                    Self::lost(&this, why, cx);
                    None
                }
            };
            loop {
                if let Some(events) = events.take() {
                    let why = Self::follow(&this, &feed, events, cx).await;
                    if QUITTING.load(Ordering::Relaxed) {
                        return;
                    }
                    Self::lost(&this, why, cx);
                }
                let Some(dial) = &dial else {
                    return;
                };
                events = Self::reconnect(&this, dial, &mut asked, cx).await;
                if this.upgrade().is_none() {
                    return;
                }
            }
        })
        .detach();
    }

    /// Takes the events of the core until the link breaks. Gives the reason.
    async fn follow(
        this: &WeakEntity<Self>,
        feed: &Entity<SettingsFeed>,
        mut events: Events,
        cx: &mut AsyncWindowContext,
    ) -> String {
        let Ok(core) = this.read_with(cx, |this, _| this.core.clone()) else {
            return String::new();
        };
        while let Some(event) = events.next().await {
            match event {
                LinkEvent::Notification(n) => {
                    if n.method == SettingsChanged::NAME || n.method == Lagged::NAME {
                        let _ = cx.update(|_, cx| palette_actions::read_settings(&core, cx));
                    }
                    if SettingsFeed::takes(&n) {
                        feed.update(cx, |_, cx| cx.emit(n.clone()));
                    }
                    // The progress of a download goes to the settings only, so no other view
                    // draws. The voice waits for its end.
                    if n.method.starts_with("models.") {
                        crate::model::raise_alerts(&core, &n, cx);
                        if n.method == ModelsDone::NAME || n.method == ModelsError::NAME {
                            core.update(cx, |_, cx| cx.emit(ChatNotice(n)));
                        }
                    } else {
                        take_event(&core, &n, cx);
                    }
                }
                LinkEvent::Lost(why) => return why,
            }
        }
        crate::link::CLOSED.into()
    }

    fn lost(this: &WeakEntity<Self>, why: String, cx: &mut AsyncWindowContext) {
        let _ = this.update(cx, |this, cx| {
            let was_up = this.core.read(cx).is_up();
            if was_up || this.connection.since.is_none() && this.core.read(cx).products_read {
                this.connection.since = Some(crate::format::clock_now());
            }
            this.connection.trying = false;
            this.core.update(cx, |s, cx| {
                s.link = Arc::new(Link::off(&why));
                s.link_state = LinkState::Off(why);
                s.meetings_lost(cx);
                cx.notify();
            });
            // No screen comes, so the start bench must not wait.
            first_screen_ready();
            cx.notify();
        });
    }

    /// Takes the answer of one try.
    fn dialed(
        this: &WeakEntity<Self>,
        dialed: Dialed,
        cx: &mut AsyncWindowContext,
    ) -> Option<Events> {
        match dialed {
            Ok((link, events)) => {
                let up = this.update_in(cx, |this, window, cx| {
                    this.core.update(cx, |s, cx| {
                        s.link = link.clone();
                        s.link_state = LinkState::Connecting;
                        cx.notify();
                    });
                    if let Some(shelf) = cx.try_global::<Shelf>() {
                        shelf.use_link(link);
                    }
                    this.connected(window, cx);
                });
                up.is_ok().then_some(events)
            }
            Err(why) => {
                // The same reason again draws nothing.
                let new = this.read_with(cx, |this, cx| {
                    this.connection.trying
                        || this.core.read(cx).link_state != LinkState::Off(why.clone())
                });
                if new.unwrap_or(false) {
                    Self::lost(this, why, cx);
                }
                None
            }
        }
    }

    /// Tries until a core answers: soon after the break, then every 10 s. It starts a core one
    /// time by itself, and each time that the owner asks.
    async fn reconnect(
        this: &WeakEntity<Self>,
        dial: &Arc<Dial>,
        asked: &mut mpsc::UnboundedReceiver<()>,
        cx: &mut AsyncWindowContext,
    ) -> Option<Events> {
        let first_start = this
            .read_with(cx, |this, _| this.connection.since.is_none())
            .unwrap_or(false);
        // The first start tried to start one already.
        let mut started = first_start;
        let mut tries = 0;
        while this.upgrade().is_some() {
            let pause = PAUSES.get(tries).copied().unwrap_or(LONG_PAUSE);
            let by_owner = Self::pause(pause, asked, cx).await;
            tries += 1;
            let start = by_owner || (!started && tries == PAUSES.len());
            started |= start;
            let answer = dial.dial(start).await;
            let answer =
                answer.unwrap_or_else(|_| Err("The connection to the core stopped.".into()));
            if let Some(events) = Self::dialed(this, answer, cx) {
                return Some(events);
            }
        }
        None
    }

    /// Waits for `pause`, or until the owner asks for a try. True: the owner asked.
    async fn pause(
        pause: Duration,
        asked: &mut mpsc::UnboundedReceiver<()>,
        cx: &mut AsyncWindowContext,
    ) -> bool {
        let timer = cx.background_executor().timer(pause);
        matches!(
            select(asked.next(), timer).await,
            Either::Left((Some(()), _))
        )
    }

    /// "Try again".
    pub(super) fn try_again(&mut self, cx: &mut Context<Self>) {
        if let Some(again) = &self.connection.again {
            self.connection.trying = again.unbounded_send(()).is_ok();
            cx.notify();
        }
    }

    /// The link is up: subscribes and reads the core. The first time, the layout follows. After
    /// that, the window keeps its layout, and only the terminals that are gone leave it.
    fn connected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.connection.trying = false;
        self.connection.since = None;
        self.connection.serial += 1;
        let serial = self.connection.serial;
        let link = self.core.read(cx).link.clone();
        let subscribed = link.call::<Subscribe>(&SubscribeParams {
            topics: TOPICS.to_vec(),
        });
        let products = link.call::<ProductList>(&Empty {});
        let terminals = link.call::<List>(&Empty {});
        let agents = link.call::<Agents>(&Empty {});
        let status = link.call::<CoreStatus>(&Empty {});
        // A core that moves the data at its start gives the settings late.
        let shelf = cx.try_global::<Shelf>().cloned();
        if self.restored || shelf.as_ref().is_some_and(|s| !s.is_loaded()) {
            palette_actions::read_settings(&self.core, cx);
        }
        let ready = shelf.as_ref().map(Shelf::ready);
        let core = self.core.clone();
        // The conversations decide what the centre shows, so the restore waits for them.
        let chats = {
            let core = core.clone();
            cx.spawn(async move |_, cx| read_chats(&core, cx).await)
        };
        cx.spawn_in(window, async move |this, cx| {
            let subscribed = subscribed.await;
            let mut loaded = true;
            if let Some((shelf, ready)) = shelf.zip(ready) {
                ready.await;
                loaded = shelf.is_loaded();
            }
            let products = products.await;
            let terminals = terminals.await;
            let agents = agents.await;
            let current = this.read_with(cx, |this, _| this.connection.serial == serial);
            if !current.unwrap_or(false) {
                return;
            }
            let listed = core.update(cx, |s, cx| {
                // The link broke in the meantime, so what came can be a part.
                if matches!(s.link_state, LinkState::Off(_)) {
                    return false;
                }
                match &subscribed {
                    Ok(_) => {}
                    // A core of another version does not know each topic. The layout stays
                    // until a core accepts the window.
                    Err(CallError::Rpc(e)) => {
                        s.products_error =
                            Some(format!("The core did not accept this window: {e}"));
                        cx.notify();
                        return false;
                    }
                    Err(CallError::Link(_)) => return false,
                }
                s.link_state = LinkState::Up;
                match products {
                    Ok(p) => s.set_products(p.products, cx),
                    Err(e) => s.products_error = Some(format!("The projects were not read: {e}")),
                }
                let listed = match terminals {
                    Ok(t) => {
                        s.set_terminals(t.terminals);
                        if let Ok(a) = agents {
                            s.set_all_agents(a.trees);
                        }
                        true
                    }
                    Err(_) => {
                        s.terminals_unread = true;
                        false
                    }
                };
                cx.notify();
                listed
            });
            chats.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if !loaded && !matches!(this.persist, Persist::None) {
                    // A save would write the default layout over the one of the owner.
                    this.persist = Persist::None;
                    this.failed(
                        "The settings were not read",
                        "The saved layout stays as it is, and this window does not save it.",
                        cx,
                    );
                }
                match (listed, this.restored) {
                    (true, false) => this.restore(window, cx),
                    (true, true) => this.resume(window, cx),
                    (false, _) => first_screen_ready(),
                }
            });
            // What the core found in the data at its start, for example an old file that it could
            // not read.
            if let Ok(status) = status.await {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.news_once(status.updated_data, window, cx)
                });
                core.update(cx, |s, cx| {
                    if s.data_notices != status.notices {
                        s.data_notices = status.notices;
                        cx.notify();
                    }
                });
            }
            read_facts(&core, cx).await;
        })
        .detach();
    }

    /// After a new connection: each terminal attaches again, or leaves when its core ended with
    /// it, and the screens read again.
    fn resume(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut ended = 0;
        for panel in self.terminal_panels() {
            let id = panel.read(cx).id.clone();
            if self.core.read(cx).terminals.contains_key(&id) {
                panel.update(cx, |p, cx| p.attach_again(window, cx));
                continue;
            }
            ended += 1;
            panel.update(cx, |p, _| p.set_ended());
            if let Some(grid) = self.grid_of(panel.entity_id(), cx) {
                let dock = self.grid(&grid, window, cx);
                dock.update(cx, |d, cx| d.remove_panel(panel.clone(), window, cx));
            }
        }
        if ended > 0 {
            let s = if ended == 1 { "" } else { "s" };
            self.notice(
                &format!("{ended} terminal{s} ended when the core of AgentSI stopped."),
                cx,
            );
        }
        self.after_terminals_left(window, cx);
        // A new core asked GitHub nothing yet.
        self.core.update(cx, |s, _| s.github.clear());
        if let Some(p) = self.core.read(cx).active.clone() {
            self.look_at(&p, cx);
        }
        if let Some(git) = self.core.read(cx).git.clone() {
            git.update(cx, |g, cx| g.read_all(cx));
        }
        Self::read_sessions(self.core.clone(), cx);
        // What played and what waited can be over: their events went to no one.
        crate::voice::shared(&self.core, cx).update(cx, |v, cx| v.read(cx));
        crate::verdicts::shared(&self.core, cx).update(cx, |v, cx| v.reread(None, cx));
        self.reload_screens(cx);
        self.grids_changed(cx);
    }

    /// The lines over the window: no core, another version of it, and what it said about the data.
    pub(super) fn bands(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut bands = Vec::new();
        let retry = self.try_button(cx);
        let core = self.core.read(cx);
        // With no data yet, the centre says it.
        if let (LinkState::Off(why), true) = (&core.link_state, core.products_read) {
            let since = self.connection.since.clone().unwrap_or_default();
            bands.push(
                kit::layout::band()
                    .debug_selector(|| "band-off".into())
                    .child(
                        kit::layout::said(
                            Work::Failed,
                            format!(
                                "No connection since {since}. What you see can be old. {}",
                                ended(why)
                            ),
                        )
                        .flex_1(),
                    )
                    .child(retry)
                    .into_any_element(),
            );
        }
        if let Some(note) = core
            .version_note()
            .filter(|_| !matches!(core.link_state, LinkState::Off(_)))
        {
            let me = cx.weak_entity();
            bands.push(
                kit::layout::band()
                    .debug_selector(|| "band-version".into())
                    .child(kit::layout::said(Work::NeedsYou, note).flex_1())
                    .child(
                        kit::Button::secondary("restart-core", "Restart the core")
                            .small()
                            .on_press(move |_, cx| {
                                let _ = me.update(cx, |this, cx| this.ask_restart(cx));
                            }),
                    )
                    .into_any_element(),
            );
        }
        let news: Vec<String> = core
            .data_notices
            .iter()
            .filter(|n| !self.seen_notices.contains(n))
            .cloned()
            .collect();
        for (i, note) in news.into_iter().enumerate() {
            let me = cx.weak_entity();
            let text = note.clone();
            bands.push(
                kit::layout::band()
                    .debug_selector(move || format!("band-data-{i}"))
                    .child(kit::layout::said(Work::NeedsYou, text).flex_1())
                    .child(
                        div()
                            .debug_selector(move || format!("band-data-{i}-close"))
                            .child(
                                kit::Button::icon(("notice-close", i), kit::Icon::Close, "Close")
                                    .small()
                                    .on_press(move |_, cx| {
                                        let _ = me.update(cx, |this, cx| {
                                            this.seen_notices.push(note.clone());
                                            this.schedule_save(cx);
                                            cx.notify();
                                        });
                                    }),
                            ),
                    )
                    .into_any_element(),
            );
        }
        bands
    }

    fn try_button(&self, cx: &mut Context<Self>) -> kit::Button {
        let me = cx.weak_entity();
        kit::Button::secondary("try-again", "Try again")
            .small()
            .loading(self.connection.trying)
            .on_press(move |_, cx| {
                let _ = me.update(cx, |this, cx| this.try_again(cx));
            })
    }

    /// What the centre shows with nothing in it.
    pub(super) fn empty_centre(&self, cx: &mut Context<Self>) -> AnyElement {
        let core: &CoreState = self.core.read(cx);
        let me = cx.weak_entity();
        let notice = match &core.link_state {
            LinkState::Off(why) if !core.products_read => kit::Notice::error(
                "no-core",
                "AgentSI did not start",
                ended(why),
                move |_, cx| {
                    let _ = me.update(cx, |this, cx| this.try_again(cx));
                },
            ),
            _ if self.connection.trying || !core.products_read && core.products_error.is_none() => {
                kit::Notice::loading("starting", "Starting AgentSI")
            }
            _ if !core.products_read => kit::Notice::error(
                "refused",
                "AgentSI did not start",
                ended(core.products_error.as_deref().unwrap_or_default()),
                move |window, cx| {
                    let _ = me.update(cx, |this, cx| this.connected(window, cx));
                },
            ),
            _ if core.products.is_empty() => kit::Notice::empty(
                "first",
                "A project is a folder on this computer. Add one to start.",
                kit::Button::primary("first-project", "Add a project").on_press(
                    move |window, cx| {
                        let _ = me.update(cx, |this, cx| this.add_project(window, cx));
                    },
                ),
            ),
            _ => kit::Notice::empty(
                "nothing",
                "Nothing is open.",
                kit::Button::primary("nothing-chat", "Open the newest chat").on_press(
                    move |window, cx| {
                        let _ = me.update(cx, |this, cx| {
                            if let Some(p) = this.core.read(cx).active.clone() {
                                this.open_desk(&p, window, cx)
                            } else {
                                this.select_nth(0, window, cx)
                            }
                        });
                    },
                ),
            ),
        };
        div()
            .debug_selector(|| "centre-empty".into())
            .size_full()
            .flex()
            .items_center()
            .child(notice)
            .into_any_element()
    }
}

/// `why` as a sentence.
fn ended(why: &str) -> String {
    let mut text: String = why.trim_end_matches('.').to_string();
    if let Some(first) = text.get(..1).map(str::to_uppercase) {
        text.replace_range(..1, &first);
    }
    text.push('.');
    text
}
