//! Fetch, Pull and Push in the header of the git screen, with ahead and behind. A push first
//! reads `git.outgoing` and shows a confirm with the branch, the remote and the commits that
//! go out. A pull that cannot fast-forward says to use a terminal. While a call runs, the
//! last `git.progress` line of the product shows under the header.

use super::{GitScreen, press, short};
use crate::screens::detail::Fetch;
use agentsi_proto::events::GitProgressParams;
use agentsi_proto::git_api::{
    GitFetch, GitOutcome, GitOutgoing, GitOutgoingResult, GitPull, GitPush, GitPushParams,
    GitSyncResult,
};
use agentsi_ui::kit::{self, Gap, Notice, Text, Tone, layout};
use gpui_kit::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Fetch,
    Pull,
    Push,
}

impl Op {
    fn word(self) -> &'static str {
        match self {
            Op::Fetch => "fetch",
            Op::Pull => "pull",
            Op::Push => "push",
        }
    }
}

#[derive(Default)]
pub(super) struct Sync {
    running: Option<Op>,
    pub(super) progress: Option<String>,
    /// The confirm of a push: what goes out.
    confirm: Option<Fetch<GitOutgoingResult>>,
    /// The line of the last fetch, pull, push or branch action: a result or an error.
    pub(super) note: Option<Result<String, String>>,
}

impl GitScreen {
    pub fn fetch(&mut self, cx: &mut Context<Self>) {
        self.run(Op::Fetch, None, cx);
    }

    pub fn pull(&mut self, cx: &mut Context<Self>) {
        self.run(Op::Pull, None, cx);
    }

    /// Reads what a push sends and asks the confirm. Nothing is pushed before the confirm.
    pub fn ask_push(&mut self, cx: &mut Context<Self>) {
        if self.sync.running.is_some() {
            return;
        }
        let call = self.core.read(cx).link.call::<GitOutgoing>(&self.repo());
        self.sync.confirm = Some(Fetch::default());
        self.sync.note = None;
        cx.spawn(async move |this, cx| {
            let result = call.await.map_err(|e| e.to_string());
            let _ = this.update(cx, |this, cx| this.outgoing_loaded(result, cx));
        })
        .detach();
        cx.notify();
    }

    pub fn outgoing_loaded(
        &mut self,
        result: Result<GitOutgoingResult, String>,
        cx: &mut Context<Self>,
    ) {
        if self.sync.confirm.is_none() {
            return;
        }
        let mut load = Fetch::default();
        load.settle(result);
        self.sync.confirm = Some(load);
        cx.notify();
    }

    /// Pushes what the confirm listed: the core refuses the push when the branch or its head
    /// moved since.
    pub fn confirm_push(&mut self, cx: &mut Context<Self>) {
        if self.sync.running.is_some() || self.busy {
            return;
        }
        let Some(o) = self.sync.confirm.as_ref().and_then(Fetch::value) else {
            return;
        };
        if o.count == 0 {
            return;
        }
        let expect = (o.branch.clone(), o.head.clone());
        self.sync.confirm = None;
        self.run(Op::Push, Some(expect), cx);
    }

    pub fn cancel_push(&mut self, cx: &mut Context<Self>) {
        self.sync.confirm = None;
        cx.notify();
    }

    fn run(&mut self, op: Op, expect: Option<(String, String)>, cx: &mut Context<Self>) {
        if self.sync.running.is_some() || self.busy {
            return;
        }
        let p = self.repo();
        let link = self.core.read(cx).link.clone();
        let call = match op {
            Op::Fetch => {
                let call = link.call::<GitFetch>(&p);
                cx.background_spawn(async move { call.await.map_err(|e| e.to_string()) })
            }
            Op::Pull => {
                let call = link.call::<GitPull>(&p);
                cx.background_spawn(async move { call.await.map_err(|e| e.to_string()) })
            }
            Op::Push => {
                let (branch, head) = expect.unzip();
                let call = link.call::<GitPush>(&GitPushParams {
                    product: p.product,
                    repo: p.repo,
                    branch,
                    head,
                });
                cx.background_spawn(async move { call.await.map_err(|e| e.to_string()) })
            }
        };
        self.sync.running = Some(op);
        self.sync.progress = None;
        self.sync.note = None;
        cx.spawn(async move |this, cx| {
            let result = call.await;
            let _ = this.update(cx, |this, cx| this.synced(op, result, cx));
        })
        .detach();
        cx.notify();
    }

    /// The answer of a fetch, a pull or a push.
    pub fn synced(
        &mut self,
        op: Op,
        result: Result<GitSyncResult, String>,
        cx: &mut Context<Self>,
    ) {
        self.sync.running = None;
        self.sync.progress = None;
        self.sync.note = Some(match result {
            Ok(r) => match r.outcome {
                GitOutcome::Done => Ok(match op {
                    Op::Fetch => "Fetched.".into(),
                    Op::Pull => "Pulled.".into(),
                    Op::Push => "Pushed.".into(),
                }),
                GitOutcome::Diverged => Err("The branch and its upstream both have new \
                    commits, so a fast-forward pull cannot run. The tree did not change. \
                    Merge or rebase in a terminal."
                    .into()),
                _ if r.output.is_empty() => Err(format!("The {} failed.", op.word())),
                _ => Err(r.output),
            },
            Err(e) => Err(e),
        });
        self.reload(cx);
        cx.notify();
    }

    pub(super) fn take_progress(&mut self, p: GitProgressParams, cx: &mut Context<Self>) {
        if self.sync.running.is_some_and(|op| op.word() == p.op) {
            self.sync.progress = Some(p.line);
            cx.notify();
        }
    }

    pub(super) fn sync_buttons(&self, cx: &mut Context<Self>) -> Vec<kit::Button> {
        let status = self.status.value();
        let ahead = status.and_then(|s| s.ahead).unwrap_or(0);
        let behind = status.and_then(|s| s.behind).unwrap_or(0);
        let upstream = status.is_some_and(|s| s.upstream.is_some());
        let branch = status.is_some_and(|s| s.branch.is_some());
        let busy = self.sync.running.is_some() || self.busy;
        let count = |label: &str, arrow: &str, n: u32| match n {
            0 => label.to_string(),
            n => format!("{label} {arrow}{n}"),
        };
        vec![
            kit::Button::secondary("git-fetch", "Fetch")
                .small()
                .disabled(busy)
                .on_press(press(cx, |this, _, cx| this.fetch(cx))),
            kit::Button::secondary("git-pull", count("Pull", "↓", behind))
                .small()
                .disabled(busy || !upstream)
                .on_press(press(cx, |this, _, cx| this.pull(cx))),
            kit::Button::secondary("git-push", count("Push", "↑", ahead))
                .small()
                .disabled(busy || !branch)
                .on_press(press(cx, |this, _, cx| this.ask_push(cx))),
        ]
    }

    fn push_card(&self, cx: &mut Context<Self>) -> Option<Div> {
        let fetch = self.sync.confirm.as_ref()?;
        let card = layout::panel(Gap::Small)
            .debug_selector(|| "git-push-confirm".into())
            .flex_none();
        let cancel = kit::Button::secondary("git-push-cancel", "Cancel")
            .small()
            .on_press(press(cx, |this, _, cx| this.cancel_push(cx)));
        let Some(o) = fetch.value() else {
            return Some(match fetch.error() {
                Some(e) => card
                    .child(Text::ui(format!("The push cannot run: {e}")).tone(Tone::Danger))
                    .child(layout::line(Gap::Small).child(cancel)),
                None => card.child(Notice::loading(
                    "git-outgoing-loading",
                    "Reading the commits that go out",
                )),
            });
        };
        let target = format!("{}/{}", o.remote, o.remote_branch);
        let head = if o.set_upstream {
            format!("Push {} to {target}, and set it as the upstream", o.branch)
        } else {
            format!("Push {} to {target}", o.branch)
        };
        let more = o.count as usize - o.commits.len().min(o.count as usize);
        let commits = o
            .commits
            .iter()
            .map(|c| format!("{} {}", short(&c.id), c.subject))
            .collect::<Vec<_>>()
            .join("\n");
        let count = match o.count {
            0 => "No commit goes out.".to_string(),
            1 => "1 commit goes out.".to_string(),
            n => format!("{n} commits go out."),
        };
        Some(
            card.child(Text::ui(head).strong())
                .child(Text::meta(count))
                .children(
                    (!commits.is_empty())
                        .then(|| kit::Code::new("git-outgoing", "Commits", commits)),
                )
                .children((more > 0).then(|| Text::meta(format!("and {more} more"))))
                .child(
                    layout::line(Gap::Small)
                        .child(
                            kit::Button::primary("git-push-confirm-button", "Push")
                                .small()
                                .disabled(o.count == 0 || self.sync.running.is_some())
                                .on_press(press(cx, |this, _, cx| this.confirm_push(cx))),
                        )
                        .child(cancel),
                ),
        )
    }

    /// The progress, the confirm of a push and the line of the last action, under the header.
    pub(super) fn sync_strip(&self, cx: &mut Context<Self>) -> Vec<Div> {
        let mut out = Vec::new();
        if let Some(op) = self.sync.running {
            let line = self
                .sync
                .progress
                .clone()
                .unwrap_or_else(|| format!("The {} runs…", op.word()));
            out.push(
                layout::panel(Gap::Tight)
                    .debug_selector(|| "git-progress".into())
                    .flex_none()
                    .child(Text::mono(line)),
            );
        }
        out.extend(self.push_card(cx));
        if let Some(note) = &self.sync.note {
            let (tone, t) = match note {
                Ok(t) => (Tone::Quiet, t.clone()),
                Err(e) => (Tone::Danger, e.clone()),
            };
            let long = t.lines().count() > 6;
            out.push(
                layout::panel(Gap::Tight)
                    .debug_selector(|| "git-sync-note".into())
                    .flex_none()
                    .child(if long {
                        kit::Code::new("git-sync-output", "Output", t).into_any_element()
                    } else {
                        Text::ui(t).tone(tone).into_any_element()
                    }),
            );
        }
        out
    }
}
