//! One row of the conversation: a message, a block of steps, a question of an agent, or a line
//! about the conversation.

use agentsi_proto::permission_api::{
    Permission, PermissionAnswer, PermissionKind, PermissionState, ThreadsPermissionAnswer,
    ThreadsPermissionAnswerParams,
};
use agentsi_proto::threads_api::{
    Attachment, LinkWay, StepKind, StepStatus, ThreadEntry, ThreadItem, WrittenBy,
};
use agentsi_ui::kit::{
    self, Answer, Asked, Gap, Message, PermissionBlock, Reply, ToolLine, Work, layout,
};
use gpui_kit::*;

use super::rows::{self, FAILED_SHOWN, Kind, LIVE_STEPS};
use super::{ChatScreen, attached};
use crate::format;
use crate::nav::Nav;
use crate::screens::ScreenSpec;
use crate::voice;

/// The name of who wrote an item, with the provider when it is not the usual one.
pub(super) fn who(by: Option<&WrittenBy>) -> String {
    match by {
        Some(b) => match &b.provider {
            Some(p) if p.experimental => format!("{} · {}", b.name, p.name),
            _ => b.name.clone(),
        },
        None => "Agent".into(),
    }
}

fn work(status: StepStatus) -> Work {
    match status {
        StepStatus::Running => Work::Running,
        StepStatus::Done => Work::Done,
        StepStatus::Failed => Work::Failed,
        StepStatus::Denied => Work::Failed,
        StepStatus::Stopped => Work::Idle,
    }
}

fn answer_of(a: Answer) -> PermissionAnswer {
    match a {
        Answer::Allow => PermissionAnswer::Allow,
        Answer::AllowInChat => PermissionAnswer::AllowInChat,
        Answer::Deny => PermissionAnswer::Deny,
    }
}

impl ChatScreen {
    pub(super) fn draw(
        &mut self,
        i: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(row) = self.rows.get(i).copied() else {
            return div().into_any_element();
        };
        match row.kind {
            Kind::Live => self.live_message(cx),
            Kind::Work { live, open } => self.block(row.first, row.last, live, open, cx),
            Kind::Step => match self.items.get(row.first).cloned() {
                Some(e) => layout::inset().child(self.step(&e, cx)).into_any_element(),
                None => div().into_any_element(),
            },
            Kind::Item => match self.items.get(row.first).cloned() {
                Some(e) => self.item_row(e, i + 1 == self.rows.len(), window, cx),
                None => div().into_any_element(),
            },
        }
    }

    fn live_message(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(live) = &self.live else {
            return div().into_any_element();
        };
        // The agent in charge writes, or one that a meeting added.
        let name = self
            .row(cx)
            .filter(|t| t.agent.id == live.agent)
            .map_or_else(|| live.agent.clone(), |t| t.agent.name.clone());
        let name = if name.is_empty() {
            "Agent".into()
        } else {
            name
        };
        Message::reply("live", name, live.text.clone(), Reply::Streaming).into_any_element()
    }

    fn block(
        &mut self,
        first: i64,
        last: i64,
        live: bool,
        open: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sum = rows::sum(self.items.between(first, last));
        let state = if live { Work::Running } else { Work::Done };
        let toggle = self.press(cx, move |this, _, cx| this.toggle_block(first, cx));
        let head =
            ToolLine::new(("block", first as usize), sum.line(live), state).toggles(open, toggle);
        // An open block has a row for each step.
        if open {
            return head.into_any_element();
        }
        let shown: Vec<ThreadEntry> = if live {
            let mut last_ones: Vec<_> = self
                .items
                .between(first, last)
                .rev()
                .take(LIVE_STEPS)
                .cloned()
                .collect();
            last_ones.reverse();
            last_ones
        } else {
            Vec::new()
        };
        // A failed step stays in view, also when it is not one of the last ones.
        let failed: Vec<ThreadEntry> = sum
            .failed
            .iter()
            .filter(|seq| !shown.iter().any(|e| e.seq == **seq))
            .filter_map(|seq| self.items.get(*seq).cloned())
            .collect();
        let more = failed.len().saturating_sub(FAILED_SHOWN);
        let lines: Vec<AnyElement> = failed
            .iter()
            .skip(more)
            .chain(&shown)
            .map(|e| self.step(e, cx))
            .collect();
        layout::column(Gap::Tight)
            .child(head)
            .children((!lines.is_empty()).then(|| {
                layout::inset()
                    .children((more > 0).then(|| {
                        kit::Text::meta(format!("{more} more failed. Open the steps to see them."))
                    }))
                    .children(lines)
            }))
            .into_any_element()
    }

    /// One step. A press shows what it gave.
    fn step(&mut self, e: &ThreadEntry, cx: &mut Context<Self>) -> AnyElement {
        let seq = e.seq;
        let id = ("step", seq as usize);
        match &e.item {
            ThreadItem::Step {
                step,
                title,
                status,
                ms,
                has_output,
                ..
            } => {
                let mut line = ToolLine::new(id, title.clone(), work(*status));
                if *status == StepStatus::Denied {
                    line = line.note("Denied");
                } else if let Some(ms) = ms.filter(|ms| *ms >= 1000) {
                    line = line.note(rows::time(ms));
                }
                if !has_output {
                    return line.into_any_element();
                }
                let output = self.outputs.get(&seq);
                line = line.toggles(
                    output.is_some(),
                    self.press(cx, move |this, _, cx| this.toggle_step(seq, cx)),
                );
                let Some(output) = output else {
                    return line.into_any_element();
                };
                let body = match (output.value(), output.error()) {
                    (Some(Some(text)), _) => {
                        let (name, diff) = match step {
                            StepKind::Edit => ("Change", true),
                            StepKind::Command => ("Output", false),
                            _ => ("Result", false),
                        };
                        let code = kit::Code::new(("output", seq as usize), name, text.clone());
                        if diff { code.diff() } else { code }.into_any_element()
                    }
                    (Some(None), _) => kit::Text::meta("It gave no text.").into_any_element(),
                    (None, Some(why)) => kit::Notice::error(
                        ("output-failed", seq as usize),
                        "The output did not load",
                        why.to_string(),
                        self.press(cx, move |this, _, cx| this.read_output(seq, cx)),
                    )
                    .inline()
                    .into_any_element(),
                    (None, None) => {
                        kit::Notice::loading(("output-loads", seq as usize), "Loading the output")
                            .inline()
                            .into_any_element()
                    }
                };
                layout::column(Gap::Tight)
                    .child(line)
                    .child(layout::inset().child(body))
                    .into_any_element()
            }
            ThreadItem::Tool { line } => {
                ToolLine::new(id, line.clone(), Work::Done).into_any_element()
            }
            ThreadItem::Permission { permission } => {
                let words = if permission.state == PermissionState::AllowedInChat {
                    "You allowed it in this chat"
                } else {
                    "You allowed it"
                };
                ToolLine::new(id, permission.title.clone(), Work::Done)
                    .note(words)
                    .into_any_element()
            }
            _ => div().into_any_element(),
        }
    }

    fn item_row(
        &mut self,
        e: ThreadEntry,
        last: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let seq = e.seq;
        let id = ("item", seq as usize);
        let time = format::when(&e.at);
        match &e.item {
            ThreadItem::Owner { text, attachments } => {
                let state = self.text(seq, text, cx);
                let chips = attachments.iter().enumerate().map(|(i, a)| {
                    let picture = match a {
                        Attachment::Image { id, .. } => self.image(id, cx),
                        _ => None,
                    };
                    let (icon, name) = attached(a);
                    match picture {
                        Some(image) => layout::picture(image, name).into_any_element(),
                        None => kit::Chip::new(("chip", i), icon, name).into_any_element(),
                    }
                });
                let chips: Vec<AnyElement> = chips.collect();
                let mut message = Message::owner(id, state).time(time).copy_text(text.clone());
                // The message of an `@all` plays its answers and its card.
                if !self.spoken(seq).is_empty() {
                    message = message.on_play(
                        self.plays_turn(seq, cx),
                        self.press(cx, move |this, _, cx| this.play(seq, cx)),
                    );
                }
                message
                    .children((!chips.is_empty()).then(|| layout::line(Gap::Small).children(chips)))
                    .into_any_element()
            }
            ThreadItem::Reply { text, partial } => {
                let end = if *partial {
                    Reply::Stopped
                } else {
                    Reply::Complete
                };
                self.message(&e, text, end, cx).into_any_element()
            }
            ThreadItem::Text { text } => self
                .message(&e, text, Reply::Complete, cx)
                .into_any_element(),
            ThreadItem::Permission { permission } => self.permission(permission, cx),
            ThreadItem::View {
                view,
                checked,
                html_len,
            } => self.view(&e, view, checked, *html_len, last, window, cx),
            ThreadItem::Meeting { run } => self.meeting_row(&e, run, cx),
            ThreadItem::Answer { text, answer } => self.answer_row(&e, text, answer, cx),
            ThreadItem::Card { card, text } => self.card_row(&e, card, text, cx),
            ThreadItem::Brief { ask } => self.brief_row(seq, ask, window, cx),
            ThreadItem::Note { text, .. } | ThreadItem::Info { text } => {
                kit::Text::meta(text.clone()).quiet().into_any_element()
            }
            ThreadItem::Link {
                way,
                thread,
                name,
                title,
                ..
            } => {
                let what = match way {
                    LinkWay::Opened => format!("{name} answers in another chat: {title}"),
                    LinkWay::From => format!("This chat comes from: {title}"),
                };
                let spec = ScreenSpec::chat(&self.product, thread);
                kit::Row::new(id, what)
                    .icon(kit::Icon::Message)
                    .on_open(move |_, cx| Nav::open(cx, spec.clone()))
                    .into_any_element()
            }
            ThreadItem::End {
                cost_usd,
                tokens,
                duration_ms,
                stopped,
                error,
            } => {
                let mut facts = vec![rows::time(*duration_ms)];
                if *cost_usd > 0. {
                    facts.push(format::usd(*cost_usd));
                }
                if let Some(n) = tokens {
                    facts.push(format!("{} tokens", format::compact(*n)));
                }
                if *stopped {
                    facts.insert(0, "You stopped it".into());
                }
                let facts = facts.join(" · ");
                match error {
                    Some(why) => layout::column(Gap::Tight)
                        .child(self.failure(id, "The agent did not finish", why, last, cx))
                        .child(kit::Text::meta(facts))
                        .into_any_element(),
                    None => kit::Text::meta(facts).into_any_element(),
                }
            }
            ThreadItem::Error { message } => {
                self.failure(id, "The agent did not run", message, last, cx)
            }
            // A step is a part of a block.
            ThreadItem::Step { .. } | ThreadItem::Tool { .. } => self.step(&e, cx),
        }
    }

    /// Why a run failed. Only the last one can run again.
    fn failure(
        &self,
        id: (&'static str, usize),
        what: &'static str,
        why: &str,
        last: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        if last && !self.busy(cx) {
            return kit::Notice::error(
                id,
                what,
                why.to_string(),
                self.press(cx, |this, _, cx| this.again(cx)),
            )
            .inline()
            .into_any_element();
        }
        layout::said(Work::Failed, format!("{what}: {why}")).into_any_element()
    }

    /// The voice speaks an answer or the card of the meeting of the message `seq`.
    pub(super) fn plays_turn(&self, seq: i64, cx: &mut Context<Self>) -> bool {
        let voice = voice::shared(&self.core, cx);
        let voice = voice.read(cx);
        self.spoken(seq)
            .iter()
            .any(|p| voice.speaks(&self.thread, p.seq).is_some())
    }

    /// A message of an agent, with Play and Copy.
    pub(super) fn message(
        &mut self,
        e: &ThreadEntry,
        text: &str,
        end: Reply,
        cx: &mut Context<Self>,
    ) -> Message {
        let seq = e.seq;
        let state = self.text(seq, text, cx);
        // The row can come into view while its sentence sounds.
        let voice = voice::shared(&self.core, cx);
        let speaks = voice.read(cx).speaks(&self.thread, seq).is_some();
        Message::reply(("item", seq as usize), who(e.by.as_ref()), state, end)
            .time(format::when(&e.at))
            .copy_text(text.to_string())
            .on_play(
                speaks,
                self.press(cx, move |this, _, cx| this.play(seq, cx)),
            )
    }

    fn permission(&mut self, p: &Permission, cx: &mut Context<Self>) -> AnyElement {
        let now = match (self.answers.get(&p.id), p.state) {
            (Some(now), PermissionState::Waiting) => now.clone(),
            (_, PermissionState::Waiting) => Asked::Waiting,
            (_, PermissionState::Allowed) => Asked::Answered(Answer::Allow),
            (_, PermissionState::AllowedInChat) => Asked::Answered(Answer::AllowInChat),
            (_, PermissionState::Denied) => Asked::Answered(Answer::Deny),
            (_, PermissionState::Ended) => Asked::Ended(
                p.ended
                    .clone()
                    .unwrap_or_else(|| "Nothing was done.".into())
                    .into(),
            ),
        };
        let name = match p.kind {
            PermissionKind::Command => "Command",
            PermissionKind::Edit => "Change",
            PermissionKind::Other => "Action",
        };
        let (me, id) = (cx.weak_entity(), p.id.clone());
        let mut block = PermissionBlock::new(
            SharedString::from(format!("permission:{}", p.id)),
            p.title.clone(),
            name,
            p.detail.clone(),
            now,
            move |answer, _, cx| {
                let _ = me.update(cx, |this, cx| this.answer(&id, answer, cx));
            },
        )
        .warnings(p.warnings.clone());
        if p.kind == PermissionKind::Edit {
            block = block.diff();
        }
        if let Some(reason) = &p.reason {
            block = block.quote(p.agent_name.clone(), reason.clone());
        }
        if let Some(covers) = &p.in_chat {
            block = block.in_chat(covers.clone());
        }
        if p.not_in_copy > 0 {
            block = block.note(match p.not_in_copy {
                1 => "1 file with open changes in your project is not in the work copy.".into(),
                n => {
                    format!("{n} files with open changes in your project are not in the work copy.")
                }
            });
        }
        block.into_any_element()
    }

    /// The agent waits for this, so the answer goes at once.
    pub(super) fn answer(&mut self, id: &str, answer: Answer, cx: &mut Context<Self>) {
        if matches!(self.answers.get(id), Some(Asked::Answering(_))) {
            return;
        }
        self.answers
            .insert(id.to_string(), Asked::Answering(answer));
        let call = self.core.read(cx).link.call::<ThreadsPermissionAnswer>(
            &ThreadsPermissionAnswerParams {
                id: id.to_string(),
                answer: answer_of(answer),
            },
        );
        let id = id.to_string();
        cx.spawn(async move |this, cx| {
            let result = call.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    // The item comes with the answer.
                    Ok(_) => {}
                    Err(e) => {
                        this.answers.insert(id, Asked::Failed(e.to_string().into()));
                    }
                }
                this.cards_changed(cx);
            });
        })
        .detach();
        self.cards_changed(cx);
    }
}
