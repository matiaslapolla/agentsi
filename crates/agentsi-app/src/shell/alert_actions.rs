//! What the shell does when an alert is raised: the tone, the toast and the system
//! notification. It also opens the target of an alert. "Needs you" keeps what waits.

use std::time::Instant;

use agentsi_ui::kit;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::{Notification, NotificationDelivery};
use gpui_kit::*;

use super::{Centre, Shell};
use crate::alerts::{Alert, AlertTarget, Alerts};
use crate::alerts_file::{self, local_minute};
use crate::chime::{self, ChimeGlobal, Scene};
use crate::screens::{ScreenKind, ScreenSpec};

/// The id type of the system notifications of the alerts.
struct AlertSystem;

impl Shell {
    /// True when the owner sees `target` now: the window is active, and the centre or the detail
    /// shows it.
    pub(super) fn target_visible(&self, target: &AlertTarget, window: &Window, cx: &App) -> bool {
        if !window.is_window_active() {
            return false;
        }
        let screen = |kind: ScreenKind, product: &str, arg: Option<&str>| {
            let centre = match &self.centre {
                Centre::Screen(p) => Some(p),
                _ => None,
            };
            centre.into_iter().chain(self.detail_screen()).any(|p| {
                let p = p.read(cx);
                p.kind == kind
                    && (kind == ScreenKind::Settings
                        || (p.product == product
                            && arg.is_none_or(|a| p.arg.as_deref() == Some(a))))
            })
        };
        match target {
            AlertTarget::Pane { id } => self
                .terminal_panel(id, cx)
                .is_some_and(|p| p.read(cx).shown),
            AlertTarget::Meeting { product } => screen(ScreenKind::Meeting, product, None),
            AlertTarget::Story { product, id } => screen(ScreenKind::Story, product, Some(id)),
            AlertTarget::Decisions { product } => screen(ScreenKind::Desk, product, None),
            AlertTarget::Model { .. } => screen(ScreenKind::Settings, "", None),
        }
    }

    /// Takes a new alert: the tone, then the toast when the owner cannot see the target, then
    /// the system notification when the window is not active.
    pub(super) fn alert_raised(
        &mut self,
        alert: &Alert,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let visible = self.target_visible(&alert.target, window, cx);
        self.play_tone(alert, visible, cx);
        if !Alert::is_alertable(alert.state) {
            return;
        }
        let config = alerts_file::current(cx);
        let key: SharedString = format!("{:?}", alert.target).into();
        let shell = cx.weak_entity();
        let target = alert.target.clone();
        let open = move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
            let _ = shell.update(cx, |this, cx| this.open_alert_target(&target, window, cx));
        };
        if !visible {
            let act = open.clone();
            let toast = kit::Toast::info(alert.line()).action("Open", move |window, cx| {
                act(&ClickEvent::default(), window, cx)
            });
            self.toasts.update(cx, |t, cx| t.show(toast, cx));
        }
        let quiet = config.is_quiet(local_minute(std::time::SystemTime::now()));
        if !window.is_window_active() && config.system && !quiet {
            let system = Notification::new()
                .id1::<AlertSystem>(key)
                .title(alert.state.word())
                .message(alert.text.clone())
                .delivery(NotificationDelivery::System)
                .on_click(open);
            window.push_notification(system, cx);
        }
    }

    /// Shows the target of an alert, and ends its glow.
    pub(super) fn open_alert_target(
        &mut self,
        target: &AlertTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(center) = Alerts::try_get(cx) {
            center.update(cx, |c, cx| c.opened(target, cx));
        }
        match target {
            AlertTarget::Pane { id } => self.focus_terminal(id, window, cx),
            AlertTarget::Meeting { product } => {
                self.show_screen(ScreenSpec::meeting(product), window, cx)
            }
            AlertTarget::Story { product, id } => {
                self.show_screen(ScreenSpec::story(product, id), window, cx)
            }
            AlertTarget::Decisions { product } => {
                self.show_screen(ScreenSpec::desk(product), window, cx)
            }
            AlertTarget::Model { .. } => self.show_screen(ScreenSpec::settings(), window, cx),
        }
    }

    fn play_tone(&mut self, alert: &Alert, visible: bool, cx: &mut Context<Self>) {
        let Some(chime) = cx.try_global::<ChimeGlobal>().map(|g| g.0.clone()) else {
            return;
        };
        let now = Instant::now();
        let scene = Scene {
            now,
            minute: alerts_file::local_minute(std::time::SystemTime::now()),
            visible,
            call_playing: chime::call_playing(),
        };
        let config = alerts_file::current(cx);
        if chime.borrow_mut().consider(alert, &config, scene).is_err() {
            return;
        }
        chime::close_when_idle(cx);
    }
}
