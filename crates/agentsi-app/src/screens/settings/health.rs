//! The checks of `core.doctor`: the ones that need the owner first, with what they stop. A run
//! takes up to 15 seconds for each program, so the old checks stay while it runs.

use agentsi_proto::core_api::Empty;
use agentsi_proto::doctor::{Level, Status as Check};
use agentsi_proto::ops_api::{CoreDoctor, DoctorCheck};
use agentsi_ui::kit::{self, Gap, Work, layout};
use gpui_kit::*;

use super::{Load, SettingsScreen, named, said};

#[derive(Default)]
pub(super) struct HealthState {
    pub(super) checks: Load<Vec<DoctorCheck>>,
    running: bool,
}

/// A check that stops something: it failed, or a program that is not optional is missing.
fn needs_owner(c: &DoctorCheck) -> bool {
    match c.status {
        Check::Ok => false,
        Check::Missing => c.level != Level::Optional,
        Check::Fail => true,
    }
}

fn summary(checks: &[DoctorCheck]) -> String {
    match checks.iter().filter(|c| needs_owner(c)).count() {
        0 => "Everything that AgentSI needs is here.".into(),
        1 => "1 thing needs you.".into(),
        n => format!("{n} things need you."),
    }
}

/// What is wrong with a check, and what it stops.
fn trouble(c: &DoctorCheck) -> String {
    let what = match c.status {
        Check::Missing => format!("{} is missing.", c.name),
        _ if c.detail.is_empty() => format!("{} does not work.", c.name),
        _ => format!(
            "{} does not work: {}.",
            c.name,
            c.detail.trim_end_matches('.')
        ),
    };
    if c.blocks.is_empty() {
        what
    } else {
        format!("{what} It stops: {}.", c.blocks.trim_end_matches('.'))
    }
}

impl SettingsScreen {
    /// Runs `core.doctor`. A second run waits for the first.
    pub fn check_health(&mut self, cx: &mut Context<Self>) {
        if self.health.running {
            return;
        }
        self.health.running = true;
        self.ask::<CoreDoctor>(&Empty {}, cx, |this, result, cx| {
            this.finish_health(result.map(|r| r.checks), cx)
        });
        cx.notify();
    }

    pub(super) fn finish_health(
        &mut self,
        result: Result<Vec<DoctorCheck>, String>,
        cx: &mut Context<Self>,
    ) {
        self.health.running = false;
        self.health.checks.settle(result);
        cx.notify();
    }

    pub(super) fn health_section(&mut self, cx: &mut Context<Self>) -> Div {
        let checks = match &self.health.checks {
            Load::Loading => {
                return layout::form()
                    .child(kit::Notice::loading("health", "Checking the programs").inline());
            }
            Load::Failed(e) => {
                let retry = self.press(cx, |this, _, cx| this.check_health(cx));
                return layout::form().child(
                    kit::Notice::error("health", "The checks did not run", e, retry).inline(),
                );
            }
            Load::Ready(checks) => checks,
        };
        let again = self.press(cx, |this, _, cx| this.check_health(cx));
        let bad: Vec<&DoctorCheck> = checks.iter().filter(|c| needs_owner(c)).collect();
        let head = layout::column(Gap::Medium)
            .child(named(
                "health-summary",
                kit::Text::ui(summary(checks)).strong(),
            ))
            .children(bad.iter().map(|c| {
                let work = if c.status == Check::Fail {
                    Work::Failed
                } else {
                    Work::NeedsYou
                };
                named(format!("health-row:{}", c.name), said(work, trouble(c)))
            }))
            .child(named(
                "health-check",
                kit::Button::secondary("health-check", "Check again")
                    .loading(self.health.running)
                    .on_press(again),
            ));
        let mut fine = kit::Section::new("All the others");
        for c in checks.iter().filter(|c| !needs_owner(c)) {
            let (work, word) = match c.status {
                Check::Ok if c.detail.is_empty() => (Work::Done, "Here".to_string()),
                Check::Ok => (Work::Done, c.detail.clone()),
                _ if c.blocks.is_empty() => (Work::Idle, "Not here. You can do without".into()),
                _ => (Work::Idle, format!("Not here. Only for: {}", c.blocks)),
            };
            fine = fine.status(c.name.clone(), work, word);
        }
        layout::column(Gap::Page).child(head).child(fine)
    }
}

#[cfg(test)]
mod tests {
    use agentsi_proto::ops_api::{DataBackupResult, DoctorCheck};
    use gpui::{TestAppContext, VisualTestContext};
    use serde_json::Value;

    use crate::screens::settings::tests::support::{Setup, press, setup};

    fn draw(cx: &mut VisualTestContext) {
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    /// The methods that the screen sent since the last read.
    fn methods(t: &mut Setup) -> Vec<String> {
        t.core_end.set_nonblocking(true).unwrap();
        let mut out = Vec::new();
        while let Some(f) = agentsi_proto::frame::read_frame(&mut t.core_end)
            .ok()
            .flatten()
        {
            let v: Value = serde_json::from_slice(&f.payload).unwrap();
            out.push(v["method"].as_str().unwrap().to_string());
        }
        out
    }

    fn check(name: &str, status: &str) -> DoctorCheck {
        serde_json::from_value(serde_json::json!({
            "name": name, "level": "required", "status": status,
            "detail": "x", "blocks": "meetings"
        }))
        .unwrap()
    }

    #[gpui::test]
    fn the_health_section_runs_core_doctor_shows_the_failing_rows_and_checks_again(
        cx: &mut TestAppContext,
    ) {
        let (mut t, cx) = setup(cx, None);
        t.open(cx, crate::screens::settings::Section::Health);
        assert!(methods(&mut t).contains(&"core.doctor".to_string()));
        t.screen.update(cx, |s, cx| {
            s.finish_health(Ok(vec![check("core", "ok"), check("git", "missing")]), cx)
        });
        draw(cx);
        assert!(cx.debug_bounds("health-summary").is_some());
        assert!(
            cx.debug_bounds("health-row:core").is_none(),
            "a check that passes is not among the ones that need the owner"
        );
        assert!(cx.debug_bounds("health-row:git").is_some());

        press(cx, "health-check");
        assert_eq!(methods(&mut t), ["core.doctor"]);
        // The old checks stay while the run waits.
        assert!(cx.debug_bounds("health-row:git").is_some());
    }

    #[gpui::test]
    fn back_up_now_calls_data_backup_and_shows_the_path(cx: &mut TestAppContext) {
        let (mut t, cx) = setup(cx, None);
        t.open(cx, crate::screens::settings::Section::Data);
        methods(&mut t);
        press(cx, "backup-now");
        assert_eq!(methods(&mut t), ["data.backup"]);
        let done = DataBackupResult {
            file: "/d/backups/agentsi-2026-11-09.db".into(),
            removed: vec![],
        };
        t.screen.update(cx, |s, cx| s.finish_backup(Ok(done), cx));
        draw(cx);
        assert!(cx.debug_bounds("backup-outcome").is_some());
        let file = t.screen.read_with(cx, |s, _| s.clear.backup.clone());
        assert_eq!(file, Some(Ok("/d/backups/agentsi-2026-11-09.db".into())));

        t.screen
            .update(cx, |s, cx| s.finish_backup(Err("closed".into()), cx));
        assert!(
            t.screen
                .read_with(cx, |s, _| s.clear.backup.clone())
                .unwrap()
                .is_err()
        );
    }
}
