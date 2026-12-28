//! `<config>/agentsi/look.toml`: the labels, the colors and the product groups.
//!
//! ```toml
//! [products.demo]          # a product, by product id
//! label = "api"
//! color = "teal"
//!
//! [panes.t1-a]             # a terminal, by terminal id
//! label = "build"
//!
//! [[groups]]               # a product group, in the order of the sidebar
//! name = "Work"
//! color = "sky"
//! collapsed = false
//! products = ["demo", "other"]
//! ```
//!
//! - A label is free text of 40 characters or less. A color is one of `tokens::label::Hue`.
//! - The app reads what it knows. An entry or a key that it does not know stays in the file:
//!   each write edits the file in place. A file that does not parse is not overwritten.
//! - At start, the app drops the pane entries of terminals that the core no longer knows
//!   ([`Look::prune_panes`]), as `layout.rs` prunes panels.
//! - The state of the open and closed products is in `layout.json`, not here.
//! - A file of version 0.2.0 can hold entries of an SSH host: a key `@host/id`, or a group with
//!   `host`. The app does not read them, and they stay in the file.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use agentsi_proto::desk_api::ProductInfo;
use agentsi_ui::tokens::label::Hue;
use gpui_kit::{App, AppContext as _, Context, Entity, Global};
use toml_edit::{Array, ArrayOfTables, DocumentMut, Item, Table, value};

use crate::layout::of_removed_host;

pub const FILE_NAME: &str = "look.toml";
/// The longest label, in characters.
pub const LABEL_MAX: usize = 40;

/// `<config>/agentsi/look.toml`.
pub fn path() -> Option<PathBuf> {
    crate::layout::path().map(|p| p.with_file_name(FILE_NAME))
}

/// A label and a color. Both are optional.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Style {
    pub label: Option<String>,
    pub hue: Option<Hue>,
}

impl Style {
    fn is_empty(&self) -> bool {
        self.label.is_none() && self.hue.is_none()
    }
}

/// Trims a label and cuts it to [`LABEL_MAX`] characters. An empty label is none.
pub fn clean_label(text: &str) -> Option<String> {
    let text: String = text.trim().chars().take(LABEL_MAX).collect();
    let text = text.trim_end().to_string();
    (!text.is_empty()).then_some(text)
}

/// A named, ordered set of products.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub name: String,
    pub hue: Option<Hue>,
    pub collapsed: bool,
    /// Product ids, in order.
    pub products: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LookData {
    pub products: BTreeMap<String, Style>,
    pub panes: BTreeMap<String, Style>,
    pub groups: Vec<Group>,
}

/// One group with its products, for the sidebar.
#[derive(Debug, Clone, PartialEq)]
pub struct GroupView {
    pub name: String,
    pub hue: Option<Hue>,
    pub collapsed: bool,
    /// Indexes into the product list, in the order of the group.
    pub members: Vec<usize>,
}

/// The products as the sidebar shows them: those with no group first, then each
/// group.
#[derive(Debug, Clone, PartialEq)]
pub struct Arranged {
    pub top: Vec<usize>,
    pub groups: Vec<GroupView>,
}

impl Arranged {
    /// Each product index in the order of the sidebar, also those in a collapsed group.
    pub fn flat(&self) -> Vec<usize> {
        let mut out = self.top.clone();
        for g in &self.groups {
            out.extend(&g.members);
        }
        out
    }
}

impl LookData {
    pub fn product(&self, id: &str) -> Style {
        self.products.get(id).cloned().unwrap_or_default()
    }

    pub fn pane(&self, id: &str) -> Style {
        self.panes.get(id).cloned().unwrap_or_default()
    }

    /// The name of the group of a product.
    pub fn group_of(&self, id: &str) -> Option<&str> {
        self.groups
            .iter()
            .find(|g| g.products.iter().any(|p| p == id))
            .map(|g| g.name.as_str())
    }

    /// The names of the groups, in order.
    pub fn group_names(&self) -> Vec<&str> {
        self.groups.iter().map(|g| g.name.as_str()).collect()
    }

    /// The products in the order of the sidebar. A product that two groups name
    /// stays in the first. A group names products that the core may not list: they are skipped.
    pub fn arrange(&self, products: &[ProductInfo]) -> Arranged {
        let mut seen = BTreeSet::new();
        let mut groups = Vec::new();
        for g in &self.groups {
            let members: Vec<usize> = g
                .products
                .iter()
                .filter_map(|id| products.iter().position(|p| &p.id == id))
                .filter(|i| seen.insert(*i))
                .collect();
            groups.push(GroupView {
                name: g.name.clone(),
                hue: g.hue,
                collapsed: g.collapsed,
                members,
            });
        }
        let top = (0..products.len()).filter(|i| !seen.contains(i)).collect();
        Arranged { top, groups }
    }
}

/// The file and the data, as an entity that the views observe.
pub struct Look {
    path: Option<PathBuf>,
    pub data: LookData,
    /// One line about the file when something in it cannot be used or saved.
    pub note: Option<String>,
}

/// The `Look` of the window, for the views that draw a label or a color.
#[derive(Clone)]
pub struct LookGlobal(pub Entity<Look>);

impl Global for LookGlobal {}

impl LookGlobal {
    /// Reads the data of the window. It gives none while no look is installed: some benches
    /// and tests have none.
    pub fn with<R>(cx: &App, f: impl FnOnce(&LookData) -> R) -> Option<R> {
        cx.try_global::<LookGlobal>().map(|g| f(&g.0.read(cx).data))
    }
}

/// Reads the file at `path` and makes it the look of the window. Call it once, at start.
pub fn install(cx: &mut App, path: Option<PathBuf>) -> Entity<Look> {
    let look = cx.new(|_| Look::open(path));
    cx.set_global(LookGlobal(look.clone()));
    look
}

impl Look {
    pub fn open(path: Option<PathBuf>) -> Look {
        let (data, note) = match &path {
            Some(p) => read(p),
            None => (LookData::default(), None),
        };
        Look { path, data, note }
    }

    /// Reads the file again, for an edit by hand.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        *self = Look::open(self.path.take());
        cx.notify();
    }

    /// Writes the data. A failed save keeps the change in memory and says why in `note`.
    fn save(&mut self) {
        let Some(path) = self.path.clone() else {
            return;
        };
        self.note = write(&path, &self.data).err();
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.save();
        cx.notify();
    }

    pub fn set_product_label(&mut self, key: &str, label: &str, cx: &mut Context<Self>) {
        let label = clean_label(label);
        style_of(&mut self.data.products, key, |s| s.label = label);
        self.changed(cx);
    }

    pub fn set_product_hue(&mut self, key: &str, hue: Option<Hue>, cx: &mut Context<Self>) {
        style_of(&mut self.data.products, key, |s| s.hue = hue);
        self.changed(cx);
    }

    pub fn set_pane_label(&mut self, key: &str, label: &str, cx: &mut Context<Self>) {
        let label = clean_label(label);
        style_of(&mut self.data.panes, key, |s| s.label = label);
        self.changed(cx);
    }

    pub fn set_pane_hue(&mut self, key: &str, hue: Option<Hue>, cx: &mut Context<Self>) {
        style_of(&mut self.data.panes, key, |s| s.hue = hue);
        self.changed(cx);
    }

    /// Puts a product into the group `name` which this call makes when it is new.
    /// An empty name takes the product out of its group.
    pub fn move_product(&mut self, id: &str, name: &str, cx: &mut Context<Self>) {
        for g in &mut self.data.groups {
            g.products.retain(|p| p != id);
        }
        if let Some(name) = clean_label(name) {
            let at = self.data.groups.iter().position(|g| g.name == name);
            let at = at.unwrap_or_else(|| {
                self.data.groups.push(Group {
                    name,
                    hue: None,
                    collapsed: false,
                    products: Vec::new(),
                });
                self.data.groups.len() - 1
            });
            self.data.groups[at].products.push(id.to_string());
        }
        self.changed(cx);
    }

    fn group_mut(&mut self, name: &str) -> Option<&mut Group> {
        self.data.groups.iter_mut().find(|g| g.name == name)
    }

    pub fn toggle_group(&mut self, name: &str, cx: &mut Context<Self>) {
        if let Some(g) = self.group_mut(name) {
            g.collapsed = !g.collapsed;
            self.changed(cx);
        }
    }

    pub fn set_group_hue(&mut self, name: &str, hue: Option<Hue>, cx: &mut Context<Self>) {
        if let Some(g) = self.group_mut(name) {
            g.hue = hue;
            self.changed(cx);
        }
    }

    /// Renames a group. Returns false when the new name is empty or another group
    /// has it.
    pub fn rename_group(&mut self, from: &str, to: &str, cx: &mut Context<Self>) -> bool {
        let Some(to) = clean_label(to) else {
            return false;
        };
        if to != from && self.data.group_names().contains(&to.as_str()) {
            return false;
        }
        match self.group_mut(from) {
            Some(g) => g.name = to,
            None => return false,
        }
        self.changed(cx);
        true
    }

    /// Removes a group and keeps its products.
    pub fn remove_group(&mut self, name: &str, cx: &mut Context<Self>) {
        self.data.groups.retain(|g| g.name != name);
        self.changed(cx);
    }

    /// Moves a group to place `to` among the groups.
    #[cfg_attr(not(test), allow(dead_code))] // no menu entry moves a group yet
    pub fn move_group(&mut self, name: &str, to: usize, cx: &mut Context<Self>) {
        let Some(from) = self.data.groups.iter().position(|g| g.name == name) else {
            return;
        };
        let to = to.min(self.data.groups.len() - 1);
        if from == to {
            return;
        }
        let group = self.data.groups.remove(from);
        self.data.groups.insert(to, group);
        self.changed(cx);
    }

    /// Drops the pane entries of terminals that the core no longer knows. `known` is the set
    /// of its terminals. Returns the number of entries dropped.
    pub fn prune_panes(&mut self, known: &BTreeSet<String>, cx: &mut Context<Self>) -> usize {
        let before = self.data.panes.len();
        self.data.panes.retain(|k, _| known.contains(k));
        let dropped = before - self.data.panes.len();
        if dropped > 0 {
            self.changed(cx);
        }
        dropped
    }
}

fn style_of(map: &mut BTreeMap<String, Style>, key: &str, f: impl FnOnce(&mut Style)) {
    let mut style = map.get(key).cloned().unwrap_or_default();
    f(&mut style);
    if style.is_empty() {
        map.remove(key);
    } else {
        map.insert(key.to_string(), style);
    }
}

/// The file in `path`, and one line for the owner when something in it cannot be used.
pub fn read(path: &Path) -> (LookData, Option<String>) {
    match std::fs::read_to_string(path) {
        Ok(text) => parse(&text, path),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (LookData::default(), None),
        Err(e) => (
            LookData::default(),
            Some(format!("{} cannot be read: {e}.", path.display())),
        ),
    }
}

fn parse(text: &str, path: &Path) -> (LookData, Option<String>) {
    let doc: DocumentMut = match text.parse() {
        Ok(d) => d,
        Err(e) => {
            let e: toml_edit::TomlError = e;
            return (
                LookData::default(),
                Some(format!(
                    "{} does not parse: {}. Labels, colors and groups stay off until you fix it.",
                    path.display(),
                    e.message()
                )),
            );
        }
    };
    let mut problems = Vec::new();
    let mut data = LookData {
        products: styles(doc.get("products"), "products", &mut problems),
        panes: styles(doc.get("panes"), "panes", &mut problems),
        ..LookData::default()
    };
    if let Some(groups) = doc.get("groups").and_then(Item::as_array_of_tables) {
        for t in groups.iter().filter(|t| !t.contains_key("host")) {
            let Some(name) = t.get("name").and_then(Item::as_str).and_then(clean_label) else {
                problems.push("a group has no name.".into());
                continue;
            };
            data.groups.push(Group {
                hue: hue_of(t, &format!("group {name}"), &mut problems),
                collapsed: t.get("collapsed").and_then(Item::as_bool).unwrap_or(false),
                products: t
                    .get("products")
                    .and_then(Item::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(|v| v.as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_default(),
                name,
            });
        }
    }
    let note = (!problems.is_empty()).then(|| {
        format!(
            "{}: {} The app skips each of these.",
            path.display(),
            problems.join(" ")
        )
    });
    (data, note)
}

fn hue_of(t: &Table, what: &str, problems: &mut Vec<String>) -> Option<Hue> {
    let word = t.get("color")?.as_str();
    match word.map(|w| (w, Hue::from_key(w))) {
        Some((_, Some(h))) => Some(h),
        Some((w, None)) => {
            problems.push(format!("{what}: color \"{w}\" is not one of the 8 colors."));
            None
        }
        None => {
            problems.push(format!("{what}: color must be text."));
            None
        }
    }
}

fn styles(item: Option<&Item>, table: &str, problems: &mut Vec<String>) -> BTreeMap<String, Style> {
    let mut out = BTreeMap::new();
    let Some(t) = item.and_then(Item::as_table_like) else {
        return out;
    };
    for (k, v) in t.iter().filter(|(k, _)| !of_removed_host(k)) {
        let Some(entry) = v.as_table_like() else {
            continue;
        };
        let hue = entry.get("color").and_then(|c| match c.as_str() {
            Some(w) => match Hue::from_key(w) {
                Some(h) => Some(h),
                None => {
                    problems.push(format!(
                        "{table}.{k}: color \"{w}\" is not one of the 8 colors."
                    ));
                    None
                }
            },
            None => None,
        });
        let style = Style {
            label: entry
                .get("label")
                .and_then(Item::as_str)
                .and_then(clean_label),
            hue,
        };
        if !style.is_empty() {
            out.insert(k.to_string(), style);
        }
    }
    out
}

/// Writes `data` into the file in place: the known keys change, the rest stays.
fn write(path: &Path, data: &LookData) -> Result<(), String> {
    crate::keys::edit(path, |doc| {
        sync_styles(doc, "products", &data.products)?;
        sync_styles(doc, "panes", &data.panes)?;
        sync_groups(doc, &data.groups)
    })
}

fn sync_styles(
    doc: &mut DocumentMut,
    name: &str,
    styles: &BTreeMap<String, Style>,
) -> Result<(), String> {
    if styles.is_empty() && !doc.contains_key(name) {
        return Ok(());
    }
    let root = doc
        .entry(name)
        .or_insert_with(|| Item::Table(implicit()))
        .as_table_like_mut()
        .ok_or_else(|| format!("`{name}` in look.toml is not a table. Fix it by hand first."))?;
    // An entry that the data no longer holds loses its two keys. It goes when nothing else is in it.
    let stale: Vec<String> = root
        .iter()
        .filter(|(k, _)| !styles.contains_key(*k) && !of_removed_host(k))
        .map(|(k, _)| k.to_string())
        .collect();
    for k in stale {
        let empty = match root.get_mut(&k).and_then(Item::as_table_like_mut) {
            Some(t) => {
                t.remove("label");
                t.remove("color");
                t.is_empty()
            }
            None => false,
        };
        if empty {
            root.remove(&k);
        }
    }
    for (k, s) in styles {
        if !root.contains_key(k) {
            root.insert(k, Item::Table(Table::new()));
        }
        let Some(t) = root.get_mut(k).and_then(Item::as_table_like_mut) else {
            continue;
        };
        match &s.label {
            Some(l) => {
                t.insert("label", value(l.as_str()));
            }
            None => {
                t.remove("label");
            }
        }
        match s.hue {
            Some(h) => {
                t.insert("color", value(h.key()));
            }
            None => {
                t.remove("color");
            }
        }
    }
    if root.is_empty() {
        doc.remove(name);
    }
    Ok(())
}

/// A table with no header of its own, so `[products.demo]` stays the form of the file.
fn implicit() -> Table {
    let mut t = Table::new();
    t.set_implicit(true);
    t
}

fn sync_groups(doc: &mut DocumentMut, groups: &[Group]) -> Result<(), String> {
    let old: Vec<Table> = match doc.get("groups") {
        None => Vec::new(),
        Some(i) => i
            .as_array_of_tables()
            .ok_or("`groups` in look.toml is not a list of tables. Fix it by hand first.")?
            .iter()
            .cloned()
            .collect(),
    };
    if groups.is_empty() && old.is_empty() {
        return Ok(());
    }
    let mut out = ArrayOfTables::new();
    for g in groups {
        // A group that the file has already keeps its unknown keys.
        let mut t = old
            .iter()
            .find(|t| {
                !t.contains_key("host")
                    && t.get("name").and_then(Item::as_str) == Some(g.name.as_str())
            })
            .cloned()
            .unwrap_or_default();
        t.insert("name", value(g.name.as_str()));
        match g.hue {
            Some(h) => {
                t.insert("color", value(h.key()));
            }
            None => {
                t.remove("color");
            }
        }
        t.insert("collapsed", value(g.collapsed));
        let mut ids = Array::new();
        for p in &g.products {
            ids.push(p.as_str());
        }
        t.insert("products", value(ids));
        out.push(t);
    }
    // The groups of an SSH host, from a file of version 0.2.0, stay as they are.
    for t in old.iter().filter(|t| t.contains_key("host")) {
        out.push(t.clone());
    }
    if out.is_empty() {
        doc.remove("groups");
    } else {
        doc.insert("groups", Item::ArrayOfTables(out));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    fn tempdir(name: &str) -> PathBuf {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("agentsi-look-{name}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn product(id: &str) -> ProductInfo {
        ProductInfo {
            id: id.into(),
            name: id.into(),
            path: None,
            archived: false,
        }
    }

    fn open(file: &Path, cx: &mut TestAppContext) -> Entity<Look> {
        let file = file.to_path_buf();
        cx.new(move |_| Look::open(Some(file)))
    }

    #[test]
    fn a_label_is_trimmed_cut_to_40_characters_and_empty_means_none() {
        assert_eq!(clean_label("  api  ").as_deref(), Some("api"));
        assert_eq!(clean_label("   "), None);
        let long = "x".repeat(60);
        assert_eq!(clean_label(&long).unwrap().chars().count(), LABEL_MAX);
        assert_eq!(
            clean_label("é".repeat(50).as_str())
                .unwrap()
                .chars()
                .count(),
            40
        );
    }

    #[test]
    fn a_file_is_read_into_labels_colors_and_groups() {
        let text = r#"
            [products.demo]
            label = "api"
            color = "teal"

            [products."@studio/demo"]
            color = "violet"

            [panes.t1-a]
            label = "build"

            [[groups]]
            name = "Work"
            color = "sky"
            collapsed = true
            products = ["demo", "other"]

            [[groups]]
            host = "studio"
            name = "Remote"
            products = ["demo"]
        "#;
        let (data, note) = parse(text, Path::new("look.toml"));
        assert_eq!(note, None);
        assert_eq!(
            data.product("demo"),
            Style {
                label: Some("api".into()),
                hue: Some(Hue::Teal)
            }
        );
        assert_eq!(data.products.len(), 1, "the entry of the host is not read");
        assert_eq!(data.pane("t1-a").label.as_deref(), Some("build"));
        assert_eq!(data.groups.len(), 1, "the group of the host is not read");
        assert!(data.groups[0].collapsed);
        assert_eq!(data.group_of("other"), Some("Work"));
    }

    #[test]
    fn a_bad_color_is_skipped_with_one_note_and_the_rest_stays() {
        let (data, note) = parse(
            "[products.a]\nlabel = \"x\"\ncolor = \"mauve\"\n[products.b]\ncolor = \"rose\"\n",
            Path::new("look.toml"),
        );
        assert_eq!(data.product("a").label.as_deref(), Some("x"));
        assert_eq!(data.product("a").hue, None);
        assert_eq!(data.product("b").hue, Some(Hue::Rose));
        let note = note.unwrap();
        assert!(note.contains("mauve"), "{note}");
        assert_eq!(note.lines().count(), 1);
    }

    #[test]
    fn the_sidebar_order_puts_the_products_with_no_group_first() {
        let mut data = LookData::default();
        data.groups.push(Group {
            name: "Work".into(),
            hue: Some(Hue::Sky),
            collapsed: false,
            products: vec!["c".into(), "gone".into(), "a".into()],
        });
        data.groups.push(Group {
            name: "Dup".into(),
            hue: None,
            collapsed: false,
            products: vec!["a".into()],
        });
        let ps = [product("a"), product("b"), product("c"), product("d")];
        let arranged = data.arrange(&ps);
        assert_eq!(arranged.top, [1, 3]);
        assert_eq!(arranged.groups[0].members, [2, 0]);
        assert!(
            arranged.groups[1].members.is_empty(),
            "a product stays in its first group"
        );
        assert_eq!(arranged.flat(), [1, 3, 2, 0]);
    }

    #[gpui::test]
    fn each_change_is_saved_and_reads_back_with_the_unknown_entries_kept(cx: &mut TestAppContext) {
        let file = tempdir("save").join("look.toml");
        std::fs::write(
            &file,
            "# my notes\ntheme = \"night\"\n\n[products.demo]\nmood = \"calm\"\n\n[future]\nx = 1\n",
        )
        .unwrap();
        let look = open(&file, cx);
        look.update(cx, |l, cx| {
            l.set_product_label("demo", "api", cx);
            l.set_product_hue("demo", Some(Hue::Teal), cx);
            l.set_pane_label("t1-a", "build", cx);
            l.set_pane_hue("t1-a", Some(Hue::Pink), cx);
            l.move_product("demo", "Work", cx);
            l.toggle_group("Work", cx);
        });
        let text = std::fs::read_to_string(&file).unwrap();
        for kept in [
            "# my notes",
            "theme = \"night\"",
            "mood = \"calm\"",
            "[future]",
            "x = 1",
        ] {
            assert!(text.contains(kept), "{kept} is lost:\n{text}");
        }
        let (data, note) = read(&file);
        assert_eq!(note, None);
        assert_eq!(data, look.read_with(cx, |l, _| l.data.clone()));
        assert_eq!(data.product("demo").label.as_deref(), Some("api"));
        assert_eq!(data.pane("t1-a").hue, Some(Hue::Pink));
        assert!(data.groups[0].collapsed);
        // Clearing a label and a color drops the entry but keeps the unknown key beside them.
        look.update(cx, |l, cx| {
            l.set_product_label("demo", "", cx);
            l.set_product_hue("demo", None, cx);
        });
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("mood = \"calm\""), "{text}");
        assert!(!text.contains("label = \"api\""), "{text}");
    }

    #[gpui::test]
    fn a_gone_terminal_loses_its_entry_at_start_and_an_unknown_entry_stays(
        cx: &mut TestAppContext,
    ) {
        let file = tempdir("prune").join("look.toml");
        std::fs::write(
            &file,
            "mystery = [1, 2]\n\n[panes.t1-old]\nlabel = \"gone\"\n\n[panes.t2-run]\nlabel = \"kept\"\n\n[panes.\"@studio/t3-x\"]\ncolor = \"rose\"\n\n[panes.\"@laptop/t4-x\"]\ncolor = \"rose\"\n",
        )
        .unwrap();
        let look = open(&file, cx);
        let local = BTreeSet::from(["t2-run".to_string()]);
        let dropped = look.update(cx, |l, cx| l.prune_panes(&local, cx));
        assert_eq!(dropped, 1);
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("mystery = [1, 2]"), "{text}");
        assert!(!text.contains("t1-old"), "{text}");
        assert!(
            text.contains("@studio/t3-x") && text.contains("@laptop/t4-x"),
            "the entries of a host stay in the file: {text}"
        );
        let (data, _) = read(&file);
        assert_eq!(data.pane("t2-run").label.as_deref(), Some("kept"));
    }

    #[gpui::test]
    fn a_file_that_does_not_parse_is_not_overwritten(cx: &mut TestAppContext) {
        let file = tempdir("broken").join("look.toml");
        std::fs::write(&file, "[products\nlabel = =").unwrap();
        let look = open(&file, cx);
        assert!(
            look.read_with(cx, |l, _| l.note.clone())
                .unwrap()
                .contains("does not parse")
        );
        look.update(cx, |l, cx| l.set_product_label("demo", "api", cx));
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "[products\nlabel = ="
        );
        assert!(look.read_with(cx, |l, _| l.note.clone()).is_some());
        // The change still shows in the window.
        assert_eq!(
            look.read_with(cx, |l, _| l.data.product("demo").label),
            Some("api".into())
        );
    }

    #[gpui::test]
    fn groups_rename_reorder_collapse_and_go_while_their_products_stay(cx: &mut TestAppContext) {
        let file = tempdir("groups").join("look.toml");
        let look = open(&file, cx);
        look.update(cx, |l, cx| {
            l.move_product("a", "One", cx);
            l.move_product("b", "Two", cx);
            l.move_product("c", "Two", cx);
        });
        let names = |cx: &mut TestAppContext| {
            look.read_with(cx, |l, _| {
                l.data
                    .group_names()
                    .into_iter()
                    .map(String::from)
                    .collect::<Vec<_>>()
            })
        };
        assert_eq!(names(cx), ["One", "Two"]);
        look.update(cx, |l, cx| l.move_group("Two", 0, cx));
        assert_eq!(names(cx), ["Two", "One"]);
        assert!(look.update(cx, |l, cx| l.rename_group("Two", "Ops", cx)));
        assert!(!look.update(cx, |l, cx| l.rename_group("Ops", "One", cx)));
        assert!(!look.update(cx, |l, cx| l.rename_group("Ops", "  ", cx)));
        look.update(cx, |l, cx| l.set_group_hue("Ops", Some(Hue::Amber), cx));
        look.update(cx, |l, cx| l.remove_group("Ops", cx));
        assert_eq!(names(cx), ["One"]);
        // A product moves to the group of an empty name: out of every group.
        look.update(cx, |l, cx| l.move_product("a", "", cx));
        let (data, _) = read(&file);
        assert!(data.group_of("a").is_none());
        // "b" and "c" are no longer in a group: the products stay in the sidebar.
        let ps = [product("a"), product("b"), product("c")];
        assert_eq!(data.arrange(&ps).top, [0, 1, 2]);
    }
}
