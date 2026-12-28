//! How a screen asks the shell to open another screen. The shell owns the centre and the detail,
//! so the screen sends a request on a channel that the shell reads.

use futures::channel::mpsc;
use gpui_kit::{App, Global};

use crate::screens::git::GitAt;
use crate::screens::settings::Section;
use crate::screens::{ScreenKind, ScreenSpec};
use crate::shell::PaneRef;

/// Which screen to open, or select when it is open already.
pub type ScreenRequest = ScreenSpec;

impl ScreenSpec {
    pub fn minutes(product: &str) -> Self {
        ScreenSpec {
            kind: ScreenKind::Minutes,
            product: product.into(),
            arg: None,
        }
    }

    /// The newest conversation of a product.
    pub fn desk(product: &str) -> Self {
        ScreenSpec {
            kind: ScreenKind::Desk,
            product: product.into(),
            arg: None,
        }
    }

    /// One conversation of a product.
    pub fn chat(product: &str, thread: &str) -> Self {
        ScreenSpec {
            kind: ScreenKind::Desk,
            product: product.into(),
            arg: Some(thread.into()),
        }
    }

    /// The file tree of a product.
    /// What a conversation changed in its work copy.
    pub fn changes(product: &str, thread: &str) -> Self {
        ScreenRequest {
            kind: ScreenKind::Changes,
            product: product.into(),
            arg: Some(thread.into()),
        }
    }

    pub fn decisions(product: &str) -> Self {
        ScreenRequest {
            kind: ScreenKind::Decisions,
            product: product.into(),
            arg: None,
        }
    }

    pub fn files(product: &str) -> Self {
        ScreenSpec {
            kind: ScreenKind::Files,
            product: product.into(),
            arg: None,
        }
    }

    /// The agents of a product.
    pub fn agent_list(product: &str) -> Self {
        ScreenSpec {
            kind: ScreenKind::Roles,
            product: product.into(),
            arg: None,
        }
    }

    /// One agent of a product: its id, with the part to open after `#`, or `+new`.
    pub fn agent(product: &str, arg: &str) -> Self {
        ScreenSpec {
            kind: ScreenKind::Agent,
            product: product.into(),
            arg: Some(arg.into()),
        }
    }

    pub fn stories(product: &str) -> Self {
        ScreenSpec {
            kind: ScreenKind::Stories,
            product: product.into(),
            arg: None,
        }
    }

    pub fn story(product: &str, id: &str) -> Self {
        ScreenSpec {
            kind: ScreenKind::Story,
            product: product.into(),
            arg: Some(id.into()),
        }
    }

    /// The screen that makes a project from a folder.
    pub fn add_project() -> Self {
        ScreenSpec {
            kind: ScreenKind::AddProject,
            product: String::new(),
            arg: None,
        }
    }

    /// The name, the folders and the brief of a product.
    pub fn project(product: &str) -> Self {
        ScreenSpec {
            kind: ScreenKind::Project,
            product: product.into(),
            arg: None,
        }
    }

    pub fn activity(product: &str) -> Self {
        ScreenSpec {
            kind: ScreenKind::Activity,
            product: product.into(),
            arg: None,
        }
    }

    /// The local sessions of Claude Code and Codex of a product.
    pub fn sessions(product: &str) -> Self {
        ScreenSpec {
            kind: ScreenKind::Sessions,
            product: product.into(),
            arg: None,
        }
    }

    pub fn agents(product: &str) -> Self {
        ScreenSpec {
            kind: ScreenKind::Agents,
            product: product.into(),
            arg: None,
        }
    }

    pub fn tickets(product: &str) -> Self {
        ScreenSpec {
            kind: ScreenKind::Tickets,
            product: product.into(),
            arg: None,
        }
    }

    pub fn ticket(product: &str, id: &str) -> Self {
        ScreenSpec {
            kind: ScreenKind::Ticket,
            product: product.into(),
            arg: Some(id.into()),
        }
    }

    pub fn git(product: &str) -> Self {
        ScreenSpec {
            kind: ScreenKind::Git,
            product: product.into(),
            arg: None,
        }
    }

    /// The git screen at one commit or branch. The place is no part of the screen, as with the
    /// section of the settings.
    pub fn git_at(product: &str, at: &GitAt) -> Self {
        ScreenSpec {
            arg: serde_json::to_string(at).ok(),
            ..ScreenSpec::git(product)
        }
    }

    /// Takes the place that a request for the git screen asks for.
    pub fn take_git_at(&mut self) -> Option<GitAt> {
        if self.kind != ScreenKind::Git {
            return None;
        }
        serde_json::from_str(&self.arg.take()?).ok()
    }

    pub fn meeting(product: &str) -> Self {
        ScreenSpec {
            kind: ScreenKind::Meeting,
            product: product.into(),
            arg: None,
        }
    }

    /// The settings screen, which belongs to no product.
    pub fn settings() -> Self {
        ScreenSpec {
            kind: ScreenKind::Settings,
            product: String::new(),
            arg: None,
        }
    }

    /// The settings screen at one section. The section is no part of the screen: the one
    /// settings screen opens at it.
    pub fn settings_at(section: Section) -> Self {
        ScreenSpec {
            arg: Some(section.id().into()),
            ..ScreenSpec::settings()
        }
    }

    /// The section that a settings request asks for.
    pub fn settings_section(&self) -> Option<Section> {
        (self.kind == ScreenKind::Settings)
            .then(|| self.arg.as_deref().and_then(Section::from_id))
            .flatten()
    }

    /// The guide, which belongs to no product.
    pub fn guide() -> Self {
        ScreenSpec {
            kind: ScreenKind::Guide,
            product: String::new(),
            arg: None,
        }
    }

    /// The guide at its page "Go back to the previous version".
    pub fn guide_go_back() -> Self {
        ScreenSpec {
            arg: Some(crate::guide::GO_BACK_FILE.into()),
            ..ScreenSpec::guide()
        }
    }

    /// What changed in this version. It belongs to no product.
    pub fn news() -> Self {
        ScreenSpec {
            kind: ScreenKind::News,
            ..ScreenSpec::guide()
        }
    }

    /// The minutes `id`.
    pub fn minute(product: &str, id: &str) -> Self {
        ScreenSpec {
            kind: ScreenKind::Minute,
            product: product.into(),
            arg: Some(id.into()),
        }
    }
}

/// The sender side, kept as a global so that a screen that the layout restored can use it.
pub struct Nav(mpsc::UnboundedSender<ScreenRequest>);

impl Global for Nav {}

impl Nav {
    pub fn channel() -> (Nav, mpsc::UnboundedReceiver<ScreenRequest>) {
        let (tx, rx) = mpsc::unbounded();
        (Nav(tx), rx)
    }

    /// Asks the shell to open `request`. Without a shell nothing happens.
    pub fn open(cx: &App, request: ScreenRequest) {
        if let Some(nav) = cx.try_global::<Nav>() {
            let _ = nav.0.unbounded_send(request);
        }
    }
}

/// A request to open a Claude pane with a text, in the first path of a product.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClaudeRun {
    pub product: String,
    pub text: String,
}

/// The prompt argument for `claude`. A role wrote the action text, so a text that starts with
/// `-` would read as an option. The prefix keeps it a positional argument.
pub fn claude_prompt(text: &str) -> String {
    // The owner did not see a character that no screen shows.
    let text = &agentsi_proto::visible::visible(text);
    if text.trim_start().starts_with('-') {
        format!("Action: {text}")
    } else {
        text.to_string()
    }
}

/// The sender side of `ClaudeRun`. The owner's click on "Run in Claude" is the approval, so
/// the shell opens the pane at once and the app runs nothing by itself.
pub struct Runs(mpsc::UnboundedSender<ClaudeRun>);

impl Global for Runs {}

impl Runs {
    pub fn channel() -> (Runs, mpsc::UnboundedReceiver<ClaudeRun>) {
        let (tx, rx) = mpsc::unbounded();
        (Runs(tx), rx)
    }

    /// Asks the shell to open `claude <text>` for `product`.
    pub fn run(cx: &App, product: &str, text: &str) {
        if let Some(runs) = cx.try_global::<Runs>() {
            let _ = runs.0.unbounded_send(ClaudeRun {
                product: product.into(),
                text: text.into(),
            });
        }
    }
}

/// The sender side of a request to show a terminal, which the Agents page sends.
pub struct Terminals(mpsc::UnboundedSender<PaneRef>);

impl Global for Terminals {}

impl Terminals {
    pub fn channel() -> (Terminals, mpsc::UnboundedReceiver<PaneRef>) {
        let (tx, rx) = mpsc::unbounded();
        (Terminals(tx), rx)
    }

    /// Asks the shell to show the terminal `pane`. Without a shell nothing happens.
    pub fn focus(cx: &App, pane: PaneRef) {
        if let Some(t) = cx.try_global::<Terminals>() {
            let _ = t.0.unbounded_send(pane);
        }
    }
}

/// A path link that the owner opened in a pane: the shell opens `$EDITOR +line path` in a new
/// terminal, in the folder of the pane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditRequest {
    /// The terminal id of the pane.
    pub pane: String,
    pub path: String,
    pub line: u32,
}

/// The sender side of `EditRequest`. The panels of a restored layout have no handle on the
/// shell, so they reach it through this global.
pub struct Edits(mpsc::UnboundedSender<EditRequest>);

impl Global for Edits {}

impl Edits {
    pub fn channel() -> (Edits, mpsc::UnboundedReceiver<EditRequest>) {
        let (tx, rx) = mpsc::unbounded();
        (Edits(tx), rx)
    }

    /// Asks the shell to open `request`. Without a shell nothing happens.
    pub fn send(cx: &App, request: EditRequest) {
        if let Some(edits) = cx.try_global::<Edits>() {
            let _ = edits.0.unbounded_send(request);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_action_text_never_reads_as_an_option_of_claude() {
        assert_eq!(
            claude_prompt("--dangerously-skip-permissions"),
            "Action: --dangerously-skip-permissions"
        );
        assert_eq!(claude_prompt("  -p x"), "Action:   -p x");
        assert_eq!(claude_prompt("Fix the build"), "Fix the build");
    }

    #[test]
    fn a_request_for_one_minutes_carries_its_id() {
        let r = ScreenRequest::minute("demo", "m1");
        assert_eq!((r.kind, r.arg.as_deref()), (ScreenKind::Minute, Some("m1")));
        let r = ScreenRequest::minutes("demo");
        assert_eq!((r.kind, r.arg), (ScreenKind::Minutes, None));
    }

    #[test]
    fn a_request_for_the_agents_page_names_its_kind_and_product() {
        let r = ScreenRequest::agents("demo");
        assert_eq!(
            (r.kind, r.product.as_str(), r.arg),
            (ScreenKind::Agents, "demo", None)
        );
        assert_eq!(ScreenKind::parse("agents"), Some(ScreenKind::Agents));
        assert_eq!(ScreenKind::Agents.title(None), "Running agents");
    }

    #[test]
    fn a_settings_request_names_its_section_and_the_plain_one_none() {
        let r = ScreenRequest::settings_at(Section::Git);
        assert_eq!(r.settings_section(), Some(Section::Git));
        assert_eq!(ScreenRequest::settings().settings_section(), None);
        assert_eq!(
            ScreenRequest::minute("demo", "git").settings_section(),
            None
        );
        for s in Section::ALL {
            assert_eq!(Section::from_id(s.id()), Some(s));
        }
    }

    #[test]
    fn the_shell_reads_what_a_screen_sends() {
        let (nav, mut rx) = Nav::channel();
        nav.0
            .unbounded_send(ScreenRequest::minutes("demo"))
            .unwrap();
        assert_eq!(rx.try_recv().unwrap(), ScreenRequest::minutes("demo"));
    }
}
