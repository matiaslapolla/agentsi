//! The context menus: what each object offers, and the popup that shows it.
//!
//! One module holds the menu of each object, so that a row, a header and a palette entry do the
//! same. `items` is a plain function of the target and of some facts about it, so a test can read
//! each menu without a window. The shell runs a chosen entry (`shell/menu_actions.rs`).
//!
//! Each entry has a palette entry. `palette` names it. The palette entry acts on the active
//! project, the conversation in the centre, the focused terminal, or the screen in view, and then
//! runs the same code as the menu entry.
//!
//! A view asks for a menu with `request`, and for one command with `run`. The shell draws the
//! popup, so no view keeps menu state, and an idle window draws nothing for a closed menu.

use std::rc::Rc;

use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::*;

use agentsi_proto::ticket_api::TicketState;

use crate::files::FileRef;
use crate::model::ProductRef;
use crate::shell::PaneRef;

/// The object that a menu belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Product(ProductRef),
    /// A conversation, by its id.
    Chat(ProductRef, String),
    /// A terminal: its row and the header of its zone.
    Pane(PaneRef),
    /// Something of "Needs you", by its id.
    Need(String),
    /// A story with a session, by story id.
    Story(ProductRef, String),
    /// A ticket, by id, with its state when the menu opened.
    Ticket(ProductRef, String, TicketState),
    /// A file or a folder of the file tree.
    File(FileRef),
}

/// The kind of a target, to find the target of a palette entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Product,
    Chat,
    Pane,
    Need,
    Story,
    Ticket,
    File,
    Folder,
}

impl Target {
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn kind(&self) -> Kind {
        match self {
            Target::Product(_) => Kind::Product,
            Target::Chat(..) => Kind::Chat,
            Target::Pane(_) => Kind::Pane,
            Target::Need(_) => Kind::Need,
            Target::Story(..) => Kind::Story,
            Target::Ticket(..) => Kind::Ticket,
            Target::File(f) if f.folder => Kind::Folder,
            Target::File(_) => Kind::File,
        }
    }
}

/// One thing that a menu entry does. The target tells on what.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cmd {
    // A project.
    NewChat,
    NewTerminal,
    OpenFiles,
    OpenGit,
    OpenTickets,
    OpenStories,
    OpenMeetings,
    OpenRunning,
    OpenAgents,
    OpenDecisions,
    StartMeeting,
    CancelMeeting,
    NewStory,
    Suggest,
    NewTicket,
    Reflect,
    CancelReflect,
    OpenProject,
    OpenActivity,
    OpenSessions,
    ToggleArchive,
    MoveUp,
    MoveDown,
    CopyPath,
    OpenFolder,
    DeleteData,
    Archive,
    // A conversation.
    RenameChat,
    ArchiveChat,
    RestoreChat,
    DeleteChat,
    // A terminal.
    OpenLink,
    CopyLink,
    TalkToPane,
    SplitRight,
    SplitDown,
    CopyFolder,
    ClosePane,
    // Something of "Needs you", a conversation, a story, a ticket or a file.
    Open,
    Dismiss,
    // A story session.
    Review,
    Accept,
    Reject,
    StoryTerminal,
    ArchiveStory,
    RestoreStory,
    RecordMerge,
    // A ticket.
    TicketDone,
    TicketWait,
    TicketDrop,
    TicketReopen,
    PromoteStory,
    PromoteDecision,
    CopyId,
    // A file or a folder of the file tree.
    NewFile,
    NewFolder,
    OpenInEditor,
    Rename,
    MoveToTrash,
    TerminalHere,
    CopyFilePath,
    Reveal,
}

/// The screens of a project that open in the detail, with their names in its menus.
pub const DETAILS: [(Cmd, &str); 11] = [
    (Cmd::OpenActivity, "Activity"),
    (Cmd::OpenFiles, "Files"),
    (Cmd::OpenGit, "Git"),
    (Cmd::OpenDecisions, "Decisions"),
    (Cmd::OpenTickets, "Tickets"),
    (Cmd::OpenStories, "Stories"),
    (Cmd::OpenMeetings, "Meetings"),
    (Cmd::OpenRunning, "Running agents"),
    (Cmd::OpenAgents, "Agents"),
    (Cmd::OpenSessions, "Local sessions"),
    (Cmd::OpenProject, "Name, folders and brief"),
];

/// What decides which entries are on: facts about the target that the shell reads from the core.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Facts {
    /// A program runs in the terminal, or an agent works in the conversation.
    pub running: bool,
    /// The project or the terminal has a folder.
    pub folder: bool,
    /// A meeting runs on the project.
    pub meeting: bool,
    /// A reflection of this window runs on the project.
    pub reflecting: bool,
    /// The story has a session.
    pub session: bool,
    /// The session is ready to accept.
    pub ready: bool,
    /// The conversation is in the archive.
    pub archived: bool,
    /// The state of the ticket.
    pub ticket: Option<TicketState>,
    /// The menu of a terminal opened with the pointer on a link.
    pub link: bool,
    /// The item can leave the list with no answer.
    pub dismiss: bool,
}

impl Facts {
    /// Every entry on, for the tests.
    #[cfg(test)]
    pub fn all() -> Facts {
        Facts {
            running: false,
            folder: true,
            meeting: true,
            reflecting: false,
            session: true,
            ready: true,
            archived: false,
            ticket: Some(TicketState::Open),
            link: true,
            dismiss: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry {
    pub cmd: Cmd,
    pub label: &'static str,
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    Entry(Entry),
    Separator,
}

fn on(cmd: Cmd, label: &'static str) -> Item {
    when(cmd, label, true)
}

fn when(cmd: Cmd, label: &'static str, enabled: bool) -> Item {
    Item::Entry(Entry {
        cmd,
        label,
        enabled,
    })
}

/// The entries of the menu of `target`.
pub fn items(target: &Target, f: &Facts) -> Vec<Item> {
    use Cmd::*;
    match target {
        Target::Product(_) => {
            let mut v = vec![
                on(NewChat, "New chat"),
                on(NewTerminal, "New terminal"),
                Item::Separator,
            ];
            v.extend(DETAILS.map(|(cmd, name)| on(cmd, name)));
            v.extend([
                Item::Separator,
                if f.meeting {
                    on(CancelMeeting, "Cancel the meeting")
                } else {
                    on(StartMeeting, "Start a meeting")
                },
                on(NewTicket, "New ticket"),
                on(NewStory, "New story"),
                on(Suggest, "Suggest stories"),
                if f.reflecting {
                    on(CancelReflect, "Cancel the reflection")
                } else {
                    on(Reflect, "Reflect")
                },
                Item::Separator,
                on(ToggleArchive, "Archived chats"),
                on(MoveUp, "Move up"),
                on(MoveDown, "Move down"),
                when(CopyPath, "Copy path", f.folder),
                when(OpenFolder, "Open folder", f.folder),
                Item::Separator,
                on(Archive, "Archive the project"),
                on(DeleteData, "Delete data"),
            ]);
            v
        }
        Target::Chat(..) => {
            let mut v = vec![on(Open, "Open"), on(RenameChat, "Rename")];
            v.push(if f.archived {
                on(RestoreChat, "Restore")
            } else {
                when(ArchiveChat, "Archive", !f.running)
            });
            v.extend([Item::Separator, on(DeleteChat, "Delete")]);
            v
        }
        Target::Need(_) => vec![on(Open, "Open"), when(Dismiss, "Dismiss", f.dismiss)],
        Target::Pane(_) => {
            let mut v = Vec::new();
            if f.link {
                v.extend([
                    on(OpenLink, "Open link"),
                    on(CopyLink, "Copy link"),
                    Item::Separator,
                ]);
            }
            v.extend([
                on(SplitRight, "Split right"),
                on(SplitDown, "Split down"),
                Item::Separator,
                on(TalkToPane, "Talk to this terminal"),
                when(CopyFolder, "Copy folder", f.folder),
                Item::Separator,
                on(ClosePane, "Close"),
            ]);
            v
        }
        Target::Story(..) => vec![
            on(Open, "Open"),
            when(Review, "Review", f.session),
            when(Accept, "Accept", f.ready),
            when(Reject, "Reject", f.session),
            Item::Separator,
            when(StoryTerminal, "Open a terminal in the worktree", f.session),
            Item::Separator,
            on(ArchiveStory, "Archive"),
            on(RestoreStory, "Restore"),
            on(RecordMerge, "Record a merge"),
        ],
        Target::Ticket(..) => {
            let open = |act| {
                f.ticket
                    .is_some_and(|s| crate::screens::ticket::allowed(s, act))
            };
            use crate::screens::ticket::Act;
            vec![
                on(Open, "Open"),
                Item::Separator,
                when(TicketDone, "Done", open(Act::Done)),
                when(TicketWait, "Wait", open(Act::Wait)),
                when(TicketDrop, "Drop", open(Act::Drop)),
                when(TicketReopen, "Reopen", open(Act::Reopen)),
                Item::Separator,
                when(PromoteStory, "Promote to story", open(Act::PromoteStory)),
                when(
                    PromoteDecision,
                    "Promote to decision",
                    open(Act::PromoteDecision),
                ),
                Item::Separator,
                on(CopyId, "Copy id"),
            ]
        }
        // The folder of the project itself keeps its name and its place.
        Target::File(file) if file.folder => {
            let mut v = vec![on(NewFile, "New file"), on(NewFolder, "New folder")];
            if !file.path.is_empty() {
                v.extend([
                    Item::Separator,
                    on(Rename, "Rename"),
                    on(MoveToTrash, "Move to trash"),
                ]);
            }
            v.extend([
                Item::Separator,
                on(TerminalHere, "Open terminal here"),
                on(CopyFilePath, "Copy path"),
                on(Reveal, "Reveal in system"),
            ]);
            v
        }
        Target::File(_) => vec![
            on(Open, "Open"),
            on(OpenInEditor, "Open with $EDITOR in a terminal"),
            Item::Separator,
            on(Rename, "Rename"),
            on(MoveToTrash, "Move to trash"),
            Item::Separator,
            on(CopyFilePath, "Copy path"),
            on(Reveal, "Reveal in system"),
        ],
    }
}

/// The label of the palette entry that does what `cmd` does on a target of `kind`. The tests
/// check that each menu entry has one. `None`: "Needs you" is a list of the
/// sidebar only, and the search lists each chat itself.
#[cfg_attr(not(test), allow(dead_code))]
pub fn palette(kind: Kind, cmd: Cmd) -> Option<&'static str> {
    use Cmd::*;
    Some(match (kind, cmd) {
        (Kind::Need, _) | (Kind::Chat, Open) => return None,
        (_, NewChat) => "New chat in the project",
        (_, NewTerminal) => "New terminal in the project",
        (_, OpenFiles) => "Open the files of the project",
        (_, OpenGit) => "Open Git of the project",
        (_, OpenTickets) => "Open the tickets of the project",
        (_, OpenStories) => "Open the stories of the project",
        (_, OpenMeetings) => "Open the meetings of the project",
        (_, OpenRunning) => "Open the running agents of the project",
        (_, OpenAgents) => "Open the agents of the project",
        (_, OpenDecisions) => "Open the decisions of the project",
        (_, StartMeeting) => "Start the meeting in the question field (meeting)",
        (_, CancelMeeting) => "Cancel the meeting of the project",
        (_, NewStory) => "New story in the project",
        (_, Suggest) => "Suggest stories for the project",
        (_, NewTicket) => "New ticket for the project",
        (_, Reflect) => "Reflect on the project",
        (_, CancelReflect) => "Cancel the reflection of the project",
        (_, OpenProject) => "Open the name, the folders and the brief of the project",
        (_, OpenActivity) => "Open the activity of the project",
        (_, OpenSessions) => "Open the local sessions of the project",
        (_, ToggleArchive) => "Show or hide the archived chats of the project",
        (_, MoveUp) => "Move the project up",
        (_, MoveDown) => "Move the project down",
        (_, CopyPath) => "Copy the folder of the project",
        (_, OpenFolder) => "Open the folder of the project",
        (_, DeleteData) => "Delete the data of the project",
        (_, Archive) => "Archive the project",
        (_, RenameChat) => "Rename the chat",
        (_, ArchiveChat) => "Archive the chat",
        (_, RestoreChat) => "Restore the chat",
        (_, DeleteChat) => "Delete the chat",
        (_, OpenLink) => "Open the link under the mouse in the terminal",
        (_, CopyLink) => "Copy the link under the mouse in the terminal",
        (_, TalkToPane) => "Talk to this terminal",
        (_, SplitRight) => "Split the terminal to the right",
        (_, SplitDown) => "Split the terminal down",
        (_, CopyFolder) => "Copy the folder of the terminal",
        (_, ClosePane) => "Close the terminal",
        (_, ArchiveStory) => "Archive the story",
        (_, RestoreStory) => "Restore the story",
        (_, RecordMerge) => "Record a merge of the story",
        (_, NewFile) => "New file",
        (_, NewFolder) => "New folder",
        (Kind::File | Kind::Folder, Open) => "Open the selected file",
        (_, OpenInEditor) => "Open the selected file with $EDITOR in a terminal",
        (_, Rename) => "Rename the selected file or folder",
        (_, MoveToTrash) => "Move the selected file or folder to the trash",
        (_, TerminalHere) => "Open a terminal in the selected folder",
        (_, CopyFilePath) => "Copy the path of the selected file or folder",
        (_, Reveal) => "Reveal the selected file or folder in the system",
        (Kind::Ticket, Open) => "Open the ticket under the cursor (tickets)",
        (_, TicketDone) => "Mark the ticket done (tickets)",
        (_, TicketWait) => "Mark the ticket waiting (tickets)",
        (_, TicketDrop) => "Drop the ticket (tickets)",
        (_, TicketReopen) => "Reopen the ticket (tickets)",
        (_, PromoteStory) => "Promote the ticket to a story (tickets)",
        (_, PromoteDecision) => "Promote the ticket to a decision (tickets)",
        (_, CopyId) => "Copy the id of the ticket (tickets)",
        (_, Open) => "Open the story session",
        (_, Review) => "Review the story session",
        (_, Accept) => "Accept the story session",
        (_, Reject) => "Reject the story session",
        (_, StoryTerminal) => "Open a terminal in the worktree of the story session",
        (_, Dismiss) => return None,
    })
}

/// The question of a command that deletes, stops a program, spends money or hides a project.
/// Accept and Reject of a story keep the question of the story screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub title: String,
    pub text: SharedString,
    pub yes: &'static str,
    /// The command deletes or stops something.
    pub danger: bool,
}

/// What `cmd` asks before it runs on the thing `name`, or `None` when it asks nothing.
pub fn question(cmd: Cmd, name: &str, f: &Facts) -> Option<Question> {
    let ask = |title: String, text: &'static str, yes, danger| {
        Some(Question {
            title,
            text: text.into(),
            yes,
            danger,
        })
    };
    match cmd {
        Cmd::Archive => ask(
            format!("Archive {name}?"),
            "It leaves the sidebar and the counts. Nothing is deleted.",
            "Archive",
            false,
        ),
        Cmd::DeleteChat => ask(
            format!("Delete the chat \u{201c}{name}\u{201d}?"),
            "Its messages, its queue and its images go. Nothing brings them back.",
            "Delete",
            true,
        ),
        Cmd::Reflect => ask(
            format!("Reflect on {name}?"),
            "Each agent calls its model, which costs money.",
            "Reflect",
            false,
        ),
        Cmd::Suggest => ask(
            format!("Suggest stories for {name}?"),
            "The agent calls its model, which costs money.",
            "Suggest",
            false,
        ),
        Cmd::CancelMeeting => ask(
            format!("Cancel the meeting of {name}?"),
            "The agents stop, and the meeting has no result.",
            "Cancel the meeting",
            true,
        ),
        Cmd::PromoteStory => ask(
            format!("Promote {name} to a story?"),
            "The agent calls its model, which costs money.",
            "Promote",
            false,
        ),
        Cmd::MoveToTrash => ask(
            format!("Move {name} to the trash?"),
            "The trash of the system keeps it.",
            "Move to trash",
            true,
        ),
        Cmd::ClosePane if f.running => ask(
            format!("Close {name}?"),
            "The program in it stops.",
            "Close",
            true,
        ),
        _ => None,
    }
}

/// A menu that a view asks for.
#[derive(Debug, Clone)]
pub struct MenuRequest {
    pub target: Target,
    /// Where the menu opens, in window coordinates.
    pub position: Point<Pixels>,
}

/// The entity that carries the requests to the shell.
pub struct MenuHub;

impl EventEmitter<MenuRequest> for MenuHub {}

/// A command that a view runs with no menu, as a double click on a file does.
#[derive(Debug, Clone)]
pub struct RunRequest(pub Target, pub Cmd);

impl EventEmitter<RunRequest> for MenuHub {}

struct MenuHubGlobal(Entity<MenuHub>);

impl Global for MenuHubGlobal {}

/// Makes the hub that the views ask. The shell calls it once.
pub fn install(cx: &mut App) -> Entity<MenuHub> {
    let hub = cx.new(|_| MenuHub);
    cx.set_global(MenuHubGlobal(hub.clone()));
    hub
}

/// Asks the shell for the menu of `target` at `position`. Without a shell nothing happens.
pub fn request(cx: &mut App, target: Target, position: Point<Pixels>) {
    if let Some(hub) = cx.try_global::<MenuHubGlobal>().map(|g| g.0.clone()) {
        hub.update(cx, |_, cx| cx.emit(MenuRequest { target, position }));
    }
}

/// Asks the shell to run `cmd` on `target`. Without a shell nothing happens.
pub fn run(cx: &mut App, target: Target, cmd: Cmd) {
    if let Some(hub) = cx.try_global::<MenuHubGlobal>().map(|g| g.0.clone()) {
        hub.update(cx, |_, cx| cx.emit(RunRequest(target, cmd)));
    }
}

/// The popup of `items`. A chosen entry calls `run`; `back` gets the focus when the popup closes.
pub fn popup(
    items: &[Item],
    run: impl Fn(Cmd, &mut Window, &mut App) + 'static,
    back: FocusHandle,
    window: &mut Window,
    cx: &mut App,
) -> Entity<PopupMenu> {
    let run = Rc::new(run);
    let items = items.to_vec();
    PopupMenu::build(window, cx, move |mut menu, _, _| {
        for item in items {
            menu = match item {
                Item::Separator => menu.separator(),
                Item::Entry(e) => {
                    let run = run.clone();
                    menu.item(
                        PopupMenuItem::new(e.label)
                            .disabled(!e.enabled)
                            .on_click(move |_, window, cx| run(e.cmd, window, cx)),
                    )
                }
            };
        }
        menu.action_context(back)
    })
}

#[cfg(test)]
mod tests {
    // No glob import: `super` brings `gpui::test` in as `test`, and `#[test]` then loops.
    use super::{Cmd, Facts, Item, Target, items, palette, question};
    use crate::actions::ENTRIES;
    use crate::model::ProductRef;
    use crate::shell::PaneRef;
    use agentsi_proto::ticket_api::TicketState;

    fn product() -> ProductRef {
        ProductRef { id: "a".into() }
    }

    fn file(path: &str, folder: bool) -> Target {
        Target::File(crate::files::FileRef {
            product: product(),
            path: path.into(),
            folder,
        })
    }

    fn targets() -> Vec<Target> {
        vec![
            Target::Product(product()),
            Target::Chat(product(), "c1".into()),
            Target::Pane(PaneRef { id: "t1-a".into() }),
            Target::Need("chat:c1".into()),
            Target::Story(product(), "S1".into()),
            Target::Ticket(product(), "C001".into(), TicketState::Open),
            file("docs", true),
            file("docs/a.md", false),
            file("", true),
        ]
    }

    fn entries(target: &Target, f: &Facts) -> Vec<(Cmd, &'static str, bool)> {
        items(target, f)
            .into_iter()
            .filter_map(|i| match i {
                Item::Entry(e) => Some((e.cmd, e.label, e.enabled)),
                Item::Separator => None,
            })
            .collect()
    }

    fn has(target: &Target, f: &Facts, cmd: Cmd) -> Option<bool> {
        let found = entries(target, f).into_iter().find(|e| e.0 == cmd);
        found.map(|e| e.2)
    }

    #[test]
    fn each_menu_entry_has_a_palette_entry() {
        for t in targets() {
            for f in [
                Facts::all(),
                Facts::default(),
                Facts {
                    archived: true,
                    reflecting: true,
                    ..Facts::default()
                },
            ] {
                for (cmd, ..) in entries(&t, &f) {
                    let Some(label) = palette(t.kind(), cmd) else {
                        continue;
                    };
                    assert!(
                        ENTRIES.iter().any(|e| e.label == label),
                        "{cmd:?} of {t:?}: no palette entry {label:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn no_menu_starts_or_ends_with_a_line_or_has_two_together() {
        for t in targets() {
            for f in [Facts::all(), Facts::default()] {
                let v = items(&t, &f);
                assert!(!matches!(v.first(), None | Some(Item::Separator)), "{t:?}");
                assert_ne!(v.last(), Some(&Item::Separator), "{t:?}");
                assert!(
                    !v.windows(2)
                        .any(|w| w == [Item::Separator, Item::Separator])
                );
            }
        }
    }

    #[test]
    fn a_chat_that_runs_cannot_go_to_the_archive_and_an_archived_one_comes_back() {
        let chat = &targets()[1];
        let at = |running, archived| Facts {
            running,
            archived,
            ..Facts::default()
        };
        assert_eq!(has(chat, &at(false, false), Cmd::ArchiveChat), Some(true));
        assert_eq!(has(chat, &at(true, false), Cmd::ArchiveChat), Some(false));
        assert_eq!(has(chat, &at(false, true), Cmd::ArchiveChat), None);
        assert_eq!(has(chat, &at(false, true), Cmd::RestoreChat), Some(true));
        assert_eq!(has(chat, &at(true, true), Cmd::DeleteChat), Some(true));
    }

    #[test]
    fn a_delete_a_stop_a_cost_and_an_archive_of_a_project_ask_and_the_rest_does_not() {
        let asks = |cmd, f: &Facts| question(cmd, "X", f).is_some();
        let none = Facts::default();
        for cmd in [
            Cmd::DeleteChat,
            Cmd::Archive,
            Cmd::Reflect,
            Cmd::Suggest,
            Cmd::CancelMeeting,
            Cmd::PromoteStory,
            Cmd::MoveToTrash,
        ] {
            assert!(asks(cmd, &none), "{cmd:?}");
        }
        for cmd in [Cmd::ArchiveChat, Cmd::Accept, Cmd::NewChat, Cmd::ClosePane] {
            assert!(!asks(cmd, &none), "{cmd:?}");
        }
        let running = Facts {
            running: true,
            ..none
        };
        assert!(asks(Cmd::ClosePane, &running));
        assert!(question(Cmd::DeleteChat, "X", &none).unwrap().danger);
    }

    #[test]
    fn the_folder_of_the_project_keeps_its_name_and_its_place() {
        let f = Facts::all();
        assert_eq!(has(&targets()[6], &f, Cmd::Rename), Some(true));
        for cmd in [Cmd::Rename, Cmd::MoveToTrash] {
            assert_eq!(has(&targets()[8], &f, cmd), None);
        }
    }

    #[test]
    fn the_state_of_a_ticket_and_of_a_story_decides_what_is_on() {
        let f = |state| Facts {
            ticket: Some(state),
            ..Facts::default()
        };
        let ticket = &targets()[5];
        assert_eq!(
            has(ticket, &f(TicketState::Open), Cmd::TicketDone),
            Some(true)
        );
        assert_eq!(
            has(ticket, &f(TicketState::Done), Cmd::TicketDone),
            Some(false)
        );
        assert_eq!(
            has(ticket, &f(TicketState::Done), Cmd::TicketReopen),
            Some(true)
        );
        let story = &targets()[4];
        assert_eq!(has(story, &Facts::default(), Cmd::Accept), Some(false));
        assert_eq!(has(story, &Facts::all(), Cmd::Accept), Some(true));
    }
}
