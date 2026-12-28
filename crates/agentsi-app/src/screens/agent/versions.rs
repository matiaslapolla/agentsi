//! The part "Versions": each save, how it differs from the present one, and the way back.

use agentsi_proto::agents_api::{AgentVersion, Author};
use agentsi_ui::kit::{Button, Code, Gap, Row, Rows, Text, layout};
use gpui_kit::*;

use super::{AgentScreen, quiet_line, words};
use crate::screens::detail;

fn author(a: Author) -> &'static str {
    match a {
        Author::Owner => "You",
        Author::Migration => "The upgrade to 0.3.0",
        Author::Template => "From a template",
        Author::Draft => "A draft that you saved",
        Author::Reflection => "A change that you approved",
    }
}

fn detail_of(v: &AgentVersion) -> String {
    let mut text = format!("{} · {}", crate::format::date_of(&v.at), author(v.author));
    if let Some(note) = &v.note {
        text.push_str(" · ");
        text.push_str(note);
    }
    text
}

impl AgentScreen {
    pub(super) fn versions_part(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let entity = cx.entity();
        let Some(versions) = self.versions.value() else {
            return vec![
                detail::not_loaded(&self.versions, "the versions", move |_, cx| {
                    entity.update(cx, |this, cx| this.reload(cx))
                })
                .into_any_element(),
            ];
        };
        let present = self.agent().map_or(0, |a| a.agent.version);
        let shown = self
            .version
            .and_then(|n| versions.iter().find(|v| v.version == n))
            .or_else(|| versions.iter().find(|v| v.version != present))
            .or_else(|| versions.first());
        let chosen = shown.map(|v| v.version);
        let rows = versions.iter().map(|v| {
            let entity = entity.clone();
            let n = v.version;
            let title = if n == present {
                format!("Version {n}, the present one")
            } else {
                format!("Version {n}")
            };
            Row::new(("agent-version", n as usize), title)
                .detail(detail_of(v))
                .selected(chosen == Some(n))
                .on_open(move |_, cx| {
                    entity.update(cx, |this, cx| {
                        this.version = Some(n);
                        cx.notify();
                    })
                })
        });
        let mut parts = vec![
            Rows::new("agent-versions", "Versions of the agent")
                .rows(rows)
                .into_any_element(),
        ];
        let (Some(old), Some(new)) = (shown, versions.iter().find(|v| v.version == present)) else {
            return parts;
        };
        if old.version == present {
            parts.push(quiet_line("Each save makes a version here.").into_any_element());
            return parts;
        }
        let number = old.version;
        let change = words::diff(&words::sheet(&old.content), &words::sheet(&new.content));
        let mut block = layout::column(Gap::Small).child(Text::heading(format!(
            "From version {number} to the present one"
        )));
        block = match change {
            Some(text) => block
                .child(quiet_line("- was in the old version. + came after it."))
                .child(Code::new(("agent-diff", number as usize), "Difference", text).diff()),
            None => block.child(quiet_line("The two are the same.")),
        };
        let back = entity.clone();
        parts.push(
            block
                .child(
                    layout::line(Gap::Small).child(
                        Button::secondary("agent-revert", format!("Bring back version {number}"))
                            .disabled(self.busy || self.dirty(cx))
                            .on_press(move |_, cx| {
                                back.update(cx, |this, cx| this.revert(number, cx))
                            }),
                    ),
                )
                .into_any_element(),
        );
        parts
    }
}
