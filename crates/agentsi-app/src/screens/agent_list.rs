//! The agents of a project, and the agents for all projects. From here the owner makes a new
//! one, copies one, turns it off or deletes it. The switch for all triggers is here too.

use agentsi_proto::agents_api::{
    AgentRef, AgentView, AgentsArchive, AgentsDuplicate, AgentsDuplicateParams, AgentsEnable,
    AgentsEnableParams, AgentsList, AgentsListParams, AgentsRestore, ProviderStateKind,
};
use agentsi_proto::triggers_api::{
    AgentTriggers, TriggersList, TriggersListParams, TriggersListResult, TriggersSet,
    TriggersSetParams, TriggersSwitch, TriggersSwitchParams,
};
use agentsi_ui::kit::{
    Badge, Button, Choice, Dialog, Gap, Header, Menu, MenuItem, Page, Text, Tone, Work, layout,
};
use futures::FutureExt as _;
use futures::future::LocalBoxFuture;
use gpui_kit::*;

use super::ScreenSpec;
use super::agent::{self, draft, words};
use super::detail::{self, Fetch};
use super::parts::{Flash, first_screen_ready};
use super::ticket::flash_note;
use crate::link::CallError;
use crate::model::{CoreEvent, CoreState};
use crate::nav::Nav;

/// What one action of the menu does to the core: the calls, one after the other.
type Calls = LocalBoxFuture<'static, Result<String, String>>;

pub struct AgentListScreen {
    product: String,
    core: Entity<CoreState>,
    agents: Fetch<Vec<AgentView>>,
    triggers: Fetch<TriggersListResult>,
    /// The agent whose deletion waits for the owner.
    delete: Option<AgentView>,
    /// The list shows the deleted agents too.
    deleted: bool,
    busy: bool,
    flash: Option<Flash>,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

fn key_of(a: &AgentView) -> AgentRef {
    AgentRef {
        product: a.product.clone(),
        id: a.id.clone(),
    }
}

impl AgentListScreen {
    pub fn new(product: String, core: Entity<CoreState>, cx: &mut Context<Self>) -> Self {
        let drafts = draft::shared(cx);
        let subscriptions = vec![
            // A row says that it has changes that are not saved.
            cx.observe(&drafts, |_, _, cx| cx.notify()),
            cx.subscribe(&core, |this, _, e: &CoreEvent, cx| {
                if *e == CoreEvent::Runs {
                    this.reload(cx);
                }
            }),
        ];
        let mut screen = AgentListScreen {
            product,
            core,
            agents: Fetch::default(),
            triggers: Fetch::default(),
            delete: None,
            deleted: false,
            busy: false,
            flash: None,
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        screen.reload(cx);
        screen
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let link = self.core.read(cx).link.clone();
        let agents = link.call::<AgentsList>(&AgentsListParams {
            product: Some(self.product.clone()),
            archived: true,
        });
        let triggers = link.call::<TriggersList>(&TriggersListParams {
            product: Some(self.product.clone()),
        });
        cx.spawn(async move |this, cx| {
            let agents = agents.await.map(|r| r.agents).map_err(|e| e.to_string());
            let triggers = triggers.await.map_err(|e| e.to_string());
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                this.agents.settle(agents);
                this.triggers.settle(triggers);
                first_screen_ready();
                cx.notify();
            });
        })
        .detach();
    }

    /// The data of the screen, for the images.
    #[cfg(test)]
    pub(super) fn set_data(
        &mut self,
        agents: Result<Vec<AgentView>, String>,
        triggers: Result<TriggersListResult, String>,
    ) {
        self.agents.settle(agents);
        self.triggers.settle(triggers);
    }

    fn triggers_of(&self, id: &str) -> Option<&AgentTriggers> {
        self.triggers.value()?.agents.iter().find(|a| a.agent == id)
    }

    fn triggers_on(&self, id: &str) -> bool {
        self.triggers_of(id)
            .is_some_and(|a| a.triggers.iter().any(|t| t.on))
    }

    /// Whether the agent does anything in this project: its meetings, or a trigger.
    pub fn is_on(&self, a: &AgentView) -> bool {
        a.on_in.contains(&self.product) || self.triggers_on(&a.id)
    }

    fn send(&mut self, work: Calls, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.flash = None;
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                this.flash = Some(match result {
                    Ok(line) => Flash::Done(line),
                    Err(e) => Flash::Failed(e),
                });
                this.reload(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Turns the agent off: out of the meetings of this project, and each trigger off.
    pub fn turn(&mut self, a: &AgentView, on: bool, cx: &mut Context<Self>) {
        let link = self.core.read(cx).link.clone();
        let (product, id, name) = (self.product.clone(), a.id.clone(), a.name.clone());
        let member = a.on_in.contains(&self.product);
        let triggers = !on && self.triggers_on(&a.id);
        let work = async move {
            let said = |e: CallError| e.to_string();
            if triggers {
                link.call::<TriggersSet>(&TriggersSetParams {
                    product: product.clone(),
                    agent: id.clone(),
                    trigger: None,
                    on: false,
                })
                .await
                .map_err(said)?;
            }
            if member != on {
                link.call::<AgentsEnable>(&AgentsEnableParams { product, id, on })
                    .await
                    .map_err(said)?;
            }
            Ok(format!("{name} is {}.", if on { "on" } else { "off" }))
        };
        self.send(work.boxed_local(), cx);
    }

    pub fn duplicate(&mut self, a: &AgentView, cx: &mut Context<Self>) {
        let call = self
            .core
            .read(cx)
            .link
            .call::<AgentsDuplicate>(&AgentsDuplicateParams {
                agent: key_of(a),
                to_product: a.product.clone(),
                new_id: None,
                name: Some(format!("{} copy", a.name)),
            });
        let name = a.name.clone();
        let work = async move {
            call.await
                .map(|r| format!("Made {}. It is off.", r.agent.name))
                .map_err(|e| format!("No copy of {name}: {e}"))
        };
        self.send(work.boxed_local(), cx);
    }

    pub(super) fn ask_delete(&mut self, a: AgentView, cx: &mut Context<Self>) {
        self.delete = Some(a);
        cx.notify();
    }

    pub(super) fn delete(&mut self, cx: &mut Context<Self>) {
        let Some(a) = self.delete.take() else { return };
        let call = self.core.read(cx).link.call::<AgentsArchive>(&key_of(&a));
        let work = async move {
            call.await
                .map(|_| format!("Deleted {}.", a.name))
                .map_err(|e| e.to_string())
        };
        self.send(work.boxed_local(), cx);
    }

    fn restore(&mut self, a: &AgentView, cx: &mut Context<Self>) {
        let link = self.core.read(cx).link.clone();
        let (key, name) = (key_of(a), a.name.clone());
        let work = async move {
            let said = |e: CallError| e.to_string();
            link.call::<AgentsRestore>(&key).await.map_err(said)?;
            // The switches of before the delete are still on in the core. A trigger starts
            // only after its own switch, so each one goes off.
            let all = link
                .call::<TriggersList>(&TriggersListParams { product: None })
                .await
                .map_err(said)?;
            for t in all.agents {
                let ours =
                    t.agent == key.id && key.product.as_ref().is_none_or(|p| *p == t.product);
                if ours && t.triggers.iter().any(|t| t.on) {
                    link.call::<TriggersSet>(&TriggersSetParams {
                        product: t.product,
                        agent: t.agent,
                        trigger: None,
                        on: false,
                    })
                    .await
                    .map_err(said)?;
                }
            }
            Ok(format!("Brought {name} back. Its triggers are off."))
        };
        self.send(work.boxed_local(), cx);
    }

    fn switch_all(&mut self, on: bool, cx: &mut Context<Self>) {
        let call = self
            .core
            .read(cx)
            .link
            .call::<TriggersSwitch>(&TriggersSwitchParams { on: Some(on) });
        let work = async move {
            call.await
                .map(|r| {
                    let word = if r.on { "on" } else { "off" };
                    format!("All triggers are {word}.")
                })
                .map_err(|e| e.to_string())
        };
        self.send(work.boxed_local(), cx);
    }

    fn open_new(&self, cx: &App) {
        Nav::open(cx, ScreenSpec::agent(&self.product, agent::NEW));
    }

    fn new_button(&self, id: &'static str, label: &'static str, cx: &mut Context<Self>) -> Button {
        let entity = cx.entity();
        Button::primary(id, label).on_press(move |_, cx| entity.read(cx).open_new(cx))
    }

    fn block(&self, i: usize, a: &AgentView, cx: &mut Context<Self>) -> Div {
        let entity = cx.entity();
        let product = self.product.clone();
        let id = a.id.clone();
        let deleted = a.archived_at.is_some();
        let on = self.is_on(a);
        let triggers_on = self.triggers_on(&a.id);
        let unsaved = draft::shared(cx)
            .read(cx)
            .get(&agent::key(a.product.as_deref(), &a.id))
            .is_some();
        let mut head = layout::line(Gap::Small).child(Text::ui(a.name.clone()).strong());
        if a.provider.experimental {
            head = head.child(Badge::new("Experimental").tone(Tone::Warn));
        }
        if deleted {
            head = head.child(Badge::new("Deleted"));
        } else if !on {
            head = head.child(Badge::new("Off"));
        }
        if unsaved {
            head = head.child(Badge::new("Not saved").tone(Tone::Warn));
        }
        let mut block = layout::column(Gap::Tight).child(head);
        if !a.purpose.is_empty() {
            block = block.child(Text::ui(a.purpose.clone()).quiet());
        }
        block = block.child(Text::meta(words::facts(a)));
        if !deleted {
            let starts = if triggers_on {
                "Triggers on"
            } else {
                "No trigger on"
            };
            let last = words::last_run(self.triggers_of(&a.id).and_then(|t| t.last_run.as_ref()));
            block = block.child(Text::meta(format!("{starts} · {last}")));
        }
        if let Some(why) = a
            .state
            .message
            .clone()
            .filter(|_| !deleted && a.state.kind != ProviderStateKind::Unknown)
        {
            block = block.child(layout::said(Work::Failed, why));
        }
        let buttons = if deleted {
            let (entity, a) = (entity.clone(), a.clone());
            layout::line(Gap::Small).child(
                Button::secondary(("agent-restore", i), "Restore")
                    .disabled(self.busy)
                    .on_press(move |_, cx| entity.update(cx, |this, cx| this.restore(&a, cx))),
            )
        } else {
            let (turn, copy, gone) = (
                (entity.clone(), a.clone()),
                (entity.clone(), a.clone()),
                (entity.clone(), a.clone()),
            );
            let menu = Menu::more(("agent-menu", i), format!("More for {}", a.name))
                .item(MenuItem::new("Duplicate", move |_, cx| {
                    copy.0.update(cx, |this, cx| this.duplicate(&copy.1, cx))
                }))
                .item(MenuItem::new(
                    if on { "Turn off" } else { "Turn on" },
                    move |_, cx| turn.0.update(cx, |this, cx| this.turn(&turn.1, !on, cx)),
                ))
                .item(
                    MenuItem::new("Delete", move |_, cx| {
                        gone.0
                            .update(cx, |this, cx| this.ask_delete(gone.1.clone(), cx))
                    })
                    .danger(),
                );
            layout::line(Gap::Small)
                .child(
                    Button::secondary(("agent-open", i), "Open")
                        .on_press(move |_, cx| Nav::open(cx, ScreenSpec::agent(&product, &id))),
                )
                .child(menu)
        };
        block.child(buttons).child(layout::separator())
    }

    fn part(&self, title: &'static str, rows: Vec<Div>) -> Option<Div> {
        (!rows.is_empty()).then(|| {
            layout::column(Gap::Medium)
                .child(Text::heading(title))
                .children(rows)
        })
    }

    fn dialog(&self, cx: &mut Context<Self>) -> Dialog {
        let (go, cancel, close) = (cx.entity(), cx.entity(), cx.entity());
        let stop = |entity: Entity<Self>| {
            move |_: &mut Window, cx: &mut App| {
                entity.update(cx, |this, cx| {
                    this.delete = None;
                    cx.notify();
                })
            }
        };
        let (title, text) = match &self.delete {
            Some(a) if a.product.is_none() => (
                format!("Delete {}?", a.name),
                "It goes from each project. Its versions and what it learned stay, and you can \
                 bring it back.",
            ),
            Some(a) => (
                format!("Delete {}?", a.name),
                "It goes from this project. Its versions and what it learned stay, and you can \
                 bring it back.",
            ),
            None => ("Delete the agent?".into(), ""),
        };
        Dialog::new("agent-delete", title, self.delete.is_some())
            .text(text)
            .action(Button::secondary("agent-delete-no", "Cancel").on_press(stop(cancel)))
            .action(
                Button::danger("agent-delete-yes", "Delete")
                    .on_press(move |_, cx| go.update(cx, |this, cx| this.delete(cx))),
            )
            .on_close(stop(close))
    }
}

impl Render for AgentListScreen {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let header = Header::new("Agents").action(self.new_button("agents-new", "New agent", cx));
        let entity = cx.entity();
        let retry =
            move |_: &mut Window, cx: &mut App| entity.update(cx, |this, cx| this.reload(cx));
        let root = detail::frame().track_focus(&self.focus).child(header);
        if self.agents.value().is_none() {
            return root.child(detail::not_loaded(&self.agents, "the agents", retry));
        }
        let stale = detail::stale(&self.agents, &self.core, cx, retry);
        let all = self.agents.value().cloned().unwrap_or_default();
        let gone = all.iter().filter(|a| a.archived_at.is_some()).count();
        let shown: Vec<AgentView> = all
            .into_iter()
            .filter(|a| self.deleted || a.archived_at.is_none())
            .collect();
        let mut column = layout::form();
        if let Some(t) = self.triggers.value() {
            let entity = cx.entity();
            column = column.child(
                Choice::switch("agents-triggers", "All triggers", t.enabled, {
                    move |on, _, cx| entity.update(cx, |this, cx| this.switch_all(on, cx))
                })
                .hint(if t.enabled {
                    "Off stops the triggers of all agents, in all projects."
                } else {
                    "Off: no trigger starts a run."
                }),
            );
        }
        column = column.children(self.flash.as_ref().map(flash_note));
        if shown.is_empty() {
            column = column.child(detail::empty(
                "No agent works on this project yet.",
                self.new_button("agents-first", "Add one", cx),
            ));
        } else {
            let mut own = Vec::new();
            let mut shared = Vec::new();
            for (i, a) in shown.iter().enumerate() {
                let block = self.block(i, a, cx);
                if a.product.is_some() {
                    own.push(block);
                } else {
                    shared.push(block);
                }
            }
            column = column
                .children(self.part("This project", own))
                .children(self.part("All projects", shared));
        }
        if gone > 0 {
            let entity = cx.entity();
            let label = if self.deleted {
                "Hide the deleted agents".to_string()
            } else {
                format!("Show the deleted agents ({gone})")
            };
            column = column.child(layout::line(Gap::Small).child(
                Button::quiet("agents-deleted", label).on_press(move |_, cx| {
                    entity.update(cx, |this, cx| {
                        this.deleted = !this.deleted;
                        cx.notify();
                    })
                }),
            ));
        }
        root.children(stale.map(|n| layout::inset().child(n)))
            .child(
                layout::rest()
                    .child(Page::new("agents-page").child(layout::panel(Gap::Large).child(column))),
            )
            .child(self.dialog(cx))
    }
}
