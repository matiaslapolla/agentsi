//! What the app knows about the core: the products, and the terminals with their
//! program state. One `CoreState` entity holds it, and each screen and terminal reads it.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use agentsi_proto::Event as _;
use agentsi_proto::activity_api::{
    ActivityEntry, ActivityEntryEvent, ActivityGithubEvent, ActivityLine, ActivityLineEvent,
    ActivityLines, GithubState,
};
use agentsi_proto::core_api::Empty;
use agentsi_proto::desk_api::{
    PendingDecision, ProductDesk, ProductDeskParams, ProductInfo, ProductList,
};
use agentsi_proto::events::{
    DataChanged, Lagged, ProgramState, TerminalAgents, TerminalExit, TerminalState,
    TerminalStateParams, TerminalTitle,
};
use agentsi_proto::permission_api::{
    Permission, PermissionState, ThreadsPermission, ThreadsPermissions, ThreadsPermissionsParams,
};
use agentsi_proto::registry_api::{FolderState, RegistryFolder, RegistryGet};
use agentsi_proto::rpc::Notification;
use agentsi_proto::story_api::{Story, StoryList, StoryListParams};
use agentsi_proto::terminal_api::{AgentRecord, AgentTree, Agents, List, TerminalInfo};
use agentsi_proto::threads_api::{
    LIST_MAX, ThreadView, ThreadsChanged, ThreadsList, ThreadsListParams, ThreadsRemoved,
};
use agentsi_proto::triggers_api::{TriggerRun, TriggersListParams, TriggersNeedsYou};
use futures::FutureExt as _;
use futures::future::LocalBoxFuture;
use gpui_kit::{App, AsyncApp, Context, Entity, EventEmitter};

use crate::alerts::{Alerts, Name};
use crate::chats::Chats;
use crate::git_marks::GitMarks;
use crate::link::{CallError, Link};
use crate::screens::meeting::MeetingFeed;

/// The `kind` values of `blocked` that wait for the owner.
const ATTENTION_KINDS: [&str; 3] = ["permission", "question", "auth"];

/// What a terminal shows in the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Term {
    pub id: String,
    pub product: Option<String>,
    pub title: String,
    pub state: Option<ProgramState>,
    pub kind: Option<String>,
    pub msg: Option<String>,
    pub running: bool,
    pub code: Option<i32>,
    /// The folder where the program started.
    pub cwd: String,
    /// The program and its arguments.
    pub argv: Vec<String>,
}

impl Term {
    pub fn from_info(t: TerminalInfo) -> Term {
        Term {
            id: t.id,
            product: t.product,
            title: t.title,
            state: t.state,
            kind: t.kind,
            msg: t.msg,
            running: t.running,
            code: t.code,
            cwd: t.cwd,
            argv: t.argv,
        }
    }

    /// The text of the attention marker, when the program waits for the owner.
    pub fn attention(&self) -> Option<String> {
        if self.state != Some(ProgramState::Blocked) {
            return None;
        }
        attention_text(self.kind.as_deref()?, self.msg.as_deref())
    }
}

/// The text of a `blocked` state of kind `kind`, or none when the kind does not wait for the owner.
pub fn attention_text(kind: &str, msg: Option<&str>) -> Option<String> {
    if !ATTENTION_KINDS.contains(&kind) {
        return None;
    }
    Some(msg.map(str::to_string).unwrap_or_else(|| match kind {
        "question" => "Claude asks a question".to_string(),
        "auth" => "Claude needs a login".to_string(),
        _ => "Claude asks for a permission".to_string(),
    }))
}

/// A story that has a session, for the sidebar tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorySessionItem {
    pub id: String,
    pub title: String,
    /// `queued`, `tests`, `work`, `checks`, `ready` or `failed`.
    pub state: String,
    /// The agent that owns the story, for its card.
    pub owner_role: String,
}

impl StorySessionItem {
    /// The sessions of a story list: a story that is not done and has a session.
    pub fn of(stories: Vec<Story>) -> Vec<StorySessionItem> {
        stories
            .into_iter()
            .filter(|s| s.archived != Some(true) && s.status == "not_implemented")
            .filter_map(|s| {
                let state = s.session?.state;
                Some(StorySessionItem {
                    id: s.id,
                    title: s.title,
                    state,
                    owner_role: s.owner_role,
                })
            })
            .collect()
    }
}

/// One `story.list` call for one product, and the product.
pub type SessionRead = (
    String,
    LocalBoxFuture<'static, Result<Vec<StorySessionItem>, CallError>>,
);

/// What one event did to the state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Applied {
    Changed,
    Same,
    /// The event names a terminal that the app does not know: another client made it.
    /// Read `terminal.list` again.
    Unknown,
}

/// The state of the link to the core.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkState {
    Connecting,
    Up,
    /// There is no core, with the reason. What the app shows can be old.
    Off(String),
}

/// One product, by its id.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProductRef {
    pub id: String,
}

/// What a core tells the views apart from a redraw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoreEvent {
    /// The data of this core changed: its open screens read again.
    DataChanged,
    /// The product list changed: a product was archived or restored.
    Products,
    /// A triggered run started, ended or got a mark: the screens of the agents read again.
    Runs,
}

impl EventEmitter<CoreEvent> for CoreState {}

/// A `threads.*`, `voice.*`, `models.*`, `data.changed` or `lagged` notification, for the open
/// conversations and the voice. Each one keeps its own events.
#[derive(Debug, Clone)]
pub struct ChatNotice(pub Notification);

impl EventEmitter<ChatNotice> for CoreState {}

/// A `git.*` event (`git.changed`, `git.progress`), for the git screens of this core. Each
/// screen keeps the events of its own product.
#[derive(Debug, Clone)]
pub struct GitNotice(pub Notification);

impl EventEmitter<GitNotice> for CoreState {}

/// A `files.changed` or `lagged` notification, for the file tree.
#[derive(Debug, Clone)]
pub struct FilesNotice(pub Notification);

impl EventEmitter<FilesNotice> for CoreState {}

/// A new or a changed entry of an activity record, for its view.
#[derive(Debug, Clone)]
pub struct ActivityNotice(pub ActivityEntry);

impl EventEmitter<ActivityNotice> for CoreState {}

pub struct CoreState {
    pub link: Arc<Link>,
    pub link_state: LinkState,
    pub products: Vec<ProductInfo>,
    /// The archived products of `product.list`. The palette restores them.
    pub archived_products: Vec<ProductInfo>,
    /// The core gave the product list at least once.
    pub products_read: bool,
    /// Why the product list is missing, for the sidebar.
    pub products_error: Option<String>,
    pub terminals: BTreeMap<String, Term>,
    /// The first `terminal.list` failed, so `terminals` can miss some.
    pub terminals_unread: bool,
    /// The agent tree of each terminal that has agent records, by terminal id.
    pub agents: BTreeMap<String, Vec<AgentRecord>>,
    /// The conversations of all products, with the archive.
    pub chats: Chats,
    /// The questions of the agents that wait for the owner, by their id, in all products.
    pub permissions: BTreeMap<String, Permission>,
    /// The line of live activity of each product.
    pub lines: BTreeMap<String, ActivityLine>,
    /// What the core knows about the GitHub of each product that the owner opened.
    pub github: BTreeMap<String, GithubState>,
    /// The folders of each product, with the ones that are not at their place.
    pub folders: BTreeMap<String, Vec<RegistryFolder>>,
    /// The decisions that wait for the owner, by product.
    pub decisions: BTreeMap<String, Vec<PendingDecision>>,
    /// The results of triggered runs that wait for the owner, newest first.
    pub runs: Vec<TriggerRun>,
    /// What the core said about the data at its start, for example an old file that it could not
    /// read. The window shows each one until the owner closes it.
    pub data_notices: Vec<String>,
    /// The product of the sidebar selection: a new terminal opens in its folder.
    pub active: Option<ProductRef>,
    /// The focused terminal, as the app last reported it with `focus.report`.
    pub focused: Option<String>,
    /// The meetings of this core.
    pub meetings: Option<Entity<MeetingFeed>>,
    /// Terminals that the owner closed. The core lists them until the program stops,
    /// so a later `terminal.list` must not add them again.
    pub gone: BTreeSet<String>,
    /// The story sessions that are not done, by product. A story has no progress event, so
    /// `read_sessions` runs again after `data.changed` of kind `stories`.
    pub sessions: BTreeMap<String, Vec<StorySessionItem>>,
    /// The products with a reflection that this window started and that runs. The core has no
    /// list of running reflections, so a reflection that the CLI started does not show here.
    pub reflecting: BTreeSet<String>,
    /// The git summaries of the products and the terminal folders of this core.
    pub git: Option<Entity<GitMarks>>,
}

impl CoreState {
    pub fn new(link: Arc<Link>) -> CoreState {
        CoreState {
            link,
            link_state: LinkState::Connecting,
            products: Vec::new(),
            archived_products: Vec::new(),
            products_read: false,
            products_error: None,
            terminals: BTreeMap::new(),
            terminals_unread: false,
            agents: BTreeMap::new(),
            chats: Chats::default(),
            permissions: BTreeMap::new(),
            lines: BTreeMap::new(),
            github: BTreeMap::new(),
            folders: BTreeMap::new(),
            decisions: BTreeMap::new(),
            runs: Vec::new(),
            data_notices: Vec::new(),
            active: None,
            focused: None,
            meetings: None,
            gone: BTreeSet::new(),
            sessions: BTreeMap::new(),
            reflecting: BTreeSet::new(),
            git: None,
        }
    }

    /// One `story.list` call for each of `products`, to hand to `take_sessions`.
    pub fn read_sessions(&self, products: impl IntoIterator<Item = String>) -> Vec<SessionRead> {
        products
            .into_iter()
            .map(|product| {
                let call = self.link.call::<StoryList>(&StoryListParams {
                    product: product.clone(),
                    include_archived: false,
                });
                let read = async move { call.await.map(|r| StorySessionItem::of(r.stories)) };
                (product, read.boxed_local())
            })
            .collect()
    }

    /// Takes the sessions of a product. An empty list drops the entry. Returns true on a change.
    pub fn set_sessions(&mut self, product: &str, items: Vec<StorySessionItem>) -> bool {
        if items.is_empty() {
            return self.sessions.remove(product).is_some();
        }
        self.sessions.insert(product.to_string(), items.clone()) != Some(items)
    }

    /// A reflection of `product` starts or ends. Returns true on a change.
    #[cfg_attr(not(test), allow(dead_code))] // the Reflect entry of N8
    pub fn set_reflecting(&mut self, product: &str, on: bool) -> bool {
        if on {
            self.reflecting.insert(product.to_string())
        } else {
            self.reflecting.remove(product)
        }
    }

    /// What the owner reads when the core runs another version than this app.
    /// An update leaves the old core running while the app is open.
    pub fn version_note(&self) -> Option<String> {
        const APP: &str = env!("CARGO_PKG_VERSION");
        let core = self.link.core_version.as_deref()?;
        (core != APP).then(|| {
            format!(
                "The core runs version {core}, and this window is version {APP}. Restart the core to use one version."
            )
        })
    }

    /// The link broke, so no meeting of this core can report its end.
    pub fn meetings_lost(&self, cx: &mut App) {
        if let Some(feed) = &self.meetings {
            feed.update(cx, |m, cx| {
                if m.0.link_lost() {
                    cx.notify();
                }
            });
        }
    }

    /// Takes a question of an agent: one that waits joins the list, and each other one leaves it.
    /// Returns true on a change.
    pub fn put_permission(&mut self, p: Permission) -> bool {
        if p.state == PermissionState::Waiting {
            self.permissions.insert(p.id.clone(), p.clone()) != Some(p)
        } else {
            self.permissions.remove(&p.id).is_some()
        }
    }

    pub fn product(&self, id: &str) -> Option<&ProductInfo> {
        self.products.iter().find(|p| p.id == id)
    }

    /// The first folder of `product` that is not at its place, with its position.
    pub fn lost_folder(&self, product: &str) -> Option<(usize, &RegistryFolder)> {
        let folders = self.folders.get(product)?;
        folders
            .iter()
            .enumerate()
            .find(|(_, f)| f.state == FolderState::NotFound)
    }

    /// The active product after a change of the list: `active` while the core lists it, else
    /// the first product, else `None`. A call with no active product gives none.
    pub fn keep_active(&self, active: Option<&ProductRef>) -> Option<ProductRef> {
        let active = active?;
        if self.product(&active.id).is_some() {
            return Some(active.clone());
        }
        self.products
            .first()
            .map(|p| ProductRef { id: p.id.clone() })
    }

    /// The link is up, so what the app knows is current.
    pub fn is_up(&self) -> bool {
        self.link_state == LinkState::Up
    }

    /// Takes the terminals of the core in place of each one that the app knows. A core that
    /// started again has none of the earlier ones.
    pub fn set_terminals(&mut self, terminals: Vec<TerminalInfo>) {
        self.terminals.clear();
        for info in terminals {
            self.put(info);
        }
        self.terminals_unread = false;
    }

    /// Takes one event of the core.
    pub fn apply(&mut self, n: &Notification) -> Applied {
        if let Some(p) = n.parse::<TerminalState>() {
            return self.set_state(p);
        }
        if let Some(p) = n.parse::<TerminalAgents>() {
            return self.set_agents(p);
        }
        if let Some(p) = n.parse::<TerminalTitle>() {
            return match self.terminals.get_mut(&p.id) {
                Some(t) if t.title != p.title => {
                    t.title = p.title;
                    Applied::Changed
                }
                Some(_) => Applied::Same,
                None => Applied::Unknown,
            };
        }
        if let Some(p) = n.parse::<TerminalExit>() {
            return match self.terminals.get_mut(&p.id) {
                Some(t) => {
                    t.running = false;
                    t.code = p.code;
                    Applied::Changed
                }
                None => Applied::Unknown,
            };
        }
        Applied::Same
    }

    fn set_state(&mut self, p: TerminalStateParams) -> Applied {
        let Some(t) = self.terminals.get_mut(&p.id) else {
            return Applied::Unknown;
        };
        t.state = Some(p.state);
        t.kind = p.kind;
        t.msg = p.msg;
        Applied::Changed
    }

    /// Takes the tree of one terminal. An empty tree drops the entry. A tree can come before
    /// its terminal is listed, so an unknown id reads no list.
    pub fn set_agents(&mut self, tree: AgentTree) -> Applied {
        let changed = if tree.agents.is_empty() {
            self.agents.remove(&tree.id).is_some()
        } else if self.gone.contains(&tree.id) {
            false
        } else {
            self.agents.insert(tree.id, tree.agents.clone()).as_ref() != Some(&tree.agents)
        };
        if changed {
            Applied::Changed
        } else {
            Applied::Same
        }
    }

    /// Takes the trees of `terminal.agents`, in place of each tree the app knows.
    pub fn set_all_agents(&mut self, trees: Vec<AgentTree>) {
        self.agents.clear();
        for tree in trees {
            self.set_agents(tree);
        }
    }

    /// The owner closed terminal `id`: the app forgets it for good.
    pub fn close(&mut self, id: &str) {
        self.terminals.remove(id);
        self.agents.remove(id);
        self.gone.insert(id.to_string());
    }

    /// Takes a new product list, without the archived products, and tells the views.
    pub fn set_products(&mut self, products: Vec<ProductInfo>, cx: &mut Context<CoreState>) {
        self.archived_products = products.iter().filter(|p| p.archived).cloned().collect();
        self.products = listed(products);
        self.products_read = true;
        self.products_error = None;
        cx.emit(CoreEvent::Products);
        cx.notify();
    }

    /// Adds or replaces a terminal from `terminal.create` or `terminal.list`. A terminal that the
    /// owner closed stays out.
    pub fn put(&mut self, info: TerminalInfo) {
        if self.gone.contains(&info.id) {
            return;
        }
        let t = Term::from_info(info);
        self.terminals.insert(t.id.clone(), t);
    }
}

/// Takes one event of a core: `data.changed` and `lagged` make the screens of that core read
/// again, and a terminal that the app does not know reads the list again. The list runs on
/// its own task, so a slow read holds up no other event. A `meeting.*` event goes to the
/// meetings of that core only, so no other view draws.
pub fn take_event(core: &Entity<CoreState>, n: &Notification, cx: &mut AsyncApp) {
    raise_alerts(core, n, cx);
    let triggers = n.method.starts_with("triggers.")
        || n.method == Lagged::NAME
        || (n.method == DataChanged::NAME
            && n.params.get("kind").and_then(|k| k.as_str()) == Some("triggers"));
    if triggers {
        read_runs(core, cx);
    }
    if n.method.starts_with("triggers.") {
        core.update(cx, |_, cx| cx.emit(CoreEvent::Runs));
        return;
    }
    if n.method.starts_with("threads.") {
        take_thread(core, n, cx);
        return;
    }
    if n.method.starts_with("voice.") || n.method.starts_with("models.") {
        core.update(cx, |_, cx| cx.emit(ChatNotice(n.clone())));
        return;
    }
    if let Some(line) = n.parse::<ActivityLineEvent>() {
        core.update(cx, |s, cx| {
            if s.lines.insert(line.product.clone(), line.clone()) != Some(line) {
                cx.notify();
            }
        });
        return;
    }
    if let Some(p) = n.parse::<ActivityEntryEvent>() {
        core.update(cx, |_, cx| cx.emit(ActivityNotice(p.entry)));
        return;
    }
    if let Some(p) = n.parse::<ActivityGithubEvent>() {
        core.update(cx, |s, cx| {
            if s.github.insert(p.product, p.state) != Some(p.state) {
                cx.notify();
            }
        });
        return;
    }
    let meeting = n.method.starts_with("meeting.");
    // An archive, a restore or a clear of a product changes the list of the sidebar.
    let products = (n.method == DataChanged::NAME
        && matches!(
            n.params.get("kind").and_then(|k| k.as_str()),
            Some("product" | "clear")
        ))
    .then(|| core.read_with(cx, |s, _| s.link.call::<ProductList>(&Empty {})));
    if let Some(call) = products {
        let core = core.clone();
        cx.spawn(async move |cx| {
            if let Ok(list) = call.await {
                core.update(cx, |s, cx| s.set_products(list.products, cx));
                // A clear takes the conversations of its product with no event for each one.
                read_chats(&core, cx).await;
                read_facts(&core, cx).await;
            }
        })
        .detach();
    }
    let sessions = core.read_with(cx, |s, _| {
        if n.method == Lagged::NAME {
            let all = s.products.iter().map(|p| p.id.clone()).collect::<Vec<_>>();
            return s.read_sessions(all);
        }
        let stories = n.method == DataChanged::NAME
            && n.params.get("kind").and_then(|k| k.as_str()) == Some("stories");
        match n.params.get("product").and_then(|p| p.as_str()) {
            Some(product) if stories => s.read_sessions([product.to_string()]),
            _ => Vec::new(),
        }
    });
    take_sessions(core, sessions, cx);
    if n.method == Lagged::NAME {
        read_agents(core, cx);
        let core = core.clone();
        cx.spawn(async move |cx| {
            read_chats(&core, cx).await;
            read_facts(&core, cx).await;
        })
        .detach();
    }
    let decisions = n.method == DataChanged::NAME
        && matches!(
            n.params.get("kind").and_then(|k| k.as_str()),
            Some("decision" | "minutes")
        );
    if decisions && let Some(product) = n.params.get("product").and_then(|p| p.as_str()) {
        let (core, product) = (core.clone(), product.to_string());
        cx.spawn(async move |cx| read_desk(&core, &product, cx).await)
            .detach();
    }
    if n.method.starts_with("files.") || n.method == Lagged::NAME {
        core.update(cx, |_, cx| cx.emit(FilesNotice(n.clone())));
        if n.method != Lagged::NAME {
            return;
        }
    }
    if n.method.starts_with("git.") {
        core.update(cx, |_, cx| cx.emit(GitNotice(n.clone())));
        return;
    }
    let refresh = core.update(cx, |s, cx| {
        if n.method == DataChanged::NAME || n.method == Lagged::NAME {
            cx.emit(ChatNotice(n.clone()));
        }
        if (meeting || n.method == Lagged::NAME)
            && let Some(feed) = &s.meetings
        {
            feed.update(cx, |m, cx| {
                if m.0.apply(n) {
                    cx.notify();
                }
            });
        }
        if meeting {
            return None;
        }
        if n.method == DataChanged::NAME || n.method == Lagged::NAME {
            cx.emit(CoreEvent::DataChanged);
        }
        match s.apply(n) {
            Applied::Changed => {
                cx.notify();
                None
            }
            Applied::Same => None,
            Applied::Unknown => Some(s.link.call::<List>(&Empty {})),
        }
    });
    let Some(call) = refresh else {
        return;
    };
    let core = core.clone();
    cx.spawn(async move |cx| {
        if let Ok(list) = call.await {
            core.update(cx, |s, cx| {
                for info in list.terminals {
                    s.put(info);
                }
                cx.notify();
            });
        }
    })
    .detach();
}

/// Gives one event of a core to the alert center.
pub fn raise_alerts(core: &Entity<CoreState>, n: &Notification, cx: &mut AsyncApp) {
    if let Some(chime) = cx.update(|cx| {
        cx.try_global::<crate::chime::ChimeGlobal>()
            .map(|g| g.0.clone())
    }) {
        chime.borrow_mut().hear(n);
    }
    let Some(center) = cx.update(|cx| Alerts::try_get(cx)) else {
        return;
    };
    let (name, focused) = core.read_with(cx, |s, _| {
        let term = n
            .params
            .get("id")
            .and_then(|i| i.as_str())
            .and_then(|id| s.terminals.get(id));
        let name = Name {
            title: term.map(|t| t.title.clone()).unwrap_or_default(),
            product: term.and_then(|t| t.product.clone()),
        };
        (name, s.focused.clone())
    });
    center.update(cx, |c, cx| c.hear(n, focused.as_deref(), cx));
    center.update(cx, |c, cx| c.take(n, &|_| name.clone(), cx));
}

/// Takes one event of a conversation. Only a change of its row draws the sidebar again, and not
/// the text that streams.
fn take_thread(core: &Entity<CoreState>, n: &Notification, cx: &mut AsyncApp) {
    core.update(cx, |s, cx| {
        let changed = if let Some(p) = n.parse::<ThreadsChanged>() {
            s.chats.put(p.thread)
        } else if let Some(p) = n.parse::<ThreadsRemoved>() {
            s.permissions.retain(|_, q| q.thread != p.thread);
            s.chats.remove(&p.thread)
        } else if let Some(p) = n.parse::<ThreadsPermission>() {
            s.put_permission(p.permission)
        } else {
            false
        };
        cx.emit(ChatNotice(n.clone()));
        if changed {
            cx.notify();
        }
    });
}

/// Every conversation, page by page: the ones in the archive too.
async fn all_threads(link: &Link) -> Result<Vec<ThreadView>, CallError> {
    let mut rows = Vec::new();
    for archived in [false, true] {
        let mut before = None;
        loop {
            let page = link
                .call::<ThreadsList>(&ThreadsListParams {
                    archived,
                    before: before.take(),
                    limit: Some(LIST_MAX),
                    ..Default::default()
                })
                .await?;
            rows.extend(page.threads);
            match page.next {
                Some(next) => before = Some(next),
                None => break,
            }
        }
    }
    Ok(rows)
}

/// Reads the conversations of all projects.
pub async fn read_chats(core: &Entity<CoreState>, cx: &mut AsyncApp) {
    let link = core.read_with(cx, |s, _| s.link.clone());
    core.update(cx, |s, _| s.chats.read_starts());
    let rows = all_threads(&link).await.ok();
    core.update(cx, |s, cx| {
        s.chats.read_ended(rows);
        cx.notify();
    });
}

/// Reads the line of activity of each project, and then the decisions that wait. Each part shows
/// when it comes.
pub async fn read_facts(core: &Entity<CoreState>, cx: &mut AsyncApp) {
    // On its own task, so it holds up no other read.
    read_runs(core, cx);
    let link = core.read_with(cx, |s, _| s.link.clone());
    if let Ok(r) = link.call::<ActivityLines>(&Empty {}).await {
        core.update(cx, |s, cx| {
            s.lines = r
                .lines
                .into_iter()
                .map(|l| (l.product.clone(), l))
                .collect();
            cx.notify();
        });
    }
    let params = ThreadsPermissionsParams::default();
    if let Ok(r) = link.call::<ThreadsPermissions>(&params).await {
        core.update(cx, |s, cx| {
            s.permissions = r
                .permissions
                .into_iter()
                .map(|p| (p.id.clone(), p))
                .collect();
            cx.notify();
        });
    }
    // One read of the store for each project, one after the other.
    let products: Vec<String> =
        core.read_with(cx, |s, _| s.products.iter().map(|p| p.id.clone()).collect());
    for product in products {
        read_desk(core, &product, cx).await;
    }
    read_folders(core, cx).await;
}

/// Reads where the folders of the projects are. No event says that a folder moved, so the shell
/// asks again when the owner opens a project.
pub async fn read_folders(core: &Entity<CoreState>, cx: &mut AsyncApp) {
    let call = core.read_with(cx, |s, _| s.link.call::<RegistryGet>(&Empty {}));
    let Ok(r) = call.await else {
        return;
    };
    let folders = r.products.into_iter().map(|p| (p.id, p.folders)).collect();
    core.update(cx, |s, cx| {
        if s.folders != folders {
            s.folders = folders;
            cx.notify();
        }
    });
}

/// Reads the results of triggered runs that wait for the owner.
fn read_runs(core: &Entity<CoreState>, cx: &mut AsyncApp) {
    let call = core.read_with(cx, |s, _| {
        s.link
            .call::<TriggersNeedsYou>(&TriggersListParams { product: None })
    });
    let core = core.clone();
    cx.spawn(async move |cx| {
        if let Ok(r) = call.await {
            core.update(cx, |s, cx| {
                if s.runs != r.runs {
                    s.runs = r.runs;
                    cx.notify();
                }
            });
        }
    })
    .detach();
}

/// Reads the pending decisions of `product` and tells the alert center.
async fn read_desk(core: &Entity<CoreState>, product: &str, cx: &mut AsyncApp) {
    let call = core.read_with(cx, |s, _| {
        s.link.call::<ProductDesk>(&ProductDeskParams {
            product: product.to_string(),
        })
    });
    let Ok(desk) = call.await else {
        return;
    };
    let pending = desk.pending_decisions;
    if let Some(center) = cx.update(|cx| Alerts::try_get(cx)) {
        center.update(cx, |c, cx| c.take_desk(product, &pending, cx));
    }
    core.update(cx, |s, cx| {
        let old = if pending.is_empty() {
            s.decisions.remove(product).unwrap_or_default()
        } else {
            s.decisions
                .insert(product.to_string(), pending.clone())
                .unwrap_or_default()
        };
        if old != pending {
            cx.notify();
        }
    });
}

/// Takes the answers of `read_sessions`. A product for which stories mode is off, or that the
/// core does not know, has no sessions. A broken link keeps what the app knows.
pub fn take_sessions(core: &Entity<CoreState>, reads: Vec<SessionRead>, cx: &mut AsyncApp) {
    if reads.is_empty() {
        return;
    }
    let core = core.clone();
    cx.spawn(async move |cx| {
        for (product, read) in reads {
            let items = match read.await {
                Ok(items) => items,
                Err(CallError::Rpc(_)) => Vec::new(),
                Err(CallError::Link(_)) => continue,
            };
            core.update(cx, |s, cx| {
                if s.set_sessions(&product, items.clone()) {
                    cx.notify();
                }
            });
            if let Some(center) = cx.update(|cx| Alerts::try_get(cx)) {
                center.update(cx, |c, cx| c.take_stories(&product, &items, cx));
            }
        }
    })
    .detach();
}

/// Reads the agent trees of each terminal of `core` again, after a lost event or a new link.
fn read_agents(core: &Entity<CoreState>, cx: &mut AsyncApp) {
    let call = core.read_with(cx, |s, _| s.link.call::<Agents>(&Empty {}));
    let core = core.clone();
    cx.spawn(async move |cx| {
        if let Ok(r) = call.await {
            core.update(cx, |s, cx| {
                s.set_all_agents(r.trees);
                cx.notify();
            });
        }
    })
    .detach();
}

/// The products that the sidebar lists. An archived product stays out.
/// A core that sends no `archived` field has no archived product.
pub fn listed(products: Vec<ProductInfo>) -> Vec<ProductInfo> {
    products.into_iter().filter(|p| !p.archived).collect()
}

#[cfg(test)]
pub(crate) mod test_core {
    use std::os::unix::net::UnixStream;

    use gpui::TestAppContext;

    use super::*;
    use gpui_kit::AppContext as _;

    pub(crate) struct TestCore {
        pub core: Entity<CoreState>,
        /// The other end of the link: what a view sent to the core.
        pub sent: UnixStream,
    }

    /// A core with product `demo`, for the tests of the views.
    pub(crate) fn test_core(cx: &mut TestAppContext) -> TestCore {
        let (end, sent) = UnixStream::pair().unwrap();
        sent.set_nonblocking(true).unwrap();
        let core = cx.new(|cx| {
            let mut s = CoreState::new(Arc::new(Link::for_tests(end)));
            s.meetings = Some(cx.new(|_| MeetingFeed(Default::default())));
            s.link_state = LinkState::Up;
            s.products = vec![ProductInfo {
                id: "demo".into(),
                name: "Demo".into(),
                path: None,
                archived: false,
            }];
            s
        });
        TestCore { core, sent }
    }

    /// Each method that the core on `socket` received since the last read.
    pub(crate) fn received(socket: &mut UnixStream) -> Vec<serde_json::Value> {
        let mut out = Vec::new();
        while let Ok(Some(frame)) = agentsi_proto::frame::read_frame(socket) {
            out.push(serde_json::from_slice(&frame.payload).unwrap());
        }
        out
    }

    pub(crate) fn methods(socket: &mut UnixStream) -> Vec<String> {
        received(socket)
            .iter()
            .map(|r| r["method"].as_str().unwrap_or_default().to_string())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::test_core::{methods, test_core};
    use super::*;
    use gpui::TestAppContext;
    use serde_json::json;

    fn info(id: &str, product: Option<&str>) -> TerminalInfo {
        serde_json::from_value(json!({
            "id": id, "argv": ["sh"], "cwd": "/", "product": product, "pid": 1,
            "cols": 80, "rows": 24, "title": "", "state": null, "running": true, "code": null,
        }))
        .unwrap()
    }

    fn note(method: &str, params: serde_json::Value) -> Notification {
        serde_json::from_value(json!({"jsonrpc": "2.0", "method": method, "params": params}))
            .unwrap()
    }

    #[test]
    fn the_sidebar_lists_no_archived_product_and_a_missing_field_means_not_archived() {
        let from_core: agentsi_proto::desk_api::ProductListResult = serde_json::from_value(json!({
            "products": [
                {"id": "old", "name": "Old", "path": null, "archived": true},
                {"id": "live", "name": "Live", "path": null},
                {"id": "kept", "name": "Kept", "path": "/k", "archived": false},
            ]
        }))
        .unwrap();
        let ids: Vec<_> = listed(from_core.products)
            .into_iter()
            .map(|p| p.id)
            .collect();
        assert_eq!(ids, ["live", "kept"]);
    }

    fn state() -> CoreState {
        let (a, _b) = std::os::unix::net::UnixStream::pair().unwrap();
        // The link is never used in these tests: a socket pair with no core behind it.
        let link = Arc::new(crate::link::Link::for_tests(a));
        CoreState::new(link)
    }

    #[test]
    fn a_blocked_state_with_a_permission_marks_the_terminal() {
        let mut s = state();
        s.put(info("t1-a", Some("demo")));
        s.put(info("t2-a", None));
        assert_eq!(
            s.apply(&note(
                "terminal.state",
                json!({"id": "t1-a", "state": "blocked", "kind": "permission", "msg": "Bash"})
            )),
            Applied::Changed
        );
        assert_eq!(s.terminals["t1-a"].attention().as_deref(), Some("Bash"));
        // A blocked state of another kind, or without a kind, is no attention.
        s.apply(&note(
            "terminal.state",
            json!({"id": "t1-a", "state": "blocked", "kind": "rate_limit"}),
        ));
        assert_eq!(s.terminals["t1-a"].attention(), None);
        s.apply(&note(
            "terminal.state",
            json!({"id": "t1-a", "state": "blocked", "kind": "question"}),
        ));
        assert_eq!(
            s.terminals["t1-a"].attention().as_deref(),
            Some("Claude asks a question")
        );
        s.apply(&note(
            "terminal.state",
            json!({"id": "t1-a", "state": "working"}),
        ));
    }

    #[test]
    fn title_and_exit_events_change_the_terminal_and_an_unknown_id_asks_for_the_list() {
        let mut s = state();
        s.put(info("t1-a", None));
        let title = note("terminal.title", json!({"id": "t1-a", "title": "zsh"}));
        assert_eq!(s.apply(&title), Applied::Changed);
        assert_eq!(s.apply(&title), Applied::Same);
        let exit = note("terminal.exit", json!({"id": "t1-a", "code": 3}));
        assert_eq!(s.apply(&exit), Applied::Changed);
        let t = &s.terminals["t1-a"];
        assert_eq!(
            (t.title.as_str(), t.running, t.code),
            ("zsh", false, Some(3))
        );
        let other = note("terminal.state", json!({"id": "t9-a", "state": "idle"}));
        assert_eq!(s.apply(&other), Applied::Unknown);
        let other = note("terminal.exit", json!({"id": "t9-a", "code": 0}));
        assert_eq!(s.apply(&other), Applied::Unknown);
        let voice = note("voice.stop", json!({"terminal": "t1-a"}));
        assert_eq!(s.apply(&voice), Applied::Same);
    }

    #[test]
    fn agents_events_keep_the_tree_of_each_terminal_and_an_empty_tree_drops_it() {
        let mut s = state();
        s.put(info("t1-a", None));
        let tree = |id: &str, n: usize| {
            let agents: Vec<_> = (0..n)
                .map(|i| {
                    json!({"id": format!("a{i}"), "parent": "", "app": "claude-code",
                        "agent_type": "Explore", "task": "Read", "state": "working",
                        "started_ms": 1})
                })
                .collect();
            note("terminal.agents", json!({"id": id, "agents": agents}))
        };
        assert_eq!(s.apply(&tree("t1-a", 2)), Applied::Changed);
        assert_eq!(s.apply(&tree("t1-a", 2)), Applied::Same);
        assert_eq!(s.agents["t1-a"].len(), 2);
        // A tree can come before the terminal list names its terminal.
        assert_eq!(s.apply(&tree("t9-a", 1)), Applied::Changed);
        assert_eq!(s.apply(&tree("t1-a", 0)), Applied::Changed);
        assert_eq!(s.apply(&tree("t1-a", 0)), Applied::Same);
        assert_eq!(s.agents.keys().collect::<Vec<_>>(), ["t9-a"]);
        s.close("t9-a");
        assert_eq!(s.apply(&tree("t9-a", 1)), Applied::Same);
        assert!(s.agents.is_empty());
    }

    #[test]
    fn a_closed_terminal_does_not_come_back_from_a_later_list() {
        let mut s = state();
        s.put(info("t1-a", None));
        s.close("t1-a");
        s.put(info("t1-a", None));
        assert!(s.terminals.is_empty());
    }

    /// The tree reads `story.list` again when a story changes, because stories have no
    /// progress event.
    #[gpui::test]
    fn a_stories_event_reads_the_story_list_of_its_product_and_lagged_reads_each_product(
        cx: &mut TestAppContext,
    ) {
        let mut t = test_core(cx);
        let note = |method: &str, kind: &str| -> Notification {
            serde_json::from_value(json!({"jsonrpc": "2.0", "method": method,
                "params": {"product": "demo", "kind": kind, "missed": 3}}))
            .unwrap()
        };
        take_event(
            &t.core,
            &note("data.changed", "minutes"),
            &mut cx.to_async(),
        );
        cx.run_until_parked();
        // The minutes can hold a decision that waits for the owner.
        assert_eq!(methods(&mut t.sent), ["product.desk"]);
        take_event(
            &t.core,
            &note("data.changed", "stories"),
            &mut cx.to_async(),
        );
        cx.run_until_parked();
        let sent = super::test_core::received(&mut t.sent);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0]["method"], "story.list");
        assert_eq!(sent[0]["params"]["product"], "demo");
        take_event(&t.core, &note("core.lagged", ""), &mut cx.to_async());
        cx.run_until_parked();
        assert!(methods(&mut t.sent).contains(&"story.list".to_string()));
    }

    fn story(id: &str, status: &str, session: Option<&str>, archived: bool) -> Story {
        serde_json::from_value(json!({
            "id": id, "type": "story", "slug": "s", "title": format!("Title {id}"),
            "owner_role": "dev", "status": status, "approval": "approved",
            "proposed_by": "owner", "created_at": "t", "updated_at": "t",
            "archived": archived.then_some(true),
            "session": session.map(|state| json!({
                "state": state, "branch": "b", "worktree": "w", "base": "main",
                "log": "l", "started_at": "t",
            })),
        }))
        .unwrap()
    }

    #[test]
    fn only_a_story_that_is_not_done_and_has_a_session_is_an_item() {
        let items = StorySessionItem::of(vec![
            story("S1", "not_implemented", Some("work"), false),
            story("S2", "not_implemented", None, false),
            story("S3", "implemented", Some("ready"), false),
            story("S4", "not_implemented", Some("ready"), true),
            story("S5", "not_implemented", Some("failed"), false),
        ]);
        let got: Vec<_> = items
            .iter()
            .map(|i| (i.id.as_str(), i.state.as_str()))
            .collect();
        assert_eq!(got, [("S1", "work"), ("S5", "failed")]);
        assert_eq!(items[0].title, "Title S1");
    }

    #[test]
    fn sessions_and_reflections_report_a_change_once() {
        let mut s = state();
        let one = vec![StorySessionItem {
            id: "S1".into(),
            title: "T".into(),
            state: "work".into(),
            owner_role: "dev".into(),
        }];
        assert!(s.set_sessions("demo", one.clone()));
        assert!(!s.set_sessions("demo", one));
        assert!(s.set_sessions("demo", vec![]));
        assert!(!s.set_sessions("demo", vec![]));
        assert!(s.set_reflecting("demo", true));
        assert!(!s.set_reflecting("demo", true));
        assert!(s.set_reflecting("demo", false));
    }
}

#[cfg(test)]
mod product_tests {
    use super::test_core::{methods, test_core};
    use super::*;
    use gpui::TestAppContext;
    use gpui_kit::AppContext as _;
    use serde_json::json;

    fn info(id: &str) -> ProductInfo {
        ProductInfo {
            id: id.into(),
            name: id.into(),
            path: None,
            archived: false,
        }
    }

    fn at(id: &str) -> ProductRef {
        ProductRef { id: id.into() }
    }

    #[gpui::test]
    fn the_core_keeps_the_archived_products_apart_from_the_listed_ones(cx: &mut TestAppContext) {
        let (end, _other) = std::os::unix::net::UnixStream::pair().unwrap();
        let core = cx.new(|_| CoreState::new(std::sync::Arc::new(Link::for_tests(end))));
        let info = |id: &str, archived| ProductInfo {
            id: id.into(),
            name: id.into(),
            path: None,
            archived,
        };
        core.update(cx, |s, cx| {
            s.set_products(vec![info("a", false), info("old", true)], cx)
        });
        core.read_with(cx, |s, _| {
            assert_eq!(s.products.len(), 1);
            assert_eq!(s.archived_products[0].id, "old");
        });
    }

    #[gpui::test]
    fn the_active_product_moves_when_the_core_stops_listing_it(cx: &mut TestAppContext) {
        let t = test_core(cx);
        let core = t.core.clone();
        core.update(cx, |s, cx| {
            s.set_products(vec![info("demo"), info("old")], cx)
        });
        let old = Some(at("old"));
        core.read_with(cx, |s, _| {
            assert_eq!(s.keep_active(old.as_ref()), old);
            assert_eq!(s.keep_active(None), None);
        });
        core.update(cx, |s, cx| s.set_products(vec![info("demo")], cx));
        core.read_with(cx, |s, _| {
            assert_eq!(s.keep_active(old.as_ref()), Some(at("demo")));
        });
        core.update(cx, |s, cx| s.set_products(vec![], cx));
        core.read_with(cx, |s, _| assert_eq!(s.keep_active(old.as_ref()), None));
    }

    /// B7: `agentsi restore --product X` with the app open.
    #[gpui::test]
    fn a_data_event_of_kind_product_reads_the_product_list_again(cx: &mut TestAppContext) {
        let mut t = test_core(cx);
        let note = |kind: &str| -> Notification {
            serde_json::from_value(json!({"jsonrpc": "2.0", "method": "data.changed",
                "params": {"product": "demo", "kind": kind}}))
            .unwrap()
        };
        take_event(&t.core, &note("minutes"), &mut cx.to_async());
        cx.run_until_parked();
        assert_eq!(methods(&mut t.sent), ["product.desk"]);
        take_event(&t.core, &note("product"), &mut cx.to_async());
        cx.run_until_parked();
        assert_eq!(methods(&mut t.sent), ["product.list"]);
        // A clear of data can remove a product.
        take_event(&t.core, &note("clear"), &mut cx.to_async());
        cx.run_until_parked();
        assert_eq!(methods(&mut t.sent), ["product.list"]);
    }

    #[gpui::test]
    fn the_product_list_reply_replaces_the_list_and_tells_the_views(cx: &mut TestAppContext) {
        let t = test_core(cx);
        let seen: std::rc::Rc<std::cell::RefCell<Vec<CoreEvent>>> = Default::default();
        let out = seen.clone();
        cx.update(|cx| {
            cx.subscribe(&t.core, move |_, e: &CoreEvent, _| {
                out.borrow_mut().push(*e)
            })
            .detach()
        });
        t.core.update(cx, |s, cx| {
            s.set_products(
                vec![
                    info("a"),
                    ProductInfo {
                        archived: true,
                        ..info("b")
                    },
                ],
                cx,
            )
        });
        assert_eq!(
            t.core.read_with(cx, |s, _| s
                .products
                .iter()
                .map(|p| p.id.clone())
                .collect::<Vec<_>>()),
            ["a"]
        );
        assert_eq!(*seen.borrow(), [CoreEvent::Products]);
    }
}
