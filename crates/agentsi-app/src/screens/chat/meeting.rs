//! A meeting in the conversation: who answers, each answer, the card with the decisions, and the
//! brief that the first meeting of a project asks for.

use std::collections::HashMap;

use agentsi_proto::meeting_api::{
    BriefAnswers, BriefAsk, BriefState, CardDecision, Claim, ClaimSource, MeetingAnswer,
    MeetingBrief, MeetingBriefParams, MeetingCard, MeetingRun, MeetingState, MemberState,
};
use agentsi_proto::threads_api::ThreadEntry;
use agentsi_ui::kit::{self, Gap, Object, ObjectBlock, Reply, Work, layout};
use gpui_kit::*;

use super::ChatScreen;
use super::rows::{count, time};
use crate::format;
use crate::nav::Nav;
use crate::screens::ScreenSpec;
use crate::voice;

/// The fields of a brief that the owner fills in.
struct Form {
    fields: Vec<(String, kit::Area)>,
    /// The answers go to the core.
    sending: bool,
    error: Option<String>,
}

#[derive(Default)]
pub(super) struct Forms(HashMap<i64, Form>);

/// The sources of a claim in one line. One that AgentSI did not find says so.
fn sources(all: &[ClaimSource]) -> Option<String> {
    if all.is_empty() {
        return None;
    }
    let names: Vec<String> = all
        .iter()
        .map(|s| match s.valid {
            Some(false) => format!("{} (not found)", s.reference),
            _ => s.reference.clone(),
        })
        .collect();
    Some(format!("Sources: {}", names.join(", ")))
}

/// The sources of a claim, or the mark that it has none.
fn proof(all: &[ClaimSource], unsourced: bool) -> Vec<AnyElement> {
    let line = sources(all).map(|s| kit::Text::meta(s).quiet().into_any_element());
    let none = unsourced
        .then(|| layout::said(Work::NeedsYou, "No source that AgentSI found").into_any_element());
    line.into_iter().chain(none).collect()
}

fn claim(c: &Claim) -> Div {
    layout::column(Gap::Tight)
        .child(kit::Text::ui(c.title.clone()).strong())
        .children((!c.why.is_empty()).then(|| kit::Text::ui(c.why.clone()).quiet()))
        .children(proof(&c.sources, c.unsourced))
}

/// The state of a meeting in one line.
fn state_line(run: &MeetingRun) -> (Work, String) {
    let total = run.agents.len();
    let of = |state: MemberState| run.agents.iter().filter(|a| a.state == state).count();
    let answered = of(MemberState::Answered);
    match run.state {
        MeetingState::Answering => (Work::Running, format!("{answered} of {total} answered")),
        MeetingState::Summing => (Work::Running, "PM writes the card".into()),
        MeetingState::Done => (Work::Done, format!("{answered} of {total} answered")),
        MeetingState::Stopped => (Work::Idle, "You stopped it. There is no card".into()),
        MeetingState::Failed => (Work::Failed, "There is no card".into()),
        MeetingState::Interrupted => (
            Work::Failed,
            "AgentSI stopped during the meeting. There is no card".into(),
        ),
    }
}

impl ChatScreen {
    pub(super) fn meeting_row(
        &mut self,
        e: &ThreadEntry,
        run: &MeetingRun,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let seq = e.seq;
        let (work, line) = state_line(run);
        let agents = run.agents.iter().enumerate().map(|(i, a)| {
            let (work, word) = match a.state {
                MemberState::Working if run.state.runs() => (Work::Running, "answers"),
                MemberState::Working | MemberState::Stopped => (Work::Idle, "stopped"),
                MemberState::Answered => (Work::Done, "answered"),
                MemberState::Failed => (Work::Failed, "did not answer"),
            };
            let provider = a.provider.as_ref().filter(|p| p.experimental);
            let note = match provider {
                Some(p) => format!("{} · {word}", p.name),
                None => word.to_string(),
            };
            let row = kit::Row::new(("member", i), a.name.clone())
                .status(work)
                .note(note);
            let row = match &a.reason {
                Some(why) => row.detail(why.clone()),
                None => row,
            };
            // A press goes to the answer.
            match a.answer {
                Some(answer) => row.on_open(self.press(cx, move |this, _, cx| {
                    if let Some(i) = this.rows.iter().position(|r| r.first == answer) {
                        this.place.show(i);
                        cx.notify();
                    }
                })),
                None => row,
            }
        });
        let agents: Vec<_> = agents.collect();
        let play = (!self.spoken(seq).is_empty()).then(|| {
            let on = self.plays_turn(seq, cx);
            let (icon, name) = if on {
                (kit::Icon::Stop, "Stop the voice")
            } else {
                (kit::Icon::Play, "Play the meeting")
            };
            layout::line(Gap::Small).child(
                kit::Button::secondary(("play-meeting", seq as usize), name)
                    .small()
                    .with_icon(icon)
                    .on_press(self.press(cx, move |this, _, cx| this.play_meeting(seq, cx))),
            )
        });
        ObjectBlock::new(
            ("meeting", seq as usize),
            "Meeting",
            Object::Own(kit::Icon::Agent),
        )
        .child(kit::Status::word(work).text(line))
        .child(kit::Rows::new(("members", seq as usize), "Agents of the meeting").rows(agents))
        .children(run.message.clone().map(|m| kit::Text::ui(m).quiet()))
        .children(play)
        .into_any_element()
    }

    fn play_meeting(&mut self, seq: i64, cx: &mut Context<Self>) {
        if self.plays_turn(seq, cx) {
            voice::shared(&self.core, cx).update(cx, |v, cx| v.stop(cx));
        } else {
            self.play(seq, cx);
        }
    }

    pub(super) fn answer_row(
        &mut self,
        e: &ThreadEntry,
        text: &str,
        answer: &MeetingAnswer,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let claims: Vec<Div> = answer.claims.iter().map(claim).collect();
        let concerns: Vec<Div> = answer
            .concerns
            .iter()
            .map(|c| layout::said(Work::NeedsYou, format!("Risk: {c}")))
            .collect();
        let mut facts = vec![time(answer.duration_ms)];
        facts.extend(answer.cost_usd.filter(|c| *c > 0.).map(format::usd));
        facts.extend(
            answer
                .tokens
                .map(|n| format!("{} tokens", format::compact(n))),
        );
        self.message(e, text, Reply::Complete, cx)
            .children(claims)
            .children(concerns)
            .child(kit::Text::meta(facts.join(" · ")))
            .into_any_element()
    }

    pub(super) fn card_row(
        &mut self,
        e: &ThreadEntry,
        card: &MeetingCard,
        text: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let seq = e.seq;
        let summary = if card.summary.is_empty() {
            text
        } else {
            &card.summary
        };
        let state = self.text(seq, summary, cx);
        let voice = voice::shared(&self.core, cx);
        let speaks = voice.read(cx).speaks(&self.thread, seq).is_some();
        let failures = (!card.failures.is_empty()).then(|| {
            layout::column(Gap::Tight)
                .child(layout::said(
                    Work::NeedsYou,
                    "The check of the sources found this",
                ))
                .children(
                    card.failures
                        .iter()
                        .map(|f| layout::inset().child(kit::Text::ui(f.clone()).quiet())),
                )
        });
        let decisions: Vec<AnyElement> = card
            .decisions
            .iter()
            .map(|d| self.card_decision(d, cx))
            .collect();
        let spec = ScreenSpec::minute(&self.product, &card.minutes);
        let shown = card.decisions.len() as u32;
        let more = (card.decisions_total > shown).then(|| {
            let spec = spec.clone();
            layout::line(Gap::Small)
                .child(kit::Text::ui(format!(
                    "This card has {shown} of {} decisions.",
                    card.decisions_total
                )))
                .child(
                    kit::Button::secondary(("all-decisions", seq as usize), "See all of them")
                        .small()
                        .on_press(move |_, cx| Nav::open(cx, spec.clone())),
                )
        });
        let disagreements: Vec<Div> = card
            .disagreements
            .iter()
            .map(|d| {
                layout::column(Gap::Tight)
                    .child(kit::Text::ui(format!("They disagree: {}", d.topic)).strong())
                    .children(d.positions.iter().map(|p| {
                        layout::inset()
                            .child(kit::Text::ui(format!("{}: {}", p.by.name, p.view)).quiet())
                    }))
            })
            .collect();
        let missing: Vec<Div> = card
            .missing
            .iter()
            .map(|m| {
                layout::said(
                    Work::Failed,
                    format!("{} did not answer: {}", m.by.name, m.reason),
                )
            })
            .collect();
        let mut facts = vec![format::usd(card.cost_usd)];
        facts.extend(
            card.tokens
                .map(|n| format!("{} tokens", format::compact(n))),
        );
        let end = layout::line(Gap::Small)
            .child(kit::Text::meta(facts.join(" · ")))
            .child(
                kit::Button::quiet(("minutes", seq as usize), "Open the minutes")
                    .small()
                    .on_press(move |_, cx| Nav::open(cx, spec.clone())),
            );
        kit::Message::reply(
            ("item", seq as usize),
            "Result of the meeting",
            state,
            Reply::Complete,
        )
        .time(format::when(&e.at))
        .copy_text(text.to_string())
        .on_play(
            speaks,
            self.press(cx, move |this, _, cx| this.play(seq, cx)),
        )
        .children(failures)
        .children(decisions)
        .children(more)
        .children(disagreements)
        .children(missing)
        .child(end)
        .into_any_element()
    }

    fn card_decision(&mut self, d: &CardDecision, cx: &mut Context<Self>) -> AnyElement {
        let by = d.by.as_ref().map(|b| b.name.as_str());
        let block = match d.id {
            Some(id) => self.decision(
                id,
                &d.text,
                Some(&d.why),
                by,
                d.action.as_deref(),
                &d.status,
                cx,
            ),
            None => layout::column(Gap::Tight)
                .child(kit::Text::ui(d.text.clone()).strong())
                .child(kit::Text::meta("This decision was deleted."))
                .into_any_element(),
        };
        layout::column(Gap::Tight)
            .child(block)
            .children(proof(&d.sources, d.unsourced))
            .into_any_element()
    }

    // ---- The brief --------------------------------------------------------------------

    pub(super) fn brief_row(
        &mut self,
        seq: i64,
        ask: &BriefAsk,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = seq as usize;
        let block = ObjectBlock::new(
            ("brief", id),
            "About the project",
            Object::Own(kit::Icon::Book),
        );
        let closed = match ask.state {
            BriefState::Open => None,
            BriefState::Answered => Some("You answered. The meeting uses it."),
            BriefState::Skipped => Some("You skipped this."),
        };
        if let Some(text) = closed {
            self.meeting.0.remove(&seq);
            return block.child(kit::Text::ui(text).quiet()).into_any_element();
        }
        let form = self.meeting.0.entry(seq).or_insert_with(|| Form {
            fields: ask
                .questions
                .iter()
                .map(|q| (q.field.clone(), kit::area("", window, cx)))
                .collect(),
            sending: false,
            error: None,
        });
        let sending = form.sending;
        let error = form.error.clone();
        let fields = ask
            .questions
            .iter()
            .zip(&form.fields)
            .map(|(q, (name, text))| {
                kit::Field::area(
                    SharedString::from(format!("brief-{name}")),
                    q.text.clone(),
                    text,
                )
                .disabled(sending)
            });
        let fields: Vec<_> = fields.collect();
        block
            .child(kit::Text::ui(ask.text.clone()))
            .children(fields)
            .child(
                layout::line(Gap::Small)
                    .child(
                        kit::Button::primary(("send-brief", id), "Start the meeting")
                            .small()
                            .loading(sending)
                            .on_press(
                                self.press(cx, move |this, _, cx| this.send_brief(seq, true, cx)),
                            ),
                    )
                    .child(
                        kit::Button::secondary(("skip-brief", id), "Skip")
                            .small()
                            .disabled(sending)
                            .on_press(
                                self.press(cx, move |this, _, cx| this.send_brief(seq, false, cx)),
                            ),
                    ),
            )
            .children(error.map(|e| layout::said(Work::Failed, e)))
            .into_any_element()
    }

    pub(super) fn send_brief(&mut self, seq: i64, answer: bool, cx: &mut Context<Self>) {
        let Some(form) = self.meeting.0.get_mut(&seq).filter(|f| !f.sending) else {
            return;
        };
        let answers = answer.then(|| {
            let mut a = BriefAnswers::default();
            for (name, text) in &form.fields {
                let text = text.read(cx).value().trim().to_string();
                match name.as_str() {
                    "what" => a.what = text,
                    "audience" => a.audience = text,
                    "goal" => a.goal = text,
                    _ => {}
                }
            }
            a
        });
        let empty = form
            .fields
            .iter()
            .filter(|(_, t)| t.read(cx).value().trim().is_empty())
            .count();
        if answer && empty > 0 {
            form.error = Some(format!(
                "{} has no answer yet. Answer each one, or skip.",
                count(empty, "question")
            ));
            self.cards_changed(cx);
            return;
        }
        form.sending = true;
        form.error = None;
        let call = self
            .core
            .read(cx)
            .link
            .call::<MeetingBrief>(&MeetingBriefParams {
                thread: self.thread.clone(),
                seq,
                answers,
            });
        cx.spawn(async move |this, cx| {
            let result = call.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(form) = this.meeting.0.get_mut(&seq) {
                    form.sending = false;
                    form.error = result.err().map(|e| e.to_string());
                }
                this.cards_changed(cx);
            });
        })
        .detach();
        self.cards_changed(cx);
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    // `gpui_kit::*` has a macro with the same name.
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn a_source_that_agentsi_did_not_find_says_so() {
        let all: Vec<ClaimSource> = serde_json::from_value(json!([
            {"type": "path", "ref": "src/a.rs", "valid": true},
            {"type": "commit", "ref": "abc", "valid": false},
            {"type": "story", "ref": "S1", "valid": null}]))
        .unwrap();
        assert_eq!(
            sources(&all).unwrap(),
            "Sources: src/a.rs, abc (not found), S1"
        );
        assert_eq!(sources(&[]), None);
        assert_eq!(proof(&[], true).len(), 1);
    }

    #[test]
    fn the_state_says_how_many_answered() {
        let run = |state: &str| -> MeetingRun {
            serde_json::from_value(json!({"meeting": "m", "question": "q", "state": state,
                "minutes": null, "message": null, "agents": [
                {"agent": "pm", "name": "PM", "provider": null, "model": null, "state": "answered", "answer": 3, "reason": null},
                {"agent": "qa", "name": "QA", "provider": null, "model": null, "state": "working", "answer": null, "reason": null}]}))
            .unwrap()
        };
        assert_eq!(
            state_line(&run("answering")),
            (Work::Running, "1 of 2 answered".into())
        );
        assert_eq!(state_line(&run("failed")).0, Work::Failed);
    }
}
