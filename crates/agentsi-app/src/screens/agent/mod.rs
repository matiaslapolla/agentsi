//! One agent: what it is, when it starts by itself, what it learned and its versions. The
//! argument of the screen is the id of the agent in the project, or [`NEW`], with the part to
//! open after `#`. Spec: `docs/specs/redesign-u2-agents.md`.
//!
//! Nothing is saved before Save. What the owner changed is in [`draft`], so a screen that closes
//! keeps it.
//!
//! What an agent or a web page wrote is data here: plain text, never a link and never a command.

use std::time::{SystemTime, UNIX_EPOCH};

use agentsi_proto::agents_api::{
    AgentContent, AgentFull, AgentRef, AgentVersion, AgentsCreate, AgentsCreateParams, AgentsDraft,
    AgentsDraftParams, AgentsEnable, AgentsEnableParams, AgentsGet, AgentsList, AgentsListParams,
    AgentsProviders, AgentsProvidersParams, AgentsRevert, AgentsRevertParams, AgentsTemplates,
    AgentsTry, AgentsTryParams, AgentsUpdate, AgentsUpdateParams, AgentsVersions, ProviderView,
    Template,
};
use agentsi_proto::core_api::Empty;
use agentsi_proto::learning_api::{LearningGet, LearningParams, LearningResult};
use agentsi_proto::meeting_api::{MeetingCancel, MeetingCancelParams};
use agentsi_proto::rpc::ErrorKind;
use agentsi_proto::triggers_api::{
    AgentTriggers, TriggerRun, TriggersList, TriggersListParams, TriggersListResult, TriggersRuns,
    TriggersRunsParams,
};
use agentsi_ui::kit::{
    Button, Dialog, Gap, Header, Line, Page, Tab, Tabs, Text, Tone, Work, layout,
};
use gpui_kit::*;

use super::detail::{self, Fetch};
use super::parts::{Flash, first_screen_ready};
use super::ticket::flash_note;
use crate::link::CallError;
use crate::model::{CoreEvent, CoreState};
use crate::nav::Nav;
use crate::screens::ScreenSpec;

mod definition;
pub mod draft;
mod learning;
#[cfg(test)]
mod shots;
#[cfg(test)]
mod tests;
mod triggers;
mod versions;
pub mod words;

use draft::{Draft, Drafts};

/// The argument of the screen for an agent that is not saved.
pub const NEW: &str = "+new";

/// The most runs that the screen lists.
const RUNS: u32 = 10;

/// The name of the changes of one agent in [`Drafts`]. `product` is `None` for an agent for all
/// projects; the new agent of a project has its project.
pub fn key(product: Option<&str>, id: &str) -> String {
    format!("{}/{id}", product.unwrap_or("*"))
}

/// A part of the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Definition,
    Triggers,
    Learning,
    Versions,
}

impl Part {
    const ALL: [Part; 4] = [
        Part::Definition,
        Part::Triggers,
        Part::Learning,
        Part::Versions,
    ];

    pub fn word(self) -> &'static str {
        match self {
            Part::Definition => "Agent",
            Part::Triggers => "Triggers",
            Part::Learning => "Learning",
            Part::Versions => "Versions",
        }
    }

    /// The part after `#` in an argument.
    pub fn anchor(self) -> &'static str {
        match self {
            Part::Definition => "",
            Part::Triggers => "triggers",
            Part::Learning => "learning",
            Part::Versions => "versions",
        }
    }
}

/// The id and the part of an argument.
pub fn arg_parts(arg: &str) -> (&str, Part) {
    let (id, anchor) = arg.split_once('#').unwrap_or((arg, ""));
    let part = Part::ALL
        .into_iter()
        .find(|p| p.anchor() == anchor)
        .unwrap_or(Part::Definition);
    (id, part)
}

/// What waits for the Confirm of the owner: it costs money, or it deletes.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Ask {
    Draft,
    Try,
    TriggerTry,
    /// Delete the learned item with this id.
    Forget(String),
}

pub struct AgentScreen {
    product: String,
    id: String,
    part: Part,
    core: Entity<CoreState>,
    drafts: Entity<Drafts>,
    /// The saved agent. `Some(None)` for a new one.
    saved: Fetch<Option<AgentFull>>,
    providers: Fetch<Vec<ProviderView>>,
    templates: Fetch<Vec<Template>>,
    triggers: Fetch<TriggersListResult>,
    runs: Fetch<Vec<TriggerRun>>,
    versions: Fetch<Vec<AgentVersion>>,
    learning: Fetch<LearningResult>,
    form: Option<definition::Form>,
    limits: Option<triggers::Limits>,
    /// Grows when the content changed from outside the fields: the fields read it again.
    reset: u64,
    /// The question of the try.
    asked: String,
    /// The version that the owner looks at.
    version: Option<u32>,
    /// The learned item that the owner edits.
    editing: Option<(String, Line)>,
    ask: Option<Ask>,
    busy: bool,
    flash: Option<Flash>,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl AgentScreen {
    pub fn new(
        product: String,
        arg: &str,
        core: Entity<CoreState>,
        cx: &mut Context<Self>,
    ) -> Self {
        let (id, part) = arg_parts(arg);
        let drafts = draft::shared(cx);
        let subscriptions = vec![
            cx.observe(&drafts, |_, _, cx| cx.notify()),
            cx.subscribe(&core, |this, _, e: &CoreEvent, cx| {
                if *e == CoreEvent::Runs {
                    this.read_runs(cx);
                    this.read_triggers(cx);
                }
            }),
        ];
        let mut screen = AgentScreen {
            product,
            id: id.to_string(),
            part: if id == NEW { Part::Definition } else { part },
            core,
            drafts,
            saved: Fetch::default(),
            providers: Fetch::default(),
            templates: Fetch::default(),
            triggers: Fetch::default(),
            runs: Fetch::default(),
            versions: Fetch::default(),
            learning: Fetch::default(),
            form: None,
            limits: None,
            reset: 0,
            asked: String::new(),
            version: None,
            editing: None,
            ask: None,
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

    fn is_new(&self) -> bool {
        self.id == NEW
    }

    /// The part that `arg` asks for, when it asks for one.
    pub fn follow(&mut self, arg: &str, cx: &mut Context<Self>) {
        if arg.contains('#') {
            self.open_part(arg_parts(arg).1, cx);
        }
    }

    /// Shows one part of the screen.
    pub fn open_part(&mut self, part: Part, cx: &mut Context<Self>) {
        self.part = part;
        self.flash = None;
        cx.notify();
    }

    /// Sends one read and takes its answer.
    fn read<M: agentsi_proto::Method>(
        &self,
        params: M::Params,
        cx: &mut Context<Self>,
        take: impl FnOnce(&mut Self, Result<M::Result, String>, &mut Context<Self>) + 'static,
    ) where
        M::Result: 'static,
    {
        let call = self.core.read(cx).link.call::<M>(&params);
        cx.spawn(async move |this, cx| {
            let result = call.await.map_err(|e| e.to_string());
            let _ = this.update(cx, |this, cx| {
                take(this, result, cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.read::<AgentsProviders>(
            AgentsProvidersParams { recheck: false },
            cx,
            |this, r, _| this.providers.settle(r.map(|r| r.providers)),
        );
        if self.is_new() {
            self.saved.settle(Ok(None));
            self.read::<AgentsTemplates>(Empty {}, cx, |this, r, _| {
                this.templates.settle(r.map(|r| r.templates))
            });
            return;
        }
        let params = AgentsListParams {
            product: Some(self.product.clone()),
            archived: true,
        };
        self.read::<AgentsList>(params, cx, |this, r, cx| match r {
            Err(e) => this.saved.settle(Err(e)),
            Ok(list) => {
                let of_id = || list.agents.iter().filter(|a| a.id == this.id);
                let found = of_id()
                    .find(|a| a.archived_at.is_none())
                    .or_else(|| of_id().next());
                match found {
                    None => this
                        .saved
                        .settle(Err("No agent of this project has this id.".into())),
                    Some(a) => {
                        let agent = AgentRef {
                            product: a.product.clone(),
                            id: a.id.clone(),
                        };
                        this.read_agent(agent, cx);
                    }
                }
            }
        });
        self.read_triggers(cx);
        self.read_runs(cx);
        self.read_learning(cx);
    }

    fn read_agent(&mut self, agent: AgentRef, cx: &mut Context<Self>) {
        self.read::<AgentsVersions>(agent.clone(), cx, |this, r, _| {
            this.versions.settle(r.map(|r| r.versions))
        });
        self.read::<AgentsGet>(agent, cx, |this, r, _| {
            this.busy = false;
            this.saved.settle(r.map(Some));
            first_screen_ready();
        });
    }

    fn read_triggers(&mut self, cx: &mut Context<Self>) {
        let params = TriggersListParams {
            product: Some(self.product.clone()),
        };
        self.read::<TriggersList>(params, cx, |this, r, _| this.triggers.settle(r));
    }

    fn read_runs(&mut self, cx: &mut Context<Self>) {
        if self.is_new() {
            return;
        }
        let params = TriggersRunsParams {
            product: Some(self.product.clone()),
            agent: Some(self.id.clone()),
            limit: Some(RUNS),
        };
        self.read::<TriggersRuns>(params, cx, |this, r, _| this.runs.settle(r.map(|r| r.runs)));
    }

    fn read_learning(&mut self, cx: &mut Context<Self>) {
        let params = LearningParams {
            product: self.product.clone(),
            agent: self.id.clone(),
        };
        self.read::<LearningGet>(params, cx, |this, r, _| this.learning.settle(r));
    }

    fn agent(&self) -> Option<&AgentFull> {
        self.saved.value()?.as_ref()
    }

    fn agent_ref(&self) -> Option<AgentRef> {
        self.agent().map(|a| AgentRef {
            product: a.agent.product.clone(),
            id: a.agent.id.clone(),
        })
    }

    /// The triggers of this agent in this project, when it has some.
    fn own_triggers(&self) -> Option<&AgentTriggers> {
        self.triggers
            .value()?
            .agents
            .iter()
            .find(|a| a.agent == self.id)
    }

    /// The name of the changes of this agent. `None` while the agent is not read.
    fn key(&self) -> Option<String> {
        if self.is_new() {
            return Some(key(Some(&self.product), NEW));
        }
        self.agent()
            .map(|a| key(a.agent.product.as_deref(), &a.agent.id))
    }

    fn saved_content(&self) -> Option<AgentContent> {
        self.agent().map(|a| words::content(&a.agent, &a.prompt))
    }

    fn revision(&self, cx: &App) -> u64 {
        self.key().map_or(0, |k| self.drafts.read(cx).revision(&k))
    }

    /// What the fields show: the changes of the owner, else the saved agent.
    fn draft(&self, cx: &App) -> Draft {
        if let Some(d) = self
            .key()
            .and_then(|k| self.drafts.read(cx).get(&k).cloned())
        {
            return d;
        }
        Draft {
            content: self.saved_content().unwrap_or_default(),
            base_version: self.agent().map(|a| a.agent.version),
            join: self.is_new(),
            ..Draft::default()
        }
    }

    /// The owner changed something that is not saved.
    fn dirty(&self, cx: &App) -> bool {
        self.key()
            .is_some_and(|k| self.drafts.read(cx).get(&k).is_some())
    }

    fn edit(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Draft)) {
        let Some(key) = self.key() else { return };
        let mut draft = self.draft(cx);
        change(&mut draft);
        let same = self.saved_content().as_ref() == Some(&draft.content);
        let before = self.revision(cx);
        self.drafts.update(cx, |d, cx| {
            if same {
                d.discard(&key, cx)
            } else {
                d.put(&key, draft, cx)
            }
        });
        // The fields of this screen have the change already. A form that was behind reads all.
        let now = self.revision(cx);
        if let Some(form) = self.form.as_mut().filter(|f| f.stamp.1 == before) {
            form.stamp.1 = now;
        }
        self.flash = None;
        cx.notify();
    }

    pub fn discard(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.key() else { return };
        self.drafts.update(cx, |d, cx| d.discard(&key, cx));
        self.reset += 1;
        self.flash = None;
        cx.notify();
    }

    /// The agent has a newer version than the one that the owner edits.
    fn moved_on(&self, cx: &App) -> bool {
        let base = self.draft(cx).base_version;
        self.dirty(cx) && self.agent().is_some_and(|a| base != Some(a.agent.version))
    }

    /// The next Save goes on top of the newer version.
    fn keep_mine(&mut self, cx: &mut Context<Self>) {
        let version = self.agent().map(|a| a.agent.version);
        self.edit(cx, |d| d.base_version = version);
    }

    fn fail(&mut self, why: impl Into<String>, cx: &mut Context<Self>) {
        self.busy = false;
        self.flash = Some(Flash::Failed(why.into()));
        cx.notify();
    }

    /// Sends one write. `done` takes the answer, and a refusal shows its words.
    fn send<M: agentsi_proto::Method>(
        &mut self,
        params: M::Params,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, M::Result, &mut Context<Self>) + 'static,
    ) where
        M::Result: 'static,
    {
        if self.busy {
            return;
        }
        self.busy = true;
        self.flash = None;
        let call = self.core.read(cx).link.call::<M>(&params);
        cx.spawn(async move |this, cx| {
            let result = call.await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(r) => done(this, r, cx),
                    Err(CallError::Rpc(e)) if e.data.kind == ErrorKind::Conflict => {
                        this.fail(e.message, cx);
                        this.reload(cx);
                    }
                    Err(e) => this.fail(e.to_string(), cx),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn save(&mut self, cx: &mut Context<Self>) {
        let draft = self.draft(cx);
        if let Some(why) = words::problem(&draft.content) {
            return self.fail(why, cx);
        }
        if self.is_new() {
            let on_in = if draft.join {
                vec![self.product.clone()]
            } else {
                Vec::new()
            };
            let params = AgentsCreateParams {
                product: (!draft.for_all).then(|| self.product.clone()),
                id: None,
                content: draft.content,
                template: draft.template,
                drafted: draft.drafted,
                voice: None,
                on_in,
            };
            self.send::<AgentsCreate>(params, cx, |this, saved, cx| {
                let Some(key) = this.key() else { return };
                this.drafts.update(cx, |d, cx| {
                    d.discard(&key, cx);
                    d.change_paid(&key, |p| *p = Default::default(), cx);
                });
                this.reset += 1;
                Nav::open(cx, ScreenSpec::agent(&this.product, &saved.agent.id));
            });
        } else {
            let (Some(agent), Some(base_version)) = (self.agent_ref(), draft.base_version) else {
                return;
            };
            let sent = draft.content.clone();
            let params = AgentsUpdateParams {
                agent,
                base_version,
                content: draft.content,
                voice: None,
            };
            self.send::<AgentsUpdate>(params, cx, move |this, saved, cx| {
                let version = saved.agent.version;
                this.saved.settle(Ok(Some(saved)));
                if let Some(key) = this.key() {
                    this.drafts.update(cx, |d, cx| match d.get(&key).cloned() {
                        Some(mut now) if now.content != sent => {
                            now.base_version = Some(version);
                            d.put(&key, now, cx);
                        }
                        _ => d.discard(&key, cx),
                    });
                }
                this.flash = Some(Flash::Done(format!("Saved as version {version}.")));
                this.reload(cx);
            });
        }
    }

    /// Whether the agent takes part in the meetings of this project.
    fn joins(&self, cx: &App) -> bool {
        match self.agent() {
            Some(a) => a.agent.on_in.contains(&self.product),
            None => self.draft(cx).join,
        }
    }

    fn set_join(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.is_new() {
            return self.edit(cx, |d| d.join = on);
        }
        let params = AgentsEnableParams {
            product: self.product.clone(),
            id: self.id.clone(),
            on,
        };
        self.send::<AgentsEnable>(params, cx, |this, _, cx| this.reload(cx));
    }

    fn recheck(&mut self, cx: &mut Context<Self>) {
        self.providers = Fetch::default();
        self.read::<AgentsProviders>(AgentsProvidersParams { recheck: true }, cx, |this, r, _| {
            this.providers.settle(r.map(|r| r.providers))
        });
        cx.notify();
    }

    fn start_template(&mut self, template: Option<Template>, cx: &mut Context<Self>) {
        self.edit(cx, |d| {
            d.drafted = false;
            match template {
                Some(t) => {
                    d.content = t.content;
                    d.template = Some(t.id);
                }
                None => {
                    d.content = AgentContent::default();
                    d.template = None;
                }
            }
        });
        self.reset += 1;
    }

    /// The paid draft of a new agent from one sentence. It saves nothing. The answer goes to the
    /// changes, so it is there also when this screen closed.
    pub fn run_draft(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.key() else { return };
        let draft = self.draft(cx);
        let sentence = draft.sentence.trim().to_string();
        if sentence.is_empty() {
            return self.fail("Write one sentence first.", cx);
        }
        let params = AgentsDraftParams {
            product: self.product.clone(),
            sentence,
            provider: draft.content.provider,
        };
        let drafts = self.drafts.clone();
        drafts.update(cx, |d, cx| {
            d.change_paid(
                &key,
                |p| {
                    p.drafting = true;
                    p.failed = None;
                },
                cx,
            )
        });
        let call = self.core.read(cx).link.call::<AgentsDraft>(&params);
        cx.spawn(async move |_, cx| {
            let result = call.await;
            drafts.update(cx, |d, cx| match result {
                Ok(r) => {
                    // What the owner changed while the draft ran stays.
                    let now = d.get(&key).cloned().unwrap_or_else(|| draft.clone());
                    let content = words::keep_changes(r.content, &draft.content, &now.content);
                    let made = Draft {
                        content,
                        template: None,
                        drafted: true,
                        ..now
                    };
                    d.drafted(&key, made, r.cost, cx);
                }
                Err(e) => d.change_paid(
                    &key,
                    |p| {
                        p.drafting = false;
                        p.failed = Some(format!("No draft: {e}"));
                    },
                    cx,
                ),
            });
        })
        .detach();
        cx.notify();
    }

    /// Asks the content on the screen, saved or not, one question. It saves nothing.
    pub fn run_try(&mut self, question: String, cx: &mut Context<Self>) {
        let Some(key) = self.key() else { return };
        let question = question.trim().to_string();
        if question.is_empty() {
            return self.fail("Write a question first.", cx);
        }
        let draft = self.draft(cx);
        if let Some(why) = words::problem(&draft.content) {
            return self.fail(why, cx);
        }
        let name = format!(
            "try-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        );
        let params = AgentsTryParams {
            product: self.product.clone(),
            content: draft.content,
            id: (!self.is_new()).then(|| self.id.clone()),
            question,
            meeting: Some(name.clone()),
        };
        let drafts = self.drafts.clone();
        drafts.update(cx, |d, cx| {
            d.change_paid(
                &key,
                |p| {
                    p.trying = Some(name);
                    p.answer = None;
                    p.failed = None;
                },
                cx,
            )
        });
        let call = self.core.read(cx).link.call::<AgentsTry>(&params);
        cx.spawn(async move |_, cx| {
            let result = call.await;
            drafts.update(cx, |d, cx| {
                d.change_paid(
                    &key,
                    |p| {
                        p.trying = None;
                        match result {
                            Ok(r) => p.answer = Some(r),
                            Err(e) => p.failed = Some(format!("No answer: {e}")),
                        }
                    },
                    cx,
                )
            });
        })
        .detach();
        cx.notify();
    }

    fn stop_try(&mut self, meeting: String, cx: &mut Context<Self>) {
        let call = self
            .core
            .read(cx)
            .link
            .call::<MeetingCancel>(&MeetingCancelParams { meeting });
        cx.background_executor()
            .spawn(async move {
                let _ = call.await;
            })
            .detach();
    }

    fn revert(&mut self, version: u32, cx: &mut Context<Self>) {
        let Some(agent) = self.agent_ref() else {
            return;
        };
        if self.dirty(cx) {
            return self.fail("Save or discard your changes first.", cx);
        }
        let params = AgentsRevertParams { agent, version };
        self.send::<AgentsRevert>(params, cx, move |this, saved, cx| {
            let now = saved.agent.version;
            this.saved.settle(Ok(Some(saved)));
            this.reset += 1;
            this.version = None;
            this.flash = Some(Flash::Done(format!(
                "Version {version} is back, as version {now}."
            )));
            this.reload(cx);
        });
    }

    fn set_ask(&mut self, ask: Option<Ask>, cx: &mut Context<Self>) {
        self.ask = ask;
        cx.notify();
    }

    /// The owner said yes.
    fn confirmed(&mut self, cx: &mut Context<Self>) {
        match self.ask.take() {
            Some(Ask::Draft) => self.run_draft(cx),
            Some(Ask::Try) => {
                let question = self.question(cx);
                self.run_try(question, cx)
            }
            Some(Ask::TriggerTry) => self.run_trigger(cx),
            Some(Ask::Forget(item)) => self.forget(item, cx),
            None => {}
        }
        cx.notify();
    }

    fn dialog(&self, cx: &mut Context<Self>) -> Dialog {
        let (title, text, yes) = match &self.ask {
            Some(Ask::Draft) => (
                "Draft the agent?",
                "AgentSI calls the model to write a draft. It costs money. The draft replaces the \
                 name, the prompt and the triggers on this screen. Nothing is saved.",
                "Draft",
            ),
            Some(Ask::Try) => (
                "Try the agent?",
                "AgentSI calls the model one time, read only. It costs money. Nothing is saved.",
                "Try",
            ),
            Some(Ask::TriggerTry) => (
                "Try the triggers?",
                "The saved agent runs one time now, read only. It costs money and counts as a \
                 start of today.",
                "Try",
            ),
            Some(Ask::Forget(_)) => (
                "Delete this?",
                "The agent forgets it. The change stays in the history.",
                "Delete",
            ),
            None => ("Sure?", "", "Yes"),
        };
        let delete = matches!(self.ask, Some(Ask::Forget(_)));
        let (go, cancel, close) = (cx.entity(), cx.entity(), cx.entity());
        let stop = |entity: Entity<Self>| {
            move |_: &mut Window, cx: &mut App| entity.update(cx, |this, cx| this.set_ask(None, cx))
        };
        let yes = if delete {
            Button::danger("agent-yes", yes)
        } else {
            Button::primary("agent-yes", yes)
        };
        Dialog::new("agent-ask", title, self.ask.is_some())
            .text(text)
            .action(Button::secondary("agent-no", "Cancel").on_press(stop(cancel)))
            .action(yes.on_press(move |_, cx| go.update(cx, |this, cx| this.confirmed(cx))))
            .on_close(stop(close))
    }

    fn header(&self, cx: &mut Context<Self>) -> Header {
        let draft = self.draft(cx);
        let name = if draft.content.name.trim().is_empty() {
            if self.is_new() { "New agent" } else { "Agent" }.to_string()
        } else {
            draft.content.name.clone()
        };
        let entity = cx.entity();
        Header::new(name).action(
            Button::primary("agent-save", "Save")
                .disabled(!self.dirty(cx) || self.moved_on(cx))
                .loading(self.busy)
                .on_press(move |_, cx| entity.update(cx, |this, cx| this.save(cx))),
        )
    }

    /// The line about changes that are not saved.
    fn unsaved(&self, cx: &mut Context<Self>) -> Option<Div> {
        if !self.dirty(cx) {
            return None;
        }
        let moved = self.moved_on(cx);
        let entity = cx.entity();
        let keep = entity.clone();
        let text = if moved {
            "The agent has a newer version than the one that you edit."
        } else {
            "Not saved. AgentSI keeps your changes until you save or discard them."
        };
        let mut line = layout::line(Gap::Small).child(
            Button::secondary("agent-discard", "Discard")
                .on_press(move |_, cx| entity.update(cx, |this, cx| this.discard(cx))),
        );
        if moved {
            line = line.child(
                Button::secondary("agent-keep", "Keep mine")
                    .on_press(move |_, cx| keep.update(cx, |this, cx| this.keep_mine(cx))),
            );
        }
        Some(
            layout::column(Gap::Small)
                .child(layout::said(Work::NeedsYou, text))
                .child(line),
        )
    }

    fn parts(&self, cx: &mut Context<Self>) -> Tabs {
        let entity = cx.entity();
        let chosen = Part::ALL.iter().position(|p| *p == self.part).unwrap_or(0);
        let mut tabs = Tabs::new(
            "agent-parts",
            "Parts of the agent",
            chosen,
            move |i, _, cx| entity.update(cx, |this, cx| this.open_part(Part::ALL[i], cx)),
        )
        .wrap();
        for (i, p) in Part::ALL.into_iter().enumerate() {
            tabs = tabs.tab(Tab::new(("agent-part", i), p.word()));
        }
        tabs
    }
}

/// A line of text that an agent or a web page wrote. It is plain text: nothing in it opens or
/// runs.
fn said_by_agent(text: impl Into<SharedString>) -> Text {
    Text::reading(text)
}

fn quiet_line(text: impl Into<SharedString>) -> Text {
    Text::meta(text).tone(Tone::Quiet)
}

impl Render for AgentScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity();
        let retry =
            move |_: &mut Window, cx: &mut App| entity.update(cx, |this, cx| this.reload(cx));
        let root = detail::frame().track_focus(&self.focus);
        if self.saved.value().is_none() {
            return root.child(Header::new("Agent")).child(detail::not_loaded(
                &self.saved,
                "the agent",
                retry,
            ));
        }
        let stale = detail::stale(&self.saved, &self.core, cx, retry);
        self.fill_form(window, cx);
        let header = self.header(cx);
        let parts = (!self.is_new()).then(|| self.parts(cx));
        let mut column = layout::form()
            .children(self.unsaved(cx))
            .children(self.flash.as_ref().map(flash_note));
        column = match self.part {
            Part::Definition => column.children(self.definition(window, cx)),
            Part::Triggers => column.children(self.triggers_part(window, cx)),
            Part::Learning => column.children(self.learning_part(window, cx)),
            Part::Versions => column.children(self.versions_part(cx)),
        };
        // A new part of the screen starts at the top.
        let page = Page::new(("agent-page", self.part as usize)).child(column);
        root.child(header)
            .children(parts)
            .children(stale.map(|n| layout::inset().child(n)))
            .child(layout::rest().child(page))
            .child(self.dialog(cx))
    }
}
