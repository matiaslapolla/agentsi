//! The screens. The shell shows one in the centre or one in the detail ([`Place`]).
//!
//! To add a screen:
//!
//! 1. Write its view in its own module here, on `agentsi_ui::kit`. It takes the product id (and
//!    an argument, for example a minutes id) and the `CoreState` entity. It reads the core through
//!    `CoreState::link` at each call, because a new connection has a new link. A view that opens
//!    another screen calls `Nav::open`.
//! 2. Add a `ScreenKind` variant with its `name`, `title` and `place`, a constructor in `nav.rs`,
//!    and its arm in `ScreenView::new` and `ScreenView::any`. Give it an arm in `show`, `reload`
//!    and `focus_handle` when it needs one.
//! 3. Add an action and a palette entry in `actions.rs`, and an entry in `menus::DETAILS` when the
//!    owner opens it from its project.
//!
//! To replace a screen, change its arm in `ScreenView`. The kind keeps its name, so a saved layout
//! opens the new screen.
//!
//! The shell gives the view all the room of its place, with a header over it. It calls `show` when
//! the screen comes into view or leaves it, and `reload` when the data of the core changes and
//! after a new connection.
//!
//! The layout saves a screen as `{"kind": <name>, "product": <id>}`, with `"arg"` when the screen
//! has one.

pub mod activity;
pub mod add_project;
pub mod agent;
pub mod agent_list;
pub mod changes;
pub mod chat;
pub mod decisions;
pub mod detail;
pub mod git;
pub mod git_config;
pub mod guide;
pub mod meeting;
pub mod minute;
pub mod minutes;
pub mod news;
pub mod parts;
pub mod project;
pub mod sessions;
pub mod settings;
pub mod stories;
pub mod story;
pub mod ticket;
pub mod ticket_rows;
pub mod tickets;

use gpui_kit::*;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use agentsi_ui::kit;

use crate::alerts::{AlertTarget, Alerts};
use crate::files::FileTree;
use crate::model::{CoreState, ProductRef};

/// Where a screen shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// In the middle of the window: a conversation and the pages of the app.
    Centre,
    /// Beside the centre: one thing of a project.
    Detail,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenKind {
    /// A conversation. Its id is the argument. With no argument, the newest one of the product.
    Desk,
    /// The file tree of a product.
    Files,
    /// The list of the minutes of a product.
    Minutes,
    /// One minutes. Its id is the argument of the panel.
    Minute,
    /// The agents of a product and the agents for all products.
    Roles,
    /// One agent. Its id is the argument, with the part to open after `#`.
    Agent,
    /// The voice models, the voices and the hotkey. It belongs to no product: its product is "".
    Settings,
    /// The stories of a product.
    Stories,
    /// One story. Its id is the argument of the panel.
    Story,
    /// One live pane for each role of the last meeting of a product.
    Meeting,
    /// What a conversation changed in its work copy. The id of the conversation is the argument.
    Changes,
    /// The decisions of a product that wait for the owner.
    Decisions,
    /// The branch, the changed files and the commit of a product, and its git config.
    Git,
    /// The guide of the program. It belongs to no product: its product is "".
    Guide,
    /// What changed in this version. It belongs to no product.
    News,
    /// The tickets of a product.
    Tickets,
    /// One ticket. Its id is the argument of the panel.
    Ticket,
    /// A folder becomes a product. It belongs to no product: its product is "".
    AddProject,
    /// The name, the folders, the brief and the stories of a product.
    Project,
    /// The activity record of a product, with its checks and pull requests.
    Activity,
    /// The sessions of Claude Code and Codex in the folders of a product.
    Sessions,
    /// The agent trees of the terminals of a product.
    Agents,
}

impl ScreenKind {
    pub fn name(self) -> &'static str {
        match self {
            ScreenKind::Desk => "desk",
            ScreenKind::Files => "files",
            ScreenKind::Minutes => "minutes",
            ScreenKind::Minute => "minute",
            ScreenKind::Roles => "roles",
            ScreenKind::Settings => "settings",
            ScreenKind::Stories => "stories",
            ScreenKind::Story => "story",
            ScreenKind::Meeting => "meeting",
            ScreenKind::Changes => "changes",
            ScreenKind::Decisions => "decisions",
            ScreenKind::Agent => "agent",
            ScreenKind::Git => "git",
            ScreenKind::Guide => "guide",
            ScreenKind::News => "news",
            ScreenKind::Tickets => "tickets",
            ScreenKind::Ticket => "ticket",
            ScreenKind::AddProject => "add-project",
            ScreenKind::Project => "project",
            ScreenKind::Activity => "activity",
            ScreenKind::Sessions => "sessions",
            ScreenKind::Agents => "agents",
        }
    }

    pub fn parse(name: &str) -> Option<ScreenKind> {
        match name {
            "desk" => Some(ScreenKind::Desk),
            "files" => Some(ScreenKind::Files),
            "minutes" => Some(ScreenKind::Minutes),
            "minute" => Some(ScreenKind::Minute),
            // A layout of an earlier version can have the screen of the memory.
            "roles" | "memory" => Some(ScreenKind::Roles),
            "agent" => Some(ScreenKind::Agent),
            "settings" => Some(ScreenKind::Settings),
            "stories" => Some(ScreenKind::Stories),
            "story" => Some(ScreenKind::Story),
            "meeting" => Some(ScreenKind::Meeting),
            "changes" => Some(ScreenKind::Changes),
            "decisions" => Some(ScreenKind::Decisions),
            "git" => Some(ScreenKind::Git),
            "guide" => Some(ScreenKind::Guide),
            "news" => Some(ScreenKind::News),
            "tickets" => Some(ScreenKind::Tickets),
            "ticket" => Some(ScreenKind::Ticket),
            "add-project" => Some(ScreenKind::AddProject),
            "project" => Some(ScreenKind::Project),
            "activity" => Some(ScreenKind::Activity),
            "sessions" => Some(ScreenKind::Sessions),
            "agents" => Some(ScreenKind::Agents),
            _ => None,
        }
    }

    /// The settings, the guide, "What's new" and "Add a project" belong to no product.
    pub fn of_no_product(self) -> bool {
        matches!(
            self,
            ScreenKind::Settings | ScreenKind::Guide | ScreenKind::News | ScreenKind::AddProject
        )
    }

    pub fn place(self) -> Place {
        match self {
            ScreenKind::Desk
            | ScreenKind::Settings
            | ScreenKind::Guide
            | ScreenKind::AddProject => Place::Centre,
            _ => Place::Detail,
        }
    }

    /// The name in a header and in the palette.
    pub fn title(self, arg: Option<&str>) -> String {
        match self {
            ScreenKind::Desk => "Chat".into(),
            ScreenKind::Files => "Files".into(),
            ScreenKind::Minutes => "Meetings".into(),
            ScreenKind::Minute => short(arg.unwrap_or("Minutes")),
            ScreenKind::Roles => "Agents".into(),
            ScreenKind::Settings => "Settings".into(),
            ScreenKind::Stories => "Stories".into(),
            ScreenKind::Story => arg.unwrap_or("Story").into(),
            ScreenKind::Meeting => "Meeting".into(),
            ScreenKind::Changes => "Changes".into(),
            ScreenKind::Decisions => "Decisions".into(),
            ScreenKind::Agent => "Agent".into(),
            ScreenKind::Git => "Git".into(),
            ScreenKind::Guide => "Guide".into(),
            ScreenKind::News => "What's new".into(),
            ScreenKind::Tickets => "Tickets".into(),
            ScreenKind::Ticket => arg.unwrap_or("Ticket").into(),
            ScreenKind::AddProject => "Add a project".into(),
            ScreenKind::Project => "Project".into(),
            ScreenKind::Activity => "Activity".into(),
            ScreenKind::Sessions => "Local sessions".into(),
            ScreenKind::Agents => "Running agents".into(),
        }
    }
}

/// The first characters of a minutes id: the date and the start of its slug.
fn short(id: &str) -> String {
    const SHOWN: usize = 22;
    if id.chars().count() <= SHOWN {
        return id.into();
    }
    id.chars().take(SHOWN).collect::<String>() + "…"
}

impl Serialize for ScreenKind {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.name())
    }
}

impl<'de> Deserialize<'de> for ScreenKind {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let name = String::deserialize(d)?;
        ScreenKind::parse(&name)
            .ok_or_else(|| serde::de::Error::custom(format!("\"{name}\" is not a screen")))
    }
}

/// Which screen, of which product, as the layout keeps it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenSpec {
    pub kind: ScreenKind,
    pub product: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arg: Option<String>,
}

impl ScreenSpec {
    /// False for a screen of one thing with no id, and for one of a product with no product.
    pub fn is_whole(&self) -> bool {
        let one = matches!(
            self.kind,
            ScreenKind::Minute
                | ScreenKind::Story
                | ScreenKind::Changes
                | ScreenKind::Ticket
                | ScreenKind::Agent
        );
        (!one || self.arg.is_some()) && (self.kind.of_no_product() || !self.product.is_empty())
    }
}

/// The view of a screen, typed so that the shell can reload it.
enum ScreenView {
    Desk(Entity<chat::ChatScreen>),
    Files(Entity<FileTree>),
    Minutes(Entity<minutes::MinutesScreen>),
    Minute(Entity<minute::MinuteScreen>),
    Roles(Entity<agent_list::AgentListScreen>),
    Agent(Entity<agent::AgentScreen>),
    Settings(Entity<settings::SettingsScreen>),
    Stories(Entity<stories::StoriesScreen>),
    Story(Entity<story::StoryScreen>),
    Meeting(Entity<meeting::MeetingScreen>),
    Changes(Entity<changes::ChangesScreen>),
    Decisions(Entity<decisions::DecisionsScreen>),
    Git(Entity<git::GitScreen>),
    Guide(Entity<guide::GuideScreen>),
    News(Entity<news::NewsScreen>),
    Tickets(Entity<tickets::TicketsScreen>),
    Ticket(Entity<ticket::TicketScreen>),
    AddProject(Entity<add_project::AddProjectScreen>),
    Project(Entity<project::ProjectScreen>),
    Activity(Entity<activity::ActivityScreen>),
    Sessions(Entity<sessions::SessionsScreen>),
    Agents(Entity<crate::agents::AgentsScreen>),
}

impl ScreenView {
    fn new(
        spec: &ScreenSpec,
        core: &Entity<CoreState>,
        window: &mut Window,
        cx: &mut Context<ScreenPanel>,
    ) -> ScreenView {
        let (product, core) = (spec.product.clone(), core.clone());
        match spec.kind {
            ScreenKind::Desk => {
                let thread = spec.arg.clone().unwrap_or_default();
                ScreenView::Desk(
                    cx.new(|cx| chat::ChatScreen::new(product, thread, core, window, cx)),
                )
            }
            ScreenKind::Files => ScreenView::Files(
                cx.new(|cx| FileTree::new(ProductRef { id: product }, core, window, cx)),
            ),
            ScreenKind::Minutes => {
                ScreenView::Minutes(cx.new(|cx| minutes::MinutesScreen::new(product, core, cx)))
            }
            ScreenKind::Minute => {
                let id = spec.arg.clone().unwrap_or_default();
                ScreenView::Minute(cx.new(|cx| minute::MinuteScreen::new(id, core, cx)))
            }
            ScreenKind::Roles => {
                ScreenView::Roles(cx.new(|cx| agent_list::AgentListScreen::new(product, core, cx)))
            }
            ScreenKind::Agent => {
                let arg = spec.arg.clone().unwrap_or_default();
                ScreenView::Agent(cx.new(|cx| agent::AgentScreen::new(product, &arg, core, cx)))
            }
            ScreenKind::Settings => {
                ScreenView::Settings(cx.new(|cx| settings::SettingsScreen::new(core, cx)))
            }
            ScreenKind::Stories => {
                ScreenView::Stories(cx.new(|cx| stories::StoriesScreen::new(product, core, cx)))
            }
            ScreenKind::Story => {
                let id = spec.arg.clone().unwrap_or_default();
                ScreenView::Story(cx.new(|cx| story::StoryScreen::new(product, id, core, cx)))
            }
            ScreenKind::Meeting => {
                ScreenView::Meeting(cx.new(|cx| meeting::MeetingScreen::new(product, core, cx)))
            }
            ScreenKind::Changes => {
                let id = spec.arg.clone().unwrap_or_default();
                ScreenView::Changes(cx.new(|cx| changes::ChangesScreen::new(id, core, cx)))
            }
            ScreenKind::Decisions => ScreenView::Decisions(
                cx.new(|cx| decisions::DecisionsScreen::new(product, core, cx)),
            ),
            ScreenKind::Git => ScreenView::Git(cx.new(|cx| git::GitScreen::new(product, core, cx))),
            ScreenKind::Guide => {
                let page = spec.arg.clone();
                ScreenView::Guide(cx.new(|cx| guide::GuideScreen::new(page.as_deref(), cx)))
            }
            ScreenKind::News => ScreenView::News(cx.new(news::NewsScreen::new)),
            ScreenKind::Tickets => {
                ScreenView::Tickets(cx.new(|cx| tickets::TicketsScreen::new(product, core, cx)))
            }
            ScreenKind::Ticket => {
                let id = spec.arg.clone().unwrap_or_default();
                ScreenView::Ticket(cx.new(|cx| ticket::TicketScreen::new(product, id, core, cx)))
            }
            ScreenKind::AddProject => {
                ScreenView::AddProject(cx.new(|cx| add_project::AddProjectScreen::new(core, cx)))
            }
            ScreenKind::Project => {
                ScreenView::Project(cx.new(|cx| project::ProjectScreen::new(product, core, cx)))
            }
            ScreenKind::Activity => {
                ScreenView::Activity(cx.new(|cx| activity::ActivityScreen::new(product, core, cx)))
            }
            ScreenKind::Sessions => {
                ScreenView::Sessions(cx.new(|cx| sessions::SessionsScreen::new(product, core, cx)))
            }
            ScreenKind::Agents => {
                ScreenView::Agents(cx.new(|cx| crate::agents::AgentsScreen::new(product, core, cx)))
            }
        }
    }

    fn any(&self) -> AnyView {
        match self {
            ScreenView::Desk(v) => v.clone().into(),
            ScreenView::Files(v) => v.clone().into(),
            ScreenView::Minutes(v) => v.clone().into(),
            ScreenView::Minute(v) => v.clone().into(),
            ScreenView::Roles(v) => v.clone().into(),
            ScreenView::Settings(v) => v.clone().into(),
            ScreenView::Stories(v) => v.clone().into(),
            ScreenView::Story(v) => v.clone().into(),
            ScreenView::Meeting(v) => v.clone().into(),
            ScreenView::Changes(v) => v.clone().into(),
            ScreenView::Decisions(v) => v.clone().into(),
            ScreenView::Agent(v) => v.clone().into(),
            ScreenView::Git(v) => v.clone().into(),
            ScreenView::Guide(v) => v.clone().into(),
            ScreenView::News(v) => v.clone().into(),
            ScreenView::Tickets(v) => v.clone().into(),
            ScreenView::Ticket(v) => v.clone().into(),
            ScreenView::AddProject(v) => v.clone().into(),
            ScreenView::Project(v) => v.clone().into(),
            ScreenView::Activity(v) => v.clone().into(),
            ScreenView::Sessions(v) => v.clone().into(),
            ScreenView::Agents(v) => v.clone().into(),
        }
    }

    /// The screen comes into view or leaves it. A palette write acts only on a screen that the
    /// owner sees.
    fn show(&self, shown: bool, cx: &mut App) {
        match self {
            ScreenView::Files(v) => v.update(cx, |s, cx| s.set_shown(shown, cx)),
            ScreenView::Desk(v) => v.update(cx, |s, cx| s.show(shown, cx)),
            ScreenView::Minute(v) => v.update(cx, |s, cx| s.show(shown, cx)),
            ScreenView::Git(v) => v.update(cx, |s, cx| s.show(shown, cx)),
            ScreenView::Settings(v) => v.update(cx, |s, cx| s.show(shown, cx)),
            ScreenView::Sessions(v) => v.update(cx, |s, cx| s.show(shown, cx)),
            ScreenView::Project(v) => v.update(cx, |s, cx| s.show(shown, cx)),
            ScreenView::AddProject(v) => v.update(cx, |s, cx| s.show(shown, cx)),
            _ => {}
        }
    }

    fn reload(&self, cx: &mut App) {
        match self {
            ScreenView::Minutes(v) => v.update(cx, |s, cx| s.reload(cx)),
            ScreenView::Minute(v) => v.update(cx, |s, cx| s.reload(cx)),
            ScreenView::Roles(v) => v.update(cx, |s, cx| s.reload(cx)),
            ScreenView::Settings(v) => v.update(cx, |s, cx| s.reload(cx)),
            ScreenView::Stories(v) => v.update(cx, |s, cx| s.reload(cx)),
            ScreenView::Story(v) => v.update(cx, |s, cx| s.reload(cx)),
            ScreenView::Changes(v) => v.update(cx, |s, cx| s.reload(cx)),
            ScreenView::Agent(v) => v.update(cx, |s, cx| s.reload(cx)),
            ScreenView::Git(v) => v.update(cx, |s, cx| s.reload(cx)),
            ScreenView::Tickets(v) => v.update(cx, |s, cx| s.reload(cx)),
            ScreenView::Ticket(v) => v.update(cx, |s, cx| s.reload(cx)),
            ScreenView::AddProject(v) => v.update(cx, |s, cx| s.reload(cx)),
            ScreenView::Project(v) => v.update(cx, |s, cx| s.reload(cx)),
            ScreenView::Activity(v) => v.update(cx, |s, cx| s.reload(cx)),
            ScreenView::Sessions(v) => v.update(cx, |s, cx| s.reload(cx)),
            // The events keep these screens current. The chat reads again after lost events and
            // after a new connection, not after each change of the data.
            ScreenView::Meeting(_)
            | ScreenView::Agents(_)
            | ScreenView::Desk(_)
            | ScreenView::Decisions(_) => {}
            ScreenView::Files(v) => v.update(cx, |s, cx| s.reload(cx)),
            // The page is in the program.
            ScreenView::Guide(_) | ScreenView::News(_) => {}
        }
    }
}

pub struct ScreenPanel {
    pub kind: ScreenKind,
    pub product: String,
    pub arg: Option<String>,
    view: ScreenView,
    focus: FocusHandle,
    /// The screen is in view.
    pub shown: bool,
    /// A fade of the tint after the owner opened an alert redraws this screen.
    _alerts: Option<Subscription>,
}

impl ScreenPanel {
    pub fn new(
        spec: ScreenSpec,
        core: Entity<CoreState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let view = ScreenView::new(&spec, &core, window, cx);
        // The shell says when the screen comes into view.
        view.show(false, cx);
        ScreenPanel {
            kind: spec.kind,
            _alerts: Alerts::try_get(cx).map(|c| cx.observe(&c, |_, _, cx| cx.notify())),
            product: spec.product,
            arg: spec.arg,
            view,
            focus: cx.focus_handle(),
            shown: false,
        }
    }

    /// The target of the alerts about this screen: the meeting, the story or the decisions.
    fn alert_target(&self) -> Option<AlertTarget> {
        let product = self.product.clone();
        match self.kind {
            ScreenKind::Meeting => Some(AlertTarget::Meeting { product }),
            ScreenKind::Story => Some(AlertTarget::Story {
                product,
                id: self.arg.clone()?,
            }),
            ScreenKind::Decisions => Some(AlertTarget::Decisions { product }),
            _ => None,
        }
    }

    /// The screen of this panel, as the layout keeps it.
    pub fn spec(&self) -> ScreenSpec {
        ScreenSpec {
            kind: self.kind,
            product: self.product.clone(),
            arg: self.arg.clone(),
        }
    }

    pub fn is(&self, spec: &ScreenSpec) -> bool {
        self.kind == spec.kind && self.product == spec.product && self.arg == spec.arg
    }

    /// The file tree of this panel, if it is one.
    pub fn files(&self) -> Option<Entity<FileTree>> {
        match &self.view {
            ScreenView::Files(v) => Some(v.clone()),
            _ => None,
        }
    }

    /// The screen comes into view or leaves it.
    pub fn set_shown(&mut self, shown: bool, cx: &mut Context<Self>) {
        if self.shown == shown {
            return;
        }
        self.shown = shown;
        if shown && let Some(center) = Alerts::try_get(cx) {
            if let Some(target) = self.alert_target() {
                center.update(cx, |c, cx| c.opened(&target, cx));
            }
            if self.kind == ScreenKind::Settings {
                center.update(cx, |c, cx| c.opened_models(cx));
            }
        }
        self.view.show(shown, cx);
    }

    /// The settings screen of this panel, for the tests.
    #[cfg(test)]
    pub fn settings(&self) -> Option<Entity<settings::SettingsScreen>> {
        match &self.view {
            ScreenView::Settings(v) => Some(v.clone()),
            _ => None,
        }
    }

    /// Opens the Data section of a settings screen. With a product, it selects
    /// the "Product" row for it.
    pub fn reveal_data(&self, product: Option<String>, cx: &mut App) {
        if let ScreenView::Settings(v) = &self.view {
            v.update(cx, |s, cx| s.reveal_data(product, cx));
        }
    }

    /// Opens a settings screen at `section`.
    pub fn open_settings_section(&self, section: settings::Section, cx: &mut App) {
        if let ScreenView::Settings(v) = &self.view {
            v.update(cx, |s, cx| s.open_section(section, cx));
        }
    }

    /// Opens the part of an agent that the argument of the screen names.
    pub fn follow_arg(&self, cx: &mut App) {
        if let ScreenView::Agent(v) = &self.view {
            let arg = self.arg.clone().unwrap_or_default();
            v.update(cx, |s, cx| s.follow(&arg, cx));
        }
    }

    /// Runs the checks of the Health section of a settings screen.
    pub fn check_health(&self, cx: &mut App) {
        if let ScreenView::Settings(v) = &self.view {
            v.update(cx, |s, cx| s.check_health(cx));
        }
    }

    /// Starts a backup from a settings screen, and opens its Data section.
    pub fn back_up_now(&self, cx: &mut App) {
        if let ScreenView::Settings(v) = &self.view {
            v.update(cx, |s, cx| {
                s.reveal_data(None, cx);
                s.back_up_now(cx)
            });
        }
    }

    /// Scrolls a guide screen to the section with this anchor.
    pub fn reveal_section(&self, anchor: &str, cx: &mut App) {
        if let ScreenView::Guide(v) = &self.view {
            v.update(cx, |s, cx| s.reveal(anchor, cx));
        }
    }

    /// The decisions of this panel, if it shows them.
    pub fn decisions(&self) -> Option<Entity<decisions::DecisionsScreen>> {
        match &self.view {
            ScreenView::Decisions(v) => Some(v.clone()),
            _ => None,
        }
    }

    /// Starts the meeting in the question field of a meeting screen.
    pub fn start_meeting(&self, cx: &mut App) {
        if let ScreenView::Meeting(v) = &self.view {
            v.update(cx, |s, cx| s.start(cx));
        }
    }

    /// The git screen of this panel, if it is one.
    pub fn git(&self) -> Option<Entity<git::GitScreen>> {
        match &self.view {
            ScreenView::Git(v) => Some(v.clone()),
            _ => None,
        }
    }

    /// Opens the form "New story" on a stories screen.
    pub fn stories_new(&self, cx: &mut App) {
        if let ScreenView::Stories(v) = &self.view {
            v.update(cx, |s, cx| s.new_story(cx));
        }
    }

    /// Calls `story.suggest` from a stories screen, after the Confirm of the menu.
    pub fn stories_suggest(&self, cx: &mut App) {
        if let ScreenView::Stories(v) = &self.view {
            v.update(cx, |s, cx| s.run_suggest(cx));
        }
    }

    /// Shows or hides the context of the next meeting on a meeting screen.
    pub fn meeting_context(&self, cx: &mut App) {
        if let ScreenView::Meeting(v) = &self.view {
            v.update(cx, |s, cx| s.show_context(cx));
        }
    }

    /// Puts the focus in the "Ask one role" field of a meeting screen.
    pub fn meeting_ask(&self, window: &mut Window, cx: &mut App) {
        if let ScreenView::Meeting(v) = &self.view {
            v.update(cx, |s, cx| s.focus_ask(window, cx));
        }
    }

    /// Starts a review action on a story screen: `accept` and `reject` show their Confirm.
    pub fn story_act(&self, action: &str, cx: &mut App) {
        if let ScreenView::Story(v) = &self.view {
            v.update(cx, |s, cx| s.act(action, cx));
        }
    }

    /// The id and the state of the ticket that this screen shows: the ticket screen's own,
    /// or the ticket under the cursor of the tickets screen.
    pub fn ticket_in_view(
        &self,
        cx: &App,
    ) -> Option<(String, agentsi_proto::ticket_api::TicketState)> {
        match &self.view {
            ScreenView::Ticket(v) => v.read(cx).ticket().map(|t| (t.id.clone(), t.state)),
            ScreenView::Tickets(v) => v.read(cx).cursor_ticket().map(|t| (t.id.clone(), t.state)),
            _ => None,
        }
    }

    /// Reads the screen from the core again.
    pub fn reload(&self, cx: &mut App) {
        self.view.reload(cx);
    }
}

impl Focusable for ScreenPanel {
    /// A list takes the focus as one element, so the panel hands out its handle.
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match &self.view {
            ScreenView::Minutes(v) => v.read(cx).focus_handle(cx),
            ScreenView::Desk(v) => v.read(cx).focus_handle(cx),
            ScreenView::Files(v) => v.read(cx).focus_handle(),
            ScreenView::Minute(v) => v.read(cx).focus_handle(),
            ScreenView::Stories(v) => v.read(cx).focus_handle(),
            ScreenView::Changes(v) => v.read(cx).focus_handle(),
            ScreenView::Decisions(v) => v.read(cx).focus_handle(),
            ScreenView::Roles(v) => v.read(cx).focus_handle(),
            ScreenView::Agent(v) => v.read(cx).focus_handle(),
            ScreenView::Git(v) => v.read(cx).focus_handle(),
            ScreenView::Settings(v) => v.read(cx).focus_handle(),
            ScreenView::Guide(v) => v.read(cx).focus_handle(),
            ScreenView::News(v) => v.read(cx).focus_handle(),
            ScreenView::Meeting(v) => v.read(cx).focus_handle(),
            ScreenView::Tickets(v) => v.read(cx).focus_handle(),
            ScreenView::Ticket(v) => v.read(cx).focus_handle(),
            ScreenView::AddProject(v) => v.read(cx).focus_handle(),
            ScreenView::Project(v) => v.read(cx).focus_handle(),
            ScreenView::Activity(v) => v.read(cx).focus_handle(),
            ScreenView::Sessions(v) => v.read(cx).focus_handle(),
            _ => self.focus.clone(),
        }
    }
}

impl Render for ScreenPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = kit::layout::ground().track_focus(&self.focus);
        let fade = self
            .alert_target()
            .zip(Alerts::try_get(cx))
            .and_then(|(t, c)| c.read(cx).fade(&t));
        // A cached view draws again only when it notifies itself: a terminal event
        // elsewhere must not rebuild a screen.
        root.child(
            self.view
                .any()
                .cached(StyleRefinement::default().size_full()),
        )
        .children(fade.map(|(state, alert)| {
            let id = format!("screen-tint:{}:{alert}", self.kind.name());
            kit::tint_fade(id, state.shown())
        }))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{ScreenKind, ScreenSpec, short};

    const KINDS: [ScreenKind; 22] = [
        ScreenKind::Desk,
        ScreenKind::Files,
        ScreenKind::Minutes,
        ScreenKind::Minute,
        ScreenKind::Roles,
        ScreenKind::Settings,
        ScreenKind::Stories,
        ScreenKind::Story,
        ScreenKind::Meeting,
        ScreenKind::Changes,
        ScreenKind::Decisions,
        ScreenKind::Agent,
        ScreenKind::Git,
        ScreenKind::Guide,
        ScreenKind::News,
        ScreenKind::Tickets,
        ScreenKind::Ticket,
        ScreenKind::AddProject,
        ScreenKind::Project,
        ScreenKind::Activity,
        ScreenKind::Sessions,
        ScreenKind::Agents,
    ];

    #[test]
    fn a_screen_reads_back_as_the_layout_keeps_it() {
        let one = ScreenSpec::minute("demo", "m1");
        let saved = serde_json::to_value(&one).unwrap();
        assert_eq!(
            saved,
            json!({"kind": "minute", "product": "demo", "arg": "m1"})
        );
        assert_eq!(serde_json::from_value::<ScreenSpec>(saved).unwrap(), one);
        let git = serde_json::to_value(ScreenSpec::git("demo")).unwrap();
        assert_eq!(git, json!({"kind": "git", "product": "demo"}));
        for bad in [
            json!({"kind": "nope", "product": "a"}),
            json!({"kind": "git"}),
        ] {
            assert!(serde_json::from_value::<ScreenSpec>(bad).is_err());
        }
    }

    #[test]
    fn a_screen_of_one_thing_needs_its_id_and_a_screen_of_a_product_its_product() {
        assert!(ScreenSpec::story("demo", "S1").is_whole());
        assert!(ScreenSpec::settings().is_whole() && ScreenSpec::add_project().is_whole());
        let bare = |kind, product: &str| ScreenSpec {
            kind,
            product: product.into(),
            arg: None,
        };
        assert!(!bare(ScreenKind::Story, "demo").is_whole());
        assert!(!bare(ScreenKind::Git, "").is_whole());
    }

    #[test]
    fn a_long_minutes_id_is_short_in_a_title() {
        assert_eq!(
            short("2026-11-02-1724-review-the-spec"),
            "2026-11-02-1724-review…"
        );
        assert_eq!(short("2026-11-02-1724"), "2026-11-02-1724");
    }

    #[test]
    fn each_kind_has_a_name_that_parses_back() {
        for k in KINDS {
            assert_eq!(ScreenKind::parse(k.name()), Some(k));
        }
    }
}
