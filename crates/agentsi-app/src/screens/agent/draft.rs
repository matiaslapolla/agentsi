//! What the owner changed and did not save, and the answers of the paid calls. Both are here and
//! not in the views, so a screen that closes loses nothing, also in the middle of a draft or a
//! try. In the app a file in the state folder keeps the changes over a restart.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use agentsi_proto::agents_api::{AgentContent, AgentsTryResult, RunCost};
use gpui_kit::*;
use serde::{Deserialize, Serialize};

/// How long after the last change the file is written.
const SAVE_DELAY: Duration = Duration::from_millis(600);

/// The changes of one agent, or of the new one of a project.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Draft {
    pub content: AgentContent,
    /// The version that the owner edits. `None` for a new agent.
    pub base_version: Option<u32>,
    /// A new agent for all projects.
    #[serde(default)]
    pub for_all: bool,
    /// A new agent takes part in the meetings of its project.
    #[serde(default)]
    pub join: bool,
    #[serde(default)]
    pub template: Option<String>,
    /// The content started as a draft of AgentSI.
    #[serde(default)]
    pub drafted: bool,
    /// The one sentence that a draft starts from.
    #[serde(default)]
    pub sentence: String,
}

/// The paid call of one agent: it runs, or what it gave.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Paid {
    /// The call that runs.
    pub drafting: bool,
    /// The name of the try that runs, for Stop.
    pub trying: Option<String>,
    pub draft_cost: Option<RunCost>,
    pub answer: Option<AgentsTryResult>,
    pub failed: Option<String>,
}

#[derive(Default)]
pub struct Drafts {
    drafts: BTreeMap<String, Draft>,
    paid: BTreeMap<String, Paid>,
    /// Grows with each change, so a form that did not make it reads the content again.
    revisions: BTreeMap<String, u64>,
    file: Option<PathBuf>,
    save: Option<Task<()>>,
}

struct Shared(Entity<Drafts>);

impl Global for Shared {}

/// The one record of the app. The first call makes it, with no file.
pub fn shared(cx: &mut App) -> Entity<Drafts> {
    if let Some(shared) = cx.try_global::<Shared>() {
        return shared.0.clone();
    }
    let drafts = cx.new(|_| Drafts::default());
    cx.set_global(Shared(drafts.clone()));
    drafts
}

/// Keeps the changes in `file`: reads it now, and writes it after each change and at quit.
pub fn keep_in(file: PathBuf, cx: &mut App) {
    let drafts = shared(cx);
    drafts.update(cx, |d, _| {
        if let Ok(text) = std::fs::read_to_string(&file) {
            d.drafts = serde_json::from_str(&text).unwrap_or_default();
        }
        d.file = Some(file);
    });
    cx.on_app_quit(move |cx| {
        drafts.read(cx).write();
        async {}
    })
    .detach();
}

impl Drafts {
    pub fn get(&self, key: &str) -> Option<&Draft> {
        self.drafts.get(key)
    }

    pub fn paid(&self, key: &str) -> Option<&Paid> {
        self.paid.get(key)
    }

    pub fn revision(&self, key: &str) -> u64 {
        self.revisions.get(key).copied().unwrap_or_default()
    }

    pub fn put(&mut self, key: &str, draft: Draft, cx: &mut Context<Self>) {
        if self.drafts.get(key) != Some(&draft) {
            self.drafts.insert(key.into(), draft);
            self.changed(key, cx);
        }
    }

    pub fn discard(&mut self, key: &str, cx: &mut Context<Self>) {
        if self.drafts.remove(key).is_some() {
            self.changed(key, cx);
        }
    }

    pub fn change_paid(
        &mut self,
        key: &str,
        change: impl FnOnce(&mut Paid),
        cx: &mut Context<Self>,
    ) {
        change(self.paid.entry(key.into()).or_default());
        cx.notify();
    }

    /// A draft of AgentSI is the new content.
    pub fn drafted(&mut self, key: &str, draft: Draft, cost: RunCost, cx: &mut Context<Self>) {
        let paid = self.paid.entry(key.into()).or_default();
        paid.drafting = false;
        paid.draft_cost = Some(cost);
        self.drafts.insert(key.into(), draft);
        self.changed(key, cx);
    }

    fn changed(&mut self, key: &str, cx: &mut Context<Self>) {
        *self.revisions.entry(key.into()).or_default() += 1;
        cx.notify();
        let Some(file) = self.file.clone() else {
            return;
        };
        self.save = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVE_DELAY).await;
            let Ok(text) = this.update(cx, |this, _| this.text()) else {
                return;
            };
            cx.background_executor()
                .spawn(async move {
                    // A draft that the disk refuses stays in memory.
                    let _ = crate::atomic::write(&file, &text);
                })
                .await;
        }));
    }

    fn text(&self) -> String {
        serde_json::to_string(&self.drafts).unwrap_or_default()
    }

    fn write(&self) {
        if let Some(file) = &self.file {
            let _ = crate::atomic::write(file, &self.text());
        }
    }
}
