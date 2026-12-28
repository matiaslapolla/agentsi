//! The checks and the open pull requests of a project, from its record, and what the core knows
//! about GitHub. Only the owner opens a link.

use std::time::Duration;

use agentsi_proto::activity_api::{
    ActivityEntry, ActivityList, ActivityListParams, ActivityOpen, ActivityOpenParams,
    ActivityType, GithubState,
};
use agentsi_ui::kit::{Button, Gap, Notice, Row, Rows, Section, Text, Work, layout};
use gpui_kit::*;

use super::super::settings::Section as Setting;
use super::{ALL, ActivityScreen, View, mark, place, press, state_word};
use crate::format;
use crate::nav::{Nav, ScreenRequest};
use crate::screens::detail::{self, Fetch};

/// How long the page says that it asked.
const ASKED: Duration = Duration::from_secs(10);
/// The commits whose checks show.
const CHECKS: usize = 10;
/// Where the owner gets `gh`, and how it signs in.
const GH: &str = "https://cli.github.com";
const GH_LOGIN: &str = "https://cli.github.com/manual/gh_auth_login";

/// The newest entry of each commit and of each pull request.
#[derive(Default)]
pub struct GitHub {
    data: Fetch<Vec<ActivityEntry>>,
    /// The owner asked for another try.
    again: bool,
}

impl GitHub {
    pub(super) fn heard(&mut self, e: &ActivityEntry) {
        if !matches!(e.kind, ActivityType::Ci | ActivityType::Pr) {
            return;
        }
        self.again = false;
        let Some(all) = self.data.value() else {
            return;
        };
        let mut all: Vec<_> = all.iter().filter(|x| x.id != e.id).cloned().collect();
        let at = all.iter().position(|x| place(x) < place(e));
        all.insert(at.unwrap_or(all.len()), e.clone());
        self.data.settle(Ok(all));
    }

    pub(super) fn of(&self, kind: ActivityType) -> impl Iterator<Item = &ActivityEntry> {
        let all = self.data.value().map_or(&[][..], Vec::as_slice);
        all.iter().filter(move |e| e.kind == kind)
    }
}

/// What a state means for the owner, and whether the list can be old then.
pub(super) fn sentence(state: GithubState) -> Option<&'static str> {
    Some(match state {
        GithubState::Ok => return None,
        GithubState::Off => "AgentSI does not read GitHub, because the switch is off.",
        GithubState::Unchecked => "AgentSI has no answer from GitHub yet.",
        GithubState::NoGh => {
            "The program gh is not on this computer. AgentSI needs it to read GitHub."
        }
        GithubState::NoLogin => "The program gh is not signed in to GitHub.",
        GithubState::NoRemote => "No folder of this project has a repo on GitHub.",
        GithubState::Offline => "GitHub did not answer. Check the network.",
        GithubState::Failed => "The program gh failed, so AgentSI has no news from GitHub.",
    })
}

impl ActivityScreen {
    pub fn set_view(&mut self, view: View, cx: &mut Context<Self>) {
        self.view = view;
        self.note = None;
        self.run = None;
        if view == View::GitHub {
            self.read_github(cx);
        }
        cx.notify();
    }

    /// Reads all the checks and pull requests of the record: an old one can still be open.
    pub(super) fn read_github(&mut self, cx: &mut Context<Self>) {
        let link = self.core.read(cx).link.clone();
        let product = self.product.clone();
        cx.spawn(async move |this, cx| {
            let mut all = Vec::new();
            let mut before = None;
            let result = loop {
                let page = link
                    .call::<ActivityList>(&ActivityListParams {
                        product: product.clone(),
                        types: vec![ActivityType::Ci, ActivityType::Pr],
                        agent: None,
                        before: before.take(),
                        limit: Some(ALL),
                    })
                    .await;
                match page {
                    Ok(page) => {
                        all.extend(page.entries);
                        before = page.next;
                        if before.is_none() {
                            break Ok(all);
                        }
                    }
                    Err(e) => break Err(e.said()),
                }
            };
            let _ = this.update(cx, |this, cx| this.github_loaded(result, cx));
        })
        .detach();
    }

    pub fn github_loaded(
        &mut self,
        result: Result<Vec<ActivityEntry>, String>,
        cx: &mut Context<Self>,
    ) {
        self.github.data.settle(result);
        cx.notify();
    }

    /// Asks the core to look at GitHub again.
    pub(super) fn ask_github(&mut self, cx: &mut Context<Self>) {
        let call = self
            .core
            .read(cx)
            .link
            .call::<ActivityOpen>(&ActivityOpenParams {
                product: self.product.clone(),
            });
        self.github.again = true;
        cx.spawn(async move |this, cx| {
            if let Err(e) = call.await {
                let _ = this.update(cx, |this, cx| {
                    this.github.again = false;
                    this.note = Some(e.said());
                    cx.notify();
                });
            }
        })
        .detach();
        // The core sends no event when the answer is the same as before.
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(ASKED).await;
            let _ = this.update(cx, |this, cx| {
                this.github.again = false;
                cx.notify();
            });
        })
        .detach();
        self.read_github(cx);
        cx.notify();
    }

    fn github_state(&self, cx: &mut Context<Self>) -> Option<Div> {
        let state = self
            .core
            .read(cx)
            .github
            .get(&self.product)
            .copied()
            .unwrap_or(GithubState::Unchecked);
        let text = sentence(state)?;
        let work = match state {
            GithubState::Failed | GithubState::Offline => Work::Failed,
            GithubState::NoGh | GithubState::NoLogin => Work::NeedsYou,
            _ => Work::Idle,
        };
        let again = Button::secondary("github-again", "Try again")
            .on_press(press(cx, |this: &mut Self, _, cx| this.ask_github(cx)));
        let page = |id: &'static str, name: &'static str, url: &'static str| {
            Button::secondary(id, name).on_press(move |_, cx| cx.open_url(url))
        };
        let settings = Button::secondary("github-settings", "Open the setting")
            .on_press(|_, cx| Nav::open(cx, ScreenRequest::settings_at(Setting::GitHub)));
        let buttons = match state {
            GithubState::Off => vec![settings],
            GithubState::NoGh => vec![page("github-gh", "Open the page of gh", GH), again],
            GithubState::NoLogin => {
                vec![page("github-login", "How to sign in", GH_LOGIN), again]
            }
            _ => vec![again],
        };
        Some(
            layout::column(Gap::Small)
                .debug_selector(|| "github-state".into())
                .child(layout::said(work, text))
                .child(layout::line(Gap::Small).children(buttons))
                .children(
                    self.github
                        .again
                        .then(|| Text::meta("Asked again. A new answer shows here.")),
                ),
        )
    }

    fn github_row(&self, e: &ActivityEntry, cx: &mut Context<Self>) -> Row {
        let mut parts: Vec<String> = Vec::new();
        // An open pull request is open, but a draft says so.
        let says = e.kind == ActivityType::Ci || e.state.as_deref() == Some("draft");
        parts.extend(
            e.state
                .as_deref()
                .filter(|_| says)
                .map(|s| state_word(e.kind, s)),
        );
        parts.extend(e.actor.as_ref().map(|a| a.name.clone()));
        let row = Row::new(("github", e.id as u64), e.text.clone()).note(format::when(&e.at));
        let row = if parts.is_empty() {
            row
        } else {
            row.detail(parts.join(" · "))
        };
        let row = match mark(e) {
            Ok(work) => row.status(work),
            Err(icon) => row.icon(icon),
        };
        let entry = e.clone();
        row.on_open(press(cx, move |this: &mut Self, _, cx| {
            this.open(&entry, cx)
        }))
    }

    pub(super) fn github_view(&self, cx: &mut Context<Self>) -> Div {
        let state = self.github_state(cx);
        let answered = state.is_none();
        let again = || press(cx, |this: &mut Self, _, cx| this.read_github(cx));
        let stale = detail::stale(&self.github.data, &self.core, cx, again());
        let body = layout::column(Gap::Wide).children(stale).children(state);
        let body = if self.github.data.value().is_none() {
            let notice: Notice =
                detail::not_loaded(&self.github.data, "the checks and pull requests", again());
            body.child(notice.inline())
        } else {
            let checks: Vec<Row> = self
                .github
                .of(ActivityType::Ci)
                .take(CHECKS)
                .map(|e| self.github_row(e, cx))
                .collect();
            let open = |e: &&ActivityEntry| matches!(e.state.as_deref(), Some("open" | "draft"));
            let pulls: Vec<Row> = self
                .github
                .of(ActivityType::Pr)
                .filter(open)
                .map(|e| self.github_row(e, cx))
                .collect();
            // With no answer from GitHub, an empty list does not say that there is none.
            let unknown = !answered && checks.is_empty() && pulls.is_empty();
            if unknown {
                return detail::body("activity-github", "GitHub", body);
            }
            let part = |title: &'static str, none: &'static str, rows: Vec<Row>| {
                let section = Section::new(title).count(rows.len());
                if rows.is_empty() {
                    section.child(Text::ui(none).quiet())
                } else {
                    section.child(Rows::new(title, title).rows(rows))
                }
            };
            body.child(part(
                "Open pull requests",
                "No pull request is open.",
                pulls,
            ))
            .child(part("Checks", "No commit has a check.", checks))
        };
        detail::body("activity-github", "GitHub", body)
    }
}
