//! What the shell does for the entries of `agentsi-desktop-palette-more.md`: the second steps
//! of the palette, the conversations and the terminals, a found file, the last closed terminal, the
//! next project, a restart of the core and a read of the settings.

use agentsi_proto::core_api::{Empty, Shutdown};
use agentsi_proto::git_api::{GitBranches, GitBranchesResult, GitRepoParams};
use futures::StreamExt as _;
use gpui_kit::*;

use super::{Ask, Confirmed, Shell, shell_argv};
use crate::chats;
use crate::menus::Question;
use crate::model::{CoreState, ProductRef};
use crate::needs::Go;
use crate::palette::{Closed, Opened};
use crate::prompt::{Choice, Prompt};
use crate::screens::ScreenSpec;
use crate::screens::desk_model::Field as DeskField;
use crate::screens::git::Tab as GitTab;
use crate::screens::parts::Live;
use crate::shelf::{Shelf, ShelfEvent};

fn desk_field(what: &Ask) -> Option<DeskField> {
    match what {
        Ask::DeskModel => Some(DeskField::Model),
        Ask::DeskEffort => Some(DeskField::Effort),
        _ => None,
    }
}

/// A conversation or a terminal, for the palette.
pub struct Place {
    pub product: Option<ProductRef>,
    pub title: String,
    pub go: Go,
}

/// The choices of a switch: the local branches, the current one first and marked, then the
/// remote ones.
pub fn branch_choices(b: &GitBranchesResult) -> Vec<Choice> {
    b.local
        .iter()
        .map(|x| {
            let label = if x.current {
                format!("{} (current)", x.name)
            } else {
                x.name.clone()
            };
            Choice::new(label, x.name.clone())
        })
        .chain(
            b.remote
                .iter()
                .map(|x| Choice::new(x.name.clone(), x.name.clone())),
        )
        .collect()
}

/// The path to start this program again. After an install, Linux names the old file, which is
/// gone, as `<path> (deleted)`, and the new program is at `<path>`.
pub(super) fn installed(exe: std::path::PathBuf) -> std::path::PathBuf {
    match exe.to_str().and_then(|p| p.strip_suffix(" (deleted)")) {
        Some(path) if !exe.exists() => path.into(),
        _ => exe,
    }
}

impl Shell {
    /// The conversations and the terminals of each project: the newest conversations first.
    pub(crate) fn places(&self, cx: &App) -> Vec<Place> {
        let core = self.core.read(cx);
        let mut chats: Vec<_> = core
            .chats
            .all()
            .filter(|t| t.archived_at.is_none())
            .collect();
        chats.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        let chats = chats.into_iter().map(|t| Place {
            product: Some(ProductRef {
                id: t.product.clone(),
            }),
            title: chats::title(t),
            go: Go::Screen(ScreenSpec::chat(&t.product, &t.id)),
        });
        let terminals = core.terminals.values().map(|t| Place {
            product: t.product.clone().map(|id| ProductRef { id }),
            title: crate::pane::title(core, &t.id),
            go: Go::Terminal(t.id.clone()),
        });
        chats.chain(terminals).collect()
    }

    /// Opens a file of a product with the program of the system, as the file tree opens it, and
    /// keeps it in the recent targets. The path comes from the product itself, not from the tree.
    pub(crate) fn open_file(
        &mut self,
        product: ProductRef,
        path: String,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let abs = self
            .folder_of(&product, cx)
            .map(|dir| std::path::Path::new(&dir).join(&path));
        let Some(abs) = abs else {
            self.notice("This project has no folder on this computer.", cx);
            return;
        };
        self.opened(Opened::File(product, path), cx);
        cx.open_with_system(&abs);
    }

    /// The prompt of a second step that only the palette asks.
    pub(super) fn step_prompt(
        &mut self,
        what: &Ask,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<Prompt>> {
        match what {
            Ask::SwitchBranch(p) => {
                let core = self.core.clone();
                let name = self
                    .products(cx)
                    .into_iter()
                    .find(|(r, _)| r == p)
                    .map_or_else(|| p.id.clone(), |(_, n)| n);
                let prompt = cx.new(|cx| {
                    Prompt::pick(format!("Switch {name} to"), Vec::new(), 0, window, cx)
                        .with_hint("Reading the branches…")
                });
                let call = core.read(cx).link.call::<GitBranches>(&GitRepoParams {
                    product: p.id.clone(),
                    repo: None,
                });
                let weak = prompt.downgrade();
                cx.spawn(async move |_, cx| {
                    let result = call.await;
                    let _ = weak.update(cx, |prompt, cx| match result {
                        Ok(b) => prompt.set_choices(branch_choices(&b), 0, None, cx),
                        Err(e) => prompt.set_choices(
                            Vec::new(),
                            0,
                            Some(format!("The branches cannot be read: {e}").into()),
                            cx,
                        ),
                    });
                })
                .detach();
                Some(prompt)
            }
            Ask::DeskModel | Ask::DeskEffort => {
                let desk = Live::desk(cx)?;
                let field = desk_field(what)?;
                let (options, now) = desk.read(cx).conversation().read(cx).options(field);
                let at = options.iter().position(|o| o.value == now).unwrap_or(0);
                let choices = options
                    .into_iter()
                    .map(|o| Choice::new(o.label, o.value))
                    .collect();
                let title = match field {
                    DeskField::Model => "Model of the chat",
                    DeskField::Effort => "Effort of the chat",
                };
                Some(cx.new(|cx| {
                    Prompt::pick(title, choices, at, window, cx).with_hint(
                        "A reply that runs keeps its model. The next message uses the pick.",
                    )
                }))
            }
            _ => None,
        }
    }

    pub(super) fn step_answer(
        &mut self,
        what: &Ask,
        answer: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match what {
            Ask::SwitchBranch(p) => {
                // The active product may have changed while the question was open.
                self.select_product(p, window, cx);
                let name = answer.to_string();
                self.on_git(window, cx, move |s, _, cx| {
                    s.set_tab(GitTab::Branches, cx);
                    s.switch_to(name.clone(), cx);
                });
            }
            Ask::DeskModel | Ask::DeskEffort => {
                if let (Some(desk), Some(field)) = (Live::desk(cx), desk_field(what)) {
                    let conversation = desk.read(cx).conversation().clone();
                    let value = answer.to_string();
                    conversation.update(cx, |c, cx| c.pick(field, value, cx));
                }
            }
            _ => return false,
        }
        true
    }

    /// Asks for the model or the effort of the desk conversation on screen. With none open,
    /// a notice says so.
    pub(super) fn ask_desk_pick(&mut self, what: Ask, window: &mut Window, cx: &mut Context<Self>) {
        if Live::desk(cx).is_none() {
            self.notice("Open a chat first.", cx);
            return;
        }
        self.ask(what, window, cx);
    }

    /// Asks for a branch of the active product.
    pub(super) fn ask_branch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_product(Ask::SwitchBranch, window, cx);
    }

    /// Opens the terminal that closed last again: a new one with its program and its folder.
    pub(super) fn reopen_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(t) = Closed::pop(cx) else {
            self.notice("No terminal closed since the window opened.", cx);
            return;
        };
        let argv = if t.argv.is_empty() {
            shell_argv(cx)
        } else {
            t.argv
        };
        self.create_terminal(t.cwd, argv, t.product, None, window, cx);
    }

    /// Shows the next project of the sidebar, or the one before.
    pub(super) fn step_product(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let products = self.products(cx);
        let n = products.len();
        if n == 0 {
            return;
        }
        let active = self.core.read(cx).active.clone();
        let at = products
            .iter()
            .position(|(p, _)| Some(p) == active.as_ref());
        let next = match (at, forward) {
            (Some(i), true) => (i + 1) % n,
            (Some(i), false) => (i + n - 1) % n,
            (None, _) => 0,
        };
        self.select_product(&products[next].0, window, cx);
    }

    /// Asks before the core restarts, and says what ends with it.
    pub(super) fn ask_restart(&mut self, cx: &mut Context<Self>) {
        let core = self.core.read(cx);
        let running = core.terminals.values().filter(|t| t.running).count();
        let ends = match running {
            _ if core.terminals_unread => "Each open terminal ends with the program in it.".into(),
            0 => "No terminal is open.".to_string(),
            1 => "1 open terminal ends with the program in it.".to_string(),
            n => format!("{n} open terminals end with the programs in them."),
        };
        let question = Question {
            title: "Restart the core?".into(),
            text: format!(
                "{ends} Meetings, stories and chats that run stop too. The window then opens again."
            )
            .into(),
            yes: "Restart",
            danger: true,
        };
        self.ask_yes(question, Confirmed::RestartCore, cx);
    }

    /// Stops the core of this device and starts the app again, which starts a new core. The
    /// layout saves first, and the panes of the old terminals drop at the next start.
    pub(super) fn restart_core(&mut self, cx: &mut Context<Self>) {
        // A verdict that waits goes to this core, not to none after it.
        crate::delayed::flush(cx);
        // The core takes the last settings before it stops.
        self.before_quit(cx);
        let call = self.core.read(cx).link.call::<Shutdown>(&Empty {});
        cx.spawn(async move |_, cx| {
            let stopped = call.await;
            // The core removes its socket when it exits: a new app before that would attach
            // to the old core.
            if let Ok(socket) = agentsi_proto::socket::socket_path() {
                for _ in 0..100 {
                    if !socket.path.exists() {
                        break;
                    }
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(50))
                        .await;
                }
            }
            let started = std::env::current_exe().map(installed).and_then(|exe| {
                std::process::Command::new(exe)
                    .args(std::env::args_os().skip(1))
                    .spawn()
            });
            if let Err(e) = stopped
                .as_ref()
                .map_err(ToString::to_string)
                .and(started.as_ref().map(|_| ()).map_err(ToString::to_string))
            {
                eprintln!("agentsi-app: the restart of the core failed: {e}");
            }
            cx.update(|cx| cx.quit());
        })
        .detach();
    }

    /// Reads the settings again, for the owner who wants to be sure of what is in effect.
    pub(super) fn reload_settings(&mut self, cx: &mut Context<Self>) {
        let core = self.core.clone();
        read_settings(&core, cx);
        self.notice("Read the settings again.", cx);
    }
}

/// Makes `shelf` the settings of the window. With `save`, each change goes to the core. The shell
/// reads the settings when the link comes up.
pub fn keep_settings(shelf: &Shelf, core: &Entity<CoreState>, save: bool, cx: &mut App) {
    cx.set_global(shelf.clone());
    if !save {
        return;
    }
    let mut events = shelf.send_to(core.read(cx).link.clone());
    let core = core.clone();
    cx.spawn(async move |cx| {
        while let Some(event) = events.next().await {
            cx.update(|cx| match event {
                ShelfEvent::Fetch => read_settings(&core, cx),
                // The section of the setting shows the reason.
                ShelfEvent::Failed => cx.refresh_windows(),
            });
        }
    })
    .detach();
}

/// Reads the settings of the core and applies the sections that changed.
pub(super) fn read_settings(core: &Entity<CoreState>, cx: &mut App) {
    let Some(shelf) = cx.try_global::<Shelf>().cloned() else {
        return;
    };
    let link = core.read(cx).link.clone();
    cx.spawn(async move |cx| {
        let changed = shelf.fetch(&link).await;
        cx.update(|cx| apply_settings(&changed, cx));
    })
    .detach();
}

/// Applies the settings of `sections` to the window. The layout is not one of them: this window
/// has its own, and the next save writes it.
pub(super) fn apply_settings(sections: &[String], cx: &mut App) {
    for section in sections {
        match section.as_str() {
            "keys" => crate::keys::reload(cx),
            "appearance" => crate::appearance::reload(cx),
            "terminal" => crate::terminal_settings::reload(cx),
            "alerts" => crate::alerts_file::reload(cx),
            _ => {}
        }
    }
    if !sections.is_empty() {
        cx.refresh_windows();
    }
}
