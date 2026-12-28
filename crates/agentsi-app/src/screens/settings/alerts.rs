//! The tones, the system notifications and the quiet hours (see `crate::alerts_file`). A new
//! volume plays the tone `attention` once.

use std::time::Instant;

use agentsi_ui::kit::{self, Gap, Work, layout};
use gpui_kit::*;

use super::{SettingsScreen, named, problem, said, with_current};
use crate::alerts_file::{self, AlertsConfig, Minute, format_time};
use crate::chime::{self, ChimeGlobal};

const VOLUMES: [u8; 5] = [0, 25, 50, 75, 100];
/// The quiet hours of the choice, from and to.
const QUIET: [(Minute, Minute); 2] = [(22 * 60, 8 * 60), (23 * 60, 7 * 60)];

fn quiet_label(range: Option<(Minute, Minute)>) -> String {
    match range {
        None => "Off".into(),
        Some((from, to)) => format!("{} to {}", format_time(from), format_time(to)),
    }
}

impl SettingsScreen {
    fn change_alerts(
        &mut self,
        control: &'static str,
        f: impl FnOnce(&mut AlertsConfig),
        cx: &mut Context<Self>,
    ) {
        match alerts_file::change(cx, f) {
            Ok(()) => self.refused.remove(control),
            Err(e) => self.refused.insert(control.into(), e),
        };
        cx.notify();
    }

    fn alert_switch(
        &self,
        id: &'static str,
        label: &'static str,
        now: bool,
        set: fn(&mut AlertsConfig, bool),
        cx: &mut Context<Self>,
    ) -> kit::Choice {
        let change = self.on(cx, move |this, on: bool, _, cx| {
            this.change_alerts(id, |c| set(c, on), cx)
        });
        kit::Choice::switch(id, label, now, change).error(self.refusal(id))
    }

    fn set_volume(&mut self, volume: u8, cx: &mut Context<Self>) {
        self.change_alerts("volume", |c| c.volume = volume, cx);
        let config = alerts_file::current(cx);
        if let Some(chime) = cx.try_global::<ChimeGlobal>() {
            chime.0.borrow_mut().preview(&config, Instant::now());
        }
        chime::close_when_idle(cx);
    }

    pub(super) fn alerts_section(&mut self, cx: &mut Context<Self>) -> Div {
        let now = alerts_file::current(cx);
        let (volumes, at) = with_current(&VOLUMES, now.volume);
        let names: Vec<String> = volumes
            .iter()
            .map(|v| match v {
                0 => "Off".into(),
                v => format!("{v} %"),
            })
            .collect();
        let volume = self.on(cx, move |this, i: usize, _, cx| {
            this.set_volume(volumes[i], cx)
        });
        // The hours of another range come from the command line. They stay in the choice.
        let mut hours: Vec<_> = [None].into_iter().chain(QUIET.map(Some)).collect();
        if !hours.contains(&now.quiet) {
            hours.push(now.quiet);
        }
        let quiet_at = hours.iter().position(|h| *h == now.quiet).unwrap_or(0);
        let hour_names: Vec<String> = hours.iter().map(|h| quiet_label(*h)).collect();
        let quiet = self.on(cx, move |this, i: usize, _, cx| {
            this.change_alerts("quiet", |c| c.quiet = hours[i], cx)
        });
        let tones = kit::Section::new("Tones").child(
            layout::form()
                .child(named(
                    "mute",
                    self.alert_switch("mute", "Mute all tones", now.mute, |c, v| c.mute = v, cx),
                ))
                .child(named(
                    "volume",
                    kit::Select::new("volume", "Volume", names, Some(at))
                        .disabled(now.mute)
                        .on_choose(volume),
                ))
                .children(problem(self.refusal("volume")))
                .child(
                    self.alert_switch(
                        "done",
                        "A tone when an agent is done",
                        now.done,
                        |c, v| c.done = v,
                        cx,
                    )
                    .hint("Off: a tone comes only when something needs you, is ready to review or failed."),
                )
                .child(named(
                    "quiet",
                    kit::Choice::one_of("quiet", "Quiet hours", hour_names, quiet_at, quiet)
                        .hint("No tone and no notification comes in these hours.")
                        .error(self.refusal("quiet")),
                )),
        );
        let system = kit::Section::new("Notifications").child(
            layout::form().child(
                self.alert_switch(
                    "system",
                    "Notifications of the system",
                    now.system,
                    |c, v| c.system = v,
                    cx,
                )
                .hint("They come when the window of AgentSI is not in front."),
            ),
        );
        layout::column(Gap::Page)
            .children(alerts_file::note(cx).map(|n| named("alerts-note", said(Work::NeedsYou, n))))
            .child(tones)
            .child(system)
    }
}

#[cfg(test)]
mod tests {
    use super::VOLUMES;
    use crate::alerts_file::AlertsConfig;

    #[test]
    fn the_default_volume_is_one_of_the_choice() {
        assert!(VOLUMES.contains(&AlertsConfig::default().volume));
    }
}
