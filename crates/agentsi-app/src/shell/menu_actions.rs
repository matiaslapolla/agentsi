//! What the shell does for a context menu: it opens the popup, and it runs the entry that the
//! owner picks.
//!
//! A menu entry and its palette entry run the same code. The menu knows its target. The palette
//! entry finds the target first (`palette_target`). A command that deletes, stops a program, spends
//! money or hides a project asks before it runs (`menus::question`).

use agentsi_proto::files_api::NewKind;
use agentsi_proto::marks_api::{ArchiveArchive, ArchiveKind, ArchiveParams};
use agentsi_proto::permission_api::{ThreadsChanges, WorkLeft};
use agentsi_proto::reflect_api::{ReflectRun, ReflectRunParams};
use agentsi_proto::rpc::ErrorKind;
use agentsi_proto::story_api::{StoryGet, StoryIdParams};
use agentsi_proto::terminal_api::{Kill, TerminalId};
use agentsi_proto::threads_api::{
    ThreadIdParams, ThreadResult, ThreadsArchive, ThreadsDelete, ThreadsDeleteParams,
    ThreadsRename, ThreadsRenameParams, ThreadsRestore,
};
use agentsi_proto::ticket_api::{PromoteTo, TicketAdd, TicketAddParams, TicketKind, TicketState};
use agentsi_ui::layer::{Layer, layer};
use agentsi_ui::tokens::{control, space};
use gpui_kit::component::Placement;
use gpui_kit::component::dock::PanelId;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::*;

use super::{Ask, Centre, Confirmed, PaneRef, Shell, shell_argv};
use crate::actions;
use crate::chats;
use crate::files::{FileRef, FileTree, NameFor};
use crate::format::expand_home;
use crate::grid;
use crate::link::CallError;
use crate::menus::{self, Cmd, Facts, Item, Kind, MenuRequest, Target};
use crate::model::{LinkState, ProductRef};
use crate::needs::Need;
use crate::prompt::Prompt;
use crate::screens::meeting;
use crate::screens::ticket::{self, Op};
use crate::screens::{ScreenKind, ScreenPanel, ScreenSpec};

/// A menu that is open.
pub(super) struct OpenMenu {
    popup: Entity<PopupMenu>,
    position: Point<Pixels>,
    _dismiss: Subscription,
}

impl Shell {
    /// The facts that decide which entries of the menu of `target` are on.
    pub(super) fn menu_facts(&self, target: &Target, cx: &App) -> Facts {
        let core = self.core.read(cx);
        match target {
            Target::Product(p) => Facts {
                folder: core.product(&p.id).is_some_and(|x| x.path.is_some()),
                meeting: core
                    .meetings
                    .as_ref()
                    .is_some_and(|f| f.read(cx).0.live(&p.id).is_some_and(|m| m.running())),
                reflecting: core.reflecting.contains(&p.id),
                ..Facts::default()
            },
            Target::Chat(_, id) => core.chats.get(id).map_or_else(Facts::default, |t| Facts {
                running: t.state.is_busy(),
                archived: t.archived_at.is_some(),
                ..Facts::default()
            }),
            Target::Pane(p) => core
                .terminals
                .get(&p.id)
                .map_or_else(Facts::default, |t| Facts {
                    running: t.running,
                    link: self.menu_link.is_some(),
                    folder: !t.cwd.is_empty(),
                    ..Facts::default()
                }),
            Target::Need(id) => Facts {
                dismiss: self.need(id, cx).is_some_and(|n| n.can_dismiss()),
                ..Facts::default()
            },
            Target::Story(p, id) => {
                let session = core
                    .sessions
                    .get(&p.id)
                    .and_then(|v| v.iter().find(|s| s.id == *id));
                Facts {
                    session: session.is_some(),
                    ready: session.is_some_and(|s| s.state == "ready"),
                    ..Facts::default()
                }
            }
            Target::Ticket(_, _, state) => Facts {
                ticket: Some(*state),
                ..Facts::default()
            },
            Target::File(_) => Facts::default(),
        }
    }

    fn need(&self, id: &str, cx: &App) -> Option<Need> {
        let needs = self.sidebar.read(cx).needs(cx);
        needs.into_iter().find(|n| n.id == id)
    }

    /// Opens the menu of `request.target` at `request.position`.
    pub(super) fn open_menu(
        &mut self,
        request: MenuRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.menu_link = match &request.target {
            Target::Pane(p) => self
                .terminal_panel(&p.id, cx)
                .and_then(|panel| panel.read(cx).link_at_pointer(cx)),
            _ => None,
        };
        let items = menus::items(&request.target, &self.menu_facts(&request.target, cx));
        let shell = cx.weak_entity();
        let target = request.target;
        // The focus goes back where it was, unless the entry moves it.
        let back = window.focused(cx).unwrap_or_else(|| self.focus.clone());
        let popup = menus::popup(
            &items,
            move |cmd, window, cx| {
                let _ = shell.update(cx, |this, cx| {
                    this.run_menu(target.clone(), cmd, window, cx)
                });
            },
            back,
            window,
            cx,
        );
        window.focus(&popup.focus_handle(cx), cx);
        let dismiss = cx.subscribe(&popup, |this, _, _: &DismissEvent, cx| {
            this.menu = None;
            cx.notify();
        });
        self.menu = Some(OpenMenu {
            popup,
            position: request.position,
            _dismiss: dismiss,
        });
        cx.notify();
    }

    /// The open menu, as a layer over the window (`Shell::layers`).
    pub(super) fn menu_layer(&self) -> Option<AnyElement> {
        let m = self.menu.as_ref()?;
        Some(layer(
            Layer::Menu,
            anchored()
                .position(m.position)
                .snap_to_window_with_margin(space(2))
                .anchor(Anchor::TopLeft)
                .child(m.popup.clone()),
        ))
    }

    /// The menu key, when the sidebar does not have the focus: the menu of the ticket or of the
    /// file with the cursor, else of the terminal or the conversation in view.
    pub(super) fn open_context_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let detail = self
            .detail_screen()
            .filter(|p| p.focus_handle(cx).contains_focused(window, cx));
        let kind = match (detail.map(|p| p.read(cx).kind), &self.centre) {
            (Some(ScreenKind::Ticket | ScreenKind::Tickets), _) => Kind::Ticket,
            (Some(ScreenKind::Files), _) => Kind::File,
            (Some(ScreenKind::Story), _) => Kind::Story,
            (_, Centre::Terminals(_)) => Kind::Pane,
            _ => Kind::Chat,
        };
        // Under the start of the header of the place.
        let size = window.viewport_size();
        let position = match detail {
            Some(p) if kind == Kind::File => p.read(cx).files().map(|f| f.read(cx).menu_point()),
            Some(_) => Some(Point::new(
                size.width - Pixels::from(self.detail.width),
                control::TOOLBAR_HEIGHT * 2.,
            )),
            None => None,
        }
        .unwrap_or(Point::new(size.width / 3., control::TOOLBAR_HEIGHT * 2.));
        match self.palette_target(kind, window, cx) {
            Some(target) => self.open_menu(MenuRequest { target, position }, window, cx),
            None => self.notice("Nothing here has a menu. Choose a row first.", cx),
        }
    }

    /// Runs `cmd` on `target`. A command that asks a question asks it first.
    pub fn run_menu(
        &mut self,
        target: Target,
        cmd: Cmd,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let facts = self.menu_facts(&target, cx);
        // The palette has each command, also one that the menu does not show now.
        let on = menus::items(&target, &facts)
            .into_iter()
            .any(|i| matches!(i, Item::Entry(e) if e.cmd == cmd && e.enabled));
        let name = self.target_name(&target, cx);
        if !on {
            self.notice("That is not possible now.", cx);
        } else if let Some(question) = menus::question(cmd, &name, &facts) {
            self.ask_yes(question, Confirmed::Menu(target, cmd), cx);
        } else {
            self.perform(target, cmd, window, cx);
        }
    }

    fn target_name(&self, target: &Target, cx: &App) -> String {
        let core = self.core.read(cx);
        match target {
            Target::Product(p) | Target::Story(p, _) => self.product_name(p, cx),
            Target::Chat(_, id) => core.chats.get(id).map(chats::title).unwrap_or_default(),
            Target::Pane(p) => crate::pane::title(core, &p.id),
            Target::Ticket(_, id, _) | Target::Need(id) => id.clone(),
            Target::File(f) => f.path.clone(),
        }
    }

    /// The entry of the palette: the target is the active project, the conversation of the centre,
    /// the terminal, or the ticket, the file or the story in view.
    pub(super) fn run_active(
        &mut self,
        kind: Kind,
        cmd: Cmd,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(cmd, Cmd::OpenLink | Cmd::CopyLink) {
            self.menu_link = self
                .focused_terminal(window, cx)
                .and_then(|p| p.read(cx).link_at_pointer(cx));
        }
        match self.palette_target(kind, window, cx) {
            Some(target) => self.run_menu(target, cmd, window, cx),
            None => self.notice(
                match kind {
                    Kind::Chat => "No chat is open. Open one in the sidebar first.",
                    Kind::Pane => "No terminal is in view. Open one first.",
                    Kind::Story => "No story is open. Open one first.",
                    Kind::Ticket => "No ticket is in view. Open the tickets first.",
                    Kind::File | Kind::Folder => "The files are not open. Open them first.",
                    _ => super::NO_PROJECT,
                },
                cx,
            ),
        }
    }

    fn palette_target(&self, kind: Kind, window: &Window, cx: &App) -> Option<Target> {
        match kind {
            Kind::Product => self.core.read(cx).active.clone().map(Target::Product),
            Kind::Chat => {
                let Centre::Screen(p) = &self.centre else {
                    return None;
                };
                let p = p.read(cx);
                let id = p.arg.clone().filter(|_| p.kind == ScreenKind::Desk)?;
                let product = ProductRef {
                    id: p.product.clone(),
                };
                Some(Target::Chat(product, id))
            }
            Kind::Pane => self.focused_terminal(window, cx).map(|p| {
                Target::Pane(PaneRef {
                    id: p.read(cx).id.clone(),
                })
            }),
            Kind::Need => None,
            Kind::File | Kind::Folder => {
                let files = self.detail_screen()?.read(cx).files()?;
                files.read(cx).selected(cx).map(Target::File)
            }
            Kind::Ticket => {
                let s = self.detail_screen()?.read(cx);
                let (id, state) = s.ticket_in_view(cx)?;
                let product = ProductRef {
                    id: s.product.clone(),
                };
                Some(Target::Ticket(product, id, state))
            }
            Kind::Story => {
                // The story in view, else the first session of the active project.
                let shown = self.detail_screen().and_then(|s| {
                    let s = s.read(cx);
                    let id = s.arg.clone().filter(|_| s.kind == ScreenKind::Story)?;
                    let product = ProductRef {
                        id: s.product.clone(),
                    };
                    Some(Target::Story(product, id))
                });
                shown.or_else(|| {
                    let core = self.core.read(cx);
                    let p = core.active.clone()?;
                    let id = core.sessions.get(&p.id)?.first()?.id.clone();
                    Some(Target::Story(p, id))
                })
            }
        }
    }

    pub(super) fn perform(
        &mut self,
        target: Target,
        cmd: Cmd,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match target {
            Target::Product(p) => self.product_cmd(p, cmd, window, cx),
            Target::Chat(p, id) => self.chat_cmd(p, id, cmd, window, cx),
            Target::Pane(p) => self.pane_cmd(p, cmd, window, cx),
            Target::Need(id) => {
                let Some(need) = self.need(&id, cx) else {
                    return;
                };
                match cmd {
                    Cmd::Dismiss => self.sidebar.update(cx, |s, cx| s.dismiss(&need, cx)),
                    _ => self.go(need.go, window, cx),
                }
            }
            Target::Story(p, id) => self.story_cmd(p, id, cmd, window, cx),
            Target::Ticket(p, id, _) => self.ticket_cmd(p, id, cmd, window, cx),
            Target::File(f) => self.file_cmd(f, cmd, window, cx),
        }
    }

    /// The tree that shows `f`, in the detail.
    fn files(
        &mut self,
        f: &FileRef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<FileTree>> {
        let spec = ScreenSpec::files(&f.product.id);
        if !self.detail_screen().is_some_and(|p| p.read(cx).is(&spec)) {
            self.show_screen(spec, window, cx);
        }
        self.detail_screen()?.read(cx).files()
    }

    /// A command on a file or a folder of the file tree.
    fn file_cmd(&mut self, f: FileRef, cmd: Cmd, window: &mut Window, cx: &mut Context<Self>) {
        let Some(files) = self.files(&f, window, cx) else {
            return;
        };
        let Some(abs) = files.read(cx).abs(&f.path) else {
            self.notice("This project has no folder on this computer.", cx);
            return;
        };
        let folder_abs = files.read(cx).abs(&f.folder_path()).unwrap_or(abs.clone());
        let text = |p: &std::path::Path| p.to_string_lossy().into_owned();
        match cmd {
            Cmd::NewFile | Cmd::NewFolder => {
                let kind = if cmd == Cmd::NewFile {
                    NewKind::File
                } else {
                    NewKind::Folder
                };
                files.update(cx, |t, cx| {
                    t.start_naming(f.folder_path(), NameFor::New(kind), window, cx)
                });
            }
            Cmd::Rename | Cmd::MoveToTrash if f.path.is_empty() => self.notice(
                "The folder of the project keeps its name and its place.",
                cx,
            ),
            Cmd::Rename => {
                files.update(cx, |t, cx| {
                    t.start_naming(
                        crate::files::parent(&f.path).to_string(),
                        NameFor::Rename(f.path.clone()),
                        window,
                        cx,
                    )
                });
            }
            Cmd::MoveToTrash => files.update(cx, |t, cx| t.trash(f.path.clone(), cx)),
            Cmd::TerminalHere => {
                let argv = shell_argv(cx);
                self.create_terminal(
                    text(&folder_abs),
                    argv,
                    Some(f.product.id.clone()),
                    None,
                    window,
                    cx,
                );
            }
            Cmd::CopyFilePath => cx.write_to_clipboard(ClipboardItem::new_string(text(&abs))),
            Cmd::Reveal => cx.reveal_path(&abs),
            Cmd::Open if f.folder => {}
            Cmd::Open => cx.open_with_system(&abs),
            Cmd::OpenInEditor => {
                let editor = std::env::var("EDITOR").ok();
                match crate::pane::editor_argv(&text(&abs), 1, editor.as_deref()) {
                    Some(argv) => {
                        let dir = abs.parent().map(text).unwrap_or_else(|| text(&folder_abs));
                        self.create_terminal(
                            dir,
                            argv,
                            Some(f.product.id.clone()),
                            None,
                            window,
                            cx,
                        );
                    }
                    None => self.notice("$EDITOR is not set, so no editor opens.", cx),
                }
            }
            _ => {}
        }
    }

    /// The folder of a product, as an absolute path.
    pub(super) fn folder_of(&self, p: &ProductRef, cx: &App) -> Option<String> {
        let core = self.core.read(cx);
        core.product(&p.id)?.path.as_deref().map(expand_home)
    }

    fn product_cmd(
        &mut self,
        p: ProductRef,
        cmd: Cmd,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let spec = match cmd {
            Cmd::OpenFiles => ScreenSpec::files(&p.id),
            Cmd::OpenGit => ScreenSpec::git(&p.id),
            Cmd::OpenTickets => ScreenSpec::tickets(&p.id),
            Cmd::OpenStories => ScreenSpec::stories(&p.id),
            Cmd::OpenMeetings => ScreenSpec::minutes(&p.id),
            Cmd::OpenRunning => ScreenSpec::agents(&p.id),
            Cmd::OpenAgents => ScreenSpec::agent_list(&p.id),
            Cmd::OpenProject => ScreenSpec::project(&p.id),
            Cmd::OpenActivity => ScreenSpec::activity(&p.id),
            Cmd::OpenSessions => ScreenSpec::sessions(&p.id),
            Cmd::OpenDecisions => ScreenSpec::decisions(&p.id),
            _ => return self.product_action(p, cmd, window, cx),
        };
        self.show_screen(spec, window, cx);
    }

    fn product_action(
        &mut self,
        p: ProductRef,
        cmd: Cmd,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match cmd {
            Cmd::NewChat => self.new_chat(&p, window, cx),
            Cmd::NewTerminal => {
                let argv = shell_argv(cx);
                self.open_terminal_in(Some(p), argv, window, cx)
            }
            Cmd::StartMeeting => {
                self.show_screen(ScreenSpec::meeting(&p.id), window, cx);
                self.start_meeting(&p, cx);
            }
            Cmd::CancelMeeting => {
                let core = self.core.clone();
                meeting::cancel(&p.id, &core, cx);
            }
            Cmd::NewStory | Cmd::Suggest => {
                let spec = ScreenSpec::stories(&p.id);
                self.show_screen(spec.clone(), window, cx);
                if let Some(panel) = self.story_panel(&spec, cx) {
                    panel.update(cx, |panel, cx| match cmd {
                        Cmd::NewStory => panel.stories_new(cx),
                        _ => panel.stories_suggest(cx),
                    });
                }
            }
            Cmd::NewTicket => self.ask(Ask::NewTicket(p), window, cx),
            Cmd::Reflect => self.reflect(p, cx),
            Cmd::CancelReflect => self.cancel_reflect(p, cx),
            Cmd::ToggleArchive => {
                if self.core.read(cx).chats.of(&p.id, true).is_empty() {
                    self.notice("No chat is in the archive.", cx);
                } else {
                    self.sidebar.update(cx, |s, cx| s.toggle_archive(&p.id, cx));
                }
            }
            Cmd::MoveUp | Cmd::MoveDown => {
                let up = cmd == Cmd::MoveUp;
                self.sidebar.update(cx, |s, cx| s.shift(&p.id, up, cx));
            }
            Cmd::CopyPath => {
                if let Some(path) = self.folder_of(&p, cx) {
                    cx.write_to_clipboard(ClipboardItem::new_string(path))
                }
            }
            Cmd::OpenFolder => {
                if let Some(path) = self.folder_of(&p, cx) {
                    cx.open_url(&crate::format::file_url(std::path::Path::new(&path)))
                }
            }
            Cmd::DeleteData => {
                self.show_screen(ScreenSpec::settings(), window, cx);
                for panel in self.open_screens() {
                    if panel.read(cx).is(&ScreenSpec::settings()) {
                        let id = Some(p.id.clone());
                        panel.update(cx, |panel, cx| panel.reveal_data(id, cx));
                    }
                }
            }
            Cmd::Archive => self.archive(p, cx),
            _ => {}
        }
    }

    fn chat_cmd(
        &mut self,
        p: ProductRef,
        id: String,
        cmd: Cmd,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let link = self.core.read(cx).link.clone();
        let params = ThreadIdParams { thread: id.clone() };
        match cmd {
            Cmd::Open => self.show_screen(ScreenSpec::chat(&p.id, &id), window, cx),
            Cmd::RenameChat => self.ask(Ask::ChatTitle(id), window, cx),
            Cmd::ArchiveChat => {
                let call = link.call::<ThreadsArchive>(&params);
                let me = cx.weak_entity();
                let call = {
                    let mut cx = cx.to_async();
                    async move {
                        let r = call.await?;
                        // The core keeps a work copy with changes, and says so.
                        if let WorkLeft::Kept { message, .. } = &r.work {
                            let _ = me.update(&mut cx, |this, cx| this.notice(message, cx));
                        }
                        Ok(ThreadResult { thread: r.thread })
                    }
                };
                self.chat_changes("The chat was not archived", call, Some((p, id)), window, cx)
            }
            Cmd::RestoreChat => {
                let call = link.call::<ThreadsRestore>(&params);
                self.chat_changes("The chat was not restored", call, None, window, cx)
            }
            Cmd::DeleteChat => self.delete_chat(p, id, None, window, cx),
            _ => {}
        }
    }

    /// Deletes a conversation. `discard` names the changes of its work copy that the owner agreed
    /// to lose. Without it, a conversation with changes stays, and a second question names them.
    pub(super) fn delete_chat(
        &mut self,
        p: ProductRef,
        id: String,
        discard: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        const FAILED: &str = "The chat was not deleted";
        let link = self.core.read(cx).link.clone();
        let agreed = discard.is_some();
        let call = link.call::<ThreadsDelete>(&ThreadsDeleteParams {
            thread: id.clone(),
            discard,
        });
        cx.spawn_in(window, async move |this, cx| {
            let error = match call.await {
                Ok(done) => {
                    let _ = this.update_in(cx, |this, window, cx| {
                        if let WorkLeft::Kept { message, .. } = &done.work {
                            this.notice(message, cx);
                        }
                        this.core.update(cx, |s, cx| {
                            s.chats.remove(&id);
                            cx.notify();
                        });
                        this.leave_chat(&p, &id, window, cx);
                    });
                    return;
                }
                Err(e) => e,
            };
            let conflict = matches!(&error, CallError::Rpc(e) if e.kind() == ErrorKind::Conflict);
            let changes = if conflict && !agreed {
                let params = ThreadIdParams { thread: id.clone() };
                link.call::<ThreadsChanges>(&params).await.ok()
            } else {
                None
            };
            let _ = this.update(cx, |this, cx| match changes {
                Some(c) if !c.version.is_empty() => {
                    let files = match c.files.len() {
                        1 => "1 file".to_string(),
                        n => format!("{n} files"),
                    };
                    let question = crate::menus::Question {
                        title: format!("Delete the chat and its changes in {files}?"),
                        text: "The changes are only in the work copy of this chat. Nothing brings them back. To keep them, open the chat and apply them first.".into(),
                        yes: "Delete all",
                        danger: true,
                    };
                    this.ask_yes(question, Confirmed::DeleteChanges(p, id, c.version), cx)
                }
                _ => this.failed(FAILED, &error.to_string(), cx),
            });
        })
        .detach();
    }

    /// Takes the row that the core gives back after a change of a conversation. A conversation of
    /// `leaves` is no longer in the list, so the centre shows another one.
    fn chat_changes(
        &mut self,
        failure: &'static str,
        call: impl Future<Output = Result<ThreadResult, CallError>> + 'static,
        leaves: Option<(ProductRef, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            let result = call.await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(r) => {
                    this.core.update(cx, |s, cx| {
                        s.chats.put(r.thread);
                        cx.notify();
                    });
                    if let Some((p, id)) = leaves {
                        this.leave_chat(&p, &id, window, cx);
                    }
                }
                Err(e) => this.failed(failure, &e.to_string(), cx),
            });
        })
        .detach();
    }

    /// The conversation `id` left the list. When the centre shows it, the newest other one of its
    /// project takes its place.
    fn leave_chat(
        &mut self,
        p: &ProductRef,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let spec = ScreenSpec::chat(&p.id, id);
        self.last
            .retain(|_, l| *l != super::centre::Last::Chat(id.to_string()));
        let shown = matches!(&self.centre, Centre::Screen(s) if s.read(cx).is(&spec));
        if shown {
            self.open_desk(p, window, cx);
        }
        self.screens.retain(|s| !s.read(cx).is(&spec));
    }

    /// `reflect.run` for the product.
    fn reflect(&mut self, p: ProductRef, cx: &mut Context<Self>) {
        let name = self.product_name(&p, cx);
        let core = self.core.clone();
        core.update(cx, |s, cx| {
            if s.set_reflecting(&p.id, true) {
                cx.notify();
            }
        });
        let call = core.read(cx).link.call::<ReflectRun>(&ReflectRunParams {
            product: p.id.clone(),
            memory_only: false,
        });
        cx.spawn(async move |this, cx| {
            let result = call.await;
            core.update(cx, |s, cx| {
                if s.set_reflecting(&p.id, false) {
                    cx.notify();
                }
            });
            let text = match result {
                Ok(r) if r.entry.is_some() => format!("Reflected on {name}."),
                Ok(_) => format!("Nothing to reflect on in {name}."),
                Err(e) => format!("No reflection of {name}: {e}"),
            };
            let _ = this.update(cx, |this, cx| this.notice(&text, cx));
        })
        .detach();
    }

    /// `archive.restore` for an archived product. The core tells the app when the list changes.
    pub(crate) fn restore_product(&mut self, p: ProductRef, cx: &mut Context<Self>) {
        let name = self.product_name(&p, cx);
        let core = self.core.clone();
        let call = core
            .read(cx)
            .link
            .call::<agentsi_proto::marks_api::ArchiveRestore>(&ArchiveParams {
                product: p.id.clone(),
                kind: ArchiveKind::Product,
                id: None,
            });
        cx.spawn(async move |this, cx| {
            let text = match call.await {
                Ok(_) => format!("{name} is restored."),
                Err(e) => format!("{name} was not restored: {e}"),
            };
            let _ = this.update(cx, |this, cx| this.notice(&text, cx));
        })
        .detach();
    }

    /// `reflect.cancel` for the product.
    fn cancel_reflect(&mut self, p: ProductRef, cx: &mut Context<Self>) {
        let name = self.product_name(&p, cx);
        let core = self.core.clone();
        let call = core
            .read(cx)
            .link
            .call::<agentsi_proto::reflect_api::ReflectCancel>(
                &agentsi_proto::reflect_api::ReflectCancelParams {
                    product: p.id.clone(),
                },
            );
        cx.spawn(async move |this, cx| {
            let text = match call.await {
                Ok(r) if r.canceled => format!("The reflection of {name} stops."),
                Ok(_) => format!("No reflection of {name} runs."),
                Err(e) => format!("Could not cancel: {e}"),
            };
            let _ = this.update(cx, |this, cx| this.notice(&text, cx));
        })
        .detach();
    }

    /// `archive.archive` for the whole product. The core tells the app when the list changes.
    fn archive(&mut self, p: ProductRef, cx: &mut Context<Self>) {
        let name = self.product_name(&p, cx);
        let core = self.core.clone();
        let call = core.read(cx).link.call::<ArchiveArchive>(&ArchiveParams {
            product: p.id.clone(),
            kind: ArchiveKind::Product,
            id: None,
        });
        cx.spawn(async move |this, cx| {
            if let Err(e) = call.await {
                let _ = this.update(cx, |this, cx| {
                    this.failed(&format!("{name} was not archived"), &e.to_string(), cx)
                });
            }
        })
        .detach();
    }

    fn pane_cmd(&mut self, pane: PaneRef, cmd: Cmd, window: &mut Window, cx: &mut Context<Self>) {
        match cmd {
            Cmd::OpenLink | Cmd::CopyLink => {
                let Some(link) = self.menu_link.take() else {
                    self.notice("The mouse is on no link of this terminal.", cx);
                    return;
                };
                match link {
                    _ if cmd == Cmd::CopyLink => {
                        cx.write_to_clipboard(ClipboardItem::new_string(link.target()))
                    }
                    agentsi_term_view::Link::Url(url) => cx.open_url(&url),
                    agentsi_term_view::Link::Path { path, line, .. } => self.edit_file(
                        crate::nav::EditRequest {
                            pane: pane.id,
                            path,
                            line,
                        },
                        std::env::var("EDITOR").ok(),
                        window,
                        cx,
                    ),
                }
            }
            Cmd::TalkToPane => {
                self.focus_terminal(&pane.id, window, cx);
                if let Some(panel) = self.terminal_panel(&pane.id, cx) {
                    panel.update(cx, |p, cx| p.talk(cx));
                }
            }
            Cmd::SplitRight => self.split(pane, Placement::Right, window, cx),
            Cmd::SplitDown => self.split(pane, Placement::Bottom, window, cx),
            Cmd::CopyFolder => {
                let core = self.core.read(cx);
                if let Some(cwd) = core.terminals.get(&pane.id).map(|t| t.cwd.clone()) {
                    cx.write_to_clipboard(ClipboardItem::new_string(cwd))
                }
            }
            Cmd::ClosePane => self.close_pane(pane, window, cx),
            _ => {}
        }
    }

    /// A new terminal beside `pane`. When its zone keeps another terminal, that one goes beside it
    /// and no new one starts.
    fn split(
        &mut self,
        pane: PaneRef,
        placement: Placement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_terminal(&pane.id, window, cx);
        let Some(panel) = self.terminal_panel(&pane.id, cx) else {
            return;
        };
        let Some(t) = self.core.read(cx).terminals.get(&pane.id).cloned() else {
            return;
        };
        let this = PanelId::from(panel.entity_id());
        let kept = self.dock().and_then(|dock| {
            let zones = grid::zones(dock.read(cx));
            let zone = zones.into_iter().find(|z| z.panels.contains(&this))?;
            zone.panels.into_iter().rev().find(|p| *p != this)
        });
        if let Some(other) = kept {
            self.place_beside(other, this, placement, window, cx);
            self.grids_changed(cx);
            return;
        }
        let beside = Some((this, placement));
        let argv = shell_argv(cx);
        self.create_terminal(t.cwd, argv, t.product, beside, window, cx);
    }

    /// Closes the terminal of `pane`, and its program ends.
    fn close_pane(&mut self, pane: PaneRef, window: &mut Window, cx: &mut Context<Self>) {
        // The kill would not reach the core, and the window would never show the program again.
        if matches!(self.core.read(cx).link_state, LinkState::Off(_)) {
            self.notice("No connection, so the terminal stays open.", cx);
            return;
        }
        let place = self
            .terminal_panel(&pane.id, cx)
            .and_then(|p| Some((self.grid_of(p.entity_id(), cx)?, p)));
        if let Some((grid, panel)) = place {
            // The panel ends its terminal when it leaves the dock.
            let dock = self.grid(&grid, window, cx);
            dock.update(cx, |d, cx| d.remove_panel(panel, window, cx));
            self.after_terminals_left(window, cx);
            self.grids_changed(cx);
            return;
        }
        let link = self.core.read(cx).link.clone();
        self.core.update(cx, |s, cx| {
            s.close(&pane.id);
            cx.notify();
        });
        drop(link.call::<Kill>(&TerminalId { id: pane.id }));
    }

    fn story_panel(&self, spec: &ScreenSpec, cx: &App) -> Option<Entity<ScreenPanel>> {
        self.open_screens()
            .into_iter()
            .find(|p| p.read(cx).is(spec))
    }

    fn story_cmd(
        &mut self,
        p: ProductRef,
        id: String,
        cmd: Cmd,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let spec = ScreenSpec::story(&p.id, &id);
        match cmd {
            Cmd::Open => self.show_screen(spec, window, cx),
            // The story screen shows the diff. Review reads it again.
            Cmd::Review | Cmd::Accept | Cmd::Reject => {
                self.show_screen(spec.clone(), window, cx);
                if let Some(panel) = self.story_panel(&spec, cx) {
                    panel.update(cx, |panel, cx| match cmd {
                        Cmd::Review => panel.reload(cx),
                        Cmd::Accept => panel.story_act("accept", cx),
                        _ => panel.story_act("reject", cx),
                    });
                }
            }
            Cmd::StoryTerminal => self.story_terminal(p, id, window, cx),
            Cmd::ArchiveStory | Cmd::RestoreStory | Cmd::RecordMerge => {
                self.show_screen(spec.clone(), window, cx);
                if let Some(panel) = self.story_panel(&spec, cx) {
                    panel.update(cx, |panel, cx| {
                        panel.story_act(
                            match cmd {
                                Cmd::ArchiveStory => "archive",
                                Cmd::RestoreStory => "restore",
                                _ => "merge",
                            },
                            cx,
                        )
                    });
                }
            }
            _ => {}
        }
    }

    fn ticket_cmd(
        &mut self,
        p: ProductRef,
        id: String,
        cmd: Cmd,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let op = match cmd {
            Cmd::Open => {
                self.show_screen(ScreenSpec::ticket(&p.id, &id), window, cx);
                return;
            }
            Cmd::CopyId => {
                cx.write_to_clipboard(ClipboardItem::new_string(id));
                return;
            }
            Cmd::TicketWait => {
                self.ask(Ask::TicketWait(p, id), window, cx);
                return;
            }
            Cmd::TicketDone => Op::Move(TicketState::Done, None),
            Cmd::TicketDrop => Op::Move(TicketState::Dropped, None),
            Cmd::TicketReopen => Op::Move(TicketState::Open, None),
            Cmd::PromoteStory => Op::Promote(PromoteTo::Story),
            Cmd::PromoteDecision => Op::Promote(PromoteTo::Decision),
            _ => return,
        };
        self.ticket_op(p, id, op, cx);
    }

    /// Sends a move or a promote of the ticket. The core tells the screens when it is done.
    fn ticket_op(&mut self, p: ProductRef, id: String, op: Op, cx: &mut Context<Self>) {
        let core = self.core.clone();
        let done = ticket::run(&core, cx, &p.id, &id, op);
        cx.spawn(async move |this, cx| {
            let text = match done.await {
                Ok(line) => line,
                Err(e) => format!("Ticket {id} was not changed: {e}"),
            };
            let _ = this.update(cx, |this, cx| this.notice(&text, cx));
        })
        .detach();
    }

    /// `ticket.add` with the title of the owner. The menu adds a note.
    fn new_ticket(&mut self, p: ProductRef, title: String, cx: &mut Context<Self>) {
        let name = self.product_name(&p, cx);
        let core = self.core.clone();
        let call = core.read(cx).link.call::<TicketAdd>(&TicketAddParams {
            product: p.id.clone(),
            kind: TicketKind::Note,
            title,
            body: None,
            assignee: None,
            links: None,
            scope: None,
            objective: None,
            author: ticket::owner(),
        });
        cx.spawn(async move |this, cx| {
            let text = match call.await {
                Ok(r) => format!("Added {} to {name}.", r.ticket.id),
                Err(e) => format!("No ticket for {name}: {e}"),
            };
            let _ = this.update(cx, |this, cx| this.notice(&text, cx));
        })
        .detach();
    }

    /// A terminal in the worktree of the story session.
    fn story_terminal(
        &mut self,
        p: ProductRef,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let core = self.core.clone();
        let call = core.read(cx).link.call::<StoryGet>(&StoryIdParams {
            product: p.id.clone(),
            id: id.clone(),
        });
        cx.spawn_in(window, async move |this, cx| {
            let worktree = match call.await {
                Ok(r) => r.story.session.map(|s| s.worktree),
                Err(e) => {
                    let _ = this.update(cx, |this, cx| {
                        this.notice(&format!("No worktree for {id}: {e}"), cx)
                    });
                    return;
                }
            };
            let _ = this.update_in(cx, |this, window, cx| match worktree {
                Some(dir) => {
                    let argv = shell_argv(cx);
                    this.create_terminal(dir, argv, Some(p.id), None, window, cx)
                }
                None => this.notice(&format!("{id} has no session yet."), cx),
            });
        })
        .detach();
    }

    fn product_name(&self, p: &ProductRef, cx: &App) -> String {
        self.core
            .read(cx)
            .product(&p.id)
            .map(|x| x.name.clone())
            .unwrap_or_else(|| p.id.clone())
    }

    /// The prompt for an `Ask` of the menus, or `None` for another kind of question.
    pub(super) fn menu_prompt(
        &mut self,
        what: &Ask,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<Prompt>> {
        let (title, hint, now) = match what {
            Ask::ChatTitle(id) => {
                let now = self
                    .core
                    .read(cx)
                    .chats
                    .get(id)
                    .and_then(|t| t.title.clone());
                (
                    "Name of the chat".to_string(),
                    "One line of 120 characters or less.",
                    now.unwrap_or_default(),
                )
            }
            Ask::NewTicket(p) => (
                format!("New ticket for {}", self.product_name(p, cx)),
                "Write the title, 120 characters or less. It becomes a note.",
                String::new(),
            ),
            Ask::TicketWait(_, id) => (
                format!("{id} waits on"),
                "Write who or what the ticket waits on.",
                String::new(),
            ),
            _ => return None,
        };
        Some(cx.new(|cx| Prompt::text(title, hint, &now, Vec::new(), window, cx)))
    }

    /// Runs the answer of a question of the menus. Returns false for another kind of question.
    pub(super) fn menu_answer(&mut self, what: &Ask, answer: &str, cx: &mut Context<Self>) -> bool {
        let text = answer.trim().to_string();
        match what {
            Ask::ChatTitle(_) | Ask::NewTicket(_) | Ask::TicketWait(..) if text.is_empty() => {}
            Ask::ChatTitle(id) => self.rename_chat(id.clone(), text, cx),
            Ask::NewTicket(p) => self.new_ticket(p.clone(), text, cx),
            Ask::TicketWait(p, id) => {
                let op = Op::Move(TicketState::Waiting, Some(text));
                self.ticket_op(p.clone(), id.clone(), op, cx);
            }
            _ => return false,
        }
        true
    }

    fn rename_chat(&mut self, thread: String, title: String, cx: &mut Context<Self>) {
        let core = self.core.clone();
        let params = ThreadsRenameParams { thread, title };
        let call = core.read(cx).link.call::<ThreadsRename>(&params);
        cx.spawn(async move |this, cx| {
            let result = call.await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(r) => core.update(cx, |s, cx| {
                    s.chats.put(r.thread);
                    cx.notify();
                }),
                Err(e) => this.failed("The chat has its old name", &e.to_string(), cx),
            });
        })
        .detach();
    }
}

/// Adds the palette actions that run a menu command to the root element of the shell.
pub(super) fn handlers(root: Stateful<Div>, cx: &mut Context<Shell>) -> Stateful<Div> {
    macro_rules! palette {
        ($root:ident, $( $action:ident => ($kind:ident, $cmd:ident) ),* $(,)?) => {{
            let r = $root;
            $(
                let r = r.on_action(cx.listener(|this, _: &actions::$action, window, cx| {
                    this.run_active(Kind::$kind, Cmd::$cmd, window, cx)
                }));
            )*
            r
        }};
    }
    palette!(
        root,
        NewChat => (Product, NewChat),
        RenameChat => (Chat, RenameChat),
        ArchiveChat => (Chat, ArchiveChat),
        RestoreChat => (Chat, RestoreChat),
        DeleteChat => (Chat, DeleteChat),
        ToggleArchive => (Product, ToggleArchive),
        MoveProductUp => (Product, MoveUp),
        MoveProductDown => (Product, MoveDown),
        OpenFiles => (Product, OpenFiles),
        StartMeeting => (Product, StartMeeting),
        CancelMeeting => (Product, CancelMeeting),
        NewStory => (Product, NewStory),
        SuggestStories => (Product, Suggest),
        ArchiveStorySession => (Story, ArchiveStory),
        RestoreStorySession => (Story, RestoreStory),
        RecordStoryMerge => (Story, RecordMerge),
        NewTicket => (Product, NewTicket),
        OpenTicket => (Ticket, Open),
        TicketDone => (Ticket, TicketDone),
        TicketWait => (Ticket, TicketWait),
        TicketDrop => (Ticket, TicketDrop),
        TicketReopen => (Ticket, TicketReopen),
        PromoteTicketStory => (Ticket, PromoteStory),
        PromoteTicketDecision => (Ticket, PromoteDecision),
        CopyTicketId => (Ticket, CopyId),
        ReflectProduct => (Product, Reflect),
        CancelReflection => (Product, CancelReflect),
        CopyProductPath => (Product, CopyPath),
        OpenProductFolder => (Product, OpenFolder),
        DeleteProductData => (Product, DeleteData),
        ArchiveProduct => (Product, Archive),
        SplitPaneRight => (Pane, SplitRight),
        SplitPaneDown => (Pane, SplitDown),
        CopyPaneFolder => (Pane, CopyFolder),
        OpenPaneLink => (Pane, OpenLink),
        CopyPaneLink => (Pane, CopyLink),
        ClosePane => (Pane, ClosePane),
        OpenStorySession => (Story, Open),
        ReviewStory => (Story, Review),
        AcceptStory => (Story, Accept),
        RejectStory => (Story, Reject),
        OpenStoryTerminal => (Story, StoryTerminal),
        NewFile => (Folder, NewFile),
        NewFolder => (Folder, NewFolder),
        OpenSelectedFile => (File, Open),
        OpenSelectedFileInEditor => (File, OpenInEditor),
        RenameSelectedFile => (File, Rename),
        TrashSelectedFile => (File, MoveToTrash),
        TerminalInSelectedFolder => (Folder, TerminalHere),
        CopySelectedFilePath => (File, CopyFilePath),
        RevealSelectedFile => (File, Reveal),
    )
}
