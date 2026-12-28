//! The saved layout: the settings `layout.*`, one for each field of [`Layout`].
//!
//! It holds what the centre shows, the terminals of each project with their places, and the
//! detail. A terminal panel names its terminal id. At start, the app drops each panel whose
//! terminal the core does not know: a terminal id names one terminal of one core run, so a panel
//! of an earlier core never attaches to another program. The sidebar lists each terminal of the
//! core, so one with no panel here is not lost.
//!
//! [`read`] takes a layout of any version. It reads each field alone, so a value that this version
//! does not know costs only that field. Before version 5 a dock held screens too, and the panes,
//! pins and tab groups had fields. They go, and the terminals keep their places. The layout of
//! 0.2.0 can also name an SSH host, which the app no longer has.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use gpui_kit::component::dock::{DockAreaState, PanelInfo, PanelState};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::screens::ScreenSpec;
use crate::shelf::{Doc, LAYOUT};

/// The panel name of a terminal in the layout.
pub const TERMINAL_PANEL: &str = "terminal";
/// Version 5 dropped the panes, the pins and the tab groups, and moved the screens out of the
/// docks.
pub const VERSION: u32 = 5;
/// The key of the terminals of no project in `Layout::spaces`. A project id has no `@`, so it
/// cannot be this.
pub const NO_PROJECT: &str = "@home";

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Layout {
    pub version: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_product: Option<String>,
    /// The projects that the owner opened or closed in the sidebar, by id. A project that is not
    /// here is open.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub tree: BTreeMap<String, bool>,
    /// The order of the projects that the owner chose. A project that is not here comes after.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub order: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub centre: Option<CentreSave>,
    /// The terminals of each project, by its id or [`NO_PROJECT`].
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub spaces: BTreeMap<String, SpaceSave>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<DetailSave>,
    /// The owner closed the sidebar.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub sidebar_closed: bool,
    /// The id of the settings section that the owner opened last.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settings_section: Option<String>,
    /// The widths that the owner gave the screen columns, by `ScreenColumn::key`.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub columns: BTreeMap<String, f32>,
    /// The file tree hides the entries that git ignores.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub hide_ignored: bool,
    /// The targets that the owner opened last, newest first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub recent: Vec<RecentSave>,
    /// The notices about the data that the owner closed.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub seen_notices: Vec<String>,
    /// The version whose "What's new" the owner saw, or the first version of a new install.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seen_version: Option<String>,
}

/// What the centre shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CentreSave {
    /// The terminals of a project, by the key in `Layout::spaces`.
    Terminals {
        space: String,
    },
    Screen {
        screen: ScreenSpec,
    },
}

/// The terminals of one project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpaceSave {
    pub dock: DockAreaState,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DetailSave {
    #[serde(default)]
    pub open: bool,
    #[serde(default)]
    pub wide: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f32>,
    #[serde(
        default,
        deserialize_with = "or_none",
        skip_serializing_if = "Option::is_none"
    )]
    pub screen: Option<ScreenSpec>,
}

/// `None` for a screen of a later version.
fn or_none<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<ScreenSpec>, D::Error> {
    let value = Value::deserialize(d)?;
    Ok(ScreenSpec::deserialize(value).ok())
}

/// One recent target: a screen, a folder, a command, or a file of a project with its path from
/// the folder of the project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentSave {
    pub label: String,
    /// The id of the project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product: Option<String>,
    pub kind: String,
    pub target: String,
}

/// `$XDG_CONFIG_HOME`, else `~/.config`.
pub fn config_home() -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
}

/// The config folder of the app, `<config>/agentsi`.
pub fn dir() -> Option<PathBuf> {
    config_home().map(|c| c.join("agentsi"))
}

/// The field `key`, or its default when it is missing or does not read.
fn field<T: DeserializeOwned + Default>(values: &Map<String, Value>, key: &str) -> T {
    values
        .get(key)
        .and_then(|v| T::deserialize(v).ok())
        .unwrap_or_default()
}

/// The entries of the map `key` that read.
fn entries<T: DeserializeOwned>(values: &Map<String, Value>, key: &str) -> BTreeMap<String, T> {
    let Some(map) = values.get(key).and_then(Value::as_object) else {
        return BTreeMap::new();
    };
    map.iter()
        .filter(|(k, _)| !of_removed_host(k))
        .filter_map(|(k, v)| Some((k.clone(), T::deserialize(v).ok()?)))
        .collect()
}

/// The items of the list `key` that read.
fn items<T: DeserializeOwned>(values: &Map<String, Value>, key: &str) -> Vec<T> {
    let list = values.get(key).and_then(Value::as_array);
    list.into_iter()
        .flatten()
        .filter_map(|v| T::deserialize(v).ok())
        .collect()
}

/// The layout of `from`, or `None` when there is none.
pub fn read(from: &Doc) -> Option<Layout> {
    let values: Map<String, Value> = from
        .values()
        .into_iter()
        .map(|(k, v)| (k[LAYOUT.len() + 1..].to_string(), v))
        .collect();
    if values.is_empty() {
        return None;
    }
    let version = field(&values, "version");
    let mut spaces: BTreeMap<String, SpaceSave> = entries(&values, "spaces");
    for space in spaces.values_mut() {
        retain(&mut space.dock.center, &mut |leaf| {
            let host = match &leaf.info {
                PanelInfo::Panel(v) => v.get("host").is_some_and(Value::is_string),
                _ => false,
            };
            leaf.panel_name == TERMINAL_PANEL && !host
        });
    }
    spaces.retain(|_, s| holds_a_panel(&s.dock.center));
    // The active project was on a host: the restore takes the first project.
    let on_host = field::<Option<String>>(&values, "active_host").is_some();
    let mut centre: Option<CentreSave> = field(&values, "centre");
    if version < VERSION {
        centre = field::<Option<String>>(&values, "shown")
            .filter(|space| spaces.contains_key(space))
            .map(|space| CentreSave::Terminals { space });
    }
    Some(Layout {
        version,
        active_product: field::<Option<String>>(&values, "active_product").filter(|_| !on_host),
        tree: entries(&values, "tree"),
        order: items(&values, "order"),
        centre,
        spaces,
        detail: field(&values, "detail"),
        sidebar_closed: field(&values, "sidebar_closed"),
        settings_section: field(&values, "settings_section"),
        columns: entries(&values, "columns"),
        hide_ignored: field(&values, "hide_ignored"),
        recent: items::<RecentSave>(&values, "recent")
            .into_iter()
            .filter(|r| !r.product.as_deref().is_some_and(of_removed_host))
            .collect(),
        seen_notices: items(&values, "seen_notices"),
        seen_version: field(&values, "seen_version"),
    })
}

/// True for the key that version 0.2.0 gave a project or a terminal of an SSH host, `@host/id`.
fn of_removed_host(key: &str) -> bool {
    key.starts_with('@') && key.contains('/')
}

/// Saves the layout. The core changes the fields that differ in one step, and drops the fields of
/// an earlier version.
pub fn write(to: &Doc, layout: &Layout) -> Result<(), String> {
    let Value::Object(fields) = serde_json::to_value(layout).map_err(|e| e.to_string())? else {
        return Err("the layout is not an object".into());
    };
    to.save(
        fields
            .into_iter()
            .map(|(k, v)| (format!("{LAYOUT}.{k}"), v))
            .collect(),
    )
}

/// The info of a terminal panel.
pub fn terminal_info(id: &str) -> PanelInfo {
    PanelInfo::panel(serde_json::json!({ "terminal": id }))
}

/// The terminal id of a terminal panel.
pub fn terminal_of(state: &PanelState) -> Option<&str> {
    if state.panel_name != TERMINAL_PANEL {
        return None;
    }
    match &state.info {
        PanelInfo::Panel(v) => v.get("terminal")?.as_str(),
        _ => None,
    }
}

/// Removes each terminal panel whose id `known` does not list, and each container that
/// becomes empty. Returns the removed terminal ids, in the order of the file.
pub fn prune(dock: &mut DockAreaState, known: &BTreeSet<String>) -> Vec<String> {
    let mut dropped = Vec::new();
    retain(&mut dock.center, &mut |leaf| match terminal_of(leaf) {
        Some(id) if known.contains(id) => true,
        Some(id) => {
            dropped.push(id.to_string());
            false
        }
        None => false,
    });
    dropped
}

pub fn holds_a_panel(node: &PanelState) -> bool {
    matches!(node.info, PanelInfo::Panel(_)) || node.children.iter().any(holds_a_panel)
}

/// Keeps the panels for which `keep` is true, and the containers that still hold one. The panel
/// on screen of a zone falls back to the one before it. Returns false when `node` itself must go.
fn retain(node: &mut PanelState, keep: &mut dyn FnMut(&PanelState) -> bool) -> bool {
    if matches!(node.info, PanelInfo::Panel(_)) {
        return keep(node);
    }
    match &mut node.info {
        PanelInfo::Stack { sizes, .. } => {
            let mut kept = Vec::new();
            let mut kept_sizes = Vec::new();
            for (i, mut child) in std::mem::take(&mut node.children).into_iter().enumerate() {
                if retain(&mut child, keep) {
                    kept.push(child);
                    if let Some(s) = sizes.get(i) {
                        kept_sizes.push(*s);
                    }
                }
            }
            *sizes = kept_sizes;
            node.children = kept;
        }
        PanelInfo::Tabs { active_index } => {
            let active = *active_index;
            let mut kept = Vec::new();
            let mut new_active = 0;
            for (i, mut child) in std::mem::take(&mut node.children).into_iter().enumerate() {
                if retain(&mut child, keep) {
                    if i <= active {
                        new_active = kept.len();
                    }
                    kept.push(child);
                }
            }
            *active_index = new_active;
            node.children = kept;
        }
        PanelInfo::Panel(_) => {}
    }
    !node.children.is_empty()
}

/// Each terminal id in the layout, in the order of the file.
#[cfg(test)]
pub fn terminals(dock: &DockAreaState) -> Vec<String> {
    fn walk(node: &PanelState, out: &mut Vec<String>) {
        if let Some(id) = terminal_of(node) {
            out.push(id.to_string());
        }
        for c in &node.children {
            walk(c, out);
        }
    }
    let mut out = Vec::new();
    walk(&dock.center, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{Axis, Pixels};
    use serde_json::json;

    fn term(id: &str) -> PanelState {
        PanelState {
            panel_name: TERMINAL_PANEL.into(),
            children: vec![],
            info: terminal_info(id),
        }
    }

    fn zone(active: usize, children: Vec<PanelState>) -> PanelState {
        PanelState {
            panel_name: "TabPanel".into(),
            children,
            info: PanelInfo::tabs(active),
        }
    }

    fn row(sizes: &[f32], children: Vec<PanelState>) -> PanelState {
        let sizes = sizes.iter().map(|s| Pixels::from(*s)).collect();
        PanelState {
            panel_name: "StackPanel".into(),
            children,
            info: PanelInfo::stack(sizes, Axis::Horizontal),
        }
    }

    fn dock(center: PanelState) -> DockAreaState {
        DockAreaState {
            version: None,
            center,
            ..Default::default()
        }
    }

    fn known(ids: &[&str]) -> BTreeSet<String> {
        ids.iter().map(|s| s.to_string()).collect()
    }

    fn doc(values: Value) -> Doc {
        let dir = std::env::temp_dir().join(format!(
            "agentsi-layout-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("layout.json");
        std::fs::write(&path, values.to_string()).unwrap();
        Doc::file(&path)
    }

    #[test]
    fn a_terminal_that_the_core_does_not_know_goes_and_the_others_keep_their_places() {
        let mut d = dock(row(
            &[100., 200., 300.],
            vec![
                zone(1, vec![term("t1-old"), term("t2-run")]),
                zone(0, vec![term("t3-old")]),
                zone(0, vec![term("t4-run")]),
            ],
        ));
        assert_eq!(
            prune(&mut d, &known(&["t2-run", "t4-run"])),
            ["t1-old", "t3-old"]
        );
        assert_eq!(terminals(&d), ["t2-run", "t4-run"]);
        assert_eq!(
            d.center.info.sizes().unwrap(),
            &vec![Pixels::from(100.), Pixels::from(300.)]
        );
        assert_eq!(d.center.children[0].info.active_index(), Some(0));
    }

    #[test]
    fn a_layout_reads_back_as_it_was_written() {
        let layout = Layout {
            version: VERSION,
            active_product: Some("lumen".into()),
            tree: [("lumen".to_string(), false)].into(),
            order: vec!["orchard".into(), "lumen".into()],
            centre: Some(CentreSave::Screen {
                screen: ScreenSpec::chat("lumen", "t-1"),
            }),
            spaces: [(
                "lumen".to_string(),
                SpaceSave {
                    dock: dock(zone(0, vec![term("t1-a")])),
                },
            )]
            .into(),
            detail: Some(DetailSave {
                open: true,
                wide: false,
                width: Some(512.),
                screen: Some(ScreenSpec::git("lumen")),
            }),
            sidebar_closed: true,
            settings_section: Some("voice".into()),
            columns: [("a".to_string(), 200.)].into(),
            hide_ignored: true,
            recent: vec![RecentSave {
                label: "Git".into(),
                product: Some("lumen".into()),
                kind: "screen".into(),
                target: "git".into(),
            }],
            seen_notices: vec!["One old file was not read.".into()],
            seen_version: Some("0.3.0".into()),
        };
        let d = doc(json!({}));
        write(&d, &layout).unwrap();
        assert_eq!(read(&d), Some(layout));
        assert_eq!(read(&doc(json!({}))), None);
    }

    /// A layout of 0.2.0: version 4, with screens in the docks, panes, pins, groups and a host.
    fn old() -> Value {
        let screen = |kind: &str| json!({"panel_name": "screen", "children": [], "info": {"panel": {"kind": kind, "product": "lumen"}}});
        let term = |id: &str| json!({"panel_name": "terminal", "children": [], "info": {"panel": {"terminal": id}}});
        let on_host = json!({"panel_name": "terminal", "children": [], "info": {"panel": {"terminal": "t9", "host": "box"}}});
        json!({
            "version": 4, "active_product": "lumen", "shown": "lumen",
            "tree": {"lumen": true, "orchard": false, "@box/far": true},
            "spaces": {
                "lumen": {"dock": {"version": 1, "center": {
                    "panel_name": "StackPanel", "info": {"stack": {"sizes": [300.0, 500.0], "axis": 0}},
                    "children": [
                        {"panel_name": "TabPanel", "info": {"tabs": {"active_index": 1}}, "children": [screen("desk"), term("t1-a")]},
                        {"panel_name": "TabPanel", "info": {"tabs": {"active_index": 0}}, "children": [term("t2-a"), on_host]},
                    ]}},
                    "tab_groups": [{"name": "Work", "color": "red", "tabs": ["terminal:{}"]}]},
                "@home": {"dock": {"version": 1, "center": {"panel_name": "TabPanel", "info": {"tabs": {"active_index": 0}}, "children": [screen("settings")]}}},
                "@box/far": {"dock": {"version": 1, "center": term("t8")}},
            },
            "panes": {"left": ["products"], "folders": {"lumen": []}},
            "pinned": ["t1-a"], "settings_section": "owner", "hide_ignored": true,
            "recent": [{"label": "x", "product": "@box/far", "kind": "git", "target": ""}],
        })
    }

    #[test]
    fn a_layout_of_version_4_opens_with_its_projects_and_its_terminals() {
        let l = read(&doc(old())).unwrap();
        assert_eq!(l.active_product.as_deref(), Some("lumen"));
        assert_eq!(
            l.tree,
            [("lumen".to_string(), true), ("orchard".to_string(), false)].into()
        );
        assert_eq!(l.spaces.keys().collect::<Vec<_>>(), ["lumen"]);
        let dock = &l.spaces["lumen"].dock;
        assert_eq!(terminals(dock), ["t1-a", "t2-a"], "both zones stay");
        assert_eq!(dock.center.children.len(), 2);
        assert_eq!(
            l.centre,
            Some(CentreSave::Terminals {
                space: "lumen".into()
            })
        );
        assert!(l.hide_ignored && l.recent.is_empty());
    }

    #[test]
    fn a_value_that_does_not_read_costs_only_its_field() {
        let mut v = old();
        v["version"] = json!(99);
        v["tree"] = json!({"lumen": "half", "orchard": false});
        v["centre"] = json!({"kind": "hologram", "of": 3});
        v["detail"] = json!("open");
        v["columns"] = json!([1, 2]);
        v["spaces"]["orchard"] = json!({"dock": {"center": {"info": {"ring": 1}}}});
        v["future"] = json!({"a": 1});
        let l = read(&doc(v)).unwrap();
        assert_eq!(l.tree, [("orchard".to_string(), false)].into());
        assert_eq!((l.centre, l.detail), (None, None));
        assert_eq!(terminals(&l.spaces["lumen"].dock), ["t1-a", "t2-a"]);
        assert_eq!(l.active_product.as_deref(), Some("lumen"));
        // A screen of a later version is no screen, and the rest of the detail stays.
        let l = read(&doc(
            json!({"version": 5, "detail": {"open": true, "width": 500.0,
            "screen": {"kind": "hologram", "product": "lumen"}}}),
        ))
        .unwrap();
        let detail = l.detail.unwrap();
        assert_eq!(
            (detail.open, detail.width, detail.screen),
            (true, Some(500.), None)
        );
    }
}
