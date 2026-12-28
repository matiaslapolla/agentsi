//! The result of an agent that a trigger started. It shows in place of the record, and the list
//! keeps its place. The answer is only text: a commit or a ticket can have put words in it.

use agentsi_proto::triggers_api::{
    RUNS_MAX, Reason, RunState, TriggerRun, TriggersRuns, TriggersRunsParams,
};
use agentsi_ui::kit::{Button, Gap, Icon, Text, Work, layout};
use gpui_kit::*;

use super::{ActivityScreen, press};
use crate::format;
use crate::screens::detail::{self, Fetch};

pub struct Opened {
    id: i64,
    pub(super) data: Fetch<TriggerRun>,
}

fn said(run: &TriggerRun) -> (Work, &'static str) {
    match run.state {
        RunState::Running => (Work::Running, "It works now."),
        RunState::Done => (Work::Done, "It is done."),
        RunState::Nothing => (Work::Done, "It found nothing to say."),
        RunState::Failed => (Work::Failed, "It failed."),
        RunState::CostLimit => (Work::Failed, "It reached its limit of cost."),
        RunState::TimeLimit => (Work::Failed, "It reached its limit of time."),
        RunState::Stopped => (Work::Idle, "You stopped it."),
    }
}

fn reason(r: &Reason) -> &str {
    let (Reason::Schedule { text }
    | Reason::Commit { text }
    | Reason::Ci { text }
    | Reason::Ticket { text }) = r
    else {
        return "You tried it";
    };
    text
}

impl ActivityScreen {
    pub(super) fn open_run(&mut self, id: i64, cx: &mut Context<Self>) {
        self.run = Some(Opened {
            id,
            data: Fetch::default(),
        });
        let params = TriggersRunsParams {
            product: Some(self.product.clone()),
            agent: None,
            limit: Some(RUNS_MAX),
        };
        let call = self.core.read(cx).link.call::<TriggersRuns>(&params);
        cx.spawn(async move |this, cx| {
            let result = match call.await {
                Ok(r) => r
                    .runs
                    .into_iter()
                    .find(|r| r.id == id)
                    .ok_or_else(|| "AgentSI does not have this result any more.".to_string()),
                Err(e) => Err(e.said()),
            };
            let _ = this.update(cx, |this, cx| {
                if let Some(open) = this.run.as_mut().filter(|r| r.id == id) {
                    open.data.settle(result);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn close_run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.run = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(super) fn run_view(&self, cx: &mut Context<Self>) -> Div {
        let Some(open) = &self.run else {
            return layout::rest();
        };
        let back = Button::secondary("run-back", "Back to the record")
            .with_icon(Icon::Back)
            .on_press(press(cx, |this: &mut Self, window, cx| {
                this.close_run(window, cx)
            }));
        let part = layout::column(Gap::Medium).child(layout::line(Gap::Small).child(back));
        let id = open.id;
        let again = press(cx, move |this: &mut Self, _, cx| this.open_run(id, cx));
        let part = match open.data.value() {
            None => part.child(detail::not_loaded(&open.data, "the result", again)),
            Some(run) => {
                let (work, state) = said(run);
                let about = [run.provider.name.clone(), format::when(&run.started_at)];
                let texts = [run.message.as_ref(), run.answer.as_ref()];
                part.child(Text::heading(run.name.clone()))
                    .child(Text::meta(about.join(" · ")))
                    .children(
                        run.reasons
                            .iter()
                            .map(|r| Text::meta(reason(r).to_string())),
                    )
                    .child(layout::said(work, state))
                    .children(
                        texts
                            .into_iter()
                            .flatten()
                            .map(|t| Text::reading(t.clone())),
                    )
            }
        };
        detail::body("activity-run", "Result", part)
    }
}
