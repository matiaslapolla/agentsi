//! One project: its name, its folders, its brief and what a story session of it needs. Nothing
//! here is necessary for a chat. A folder that is not at its place shows where its repo can be
//! now, and only the owner gives it the new place.

mod forms;

use std::collections::BTreeMap;

use agentsi_proto::method::Method;
use agentsi_proto::registry_api::{
    CandidatesResult, FolderParams, FolderState, ProductChange, RegistryCandidates, RegistryFolder,
    RegistryGet, RegistryProduct, RegistryRelink, RegistryResult, RegistryUpdate,
    RegistryUpdateParams, RelinkParams,
};
use agentsi_proto::roles_api::{BriefView, RolesBrief, RolesBriefParams};
use agentsi_proto::rpc::ErrorKind;
use agentsi_proto::story_api::{StoryConfig, StoryConfigGet, StoryConfigParams};
use agentsi_ui::kit::{
    Button, Field, Gap, Header, Icon, Line, Page, Row, Rows, Section, Text, Work, layout,
};
use gpui_kit::component::input::InputEvent;
use gpui_kit::*;

use super::detail::{self, Fetch};
use super::git::press;
use super::parts::{Flash, first_screen_ready};
use super::ticket::flash_note;
use crate::format;
use crate::link::CallError;
use crate::model::CoreState;

/// What the owner chooses a folder for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum For {
    /// The new place of the folder at this position.
    Place(u32),
    Another,
}

/// A folder that is another repo than the one before.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Other {
    position: u32,
    path: String,
    why: String,
}

pub struct ProjectScreen {
    product: String,
    core: Entity<CoreState>,
    data: Fetch<RegistryProduct>,
    brief: Fetch<Option<BriefView>>,
    /// `None`: stories are off.
    stories: Fetch<Option<StoryConfig>>,
    /// Where the repo of a folder that is not at its place can be, by position.
    candidates: BTreeMap<u32, Fetch<CandidatesResult>>,
    other: Option<Other>,
    name: Option<Line>,
    brief_form: Option<forms::BriefForm>,
    stories_form: Option<forms::StoriesForm>,
    busy: bool,
    /// What the last write did, and the part of the page that shows it.
    flash: Option<(Part, Flash)>,
    /// The first read runs, so the first show asks nothing.
    fresh: bool,
    focus: FocusHandle,
    _name_events: Option<Subscription>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Name,
    Folders,
    Brief,
    Stories,
}

impl ProjectScreen {
    pub fn new(product: String, core: Entity<CoreState>, cx: &mut Context<Self>) -> Self {
        let mut screen = ProjectScreen {
            product,
            core,
            data: Fetch::default(),
            brief: Fetch::default(),
            stories: Fetch::default(),
            candidates: BTreeMap::new(),
            other: None,
            name: None,
            brief_form: None,
            stories_form: None,
            busy: false,
            flash: None,
            fresh: true,
            focus: cx.focus_handle(),
            _name_events: None,
        };
        screen.reload(cx);
        screen
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    /// No event says that a folder moved or came, so the page reads again when it comes back.
    pub fn show(&mut self, shown: bool, cx: &mut Context<Self>) {
        if shown && !std::mem::take(&mut self.fresh) {
            self.reload(cx);
        }
    }

    /// Sends one call and hands the reply to `done`.
    fn ask<M: Method + 'static>(
        &self,
        params: &M::Params,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, Result<M::Result, CallError>, &mut Context<Self>) + 'static,
    ) {
        let call = self.core.read(cx).link.call::<M>(params);
        cx.spawn(async move |this, cx| {
            let result = call.await;
            let _ = this.update(cx, |this, cx| {
                done(this, result, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Reads the project again. What the owner writes in a form stays.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.ask::<RegistryGet>(&Default::default(), cx, |this, r, cx| {
            this.registry(r.map_err(|e| e.said()), cx);
            first_screen_ready();
        });
        let product = self.product.clone();
        self.ask::<RolesBrief>(&RolesBriefParams { product }, cx, |this, r, _| {
            this.brief.settle(r.map(|r| r.brief).map_err(|e| e.said()));
        });
        let params = StoryConfigParams {
            product: self.product.clone(),
            run: false,
        };
        self.ask::<StoryConfigGet>(&params, cx, |this, r, _| {
            this.stories.settle(match r {
                Ok(c) => Ok(Some(c)),
                // The core refuses a project with no stories.
                Err(CallError::Rpc(e)) if e.kind() == ErrorKind::Invalid => Ok(None),
                Err(e) => Err(e.said()),
            });
        });
    }

    /// Takes the registry, and looks for each folder that is not at its place.
    pub fn registry(&mut self, r: Result<RegistryResult, String>, cx: &mut Context<Self>) {
        let mine = r.and_then(|r| {
            let mut all = r.products.into_iter();
            all.find(|p| p.id == self.product)
                .ok_or_else(|| "This project is not in the list any more.".to_string())
        });
        self.data.settle(mine);
        let lost: Vec<u32> = (0u32..)
            .zip(self.folders())
            .filter(|(_, f)| f.state == FolderState::NotFound)
            .map(|(i, _)| i)
            .collect();
        self.candidates.retain(|i, _| lost.contains(i));
        for position in lost {
            if !self.candidates.contains_key(&position) {
                self.look_for(position, cx);
            }
        }
        cx.notify();
    }

    fn folders(&self) -> &[RegistryFolder] {
        self.data.value().map_or(&[], |p| &p.folders)
    }

    /// Asks where the repo of a folder is now. It only reads.
    fn look_for(&mut self, position: u32, cx: &mut Context<Self>) {
        self.candidates.insert(position, Fetch::default());
        let params = FolderParams {
            product: self.product.clone(),
            position,
        };
        self.ask::<RegistryCandidates>(&params, cx, move |this, r, _| {
            if let Some(slot) = this.candidates.get_mut(&position) {
                slot.settle(r.map_err(|e| e.said()));
            }
        });
        cx.notify();
    }

    /// Gives a folder its new place, after the owner chose it.
    pub fn relink(&mut self, position: u32, path: String, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.other = None;
        let params = RelinkParams {
            product: self.product.clone(),
            position,
            path: path.clone(),
        };
        self.ask::<RegistryRelink>(&params, cx, move |this, r, cx| {
            this.busy = false;
            match r {
                Ok(r) => {
                    this.registry(Ok(r), cx);
                    this.done(Part::Folders, "The project uses this folder now.");
                }
                Err(CallError::Rpc(e)) if e.kind() == ErrorKind::Invalid => {
                    this.flash = None;
                    this.other = Some(Other {
                        position,
                        path,
                        why: e.message,
                    });
                }
                Err(e) => this.failed(Part::Folders, e.said()),
            }
        });
        cx.notify();
    }

    fn done(&mut self, part: Part, text: &str) {
        self.flash = Some((part, Flash::Done(text.into())));
    }

    fn failed(&mut self, part: Part, text: String) {
        self.flash = Some((part, Flash::Failed(text)));
    }

    /// Writes the name or the folders.
    fn change(
        &mut self,
        part: Part,
        change: ProductChange,
        said: &'static str,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.other = None;
        let params = RegistryUpdateParams {
            owner: None,
            product: Some(ProductChange {
                id: self.product.clone(),
                ..change
            }),
        };
        self.ask::<RegistryUpdate>(&params, cx, move |this, r, cx| {
            this.busy = false;
            match r {
                Ok(r) => {
                    // A folder can be at another position now.
                    this.candidates.clear();
                    this.registry(Ok(r), cx);
                    this.done(part, said);
                }
                Err(e) => this.failed(part, e.said()),
            }
        });
        cx.notify();
    }

    fn paths(&self) -> Vec<String> {
        self.folders().iter().map(|f| f.path.clone()).collect()
    }

    /// Takes another repo in the place of the folder, after the owner agreed.
    fn take_other(&mut self, cx: &mut Context<Self>) {
        let Some(other) = self.other.take() else {
            return;
        };
        let mut paths = self.paths();
        if let Some(p) = paths.get_mut(other.position as usize) {
            *p = other.path;
        }
        let change = ProductChange {
            paths: Some(paths),
            ..ProductChange::default()
        };
        self.change(
            Part::Folders,
            change,
            "The project uses this folder now.",
            cx,
        );
    }

    fn remove(&mut self, position: usize, cx: &mut Context<Self>) {
        let mut paths = self.paths();
        if paths.len() < 2 || position >= paths.len() {
            return;
        }
        paths.remove(position);
        let change = ProductChange {
            paths: Some(paths),
            ..ProductChange::default()
        };
        self.change(
            Part::Folders,
            change,
            "The project does not use this folder any more. The folder itself stays.",
            cx,
        );
    }

    fn chose(&mut self, what: For, path: String, cx: &mut Context<Self>) {
        match what {
            For::Place(position) => self.relink(position, path, cx),
            For::Another => {
                let mut paths = self.paths();
                if paths.contains(&path) {
                    self.failed(Part::Folders, "The project has this folder already.".into());
                    cx.notify();
                    return;
                }
                paths.push(path);
                let change = ProductChange {
                    paths: Some(paths),
                    ..ProductChange::default()
                };
                self.change(
                    Part::Folders,
                    change,
                    "The project has one more folder.",
                    cx,
                );
            }
        }
    }

    fn choose(&mut self, what: For, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose the folder".into()),
        });
        cx.spawn(async move |this, cx| {
            let answer = chosen.await;
            let _ = this.update(cx, |this, cx| match answer {
                Ok(Ok(Some(paths))) => {
                    if let Some(p) = paths.first() {
                        this.chose(what, p.to_string_lossy().into_owned(), cx);
                    }
                }
                Ok(Err(e)) => {
                    let text = format!("The system did not open its folder window: {e}.");
                    this.failed(Part::Folders, text);
                    cx.notify();
                }
                _ => {}
            });
        })
        .detach();
    }

    // The parts of the page.

    fn note(&self, part: Part) -> Option<Text> {
        let (at, flash) = self.flash.as_ref()?;
        (*at == part).then(|| flash_note(flash))
    }

    fn name_line(&mut self, now: &str, window: &mut Window, cx: &mut Context<Self>) -> Line {
        if let Some(line) = &self.name {
            return line.clone();
        }
        let line = agentsi_ui::kit::line("The name of the project", window, cx);
        line.update(cx, |l, cx| l.set_value(now.to_string(), window, cx));
        self._name_events = Some(cx.subscribe(&line, |this, _, e: &InputEvent, cx| match e {
            InputEvent::PressEnter { .. } => this.save_name(cx),
            // The button follows the text.
            InputEvent::Change => cx.notify(),
            _ => {}
        }));
        self.name = Some(line.clone());
        line
    }

    fn save_name(&mut self, cx: &mut Context<Self>) {
        let Some(line) = &self.name else {
            return;
        };
        let name = line.read(cx).value().trim().to_string();
        if name.is_empty() {
            self.failed(Part::Name, "Write a name first.".into());
            cx.notify();
            return;
        }
        let change = ProductChange {
            name: Some(name),
            ..ProductChange::default()
        };
        self.change(Part::Name, change, "The name is saved.", cx);
    }

    fn name_part(&mut self, now: &str, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let line = self.name_line(now, window, cx);
        let changed = line.read(cx).value().trim() != now;
        let save = press(cx, |this: &mut Self, _, cx| this.save_name(cx));
        layout::form()
            .child(Field::line("project-name", "Name", &line))
            .children(changed.then(|| {
                layout::line(Gap::Small).child(
                    Button::secondary("project-name-save", "Save the name")
                        .loading(self.busy)
                        .on_press(save),
                )
            }))
            .children(self.note(Part::Name))
    }

    /// Where the repo of a lost folder can be.
    fn lost_part(&self, position: u32, cx: &mut Context<Self>) -> Div {
        let part = layout::column(Gap::Small).debug_selector(|| "project-lost".into());
        let part = part.child(layout::said(
            Work::NeedsYou,
            "This folder is not there. The repo moved, or its disk is not connected.",
        ));
        let again = press(cx, move |this: &mut Self, _, cx| {
            this.look_for(position, cx)
        });
        let choose = press(cx, move |this: &mut Self, _, cx| {
            this.choose(For::Place(position), cx)
        });
        let choose = Button::secondary(("lost-choose", position as usize), "Choose the folder")
            .disabled(self.busy)
            .on_press(choose);
        let Some(fetch) = self.candidates.get(&position) else {
            return part.child(layout::line(Gap::Small).child(choose));
        };
        let Some(found) = fetch.value() else {
            return part
                .child(detail::not_loaded(fetch, "the places where it can be", again).inline())
                .child(layout::line(Gap::Small).child(choose));
        };
        let look =
            Button::secondary(("lost-again", position as usize), "Look again").on_press(again);
        if found.paths.is_empty() {
            let text = if found.complete {
                "No other folder in your home folder has the same repo."
            } else {
                "The search took too long and found nothing yet."
            };
            return part
                .child(Text::ui(text).quiet())
                .child(layout::line(Gap::Small).child(choose).child(look));
        }
        let rows = found.paths.iter().enumerate().map(|(i, path)| {
            let to = path.clone();
            let name = std::path::Path::new(path)
                .file_name()
                .map_or_else(|| path.clone(), |n| n.to_string_lossy().into_owned());
            Row::new(("candidate", i), name)
                .detail(format::short_home(path))
                .icon(Icon::Folder)
                .disabled(self.busy)
                .on_open(press(cx, move |this: &mut Self, _, cx| {
                    this.relink(position, to.clone(), cx)
                }))
        });
        part.child(Text::ui("The same repo is here. Choose one to use it."))
            .child(Rows::new(("candidates", position as usize), "Places of the repo").rows(rows))
            .child(layout::line(Gap::Small).child(choose))
    }

    fn folders_part(&self, folders: &[RegistryFolder], cx: &mut Context<Self>) -> Section {
        let add = press(cx, |this: &mut Self, _, cx| this.choose(For::Another, cx));
        let mut part = Section::new(if folders.len() == 1 {
            "Folder"
        } else {
            "Folders"
        });
        if folders.is_empty() {
            part = part.child(Text::ui("This project has no folder.").quiet());
        }
        for (i, f) in folders.iter().enumerate() {
            let mut line = layout::line(Gap::Small).child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Text::mono(format::short_home(&f.path)).path()),
            );
            if folders.len() > 1 {
                line = line.child(
                    Button::quiet(("project-remove-folder", i), "Remove")
                        .small()
                        .disabled(self.busy)
                        .on_press(press(cx, move |this: &mut Self, _, cx| this.remove(i, cx))),
                );
            }
            part = part.child(line);
            if f.state == FolderState::NotFound {
                part = part.child(self.lost_part(i as u32, cx));
            }
            if let Some(other) = self.other.as_ref().filter(|o| o.position as usize == i) {
                let yes = press(cx, |this: &mut Self, _, cx| this.take_other(cx));
                let no = press(cx, |this: &mut Self, _, cx| {
                    this.other = None;
                    cx.notify();
                });
                part = part.child(
                    layout::column(Gap::Small)
                        .debug_selector(|| "project-other".into())
                        .child(layout::said(Work::NeedsYou, other.why.clone()))
                        .child(Text::mono(format::short_home(&other.path)).path())
                        .child(
                            layout::line(Gap::Small)
                                .child(
                                    Button::secondary("other-no", "Keep the old one").on_press(no),
                                )
                                .child(
                                    Button::secondary("other-yes", "Use it anyway").on_press(yes),
                                ),
                        ),
                );
            }
        }
        part.child(
            layout::line(Gap::Small).child(
                Button::secondary("project-add-folder", "Add another folder")
                    .disabled(self.busy)
                    .on_press(add),
            ),
        )
        .children(self.note(Part::Folders))
    }
}

impl Render for ProjectScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let again = || press(cx, |this: &mut Self, _, cx| this.reload(cx));
        let root = detail::frame().child(Header::new("Project"));
        let Some(p) = self.data.value().cloned() else {
            let notice = detail::not_loaded(&self.data, "the project", again());
            return root.child(layout::rest().track_focus(&self.focus).child(notice));
        };
        let stale = detail::stale(&self.data, &self.core, cx, again());
        let name = self.name_part(&p.name, window, cx);
        let folders = self.folders_part(&p.folders, cx);
        let brief = self.brief_part(cx);
        let stories = self.stories_part(cx);
        root.child(
            layout::rest().child(
                Page::new("project-page")
                    .focus(&self.focus)
                    .children(stale)
                    .child(name)
                    .child(folders)
                    .child(brief)
                    .child(stories),
            ),
        )
    }
}

#[cfg(test)]
mod tests;
