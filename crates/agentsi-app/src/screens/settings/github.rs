//! The switch of the reads of GitHub (`activity.settings`).

use agentsi_proto::activity_api::{ActivitySettings, ActivitySettingsParams};
use agentsi_ui::kit::{self, layout};
use gpui_kit::*;

use super::{Load, SettingsScreen, named};

impl SettingsScreen {
    pub(super) fn load_github(&mut self, cx: &mut Context<Self>) {
        self.ask::<ActivitySettings>(&ActivitySettingsParams::default(), cx, |this, result, _| {
            if !this.writing {
                this.github.settle(result.map(|r| r.github));
            }
        });
    }

    fn set_github(&mut self, on: bool, cx: &mut Context<Self>) {
        self.github = Load::Ready(on);
        let params = ActivitySettingsParams { github: Some(on) };
        self.write::<ActivitySettings>("github", params, cx);
    }

    pub(super) fn github_section(&mut self, cx: &mut Context<Self>) -> Div {
        let on = match &self.github {
            Load::Loading => {
                return layout::form()
                    .child(kit::Notice::loading("github", "Loading the choice").inline());
            }
            Load::Failed(e) => {
                let retry = self.press(cx, |this, _, cx| this.load_github(cx));
                return layout::form().child(
                    kit::Notice::error("github", "The choice did not load", e, retry).inline(),
                );
            }
            Load::Ready(on) => *on,
        };
        let change = self.on(cx, |this, on: bool, _, cx| this.set_github(on, cx));
        layout::form()
            .child(named(
                "github",
                kit::Choice::switch("github", "Show checks and pull requests", on, change)
                    .error(self.refusal("github")),
            ))
            .child(kit::Text::ui(
                "AgentSI calls GitHub with the program gh and your account: when a project opens, after a push, and each minute while a check runs.",
            ))
            .child(kit::Text::ui("Off: AgentSI does not start gh for this.").quiet())
    }
}
