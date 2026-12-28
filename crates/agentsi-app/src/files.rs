//! The Files mode of the sidebar: the folder tree of the selected product.
//! Spec: `docs/specs/agentsi-desktop-files.md`.
//!
//! The tree reads one folder at a time with `files.list`: the folder of the product when the
//! mode shows, and a folder when the owner opens it. A `files.changed` of a folder that the
//! tree read makes it read that folder again. The core watches the folders that a list read.
//! The filter matches the names that the tree read, and opens the folders of each match.
//! New file, New folder and Rename show an inline name field in the tree.
//!
//! The tree draws only the rows in view, and it is one stop of the Tab key: the arrows, Home, End,
//! Page Up and Page Down move, Left and Right close and open, Enter opens.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::rc::Rc;

use agentsi_proto::Event as _;
use agentsi_proto::events::{FilesChanged, FilesChangedParams, Lagged};
use agentsi_proto::files_api::{
    FileEntry, FileGit, FileKind, FilesCreate, FilesCreateParams, FilesList, FilesListResult,
    FilesPathParams, FilesRename, FilesRenameParams, FilesTrash, NewKind,
};
use agentsi_ui::kit::{Button, Gap, Icon, Notice, Row, Text, Tone, layout};
use futures::FutureExt as _;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::*;

use crate::menus::{self, Cmd, Target};
use crate::model::{CoreState, FilesNotice, LinkState, ProductRef};
use crate::nav::{Nav, ScreenRequest};

/// The id of the row of the inline name field.
const NAMING: &str = "\0naming";

/// One entry of the tree, for its menu and the palette.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FileRef {
    pub product: ProductRef,
    /// From the folder of the product. Empty for the folder itself.
    pub path: String,
    pub folder: bool,
}

impl FileRef {
    /// The folder that a new entry goes into: the folder itself, or the folder of a file.
    pub fn folder_path(&self) -> String {
        if self.folder {
            self.path.clone()
        } else {
            parent(&self.path).to_string()
        }
    }
}

/// What the inline name field makes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NameFor {
    New(NewKind),
    /// The entry at this path gets the new name.
    Rename(String),
}

struct Naming {
    /// The folder of the new or renamed entry.
    folder: String,
    what: NameFor,
    input: Entity<InputState>,
    _sub: Subscription,
}

/// The view asks the shell to run a menu command, as a double click on a file does.
#[derive(Debug, Clone)]
pub struct RunFile(pub Target, pub Cmd);

/// The owner changed what the layout saves: the ignored entries show or hide.
#[derive(Debug, Clone, Copy)]
pub struct FilesSettingChanged;

impl EventEmitter<RunFile> for FileTree {}
impl EventEmitter<FilesSettingChanged> for FileTree {}

#[derive(Clone)]
struct Entry {
    name: SharedString,
    kind: FileKind,
    git: Option<FileGit>,
    /// A line with no entry: "Reading…", "Empty" or an error.
    note: bool,
}

/// One entry of the tree as [`FileTree::items`] builds it.
struct Node {
    id: SharedString,
    expanded: bool,
    children: Vec<Node>,
}

/// One row on screen.
#[derive(Clone)]
struct Shown {
    id: SharedString,
    depth: usize,
    expanded: bool,
}

/// The id of the row of a folder that did not load: Enter and a click read it again.
const FAILED: &str = "\0error:";

/// The levels that move a row to the right. A deeper row keeps the last one, so a name stays in
/// view in a narrow panel.
const INDENTS: usize = 8;

fn flatten(nodes: Vec<Node>, depth: usize, out: &mut Vec<Shown>) {
    for n in nodes {
        out.push(Shown {
            id: n.id,
            depth,
            expanded: n.expanded,
        });
        if n.expanded {
            flatten(n.children, depth + 1, out);
        }
    }
}

pub struct FileTree {
    core: Entity<CoreState>,
    /// The focused product that the shell gave, or the active product at the start. Home keeps
    /// the last one: it has no folder of its own.
    focused: Option<ProductRef>,
    /// The product of the tree on screen. Its folder can come after the focus.
    product: Option<ProductRef>,
    /// The absolute folder of the product.
    root: Option<PathBuf>,
    /// The folders that the tree read, by path.
    folders: BTreeMap<String, Result<FilesListResult, String>>,
    /// The reads that run, and the folders to read again when their read ends.
    loading: BTreeSet<String>,
    again: BTreeSet<String>,
    /// The folders that changed while they were out of sight: they read when they show.
    stale: BTreeSet<String>,
    /// The entry to select once its folder has read.
    select_later: Option<String>,
    /// The open folders.
    open: BTreeSet<String>,
    pub show_ignored: bool,
    shown: bool,
    filter: Entity<InputState>,
    naming: Option<Naming>,
    /// One line about the last write that failed.
    note: Option<String>,
    items: Rc<Vec<Shown>>,
    rows: Rc<HashMap<SharedString, Entry>>,
    selected: Option<SharedString>,
    /// Why the last read of the top folder failed, when the tree keeps the old list.
    stale_why: Option<String>,
    link_off: Option<String>,
    scroll: UniformListScrollHandle,
    focus: FocusHandle,
    list_focus: FocusHandle,
    /// Where the tree was drawn last, for the menu key: the pane can be in either column.
    drawn: Rc<Cell<Bounds<Pixels>>>,
    _subs: Vec<Subscription>,
}

/// The folder of `path`: empty for an entry at the top.
pub fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(p, _)| p)
}

fn join(folder: &str, name: &str) -> String {
    if folder.is_empty() {
        name.to_string()
    } else {
        format!("{folder}/{name}")
    }
}

/// What a git state looks like: the tone of the name, and the word beside it.
pub fn git_tone(git: Option<FileGit>) -> (Tone, Option<&'static str>) {
    match git {
        Some(FileGit::Changed) => (Tone::Warn, Some("changed")),
        Some(FileGit::New) => (Tone::Ok, Some("new")),
        Some(FileGit::Ignored) => (Tone::Faint, Some("ignored")),
        None => (Tone::Plain, None),
    }
}

impl FileTree {
    pub fn new(core: Entity<CoreState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter names"));
        let subs = vec![
            cx.subscribe(&filter, |this, _, e: &InputEvent, cx| {
                if matches!(e, InputEvent::Change) {
                    this.rebuild(cx);
                }
            }),
            cx.subscribe(&core, |this, _, e: &FilesNotice, cx| this.take(&e.0, cx)),
            cx.observe(&core, |this, _, cx| {
                this.follow(cx);
                this.follow_link(cx);
            }),
        ];
        let focused = core.read(cx).active.clone();
        let mut t = FileTree {
            core,
            focused,
            product: None,
            root: None,
            folders: BTreeMap::new(),
            loading: BTreeSet::new(),
            again: BTreeSet::new(),
            stale: BTreeSet::new(),
            select_later: None,
            open: BTreeSet::new(),
            show_ignored: true,
            shown: false,
            filter,
            naming: None,
            note: None,
            items: Rc::default(),
            rows: Rc::default(),
            selected: None,
            stale_why: None,
            link_off: None,
            scroll: UniformListScrollHandle::new(),
            focus: cx.focus_handle(),
            list_focus: cx.focus_handle().tab_stop(true),
            drawn: Rc::default(),
            _subs: subs,
        };
        t.follow(cx);
        t
    }

    /// The shown space changed: the tree reads the folder of its product. Home keeps the tree.
    pub fn set_focused(&mut self, product: Option<ProductRef>, cx: &mut Context<Self>) {
        if product.is_some() && product != self.focused {
            self.focused = product;
            self.follow(cx);
        }
    }

    pub fn has_focus(&self, window: &Window, cx: &App) -> bool {
        self.focus.contains_focused(window, cx)
    }

    /// The point where the menu key opens the menu of the selected entry: inside the tree,
    /// under its filter row.
    pub fn menu_point(&self) -> Point<Pixels> {
        let at = self.drawn.get();
        Point::new(at.origin.x + at.size.width / 8., at.origin.y)
    }

    /// Puts the keyboard focus in the tree.
    pub fn take_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.list_focus.focus(window, cx);
    }

    /// The link to the core went or came back. When it comes back, each folder reads again.
    fn follow_link(&mut self, cx: &mut Context<Self>) {
        let off = match &self.core.read(cx).link_state {
            LinkState::Off(why) => Some(why.clone()),
            _ => None,
        };
        if off == self.link_off {
            return;
        }
        let back = off.is_none();
        self.link_off = off;
        if back {
            self.reread(cx);
        }
        cx.notify();
    }

    /// Reads each folder that the tree has, and the top folder.
    fn reread(&mut self, cx: &mut Context<Self>) {
        let mut paths: Vec<String> = self.folders.keys().cloned().collect();
        if paths.is_empty() {
            paths.push(String::new());
        }
        for path in paths {
            self.refresh(path, cx);
        }
    }

    /// The mode shows or hides. The folder of the product is read when it first shows.
    pub fn set_shown(&mut self, shown: bool, cx: &mut Context<Self>) {
        self.shown = shown;
        if !shown {
            self.cancel_naming(cx);
            return;
        }
        if self.local().is_some() && !self.folders.contains_key("") {
            self.load(String::new(), cx);
        }
        self.read_stale(cx);
    }

    /// The folder draws: the mode shows, and it and each folder above it are open.
    fn in_sight(&self, path: &str) -> bool {
        self.shown && (path.is_empty() || (self.open.contains(path) && self.in_sight(parent(path))))
    }

    /// Reads `path` now when it draws, else when it next shows.
    fn refresh(&mut self, path: String, cx: &mut Context<Self>) {
        if self.in_sight(&path) {
            self.load(path, cx);
        } else {
            self.stale.insert(path);
        }
    }

    fn read_stale(&mut self, cx: &mut Context<Self>) {
        let due: Vec<String> = self
            .stale
            .iter()
            .filter(|p| self.in_sight(p))
            .cloned()
            .collect();
        for path in due {
            self.stale.remove(&path);
            self.load(path, cx);
        }
    }

    pub fn set_show_ignored(&mut self, show: bool, cx: &mut Context<Self>) {
        if self.show_ignored != show {
            self.show_ignored = show;
            cx.emit(FilesSettingChanged);
            self.rebuild(cx);
        }
    }

    /// Takes the focused product.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let core = self.core.read(cx);
        let active = self.focused.clone();
        // The product list can come after the selection.
        let root = active.as_ref().and_then(|p| {
            let path = core.product(&p.id)?.path.as_deref()?;
            Some(PathBuf::from(crate::format::expand_home(path)))
        });
        if active == self.product && root == self.root {
            return;
        }
        self.product = active;
        self.root = root;
        self.folders.clear();
        self.loading.clear();
        self.again.clear();
        self.stale.clear();
        self.select_later = None;
        self.open.clear();
        self.naming = None;
        self.note = None;
        self.selected = None;
        self.stale_why = None;
        if self.shown && self.local().is_some() {
            self.load(String::new(), cx);
        }
        self.rebuild(cx);
    }

    /// The product, when its tree can be read: it is on this device and has a folder.
    fn local(&self) -> Option<&ProductRef> {
        self.product.as_ref().filter(|_| self.root.is_some())
    }

    /// The absolute path of `path`.
    pub fn abs(&self, path: &str) -> Option<PathBuf> {
        let root = self.root.clone()?;
        Some(if path.is_empty() {
            root
        } else {
            root.join(path)
        })
    }

    fn take(&mut self, n: &agentsi_proto::rpc::Notification, cx: &mut Context<Self>) {
        if n.method == Lagged::NAME {
            for path in self.folders.keys().cloned().collect::<Vec<_>>() {
                self.refresh(path, cx);
            }
            return;
        }
        if n.method != FilesChanged::NAME {
            return;
        }
        let Ok(p) = serde_json::from_value::<FilesChangedParams>(n.params.clone()) else {
            return;
        };
        let mine = self.local().is_some_and(|me| me.id == p.product);
        if mine && self.folders.contains_key(&p.path) {
            self.refresh(p.path, cx);
        }
    }

    fn set_folder_open(&mut self, id: &str, open: bool, cx: &mut Context<Self>) {
        if id.starts_with('\0') {
            return;
        }
        if open {
            self.open.insert(id.to_string());
            if !self.folders.contains_key(id) {
                self.load(id.to_string(), cx);
            }
            self.read_stale(cx);
        } else {
            self.open.remove(id);
        }
        self.rebuild(cx);
    }

    /// Reads `path` with `files.list`. A read that runs reads again when it ends.
    pub fn load(&mut self, path: String, cx: &mut Context<Self>) {
        let Some(product) = self.local().cloned() else {
            return;
        };
        if !self.loading.insert(path.clone()) {
            self.again.insert(path);
            return;
        }
        let call = self.core.read(cx).link.call::<FilesList>(&FilesPathParams {
            product: product.id.clone(),
            path: path.clone(),
        });
        cx.spawn(async move |this, cx| {
            let result = call.await.map_err(|e| e.to_string());
            let _ = this.update(cx, |t, cx| t.loaded(&product, path, result, cx));
        })
        .detach();
        self.rebuild(cx);
    }

    /// Takes the reply of a read.
    pub fn loaded(
        &mut self,
        product: &ProductRef,
        path: String,
        result: Result<FilesListResult, String>,
        cx: &mut Context<Self>,
    ) {
        if self.product.as_ref() != Some(product) {
            return;
        }
        self.loading.remove(&path);
        if path.is_empty() {
            self.stale_why = None;
        }
        match result {
            // The old list stays, marked as old.
            Err(e) if path.is_empty() && matches!(self.folders.get(""), Some(Ok(_))) => {
                self.stale_why = Some(e);
            }
            Err(_) if !path.is_empty() && self.folders.contains_key(&path) => {
                // The folder went away: its parent reads again on its own event.
                self.folders
                    .retain(|k, _| k != &path && !k.starts_with(&format!("{path}/")));
                self.open.remove(&path);
            }
            r => {
                if let Ok(list) = &r {
                    self.forget_gone(&path, list);
                }
                self.folders.insert(path.clone(), r);
            }
        }
        if self.again.remove(&path) {
            self.load(path, cx);
        }
        self.rebuild(cx);
        if let Some(want) = self.select_later.clone()
            && self.rows.contains_key(&SharedString::from(want.clone()))
        {
            self.select_later = None;
            self.select(&want, cx);
        }
    }

    /// Drops what the tree keeps of a folder under `path` that the new list of `path` lacks: a
    /// folder that went away gets no event of its own.
    fn forget_gone(&mut self, path: &str, list: &FilesListResult) {
        let kept: BTreeSet<String> = list
            .entries
            .iter()
            .filter(|e| e.kind == FileKind::Folder)
            .map(|e| join(path, &e.name))
            .collect();
        let gone = |k: &String| {
            let under = if path.is_empty() {
                Some(k.as_str())
            } else {
                k.strip_prefix(&format!("{path}/"))
            };
            under.is_some_and(|rest| {
                let top = join(path, rest.split('/').next().unwrap_or(rest));
                !kept.contains(&top)
            })
        };
        self.folders.retain(|k, _| k.is_empty() || !gone(k));
        self.open.retain(|k| !gone(k));
        self.stale.retain(|k| !gone(k));
    }

    /// The selected entry, or the folder of the product.
    pub fn selected(&self, _: &App) -> Option<FileRef> {
        let product = self.local()?.clone();
        let (path, folder) = match &self.selected {
            Some(id) if !id.starts_with('\0') => (
                id.to_string(),
                self.rows
                    .get(id)
                    .is_some_and(|r| r.kind == FileKind::Folder),
            ),
            _ => (String::new(), true),
        };
        Some(FileRef {
            product,
            path,
            folder,
        })
    }

    /// The place of the selected row on screen.
    fn selected_ix(&self) -> Option<usize> {
        let id = self.selected.as_ref()?;
        self.items.iter().position(|i| &i.id == id)
    }

    fn select_ix(&mut self, ix: usize, cx: &mut Context<Self>) {
        if let Some(item) = self.items.get(ix) {
            self.selected = Some(item.id.clone());
            self.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    /// Enter, or a click: a folder opens or closes, a failed folder reads again.
    fn activate(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(item) = self.items.get(ix).cloned() else {
            return;
        };
        if let Some(path) = item.id.strip_prefix(FAILED) {
            self.folders.remove(path);
            self.load(path.to_string(), cx);
        } else if self.is_folder(&item.id) {
            self.set_folder_open(&item.id, !item.expanded, cx);
        } else {
            self.open_file(&item.id, cx);
        }
    }

    fn is_folder(&self, id: &SharedString) -> bool {
        self.rows
            .get(id)
            .is_some_and(|r| !r.note && r.kind == FileKind::Folder)
    }

    /// Asks the shell to open the file, as a double click does.
    fn open_file(&mut self, id: &str, cx: &mut Context<Self>) {
        let id = SharedString::from(id.to_string());
        if self.rows.get(&id).is_some_and(|r| !r.note)
            && let Some(t) = self.target(&id)
        {
            cx.emit(RunFile(t, Cmd::Open));
        }
    }

    /// The keys of the tree. A key that it takes goes no further.
    fn key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        // The name field has its own keys.
        if key.modifiers.modified() || self.naming.is_some() || self.items.is_empty() {
            return;
        }
        let last = self.items.len() - 1;
        let at = self.selected_ix();
        let page = 10;
        let to = |ix: usize| ix.min(last);
        match key.key.as_str() {
            "up" => self.select_ix(at.map_or(last, |i| i.saturating_sub(1)), cx),
            "down" => self.select_ix(at.map_or(0, |i| to(i + 1)), cx),
            "pageup" => self.select_ix(at.unwrap_or(0).saturating_sub(page), cx),
            "pagedown" => self.select_ix(to(at.unwrap_or(0) + page), cx),
            "home" => self.select_ix(0, cx),
            "end" => self.select_ix(last, cx),
            "left" => {
                let Some(ix) = at else { return };
                let item = self.items[ix].clone();
                if self.is_folder(&item.id) && item.expanded {
                    self.set_folder_open(&item.id, false, cx);
                } else if let Some(up) = self.items[..ix].iter().rposition(|i| i.depth < item.depth)
                {
                    self.select_ix(up, cx);
                }
            }
            "right" => {
                let Some(ix) = at else { return };
                let item = self.items[ix].clone();
                if !self.is_folder(&item.id) {
                    return;
                }
                if item.expanded {
                    self.select_ix(to(ix + 1), cx);
                } else {
                    self.set_folder_open(&item.id, true, cx);
                }
            }
            "enter" | "space" => {
                let Some(ix) = at else { return };
                self.activate(ix, cx);
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    /// Shows the inline name field in `folder`, or on the entry to rename.
    pub fn start_naming(
        &mut self,
        folder: String,
        what: NameFor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.local().is_none() {
            return;
        }
        let initial = match &what {
            NameFor::Rename(path) => path.rsplit('/').next().unwrap_or(path).to_string(),
            NameFor::New(_) => String::new(),
        };
        let input = cx.new(|cx| {
            let mut s = InputState::new(window, cx);
            s.set_value(initial, window, cx);
            s
        });
        // No cancel on blur: the menu that asked for the field gives the focus back after it.
        let sub = cx.subscribe(&input, |this, _, e: &InputEvent, cx| {
            if matches!(e, InputEvent::PressEnter { .. }) {
                this.commit_naming(cx)
            }
        });
        let focus = input.focus_handle(cx);
        window.defer(cx, move |window, cx| window.focus(&focus, cx));
        if !folder.is_empty() {
            for (i, _) in folder.match_indices('/').chain([(folder.len(), "")]) {
                let up = folder[..i].to_string();
                self.open.insert(up.clone());
                if !self.folders.contains_key(&up) {
                    self.load(up, cx);
                }
            }
        }
        self.note = None;
        self.naming = Some(Naming {
            folder,
            what,
            input,
            _sub: sub,
        });
        self.rebuild(cx);
    }

    pub fn cancel_naming(&mut self, cx: &mut Context<Self>) {
        if self.naming.take().is_some() {
            self.rebuild(cx);
        }
    }

    #[cfg(test)]
    pub fn is_naming(&self) -> bool {
        self.naming.is_some()
    }

    /// The text of the inline name field, for the tests.
    #[cfg(test)]
    pub fn naming_input(&self) -> Option<Entity<InputState>> {
        self.naming.as_ref().map(|n| n.input.clone())
    }

    /// Enter in the name field: create or rename, then read the folders again.
    fn commit_naming(&mut self, cx: &mut Context<Self>) {
        let Some(product) = self.local().cloned() else {
            return;
        };
        let Some(n) = self.naming.as_ref() else {
            return;
        };
        let name = n
            .input
            .read(cx)
            .value()
            .trim()
            .trim_matches('/')
            .to_string();
        if name.is_empty() {
            self.cancel_naming(cx);
            return;
        }
        let path = join(&n.folder, &name);
        let core = self.core.read(cx);
        let (call, from) = match &n.what {
            NameFor::New(kind) => (
                core.link
                    .call::<FilesCreate>(&FilesCreateParams {
                        product: product.id.clone(),
                        path: path.clone(),
                        kind: *kind,
                    })
                    .boxed_local(),
                None,
            ),
            NameFor::Rename(from) if *from == path => {
                self.cancel_naming(cx);
                return;
            }
            NameFor::Rename(from) => (
                core.link
                    .call::<FilesRename>(&FilesRenameParams {
                        product: product.id.clone(),
                        from: from.clone(),
                        to: path.clone(),
                    })
                    .boxed_local(),
                Some(from.clone()),
            ),
        };
        cx.spawn(async move |this, cx| {
            let result = call.await.map(drop).map_err(|e| e.to_string());
            let _ = this.update(cx, |t, cx| t.named(&product, from, path, result, cx));
        })
        .detach();
    }

    /// Takes the reply of a create or a rename.
    pub fn named(
        &mut self,
        product: &ProductRef,
        from: Option<String>,
        path: String,
        result: Result<(), String>,
        cx: &mut Context<Self>,
    ) {
        if self.product.as_ref() != Some(product) {
            return;
        }
        if let Err(e) = result {
            self.note = Some(e);
            cx.notify();
            return;
        }
        self.naming = None;
        if let Some(from) = &from {
            let moved: Vec<String> = self
                .open
                .iter()
                .filter(|o| *o == from || o.starts_with(&format!("{from}/")))
                .cloned()
                .collect();
            for o in moved {
                self.open.remove(&o);
                let to = format!("{path}{}", &o[from.len()..]);
                self.open.insert(to.clone());
                self.load(to, cx);
            }
            self.load(parent(from).to_string(), cx);
        }
        // Each new folder on the way shows at once, opened.
        let mut folder = String::new();
        for part in path.split('/') {
            self.open.insert(folder.clone());
            self.load(folder.clone(), cx);
            folder = join(&folder, part);
        }
        self.select_later = Some(path);
    }

    fn select(&mut self, path: &str, cx: &mut Context<Self>) {
        self.selected = Some(SharedString::from(path.to_string()));
        if let Some(ix) = self.selected_ix() {
            self.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
        }
        cx.notify();
    }

    /// `files.trash` of `path`. The folder reads again after it.
    pub fn trash(&mut self, path: String, cx: &mut Context<Self>) {
        let Some(product) = self.local().cloned() else {
            return;
        };
        let call = self
            .core
            .read(cx)
            .link
            .call::<FilesTrash>(&FilesPathParams {
                product: product.id.clone(),
                path: path.clone(),
            });
        cx.spawn(async move |this, cx| {
            let result = call.await.map(drop).map_err(|e| e.to_string());
            let _ = this.update(cx, |t, cx| {
                match result {
                    Ok(()) => {
                        t.note = None;
                        t.load(parent(&path).to_string(), cx);
                    }
                    Err(e) => t.note = Some(format!("{path} stays: {e}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn filter_text(&self, cx: &App) -> Option<String> {
        let f = self.filter.read(cx).value().trim().to_lowercase();
        (!f.is_empty()).then_some(f)
    }

    /// Builds the rows of the tree from the folders that it read.
    fn rebuild(&mut self, cx: &mut Context<Self>) {
        let filter = self.filter_text(cx);
        let mut rows = HashMap::new();
        let nodes = self.items("", filter.as_deref(), &mut rows);
        let mut items = Vec::new();
        flatten(nodes, 0, &mut items);
        self.rows = Rc::new(rows);
        self.items = Rc::new(items);
        if self.selected_ix().is_none() {
            self.selected = None;
        }
        cx.notify();
    }

    fn note_item(&self, id: String, text: &str, rows: &mut HashMap<SharedString, Entry>) -> Node {
        rows.insert(
            id.clone().into(),
            Entry {
                name: text.to_string().into(),
                kind: FileKind::File,
                git: None,
                note: true,
            },
        );
        Node {
            id: id.into(),
            expanded: false,
            children: Vec::new(),
        }
    }

    /// The items of the folder `folder`. With a filter, only the matches and their folders.
    fn items(
        &self,
        folder: &str,
        filter: Option<&str>,
        rows: &mut HashMap<SharedString, Entry>,
    ) -> Vec<Node> {
        let mut out = Vec::new();
        let naming_here = self
            .naming
            .as_ref()
            .filter(|n| n.folder == folder && matches!(n.what, NameFor::New(_)));
        if let Some(n) = naming_here {
            out.push(self.naming_item(n, rows));
        }
        let list = match self.folders.get(folder) {
            Some(Ok(list)) => list,
            Some(Err(e)) => {
                let text = format!("Try again: {e}");
                out.push(self.note_item(format!("{FAILED}{folder}"), &text, rows));
                return out;
            }
            None => {
                if filter.is_none() {
                    out.push(self.note_item(format!("\0reading:{folder}"), "Reading…", rows));
                }
                return out;
            }
        };
        for e in &list.entries {
            if !self.show_ignored && e.git == Some(FileGit::Ignored) {
                continue;
            }
            let path = join(folder, &e.name);
            let renaming = self
                .naming
                .as_ref()
                .filter(|n| n.what == NameFor::Rename(path.clone()));
            if let Some(n) = renaming {
                out.push(self.naming_item(n, rows));
                continue;
            }
            let hit = filter.is_none_or(|f| e.name.to_lowercase().contains(f));
            let item = if e.kind == FileKind::Folder {
                let open = self.open.contains(&path);
                let mut children = if open || filter.is_some() {
                    self.items(&path, filter, rows)
                } else {
                    Vec::new()
                };
                if filter.is_some() && !hit && children.is_empty() {
                    continue;
                }
                let expand = open || (filter.is_some() && !children.is_empty());
                if children.is_empty() {
                    let empty = if self.folders.contains_key(&path) {
                        "Empty"
                    } else {
                        "Reading…"
                    };
                    children.push(self.note_item(format!("\0note:{path}"), empty, rows));
                }
                Node {
                    id: path.clone().into(),
                    expanded: expand,
                    children,
                }
            } else {
                if !hit {
                    continue;
                }
                Node {
                    id: path.clone().into(),
                    expanded: false,
                    children: Vec::new(),
                }
            };
            rows.insert(path.into(), Entry::of(e));
            out.push(item);
        }
        if list.truncated && filter.is_none() {
            out.push(self.note_item(
                format!("\0more:{folder}"),
                "More entries: the list stops at 5000",
                rows,
            ));
        }
        out
    }

    fn naming_item(&self, n: &Naming, rows: &mut HashMap<SharedString, Entry>) -> Node {
        let kind = match &n.what {
            NameFor::New(NewKind::Folder) => FileKind::Folder,
            NameFor::Rename(path) => self
                .rows
                .get(&SharedString::from(path.clone()))
                .map_or(FileKind::File, |r| r.kind),
            NameFor::New(NewKind::File) => FileKind::File,
        };
        rows.insert(
            NAMING.into(),
            Entry {
                name: SharedString::default(),
                kind,
                git: None,
                note: false,
            },
        );
        Node {
            id: NAMING.into(),
            expanded: false,
            children: Vec::new(),
        }
    }

    fn target(&self, id: &str) -> Option<Target> {
        let product = self.local()?.clone();
        let row = self.rows.get(&SharedString::from(id.to_string()))?;
        Some(Target::File(FileRef {
            product,
            path: id.to_string(),
            folder: row.kind == FileKind::Folder,
        }))
    }

    #[cfg(test)]
    pub fn product(&self) -> Option<&ProductRef> {
        self.product.as_ref()
    }

    /// The names on screen, top to bottom, indented by depth. For the tests.
    #[cfg(test)]
    pub fn shown_names(&self, _: &App) -> Vec<String> {
        self.items
            .iter()
            .map(|i| {
                let name = if i.id.as_ref() == NAMING {
                    "[name]".to_string()
                } else {
                    self.rows
                        .get(&i.id)
                        .map_or(String::new(), |r| r.name.to_string())
                };
                format!("{}{}", "  ".repeat(i.depth), name)
            })
            .collect()
    }

    #[cfg(test)]
    pub fn filter_input(&self) -> Entity<InputState> {
        self.filter.clone()
    }
}

impl Entry {
    fn of(e: &FileEntry) -> Entry {
        Entry {
            name: e.name.clone().into(),
            kind: e.kind,
            git: e.git,
            note: false,
        }
    }
}

fn icon_of(kind: FileKind) -> Icon {
    match kind {
        FileKind::Folder => Icon::Folder,
        FileKind::File => Icon::File,
        FileKind::Link => Icon::Open,
    }
}

impl FileTree {
    /// The row at `ix`, with what the pointer does on it.
    fn row(&self, ix: usize, shows_cursor: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let item = self.items.get(ix)?.clone();
        let entry = self.rows.get(&item.id)?.clone();
        let id = item.id.clone();
        let depth = item.depth.min(INDENTS);
        let selected = self.selected.as_ref() == Some(&item.id);
        // With no selection, the cursor is at the first row.
        let cursor = shows_cursor && (selected || self.selected.is_none() && ix == 0);
        let name = SharedString::from(format!("file:{id}"));
        let line = div()
            .id(SharedString::from(format!("line:{id}")))
            .debug_selector(|| format!("file-row:{id}"))
            .w_full();
        if item.id.as_ref() == NAMING {
            let input = self.naming.as_ref()?.input.clone();
            let line = line
                .debug_selector(|| "file-naming".into())
                .on_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| {
                    if e.keystroke.key == "escape" {
                        this.cancel_naming(cx);
                        cx.stop_propagation();
                    }
                }))
                .child(
                    Row::new(name, "Name")
                        .icon(icon_of(entry.kind))
                        .depth(depth)
                        .editing(&input),
                );
            return Some(line.into_any_element());
        }
        let mut row = Row::new(name, entry.name.clone())
            .depth(depth)
            .selected(selected)
            .cursor(cursor);
        if entry.note {
            row = if item.id.starts_with(FAILED) {
                row.icon(Icon::TryAgain).tone(Tone::Danger)
            } else {
                row.tone(Tone::Faint)
            };
        } else {
            let (tone, word) = git_tone(entry.git);
            row = row.icon(icon_of(entry.kind)).tone(tone);
            if entry.kind == FileKind::Folder {
                row = row.open(item.expanded);
            }
            if let Some(word) = word {
                row = row.badge(word, tone);
            }
        }
        let note = entry.note;
        let folder = entry.kind == FileKind::Folder;
        let failed = item.id.starts_with(FAILED);
        let menu_id = item.id.clone();
        Some(
            line.on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                    if !note && let Some(t) = this.target(&menu_id) {
                        menus::request(cx, t, e.position);
                    }
                }),
            )
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                if note && !failed {
                    return;
                }
                this.list_focus.focus(window, cx);
                this.select_ix(ix, cx);
                if failed || folder && e.click_count() == 1 {
                    this.activate(ix, cx);
                } else if !folder && e.click_count() >= 2 {
                    this.open_file(&id, cx);
                }
            }))
            .child(row)
            .into_any_element(),
        )
    }

    /// What shows in place of the rows: no product, no folder, loading, an error or nothing to list.
    fn in_place(&self, cx: &mut Context<Self>) -> Option<Notice> {
        let Some(product) = &self.product else {
            let new =
                Button::secondary("files-new-project", "New project").on_press(|window, cx| {
                    window.dispatch_action(Box::new(crate::actions::NewProduct), cx)
                });
            return Some(Notice::empty(
                "files-none",
                "Pick a project to see its files.",
                new,
            ));
        };
        if self.root.is_none() {
            let id = product.id.clone();
            let edit = Button::secondary("files-edit-project", "Edit project")
                .on_press(move |_, cx| Nav::open(cx, ScreenRequest::setup(&id)));
            return Some(Notice::empty(
                "files-no-folder",
                "This project has no folder.",
                edit,
            ));
        }
        let this = cx.weak_entity();
        match self.folders.get("") {
            Some(Err(why)) => Some(Notice::error(
                "files-failed",
                "The files did not load",
                why.clone(),
                move |_, cx| {
                    let _ = this.update(cx, |t, cx| {
                        t.folders.remove("");
                        t.load(String::new(), cx);
                    });
                },
            )),
            None if self.naming.is_none() => {
                Some(Notice::loading("files-loading", "Loading the files"))
            }
            Some(Ok(_)) if self.items.is_empty() => Some(if self.filter_text(cx).is_some() {
                let clear = Button::secondary("files-clear", "Clear the filter").on_press(
                    move |window, cx| {
                        let _ = this.update(cx, |t, cx| {
                            t.filter.update(cx, |i, cx| i.set_value("", window, cx));
                            t.rebuild(cx);
                        });
                    },
                );
                Notice::empty("files-no-match", "No file name matches.", clear)
            } else {
                let new = Button::secondary("files-new", "New file").on_press(move |window, cx| {
                    let _ = this.update(cx, |t, cx| {
                        t.start_naming(String::new(), NameFor::New(NewKind::File), window, cx)
                    });
                });
                Notice::empty("files-empty", "This folder is empty.", new)
            }),
            _ => None,
        }
    }

    /// The line above a list that may be old.
    fn stale(&self, cx: &mut Context<Self>) -> Option<Notice> {
        if !matches!(self.folders.get(""), Some(Ok(_))) {
            return None;
        }
        let why = self.link_off.clone().or_else(|| self.stale_why.clone())?;
        let this = cx.weak_entity();
        Some(
            Notice::error(
                "files-stale",
                "This may be out of date",
                why,
                move |_, cx| {
                    let _ = this.update(cx, |t, cx| t.reread(cx));
                },
            )
            .inline(),
        )
    }
}

impl Render for FileTree {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shows_cursor = self.list_focus.is_focused(window) && window.last_input_was_keyboard();
        let ignored = self.show_ignored;
        let (icon, name) = if ignored {
            (Icon::Eye, "Hide ignored files")
        } else {
            (Icon::EyeOff, "Show ignored files")
        };
        let toggle = cx.weak_entity();
        let drawn = self.drawn.clone();
        let in_place = self.in_place(cx);
        let stale = self.stale(cx);
        let list = uniform_list(
            "files-rows",
            self.items.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                range
                    .filter_map(|ix| this.row(ix, shows_cursor, cx))
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.scroll)
        .size_full();
        layout::fill()
            .debug_selector(|| "files".into())
            .track_focus(&self.focus)
            .child(
                layout::panel(Gap::Small)
                    .child(
                        layout::line(Gap::Tight)
                            .flex_nowrap()
                            .child(layout::rest().child(Input::new(&self.filter)))
                            .child(Button::icon("files-ignored", icon, name).on_press(
                                move |_, cx| {
                                    let _ =
                                        toggle.update(cx, |t, cx| t.set_show_ignored(!ignored, cx));
                                },
                            )),
                    )
                    .children(stale)
                    .children(self.note.clone().map(|why| {
                        layout::column(Gap::Tight)
                            .child(Text::ui("The change did not happen").strong())
                            .child(Text::meta(why).tone(Tone::Danger))
                    })),
            )
            .child(
                layout::rest()
                    .id("files-tree")
                    .role(Role::ListBox)
                    .aria_label("Files")
                    .track_focus(&self.list_focus)
                    .on_key_down(cx.listener(Self::key_down))
                    .child(
                        canvas(move |bounds, _, _| drawn.set(bounds), |_, _, _, _| {})
                            .w_full()
                            .h_0(),
                    )
                    .child(match in_place {
                        Some(notice) => notice.into_any_element(),
                        None => list.into_any_element(),
                    }),
            )
    }
}

#[cfg(test)]
mod shots;
#[cfg(test)]
mod tests;
