//! The saved layout: `<config>/agentsi/layout.json`.
//!
//! The file holds one dock of `gpui-component` for each space, and the active product. A
//! space is the dock of one product, or "Home" (`HOME`) for the tabs of no product. A terminal
//! panel names its terminal id. `pinned` lists the pinned terminals of every space, in pin order.
//! At start, the app drops each panel and each pin whose terminal the core does not know: a terminal id names one terminal of one core run, so a panel
//! of an earlier core never attaches to another program.
//!
//! A panel of an SSH host also names the host. The host may be off at start, so such a
//! panel stays, unless `hosts.toml` no longer lists the host.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use gpui_kit::component::dock::{DockAreaState, PanelInfo, PanelState};
use serde::{Deserialize, Serialize};

/// The panel name of a terminal pane in the layout file.
pub const TERMINAL_PANEL: &str = "terminal";
/// The panel name of a screen of a product, for example the front desk.
pub const SCREEN_PANEL: &str = "screen";
/// The version of the file. Version 2 added `tab_groups`, version 3 `spaces`, version 4 the pane
/// stacks, the bottom column and the folders. A file of an older version goes to [`BACKUP`],
/// and the app starts from the default layout. A file of a newer version is not read.
pub const VERSION: u32 = 4;
/// The oldest version that still reads.
const OLDEST: u32 = 4;
/// The name of the backup of a file of an older version, next to the file.
pub const BACKUP: &str = "layout.v3.json.bak";
/// The key of the space "Home" in `Layout::spaces`. A product key (`look::key`) never starts
/// with `@` unless a `/` follows the host, so it cannot be this.
pub const HOME: &str = "@home";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    pub version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_product: Option<String>,
    /// The host of the active product. With none, the product is on this device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_host: Option<String>,
    /// The products that the owner opened or closed in the sidebar tree, by `look::key`. A
    /// product that is not here is open. A file from before the tree has none.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tree: BTreeMap<String, bool>,
    /// The space on screen, by its key in `spaces`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shown: Option<String>,
    /// The dock and the tab groups of each space, by `look::key` of its product or [`HOME`].
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub spaces: BTreeMap<String, SpaceSave>,
    /// The id of the settings section that the owner opened last. A file from before the
    /// sections has none, so no version bump.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings_section: Option<String>,
    /// The stacks, the column sizes and the open state of the panes, and the folders.
    #[serde(
        default,
        deserialize_with = "crate::panes::read_saved",
        skip_serializing_if = "Option::is_none"
    )]
    pub panes: Option<crate::panes::PanesSave>,
    /// The widths that the owner gave the screen columns, by `ScreenColumn::key`. A file from
    /// before the screen columns has none, so no version bump.
    #[serde(
        default,
        deserialize_with = "crate::columns::read_saved",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub columns: BTreeMap<String, f32>,
    /// The file tree hides the entries that git ignores.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hide_ignored: bool,
    /// The targets that the owner opened last, newest first. A file from before the palette
    /// sources has none, so no version bump.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recent: Vec<RecentSave>,
    /// The pinned terminals of every space, by terminal id, in pin order. A file from before
    /// the global pin has none, so no version bump.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pinned: Vec<String>,
}

/// One space in the file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpaceSave {
    pub dock: DockAreaState,
    /// The tab groups. The dock keeps the order of the tabs, and a group names its tabs by
    /// `panel_key`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tab_groups: Vec<TabGroupSave>,
}

/// One recent target: the keys of a favorite of `favorites.toml`, and the kind `file` for a
/// file of a product, with its path from the folder of the product as the target.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentSave {
    pub label: String,
    /// `look::key` of the product. Absent: Home.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product: Option<String>,
    pub kind: String,
    pub target: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
}

/// One tab group in the file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TabGroupSave {
    pub name: String,
    /// `Hue::key` of the color, if the group has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub collapsed: bool,
    /// The tabs of the group, in the order of the tab bar, by `panel_key`.
    pub tabs: Vec<String>,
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

/// `<config>/agentsi/layout.json`.
pub fn path() -> Option<PathBuf> {
    dir().map(|d| d.join("layout.json"))
}

/// The version of a file, read before the rest: an older file has fields of another shape.
#[derive(Deserialize)]
struct Versioned {
    version: u32,
}

/// The layout in `path`. A missing file gives `Ok(None)`. A file of an older version moves to
/// [`BACKUP`] with its bytes unchanged, and gives `Ok(None)`. A file that does not parse, or has
/// a newer version, is an error with the reason.
pub fn read(path: &Path) -> Result<Option<Layout>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
    };
    let parse_error = |e: serde_json::Error| format!("{} does not parse: {e}", path.display());
    let Versioned { version } = serde_json::from_str(&text).map_err(parse_error)?;
    if (1..OLDEST).contains(&version) {
        let backup = path.with_file_name(BACKUP);
        std::fs::rename(path, &backup).map_err(|e| {
            format!(
                "cannot move {} of version {version} to {}: {e}",
                path.display(),
                backup.display()
            )
        })?;
        return Ok(None);
    }
    if version != VERSION {
        return Err(format!(
            "{} has version {version}, not {VERSION}",
            path.display()
        ));
    }
    serde_json::from_str(&text).map(Some).map_err(parse_error)
}

/// Writes the layout through a temporary file, so a crash leaves the old file whole.
pub fn write(path: &Path, layout: &Layout) -> std::io::Result<()> {
    let text = serde_json::to_string_pretty(layout).map_err(std::io::Error::other)?;
    crate::atomic::write(path, &(text + "\n"))
}

/// The info of a terminal panel. `host` is its SSH host.
pub fn terminal_info(id: &str, host: Option<&str>) -> PanelInfo {
    let mut info = serde_json::json!({ "terminal": id });
    if let Some(h) = host {
        info["host"] = serde_json::json!(h);
    }
    PanelInfo::panel(info)
}

/// The SSH host of a panel, or `None` for a panel of this device.
pub fn host_of(state: &PanelState) -> Option<&str> {
    match &state.info {
        PanelInfo::Panel(v) => v.get("host")?.as_str(),
        _ => None,
    }
}

/// The key that names a panel in `SpaceSave::tab_groups`: the panel name and its info. A terminal
/// id or a screen names one panel, so the key does too. A container has no key.
pub fn panel_key(state: &PanelState) -> Option<String> {
    match &state.info {
        PanelInfo::Panel(v) => Some(format!("{}:{v}", state.panel_name)),
        _ => None,
    }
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

/// What the app knows at start, to check the panels of the file.
pub struct Known {
    /// The terminals of the core of this device.
    pub terminals: BTreeSet<String>,
    /// The SSH hosts of `hosts.toml`, or `None` when the file did not parse: then the app
    /// cannot tell which host left, and each panel of a host stays.
    pub hosts: Option<BTreeSet<String>>,
}

/// Removes each panel of a host that `known` does not list, each local terminal panel
/// whose id `known` does not list, and each container that becomes empty. Returns the
/// removed terminal ids and host names, in the order of the file.
pub fn prune(dock: &mut DockAreaState, known: &Known) -> Vec<String> {
    let mut dropped = Vec::new();
    prune_node(&mut dock.center, known, &mut dropped);
    dropped
}

/// Returns false when `node` itself must go.
fn prune_node(node: &mut PanelState, known: &Known, dropped: &mut Vec<String>) -> bool {
    retain(node, &mut |leaf| {
        if let Some(host) = host_of(leaf) {
            if known.hosts.as_ref().is_none_or(|h| h.contains(host)) {
                return true;
            }
            dropped.push(host.to_string());
            return false;
        }
        if leaf.panel_name != TERMINAL_PANEL {
            return true;
        }
        match terminal_of(leaf) {
            Some(id) if known.terminals.contains(id) => true,
            Some(id) => {
                dropped.push(id.to_string());
                false
            }
            None => false,
        }
    })
}

/// Keeps the panels for which `keep` is true, and the containers that still hold one. The tab on
/// screen of a bar falls back to the tab before it. Returns false when `node` itself must go.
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

/// The pinned terminals of `pinned` that `known` lists, in their order.
pub fn known_pins(pinned: Vec<String>, known: &Known) -> Vec<String> {
    pinned
        .into_iter()
        .filter(|id| known.terminals.contains(id))
        .collect()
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

    fn term(id: &str) -> PanelState {
        PanelState {
            panel_name: TERMINAL_PANEL.into(),
            children: vec![],
            info: terminal_info(id, None),
        }
    }

    fn screen() -> PanelState {
        PanelState {
            panel_name: SCREEN_PANEL.into(),
            children: vec![],
            info: PanelInfo::panel(serde_json::json!({"kind": "desk", "product": "demo"})),
        }
    }

    fn tabs(active: usize, children: Vec<PanelState>) -> PanelState {
        PanelState {
            panel_name: "TabPanel".into(),
            children,
            info: PanelInfo::tabs(active),
        }
    }

    fn known(ids: &[&str]) -> Known {
        Known {
            terminals: ids.iter().map(|s| s.to_string()).collect(),
            hosts: Some(BTreeSet::from(["studio".to_string()])),
        }
    }

    #[test]
    fn a_panel_of_a_known_host_stays_and_a_panel_of_a_lost_host_goes() {
        let panel = |info: serde_json::Value, name: &str| PanelState {
            panel_name: name.into(),
            children: vec![],
            info: PanelInfo::panel(info),
        };
        let mut node = tabs(
            0,
            vec![
                PanelState {
                    info: terminal_info("t1-a", Some("studio")),
                    ..term("t1-a")
                },
                PanelState {
                    info: terminal_info("t2-a", Some("laptop")),
                    ..term("t2-a")
                },
                panel(
                    serde_json::json!({"kind": "desk", "product": "demo", "host": "studio"}),
                    SCREEN_PANEL,
                ),
                panel(
                    serde_json::json!({"kind": "desk", "product": "demo", "host": "laptop"}),
                    SCREEN_PANEL,
                ),
            ],
        );
        let mut dropped = vec![];
        assert!(prune_node(&mut node, &known(&[]), &mut dropped));
        assert_eq!(dropped, ["laptop", "laptop"]);
        let hosts: Vec<_> = node.children.iter().map(host_of).collect();
        assert_eq!(hosts, [Some("studio"), Some("studio")]);
    }

    #[test]
    fn a_hosts_file_that_does_not_parse_drops_no_panel_of_a_host() {
        let mut node = tabs(
            0,
            vec![PanelState {
                info: terminal_info("t1-a", Some("laptop")),
                ..term("t1-a")
            }],
        );
        let unread = Known {
            hosts: None,
            ..known(&[])
        };
        let mut dropped = vec![];
        assert!(prune_node(&mut node, &unread, &mut dropped));
        assert!(dropped.is_empty());
    }

    #[test]
    fn panels_of_unknown_terminals_go_and_empty_containers_with_them() {
        let mut dock = DockAreaState {
            version: None,
            center: PanelState {
                panel_name: "StackPanel".into(),
                children: vec![
                    tabs(2, vec![screen(), term("t1-old"), term("t2-run")]),
                    tabs(0, vec![term("t3-old")]),
                    tabs(0, vec![term("t4-run")]),
                ],
                info: PanelInfo::stack(
                    vec![Pixels::from(100.), Pixels::from(200.), Pixels::from(300.)],
                    Axis::Horizontal,
                ),
            },
            ..Default::default()
        };
        let dropped = prune(&mut dock, &known(&["t2-run", "t4-run"]));
        assert_eq!(dropped, ["t1-old", "t3-old"]);
        assert_eq!(terminals(&dock), ["t2-run", "t4-run"]);
        let c = &dock.center;
        assert_eq!(c.children.len(), 2);
        assert_eq!(
            c.info.sizes().unwrap(),
            &vec![Pixels::from(100.), Pixels::from(300.)]
        );
        // The active tab was `t2-run`, now at index 1.
        assert_eq!(c.children[0].info.active_index(), Some(1));
    }

    #[test]
    fn the_active_tab_falls_back_to_the_tab_before_it() {
        let mut node = tabs(1, vec![term("t1-a"), term("t2-old"), term("t3-a")]);
        let mut dropped = vec![];
        assert!(prune_node(
            &mut node,
            &known(&["t1-a", "t3-a"]),
            &mut dropped
        ));
        assert_eq!(node.info.active_index(), Some(0));
    }

    fn space(center: PanelState, groups: Vec<TabGroupSave>) -> SpaceSave {
        SpaceSave {
            dock: DockAreaState {
                version: None,
                center,
                ..Default::default()
            },
            tab_groups: groups,
        }
    }

    #[test]
    fn the_file_round_trips_and_a_bad_file_is_an_error() {
        let dir = std::env::temp_dir().join(format!("agentsi-layout-{}", std::process::id()));
        let file = dir.join("agentsi").join("layout.json");
        assert_eq!(read(&file), Ok(None));
        let layout = Layout {
            version: VERSION,
            active_product: Some("demo".into()),
            active_host: Some("studio".into()),
            tree: BTreeMap::from([("demo".to_string(), false), ("@studio/x".to_string(), true)]),
            shown: Some("demo".into()),
            spaces: BTreeMap::from([
                (
                    "demo".to_string(),
                    space(
                        tabs(0, vec![term("t1-a")]),
                        vec![TabGroupSave {
                            name: "Build".into(),
                            color: Some("teal".into()),
                            collapsed: true,
                            tabs: vec![panel_key(&term("t1-a")).unwrap()],
                        }],
                    ),
                ),
                (HOME.to_string(), space(tabs(0, vec![term("t9-a")]), vec![])),
            ]),
            settings_section: Some("terminal".into()),
            panes: Some({
                let mut p = crate::panes::Panes::default();
                p.toggle(crate::panes::PaneKind::Alerts);
                p.set_size(crate::panes::Side::Right, 300., 1280.);
                p.save()
            }),
            columns: BTreeMap::from([("git-list".to_string(), 320.)]),
            hide_ignored: true,
            recent: vec![RecentSave {
                label: "main.rs".into(),
                product: Some("demo".into()),
                kind: "file".into(),
                target: "src/main.rs".into(),
                folder: None,
            }],
            pinned: vec!["t1-a".into()],
        };
        write(&file, &layout).unwrap();
        assert_eq!(read(&file), Ok(Some(layout.clone())));
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("\"spaces\"") && text.contains("\"tab_groups\""));
        assert!(text.contains("\"git-list\": 320.0"), "{text}");
        // A space with no group writes no `tab_groups` key.
        let mut bare = layout.clone();
        for s in bare.spaces.values_mut() {
            s.tab_groups.clear();
        }
        write(&file, &bare).unwrap();
        assert!(
            !std::fs::read_to_string(&file)
                .unwrap()
                .contains("tab_groups")
        );
        std::fs::write(&file, "{").unwrap();
        assert!(read(&file).unwrap_err().contains("does not parse"));
        std::fs::write(&file, r#"{"version": 9}"#).unwrap();
        assert!(read(&file).unwrap_err().contains("version 9"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_layout_of_version_3_moves_to_the_backup_and_the_app_takes_the_default_layout() {
        let dir = std::env::temp_dir().join(format!("agentsi-layout-v3-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (file, backup) = (dir.join("layout.json"), dir.join(BACKUP));
        for old in [
            r#"{"version": 3, "spaces": {}, "sidebar_mode": "files",
                "panes": {"panes": [{"pane": "files", "column": "left", "order": 0, "share": 1, "open": true}]}}"#,
            r#"{"version": 1, "dock": {"center": {"panel_name": "", "children": [], "info": {"panel": null}}}}"#,
        ] {
            let _ = std::fs::remove_file(&backup);
            std::fs::write(&file, old).unwrap();
            let read_back = read(&file).unwrap();
            assert_eq!(read_back, None, "the app starts from the default layout");
            assert!(!file.exists(), "the old file moved");
            assert_eq!(std::fs::read(&backup).unwrap(), old.as_bytes());
            let panes = crate::panes::Panes::load(read_back.and_then(|l| l.panes).as_ref());
            assert_eq!(panes, crate::panes::Panes::default());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_layout_of_version_4_with_stacks_in_both_columns_and_two_folders_round_trips() {
        use crate::panes::{Drop, FolderSave, PaneKind, Panes, Side};
        let dir = std::env::temp_dir().join(format!("agentsi-panes-{}", std::process::id()));
        let file = dir.join("layout.json");
        let mut panes = Panes::default();
        panes.toggle(PaneKind::Files);
        panes.toggle(PaneKind::Alerts);
        panes.move_to(PaneKind::Alerts, Drop::Join(PaneKind::Products));
        panes.move_to(
            PaneKind::Files,
            Drop::Split {
                side: Side::Right,
                before: None,
            },
        );
        panes.set_size(Side::Right, 300., 1280.);
        panes.set_size(Side::Left, 400., 1280.);
        let mut saved = panes.save();
        saved.folders.insert(
            "demo".into(),
            vec![
                FolderSave {
                    name: "Agents".into(),
                    open: true,
                    items: vec!["tab:t1-a".into(), "tab:t2-a".into()],
                },
                FolderSave {
                    name: "Old".into(),
                    open: false,
                    items: vec!["meeting:m1".into()],
                },
            ],
        );
        let layout = Layout {
            version: VERSION,
            panes: Some(saved.clone()),
            ..Layout::default()
        };
        write(&file, &layout).unwrap();
        let back = read(&file).unwrap().unwrap();
        assert_eq!(back, layout);
        let back_panes = back.panes.expect("the panes read");
        assert_eq!(back_panes.folders, saved.folders);
        let again = Panes::load(Some(&back_panes));
        assert_eq!(again, panes);
        assert_eq!(
            again.column(Side::Left)[0].tabs,
            [PaneKind::Products, PaneKind::Alerts]
        );
        assert_eq!(again.column(Side::Right)[0].front, PaneKind::Files);
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("\"version\": 4"), "{text}");
        assert!(text.contains("\"right_width\": 300.0"), "{text}");
        assert!(text.contains("\"left_width\": 400.0"), "{text}");
        assert!(!text.contains("bottom"), "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_version_4_file_with_alerts_on_the_bottom_opens_alerts_on_the_right() {
        use crate::panes::{PaneKind, Panes, Side};
        let dir = std::env::temp_dir().join(format!("agentsi-bottom-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("layout.json");
        let old = r#"{"version": 4, "spaces": {}, "panes": {
            "stacks": [
                {"column": "left", "share": 1, "panes": ["products", "files"], "front": "products"},
                {"column": "right", "share": 1, "panes": ["agents"], "front": "agents"},
                {"column": "bottom", "share": 1, "panes": ["alerts", "tickets"], "front": "alerts"}
            ],
            "open": ["products", "alerts", "agents", "tickets"],
            "left_width": 248, "right_width": 248, "bottom_height": 320,
            "tickets_closed": ["planning"]
        }}"#;
        std::fs::write(&file, old).unwrap();
        let back = read(&file).unwrap().expect("a version 4 file reads");
        assert_eq!(back.version, VERSION);
        let panes = Panes::load(back.panes.as_ref());
        assert_eq!(panes.side(PaneKind::Alerts), Side::Right);
        assert!(panes.is_shown(PaneKind::Alerts));
        assert_eq!(panes.open(), [PaneKind::Products, PaneKind::Alerts]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_pinned_terminals_of_two_products_round_trip_in_pin_order_without_an_unknown_one() {
        let dir = std::env::temp_dir().join(format!("agentsi-pinned-{}", std::process::id()));
        let file = dir.join("layout.json");
        let layout = Layout {
            version: VERSION,
            spaces: BTreeMap::from([
                (
                    "a".to_string(),
                    space(tabs(0, vec![term("t1-a"), term("t2-a")]), vec![]),
                ),
                ("b".to_string(), space(tabs(0, vec![term("t3-b")]), vec![])),
            ]),
            pinned: vec!["t3-b".into(), "t1-a".into(), "t2-a".into()],
            ..Layout::default()
        };
        write(&file, &layout).unwrap();
        let back = read(&file).unwrap().unwrap();
        assert_eq!(back.pinned, ["t3-b", "t1-a", "t2-a"]);
        // The core of this run does not know t1-a.
        let pins = known_pins(back.pinned, &known(&["t2-a", "t3-b"]));
        assert_eq!(pins, ["t3-b", "t2-a"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
