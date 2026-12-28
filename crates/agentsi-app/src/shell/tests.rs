//! The window over a fake core: what the owner does, and what the core is asked.

use std::cell::{Cell, RefCell};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{TestAppContext, VisualTestContext};
use gpui_kit::component::Placement;
use gpui_kit::component::Root;
use gpui_kit::component::dock::PanelId;
use gpui_kit::{AppContext as _, Context, Entity, Window};
use serde_json::{Value, json};

use super::fake::{Data, FakeCore, line, product, terminal, thread};
use super::shots::{needs, one};
use super::{Centre, Open, Persist, Shell, register_panels};
use crate::connect::{Dial, First, LONG_PAUSE, Line, PAUSES};
use crate::grid;
use crate::menus::{Cmd, Target};
use crate::model::{CoreState, LinkState, ProductRef};
use crate::screens::{ScreenKind, ScreenSpec};
use crate::shelf::Doc;

/// A window and its core.
struct Rig<'a> {
    shell: Entity<Shell>,
    core: Entity<CoreState>,
    fake: FakeCore,
    cx: &'a mut VisualTestContext,
}

/// A layout file of its own for a test.
fn layout_file(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("agentsi-shell-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("layout.json")
}

fn window(
    cx: &mut TestAppContext,
    line: Line,
    link: Arc<crate::link::Link>,
    persist: Persist,
) -> (Entity<Shell>, Entity<CoreState>, &mut VisualTestContext) {
    cx.update(|cx| {
        agentsi_ui::init(cx);
        agentsi_ui::appearance::Motion::Reduced.apply(cx);
        crate::actions::bind(cx);
    });
    let core = cx.new(|_| CoreState::new(link));
    let open = Rc::new(RefCell::new(Open::default()));
    cx.update(|cx| register_panels(&core, &open, cx));
    let mut made = None;
    let c = core.clone();
    let (_, cx) = cx.add_window_view(|window, cx| {
        let shell = cx.new(|cx| Shell::new(c, line, open, persist, None, None, window, cx));
        made = Some(shell.clone());
        Root::new(shell, window, cx)
    });
    (made.unwrap(), core, cx)
}

fn rig_with<'a>(cx: &'a mut TestAppContext, data: Data, persist: Persist) -> Rig<'a> {
    let (fake, events) = FakeCore::new(data);
    let (shell, core, cx) = window(cx, Line::of(events), fake.link.clone(), persist);
    cx.simulate_resize(size(1280., 800.));
    let mut rig = Rig {
        shell,
        core,
        fake,
        cx,
    };
    rig.settle();
    rig
}

fn size(w: f32, h: f32) -> gpui::Size<gpui::Pixels> {
    gpui::size(gpui::Pixels::from(w), gpui::Pixels::from(h))
}

/// A window that the owner used before: its layout is in a file.
fn rig(cx: &mut TestAppContext, data: Data) -> Rig<'_> {
    let file = layout_file(&format!("rig-{:?}", std::thread::current().id()));
    rig_with(cx, data, Persist::Save(Doc::file(&file)))
}

fn lumen() -> ProductRef {
    ProductRef { id: "lumen".into() }
}

fn two() -> Data {
    let mut d = one();
    d.products.push(product("orchard", "Orchard"));
    d.threads.push(thread(
        "o1",
        "orchard",
        Some("Next steps"),
        "idle",
        "2026-12-20T10:00:00Z",
    ));
    d.terminals
        .push(terminal("t9", Some("orchard"), "zsh", None));
    d
}

impl Rig<'_> {
    /// Lets the core answer until nothing more comes, and draws.
    fn settle(&mut self) {
        for _ in 0..3 {
            loop {
                self.cx.run_until_parked();
                if self.fake.answer() == 0 {
                    break;
                }
            }
            self.cx.update(|window, cx| window.draw(cx).clear(cx));
        }
    }

    fn act<R>(&mut self, f: impl FnOnce(&mut Shell, &mut Window, &mut Context<Shell>) -> R) -> R {
        let r = self.shell.update_in(self.cx, f);
        self.settle();
        r
    }

    fn keys(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(keys);
        self.settle();
    }

    /// "chat c1", "terminals lumen t1 t2", "settings" or "nothing".
    fn centre(&mut self) -> String {
        self.shell.read_with(self.cx, |s, cx| match &s.centre {
            Centre::Nothing => "nothing".into(),
            Centre::Screen(p) => {
                let p = p.read(cx);
                match p.kind {
                    ScreenKind::Desk => format!("chat {}", p.arg.clone().unwrap_or_default()),
                    kind => kind.name().to_string(),
                }
            }
            Centre::Terminals(id) => {
                let mut open: Vec<String> = s
                    .terminal_panels()
                    .iter()
                    .filter(|p| s.grid_of(p.entity_id(), cx).as_ref() == Some(id))
                    .map(|p| p.read(cx).id.clone())
                    .collect();
                open.sort();
                format!("terminals {} {}", id.key(), open.join(" "))
            }
        })
    }

    fn detail(&mut self) -> Option<ScreenSpec> {
        self.shell.read_with(self.cx, |s, cx| {
            s.detail_screen().map(|p| p.read(cx).spec())
        })
    }

    fn shows(&mut self, selector: &'static str) -> bool {
        self.cx.debug_bounds(selector).is_some()
    }

    fn needs(&mut self) -> Vec<String> {
        self.shell.read_with(self.cx, |s, cx| {
            let needs = s.sidebar.read(cx).needs(cx);
            needs.into_iter().map(|n| n.id).collect()
        })
    }

    fn params_of(&self, method: &str) -> Vec<Value> {
        let sent = self.fake.asked.iter();
        sent.filter(|r| r["method"] == method)
            .map(|r| r["params"].clone())
            .collect()
    }

    fn chat(&mut self, id: &str, cmd: Cmd) {
        let target = Target::Chat(lumen(), id.into());
        self.act(|s, window, cx| s.run_menu(target, cmd, window, cx));
    }

    /// Puts terminal `new` in its own zone beside `other`.
    fn beside(&mut self, new: &str, other: &str, side: Placement) {
        let (new, other) = (new.to_string(), other.to_string());
        self.act(move |s, window, cx| {
            let of = |id: &str| PanelId::from(s.terminal_panel(id, cx).unwrap().entity_id());
            let (new, other) = (of(&new), of(&other));
            s.place_beside(new, other, side, window, cx)
        });
    }

    fn zones(&mut self) -> usize {
        self.shell.read_with(self.cx, |s, cx| {
            s.dock().map_or(0, |d| grid::zones(d.read(cx)).len())
        })
    }
}

// The start

#[gpui::test]
fn the_first_start_shows_one_sentence_and_one_button(cx: &mut TestAppContext) {
    let mut r = rig(cx, Data::default());
    assert_eq!(r.centre(), "nothing");
    assert!(r.shows("centre-empty"));
    // The button is the one thing in the centre that the Tab key reaches after the sidebar.
    r.act(|s, window, cx| s.add_project(window, cx));
    assert_eq!(r.centre(), "add-project");
}

#[gpui::test]
fn a_start_shows_the_newest_conversation_of_the_first_project(cx: &mut TestAppContext) {
    let mut r = rig(cx, two());
    assert_eq!(r.centre(), "chat c1");
    assert_eq!(r.params_of("threads.get")[0]["thread"], "c1");
}

#[gpui::test]
fn a_relaunch_opens_the_last_project_conversation_terminals_and_detail(cx: &mut TestAppContext) {
    let file = layout_file("relaunch");
    let doc = Doc::file(&file);
    let mut r = rig_with(cx, two(), Persist::Save(doc.clone()));
    r.act(|s, window, cx| {
        s.focus_terminal("t1", window, cx);
        s.focus_terminal("t2", window, cx);
    });
    r.beside("t2", "t1", Placement::Right);
    r.act(|s, window, cx| {
        s.show_screen(ScreenSpec::chat("lumen", "c3"), window, cx);
        s.show_screen(ScreenSpec::tickets("lumen"), window, cx);
        s.set_detail_width(500., cx);
        s.save_now(&doc, cx);
    });
    let mut r = rig_with(cx, two(), Persist::Save(Doc::file(&file)));
    assert_eq!(r.centre(), "chat c3");
    assert_eq!(r.detail(), Some(ScreenSpec::tickets("lumen")));
    assert_eq!(r.shell.read_with(r.cx, |s, _| s.detail.width), 500.);
    r.act(|s, window, cx| s.focus_terminal("t1", window, cx));
    assert_eq!(r.centre(), "terminals lumen t1 t2");
    assert_eq!(r.zones(), 2, "they are side by side as before");
}

#[gpui::test]
fn a_layout_of_an_earlier_version_loses_no_running_terminal(cx: &mut TestAppContext) {
    let term = |id: &str| json!({"panel_name": "terminal", "children": [], "info": {"panel": {"terminal": id}}});
    let desk = json!({"panel_name": "screen", "children": [], "info": {"panel": {"kind": "desk", "product": "lumen"}}});
    let tabs = |of: Vec<Value>| json!({"panel_name": "TabPanel", "info": {"tabs": {"active_index": 0}}, "children": of});
    let old = json!({
        "version": 4, "active_product": "lumen", "shown": "lumen", "tree": {"orchard": false},
        "spaces": {"lumen": {"dock": {"version": 1, "center": {
            "panel_name": "StackPanel", "info": {"stack": {"sizes": [300.0, 500.0], "axis": 0}},
            // `t1` and `t5` were two tabs of one zone, and `gone` ended with an earlier core.
            "children": [tabs(vec![desk, term("t1"), term("t5")]), tabs(vec![term("t2"), term("gone")])]}},
            "tab_groups": [{"name": "Work", "color": "red", "tabs": []}]}},
        "panes": {"left": ["products"]}, "pinned": ["t1"], "a_later_thing": [1],
    });
    let file = layout_file("old");
    std::fs::write(&file, old.to_string()).unwrap();
    let mut d = two();
    d.terminals
        .push(terminal("t5", Some("lumen"), "htop", None));
    d.terminals
        .push(terminal("t6", Some("lumen"), "never in a layout", None));
    let mut r = rig_with(cx, d, Persist::Save(Doc::file(&file)));
    assert_eq!(r.centre(), "terminals lumen t1 t2 t5");
    assert_eq!(r.zones(), 2);
    let attached: Vec<_> = r.params_of("terminal.attach");
    assert!(!attached.is_empty());
    // The one that no layout names is in the sidebar, and opens.
    r.act(|s, window, cx| s.focus_terminal("t6", window, cx));
    assert_eq!(r.centre(), "terminals lumen t1 t2 t5 t6");
    assert!(r.params_of("terminal.kill").is_empty());
}

/// The files of `tests/fixtures/version-0.2.0` have each kind of thing that version 0.2.0 wrote:
/// panes, stacks, a rail, pins, folders, tab groups, screens that are gone and an SSH host.
fn old_file(name: &str) -> String {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/version-0.2.0/");
    std::fs::read_to_string(format!("{dir}{name}")).unwrap()
}

#[gpui::test]
fn the_window_of_0_2_0_opens_with_its_projects_and_terminals(cx: &mut TestAppContext) {
    let file = layout_file("0.2.0");
    std::fs::write(&file, old_file("layout.json")).unwrap();
    let mut d = two();
    d.terminals.push(terminal("t7", None, "zsh", None));
    let mut r = rig_with(cx, d, Persist::Save(Doc::file(&file)));
    // The active project was on the host, so the first one is active. The grid that showed stays.
    assert_eq!(r.centre(), "terminals lumen t1 t2");
    assert_eq!(r.zones(), 2, "the zone that had only a screen went");
    let known = |r: &mut Rig| {
        r.core.read_with(r.cx, |s, _| {
            let mut ids: Vec<String> = s.terminals.keys().cloned().collect();
            ids.sort();
            ids
        })
    };
    assert_eq!(known(&mut r), ["t1", "t2", "t7", "t9"]);
    let projects = r.shell.read_with(r.cx, |s, cx| {
        let all = s.products(cx).into_iter();
        all.map(|(p, _)| p.id).collect::<Vec<_>>()
    });
    assert_eq!(projects, ["lumen", "orchard"]);
    r.act(|s, window, cx| s.focus_terminal("t7", window, cx));
    assert_eq!(r.centre(), "terminals @home t7");
    r.act(|s, window, cx| s.focus_terminal("t9", window, cx));
    assert_eq!(r.centre(), "terminals orchard t9");
    assert!(r.params_of("terminal.kill").is_empty());
    // What still has a place keeps its value.
    let doc = Doc::file(&file);
    r.act(|s, _, cx| s.save_now(&doc, cx));
    let saved = crate::layout::read(&doc).unwrap();
    assert_eq!(saved.version, crate::layout::VERSION);
    assert!(saved.hide_ignored);
    assert_eq!(saved.columns.get("git-list"), Some(&300.));
    assert_eq!(saved.tree.get("orchard"), Some(&false));
    // The second start opens the same.
    let mut d = two();
    d.terminals.push(terminal("t7", None, "zsh", None));
    let mut r = rig_with(cx, d, Persist::Save(Doc::file(&file)));
    assert_eq!(r.centre(), "terminals orchard t9");
    assert_eq!(known(&mut r).len(), 4);
}

#[gpui::test]
fn the_settings_of_0_2_0_apply_and_give_no_note(cx: &mut TestAppContext) {
    let dir = layout_file("settings-0.2.0");
    let doc = |name: &str| {
        let file = dir.with_file_name(format!("{name}.toml"));
        std::fs::write(&file, old_file(&format!("{name}.toml"))).unwrap();
        Doc::file(&file)
    };
    cx.update(|cx| {
        agentsi_ui::init(cx);
        crate::appearance::install(cx, Some(doc("appearance")));
        crate::terminal_settings::install(cx, Some(doc("terminal")));
        crate::alerts_file::install(cx, Some(doc("alerts")));
        crate::actions::bind_from(cx, Some(doc("keys")));
        assert_eq!(crate::appearance::note(cx), None);
        assert_eq!(crate::terminal_settings::note(cx), None);
        assert_eq!(crate::alerts_file::note(cx), None);
        assert_eq!(
            cx.global::<crate::keys::Keys>().problems(),
            Vec::<String>::new()
        );
        use agentsi_ui::appearance::{Appearance, ColorTheme, TerminalSettings};
        assert_eq!(ColorTheme::get(cx), ColorTheme::Light);
        assert_eq!(Appearance::get(cx).text_offset, 2);
        assert_eq!(TerminalSettings::get(cx).font_size, 15);
        assert_eq!(crate::keys::text(cx, "new-terminal"), "Ctrl+Alt+Y");
        assert_eq!(crate::alerts_file::current(cx).volume, 30);
    });
}

/// The status of a core whose data is from an older version, or not.
fn with_data(updated: bool) -> Data {
    let mut d = two();
    let status = json!({"version": env!("CARGO_PKG_VERSION"), "data_root": "/d",
        "updated_data": updated, "notices": [], "database": null});
    d.answers.insert("core.status", status);
    d
}

#[gpui::test]
fn whats_new_opens_once_after_an_update_and_closes(cx: &mut TestAppContext) {
    let file = layout_file("news");
    let doc = Doc::file(&file);
    let mut r = rig_with(cx, with_data(true), Persist::Save(doc.clone()));
    assert_eq!(r.detail(), Some(ScreenSpec::news()));
    assert_eq!(r.centre(), "chat c1", "the centre works beside it");
    r.act(|s, window, cx| {
        let another = s.products(cx)[1].0.clone();
        s.select_product(&another, window, cx)
    });
    assert_eq!(r.detail(), Some(ScreenSpec::news()), "it is of no project");
    r.cx.dispatch_action(crate::actions::ToggleDetail);
    r.settle();
    assert_eq!(r.detail(), None);
    r.act(|s, _, cx| s.save_now(&doc, cx));

    let mut r = rig_with(cx, with_data(true), Persist::Save(Doc::file(&file)));
    assert_eq!(r.detail(), None, "one time");
    r.cx.dispatch_action(crate::actions::OpenNews);
    r.settle();
    assert_eq!(r.detail(), Some(ScreenSpec::news()), "the palette opens it");
    assert!(r.shows("news"));
}

#[gpui::test]
fn whats_new_gives_the_last_detail_back_and_never_covers_the_centre(cx: &mut TestAppContext) {
    let file = layout_file("news-back");
    let doc = Doc::file(&file);
    let mut r = rig_with(cx, two(), Persist::Save(doc.clone()));
    r.act(|s, window, cx| s.show_screen(ScreenSpec::tickets("lumen"), window, cx));
    r.act(|s, _, cx| {
        s.seen_version = Some("0.1.0".into());
        s.save_now(&doc, cx)
    });
    let mut r = rig_with(cx, with_data(true), Persist::Save(Doc::file(&file)));
    assert_eq!(r.detail(), Some(ScreenSpec::news()));
    // A quit with it open: the next start does not open it again.
    r.act(|s, _, cx| s.save_now(&doc, cx));
    let saved = crate::layout::read(&doc).unwrap().detail.unwrap();
    let before = Some(ScreenSpec::tickets("lumen"));
    assert_eq!((saved.open, saved.screen), (false, before.clone()));
    r.cx.dispatch_action(crate::actions::ToggleDetail);
    r.settle();
    assert_eq!(r.detail(), None);
    r.cx.dispatch_action(crate::actions::ToggleDetail);
    r.settle();
    assert_eq!(r.detail(), before);

    // With no room beside the centre, a toast offers it.
    r.act(|s, window, cx| s.close_detail(window, cx));
    r.cx.simulate_resize(size(700., 800.));
    r.act(|s, window, cx| {
        s.seen_version = Some("0.1.0".into());
        s.news_once(true, window, cx)
    });
    assert_eq!(r.detail(), None);
    let toasts = r.shell.read_with(r.cx, |s, cx| s.toasts.read(cx).len());
    assert_eq!(toasts, 1);
}

#[gpui::test]
fn a_new_install_shows_no_whats_new(cx: &mut TestAppContext) {
    let file = layout_file("new-install");
    let doc = Doc::file(&file);
    let mut r = rig_with(cx, with_data(false), Persist::Save(doc.clone()));
    assert_eq!(r.detail(), None);
    r.act(|s, _, cx| s.save_now(&doc, cx));
    let version = Some(env!("CARGO_PKG_VERSION").to_string());
    assert_eq!(crate::layout::read(&doc).unwrap().seen_version, version);
}

// The sidebar and the conversations

#[gpui::test]
fn the_keyboard_alone_opens_each_thing_of_the_sidebar(cx: &mut TestAppContext) {
    let mut r = rig(cx, two());
    r.act(|s, window, cx| {
        let list = s.sidebar.read(cx).list_focus();
        window.focus(&list, cx)
    });
    // The rows: Lumen, its three chats, two terminals and its archive, then Orchard.
    r.keys("home down down enter");
    assert_eq!(r.centre(), "chat c2");
    r.act(|s, window, cx| {
        let list = s.sidebar.read(cx).list_focus();
        window.focus(&list, cx)
    });
    r.keys("home down down down down enter");
    assert_eq!(r.centre(), "terminals lumen t1");
    r.act(|s, window, cx| {
        let list = s.sidebar.read(cx).list_focus();
        window.focus(&list, cx)
    });
    // Left closes the project, so the next row is the other project.
    r.keys("home left down enter");
    assert_eq!(r.centre(), "chat o1");
    assert!(
        !r.shell
            .read_with(r.cx, |s, cx| s.sidebar.read(cx).is_open("lumen"))
    );
    // The key of the menu opens the menu of the row.
    r.act(|s, window, cx| {
        let list = s.sidebar.read(cx).list_focus();
        window.focus(&list, cx)
    });
    r.keys("home shift-f10");
    assert!(r.shell.read_with(r.cx, |s, _| s.menu.is_some()));
}

#[gpui::test]
fn the_keys_of_the_projects_follow_the_order_of_the_sidebar(cx: &mut TestAppContext) {
    let mut r = rig(cx, two());
    r.keys("ctrl-2");
    assert_eq!(r.centre(), "chat o1");
    r.act(|s, _, cx| s.sidebar.update(cx, |b, cx| b.shift("orchard", true, cx)));
    r.keys("ctrl-2");
    assert_eq!(r.centre(), "chat c1", "Lumen is the second one now");
    r.keys("ctrl-tab");
    assert_eq!(r.centre(), "chat o1");
    r.keys("ctrl-shift-tab");
    assert_eq!(r.centre(), "chat c1");
}

#[gpui::test]
fn a_new_chat_opens_and_a_rename_goes_to_the_core(cx: &mut TestAppContext) {
    let mut r = rig(cx, one());
    r.act(|s, window, cx| s.new_chat(&lumen(), window, cx));
    assert_eq!(r.centre(), "chat made-1");
    assert_eq!(r.params_of("threads.create")[0]["product"], "lumen");
    r.chat("c2", Cmd::RenameChat);
    assert!(r.shell.read_with(r.cx, |s, _| s.asking.is_some()));
    r.keys("ctrl-a");
    r.cx.simulate_input("The plan");
    r.keys("enter");
    let sent = r.params_of("threads.rename");
    assert_eq!(
        (&sent[0]["thread"], &sent[0]["title"]),
        (&json!("c2"), &json!("The plan"))
    );
    let title = r
        .core
        .read_with(r.cx, |s, _| s.chats.get("c2").unwrap().title.clone());
    assert_eq!(title.as_deref(), Some("The plan"));
}

#[gpui::test]
fn an_archived_chat_leaves_the_list_and_restore_brings_it_back(cx: &mut TestAppContext) {
    let mut r = rig(cx, one());
    let list = |r: &mut Rig, archived| {
        r.core.read_with(r.cx, |s, _| {
            let of = s.chats.of("lumen", archived);
            of.iter().map(|t| t.id.clone()).collect::<Vec<_>>()
        })
    };
    assert_eq!(list(&mut r, false), ["c1", "c2", "c3"], "newest first");
    r.chat("c1", Cmd::ArchiveChat);
    assert_eq!(list(&mut r, false), ["c2", "c3"]);
    assert_eq!(r.centre(), "chat c2", "the next one takes its place");
    r.chat("c1", Cmd::RestoreChat);
    assert_eq!(list(&mut r, false).len(), 3);
    assert_eq!(list(&mut r, true), ["c0"]);
}

#[gpui::test]
fn a_delete_of_a_chat_asks_first(cx: &mut TestAppContext) {
    let mut r = rig(cx, one());
    r.chat("c1", Cmd::DeleteChat);
    assert!(r.params_of("threads.delete").is_empty());
    let question = r
        .shell
        .read_with(r.cx, |s, _| s.confirm.clone().unwrap().question.title);
    assert!(question.contains("What blocks the launch"), "{question}");
    r.act(|s, window, cx| s.answered(false, window, cx));
    assert!(r.params_of("threads.delete").is_empty());
    assert_eq!(r.centre(), "chat c1");
    r.chat("c1", Cmd::DeleteChat);
    r.act(|s, window, cx| s.answered(true, window, cx));
    assert_eq!(r.params_of("threads.delete")[0]["thread"], "c1");
    assert_eq!(r.centre(), "chat c2");
    assert!(r.core.read_with(r.cx, |s, _| s.chats.get("c1").is_none()));
}

#[gpui::test]
fn a_failed_change_of_a_chat_says_so_and_changes_nothing(cx: &mut TestAppContext) {
    let mut r = rig(cx, one());
    r.fake
        .data
        .fails
        .insert("threads.archive", "the disk is full");
    r.chat("c1", Cmd::ArchiveChat);
    assert_eq!(r.centre(), "chat c1");
    assert!(r.core.read_with(r.cx, |s, _| {
        s.chats.get("c1").is_some_and(|t| t.archived_at.is_none())
    }));
}

// Needs you

#[gpui::test]
fn needs_you_lists_each_reason_and_an_answered_item_leaves(cx: &mut TestAppContext) {
    let mut r = rig(cx, needs());
    let all = r.needs();
    assert_eq!(all.len(), 4, "{all:?}");
    assert_eq!(all[0], "terminal:t1", "blocked comes first");
    assert_eq!(all[1], "chat:c3", "then what failed");
    assert!(all[2].starts_with("decision:lumen:"), "{all:?}");
    assert!(all[3].starts_with("story:lumen:"), "{all:?}");
    // The owner answers in the terminal.
    r.fake.send(
        "terminal.state",
        json!({"id": "t1", "state": "working", "kind": null, "msg": null}),
    );
    r.settle();
    assert!(!r.needs().contains(&"terminal:t1".to_string()));
    // The decision is applied, for example by the command line.
    r.fake.data.decisions.clear();
    r.fake.send(
        "data.changed",
        json!({"product": "lumen", "kind": "decision"}),
    );
    r.settle();
    assert_eq!(r.needs().len(), 2);
    // What failed can only be put aside.
    let target = Target::Need("chat:c3".into());
    r.act(|s, window, cx| s.run_menu(target, Cmd::Dismiss, window, cx));
    assert_eq!(r.needs().len(), 1);
}

#[gpui::test]
fn a_press_on_a_need_opens_where_the_owner_answers(cx: &mut TestAppContext) {
    let mut r = rig(cx, needs());
    r.act(|s, window, cx| {
        let list = s.sidebar.read(cx).list_focus();
        window.focus(&list, cx)
    });
    r.keys("home enter");
    assert_eq!(r.centre(), "terminals lumen t1");
}

#[gpui::test]
fn the_live_line_of_a_project_follows_the_core(cx: &mut TestAppContext) {
    let mut r = rig(cx, one());
    let text = |r: &mut Rig| r.core.read_with(r.cx, |s, _| s.lines["lumen"].text.clone());
    assert_eq!(text(&mut r), "Dev works on S004 Retry of the queue");
    r.fake
        .send("activity.line", line("lumen", "commit", "fix: wait 8 s"));
    r.settle();
    assert_eq!(text(&mut r), "fix: wait 8 s");
}

// The centre and the detail

#[gpui::test]
fn a_project_shows_one_to_four_terminals_side_by_side(cx: &mut TestAppContext) {
    let mut d = one();
    for id in ["t3", "t4", "t5"] {
        d.terminals.push(terminal(id, Some("lumen"), "zsh", None));
    }
    let mut r = rig(cx, d);
    for id in ["t1", "t2", "t3", "t4", "t5"] {
        r.act(|s, window, cx| s.focus_terminal(id, window, cx));
    }
    assert_eq!(r.zones(), 1);
    r.beside("t2", "t1", Placement::Right);
    r.beside("t3", "t1", Placement::Bottom);
    r.beside("t4", "t2", Placement::Bottom);
    assert_eq!(r.zones(), 4);
    r.beside("t5", "t4", Placement::Right);
    assert_eq!(r.zones(), 4, "a fifth one is refused");
    assert_eq!(r.centre(), "terminals lumen t1 t2 t3 t4 t5");
}

#[gpui::test]
fn a_split_moves_the_terminal_that_the_zone_keeps_and_starts_none(cx: &mut TestAppContext) {
    let mut r = rig(cx, one());
    r.act(|s, window, cx| {
        s.focus_terminal("t1", window, cx);
        s.focus_terminal("t2", window, cx);
    });
    assert_eq!(r.zones(), 1);
    let pane = Target::Pane(super::PaneRef { id: "t1".into() });
    r.act(|s, window, cx| s.run_menu(pane, Cmd::SplitRight, window, cx));
    assert_eq!(r.zones(), 2);
    assert!(r.params_of("terminal.create").is_empty());
    assert!(r.params_of("terminal.kill").is_empty());
}

#[gpui::test]
fn a_terminal_does_not_close_with_no_connection(cx: &mut TestAppContext) {
    let mut r = rig(cx, one());
    r.act(|s, window, cx| s.focus_terminal("t1", window, cx));
    r.fake.stop("the core closed the connection");
    r.settle();
    let pane = Target::Pane(super::PaneRef { id: "t1".into() });
    r.act(|s, window, cx| s.run_menu(pane, Cmd::ClosePane, window, cx));
    r.act(|s, window, cx| s.answered(true, window, cx));
    r.core.read_with(r.cx, |s, _| {
        assert!(s.terminals.contains_key("t1"));
        assert!(!s.gone.contains("t1"));
    });
    assert_eq!(r.centre(), "terminals lumen t1");
}

#[gpui::test]
fn a_terminal_that_opens_before_the_restore_is_not_killed(cx: &mut TestAppContext) {
    let file = layout_file("early");
    let doc = Doc::file(&file);
    let mut r = rig_with(cx, two(), Persist::Save(doc.clone()));
    r.act(|s, window, cx| {
        s.focus_terminal("t2", window, cx);
        s.save_now(&doc, cx);
    });
    // The second window: the owner opens a terminal before the core answered anything.
    let (fake, events) = FakeCore::new(two());
    let persist = Persist::Save(Doc::file(&file));
    let (shell, core, cx) = window(cx, Line::of(events), fake.link.clone(), persist);
    let mut r = Rig {
        shell,
        core,
        fake,
        cx,
    };
    let info = serde_json::from_value(terminal("t1", Some("lumen"), "zsh", None)).unwrap();
    r.core.update(r.cx, |s, _| s.put(info));
    r.shell
        .update_in(r.cx, |s, window, cx| s.focus_terminal("t1", window, cx));
    r.settle();
    assert!(r.params_of("terminal.kill").is_empty());
    assert_eq!(r.shell.read_with(r.cx, |s, _| s.terminal_panels().len()), 1);
}

#[gpui::test]
fn a_core_that_refuses_the_window_says_so_and_offers_a_restart(cx: &mut TestAppContext) {
    let mut d = one();
    d.fails.insert("core.subscribe", "unknown topic `threads`");
    let mut r = rig(cx, d);
    assert!(r.shows("centre-empty"));
    r.core.read_with(r.cx, |s, _| {
        let why = s.products_error.clone().unwrap();
        assert!(why.contains("unknown topic"), "{why}");
    });
    let (end, _other) = std::os::unix::net::UnixStream::pair().unwrap();
    let mut link = crate::link::Link::for_tests(end);
    link.core_version = Some("0.0.0-old".into());
    r.core.update(r.cx, |s, cx| {
        s.link = Arc::new(link);
        cx.notify();
    });
    r.settle();
    assert!(r.shows("band-version"));
}

#[gpui::test]
fn a_running_terminal_asks_before_it_closes(cx: &mut TestAppContext) {
    let mut r = rig(cx, one());
    r.act(|s, window, cx| s.focus_terminal("t1", window, cx));
    let pane = || Target::Pane(super::PaneRef { id: "t1".into() });
    r.act(|s, window, cx| s.run_menu(pane(), Cmd::ClosePane, window, cx));
    assert!(r.params_of("terminal.kill").is_empty());
    r.act(|s, window, cx| s.answered(true, window, cx));
    assert_eq!(r.params_of("terminal.kill")[0]["id"], "t1");
    assert_eq!(
        r.centre(),
        "chat c1",
        "the chat takes the place of the last terminal"
    );
}

#[gpui::test]
fn the_key_of_a_new_terminal_opens_one_in_the_project(cx: &mut TestAppContext) {
    // A folder that is not there gives the home folder in its place.
    let folder = std::env::temp_dir().display().to_string();
    let mut d = one();
    d.products[0]["path"] = json!(folder);
    let mut r = rig(cx, d);
    r.keys("ctrl-shift-n");
    let sent = r.params_of("terminal.create");
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["product"], "lumen");
    assert_eq!(sent[0]["cwd"], json!(folder));
    assert_eq!(r.centre(), "terminals lumen new-1");
}

#[gpui::test]
fn ctrl_k_and_ctrl_t_open_nothing_and_ctrl_shift_p_opens_the_search(cx: &mut TestAppContext) {
    let mut r = rig(cx, one());
    r.act(|s, window, cx| s.focus_terminal("t1", window, cx));
    let made = r.params_of("terminal.create").len();
    r.keys("ctrl-k ctrl-t");
    assert_eq!(r.params_of("terminal.create").len(), made);
    assert!(r.shell.read_with(r.cx, |s, _| s.palette.is_none()));
    r.keys("ctrl-shift-p");
    assert!(r.shell.read_with(r.cx, |s, _| s.palette.is_some()));
    r.keys("escape");
    assert!(r.shell.read_with(r.cx, |s, _| s.palette.is_none()));
}

#[gpui::test]
fn the_detail_opens_goes_back_widens_and_closes(cx: &mut TestAppContext) {
    let mut r = rig(cx, one());
    r.keys("ctrl-shift-d");
    assert_eq!(r.detail(), Some(ScreenSpec::files("lumen")));
    assert!(r.shows("frame-centre") && r.shows("frame-detail"));
    r.act(|s, window, cx| s.show_screen(ScreenSpec::tickets("lumen"), window, cx));
    assert_eq!(r.centre(), "chat c1", "the centre stays");
    r.act(|s, window, cx| s.detail_back(window, cx));
    assert_eq!(r.detail(), Some(ScreenSpec::files("lumen")));
    r.act(|s, _, cx| s.widen_detail(cx));
    assert!(!r.shows("frame-centre"));
    // A chat that the owner picks comes into view.
    r.act(|s, window, cx| s.show_screen(ScreenSpec::chat("lumen", "c2"), window, cx));
    assert!(r.shows("frame-centre") && r.shows("frame-detail"));
    r.keys("ctrl-shift-d");
    assert_eq!(r.detail(), None);
    r.keys("ctrl-shift-d");
    assert_eq!(
        r.detail(),
        Some(ScreenSpec::files("lumen")),
        "at its last screen"
    );
}

#[gpui::test]
fn the_detail_follows_the_project_and_a_ticket_stays(cx: &mut TestAppContext) {
    let mut r = rig(cx, two());
    r.act(|s, window, cx| s.show_screen(ScreenSpec::tickets("lumen"), window, cx));
    r.keys("ctrl-2");
    assert_eq!(r.detail(), Some(ScreenSpec::tickets("orchard")));
    let ticket = ScreenSpec {
        kind: ScreenKind::Ticket,
        product: "orchard".into(),
        arg: Some("C001".into()),
    };
    let same = ticket.clone();
    r.act(|s, window, cx| s.show_screen(ticket, window, cx));
    r.keys("ctrl-1");
    assert_eq!(r.detail(), Some(same));
}

#[gpui::test]
fn in_a_narrow_window_the_sidebar_folds_and_the_detail_covers_the_centre(cx: &mut TestAppContext) {
    let mut r = rig(cx, one());
    assert!(r.shows("frame-side"));
    r.cx.simulate_resize(size(420., 800.));
    r.settle();
    assert!(!r.shows("frame-side"));
    r.keys("ctrl-shift-b");
    assert!(r.shows("frame-side"));
    // A pick closes it again.
    r.keys("home down down enter");
    assert_eq!(r.centre(), "chat c2");
    assert!(!r.shows("frame-side"));
    r.keys("ctrl-shift-d");
    assert!(r.shows("frame-detail") && !r.shows("frame-centre"));
    r.act(|s, window, cx| s.show_screen(ScreenSpec::chat("lumen", "c1"), window, cx));
    assert!(r.shows("frame-centre") && !r.shows("frame-detail"));
    r.cx.simulate_resize(size(1280., 800.));
    r.settle();
    assert!(r.shows("frame-side"), "the wide window keeps its sidebar");
}

// The connection

#[gpui::test]
fn with_no_core_the_window_opens_and_says_why(cx: &mut TestAppContext) {
    let link = Arc::new(crate::link::Link::off("no core"));
    let line = Line {
        dial: None,
        first: First::Failed("The core does not run.".into()),
    };
    let (shell, core, cx) = window(cx, line, link, Persist::None);
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.debug_bounds("centre-empty").is_some());
    assert!(
        cx.debug_bounds("band-off").is_none(),
        "the centre says it already"
    );
    core.read_with(cx, |s, _| {
        assert_eq!(
            s.link_state,
            LinkState::Off("The core does not run.".into())
        )
    });
    // Each command answers at once in place of waiting.
    shell.update_in(cx, |s, window, cx| s.toggle_palette(window, cx));
    cx.run_until_parked();
}

#[gpui::test]
fn a_lost_link_keeps_the_data_and_marks_it_as_old(cx: &mut TestAppContext) {
    let mut r = rig(cx, needs());
    r.fake.stop("the core closed the connection");
    r.settle();
    assert!(r.shows("band-off"));
    assert_eq!(r.centre(), "chat c1");
    r.core.read_with(r.cx, |s, _| {
        assert!(!s.is_up());
        assert_eq!(s.products.len(), 1);
        assert_eq!(s.chats.of("lumen", false).len(), 3);
    });
}

/// Lets the threads of the connection work, and moves the clock past `pause`.
fn until(
    cx: &mut VisualTestContext,
    pause: Duration,
    mut done: impl FnMut(&mut VisualTestContext) -> bool,
) {
    for _ in 0..500 {
        cx.run_until_parked();
        if done(cx) {
            return;
        }
        cx.executor().advance_clock(pause);
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("it did not happen");
}

#[gpui::test]
fn the_window_connects_again_by_itself_and_its_terminals_come_back(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = layout_file("dial").with_file_name("s");
    let _ = std::fs::remove_file(&dir);
    let (fake, events) = FakeCore::new(one());
    let line = Line {
        dial: Some(Arc::new(Dial::to(&dir, None))),
        first: First::Up(events),
    };
    let (shell, core, cx) = window(cx, line, fake.link.clone(), Persist::None);
    let mut r = Rig {
        shell,
        core,
        fake,
        cx,
    };
    r.settle();
    let core = r.core.clone();
    r.cx.update(|_, cx| crate::git_marks::GitMarks::install(&core, cx));
    r.act(|s, window, cx| {
        s.focus_terminal("t1", window, cx);
        s.focus_terminal("t2", window, cx);
    });
    r.fake.stop("the core closed the connection");
    r.settle();
    assert!(r.shows("band-off"));
    // A core comes back with one of the two terminals, and with a new chat.
    let listener = UnixListener::bind(&dir).unwrap();
    listener.set_nonblocking(true).unwrap();
    let mut data = one();
    data.terminals.remove(1);
    data.threads.push(thread(
        "c9",
        "lumen",
        Some("While you were away"),
        "idle",
        "2026-12-28T15:00:00Z",
    ));
    let answered = std::thread::spawn(move || {
        for _ in 0..1000 {
            if let Ok((stream, _)) = listener.accept() {
                return stream;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("the window did not connect");
    });
    let mut stream = Some(answered);
    until(r.cx, PAUSES[0], |_| stream.as_ref().unwrap().is_finished());
    let mut fake = FakeCore::over(stream.take().unwrap().join().unwrap(), data);
    let core = r.core.clone();
    until(r.cx, Duration::ZERO, |cx| {
        fake.answer();
        core.read_with(cx, |s, _| s.is_up() && s.chats.get("c9").is_some())
    });
    let shell = r.shell.clone();
    until(r.cx, Duration::ZERO, |cx| {
        fake.answer();
        shell.read_with(cx, |s, _| s.terminal_panels().len() == 1)
    });
    until(r.cx, Duration::ZERO, |_| {
        fake.answer();
        fake.asked
            .iter()
            .any(|q| q["method"] == "terminal.attach" && q["params"]["id"] == "t1")
    });
    until(r.cx, Duration::ZERO, |_| {
        fake.answer();
        fake.asked.iter().any(|q| q["method"] == "git.summary")
    });
    r.cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(!r.shows("band-off"));
}

#[gpui::test]
fn try_again_dials_at_once(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let at = layout_file("again").with_file_name("s");
    let link = Arc::new(crate::link::Link::off("no core"));
    let line = Line {
        dial: Some(Arc::new(Dial::to(&at, None))),
        first: First::Failed("The core does not run.".into()),
    };
    let (shell, _, cx) = window(cx, line, link, Persist::None);
    // Past the short pauses, the window looks only each 10 s.
    for pause in PAUSES {
        cx.executor().advance_clock(pause);
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(20));
        cx.run_until_parked();
    }
    let listener = UnixListener::bind(&at).unwrap();
    listener.set_nonblocking(true).unwrap();
    std::thread::sleep(Duration::from_millis(30));
    cx.run_until_parked();
    assert!(listener.accept().is_err(), "it waits {LONG_PAUSE:?}");
    shell.update(cx, |s, cx| s.try_again(cx));
    until(cx, Duration::ZERO, |_| listener.accept().is_ok());
}

#[gpui::test]
fn a_notice_about_the_data_shows_once(cx: &mut TestAppContext) {
    let file = layout_file("notices");
    let doc = Doc::file(&file);
    let mut d = one();
    d.notices = vec!["The file keys.toml was not read.".into()];
    let mut r = rig_with(cx, d.clone(), Persist::Save(doc.clone()));
    assert!(r.shows("band-data-0"));
    let at = r.cx.debug_bounds("band-data-0-close").unwrap().center();
    r.cx.simulate_click(at, gpui::Modifiers::none());
    r.settle();
    assert!(!r.shows("band-data-0"));
    r.act(|s, _, cx| s.save_now(&doc, cx));
    let mut r = rig_with(cx, d, Persist::Save(Doc::file(&file)));
    assert!(!r.shows("band-data-0"), "a relaunch does not show it again");
}

// At rest

#[gpui::test]
fn a_window_at_rest_asks_for_no_frame(cx: &mut TestAppContext) {
    let mut r = rig(cx, needs());
    r.act(|s, window, cx| s.show_screen(ScreenSpec::files("lumen"), window, cx));
    r.cx.executor().advance_clock(Duration::from_secs(5));
    r.settle();
    let told = Rc::new(Cell::new(0));
    let (shell, core) = (r.shell.clone(), r.core.clone());
    let sidebar = shell.read_with(r.cx, |s, _| s.sidebar.clone());
    let _subs = r.cx.update(|_, cx| {
        let count = |told: &Rc<Cell<usize>>| {
            let told = told.clone();
            move || told.set(told.get() + 1)
        };
        let (a, b, c) = (count(&told), count(&told), count(&told));
        [
            cx.observe(&shell, move |_, _| a()),
            cx.observe(&core, move |_, _| b()),
            cx.observe(&sidebar, move |_, _| c()),
        ]
    });
    for _ in 0..60 {
        r.cx.executor().advance_clock(Duration::from_secs(1));
        r.cx.run_until_parked();
    }
    assert_eq!(told.get(), 0);
    assert_eq!(r.fake.answer(), 0, "and it asks the core for nothing");
    // The same line again, or an event about another thing, draws nothing.
    r.fake.send(
        "activity.line",
        line("lumen", "attention", "claude asks for a permission"),
    );
    r.settle();
}

// The palette and the questions

impl Rig<'_> {
    /// Opens the palette, types `query`, and gives the labels that it lists.
    fn search(&mut self, query: &str) -> Vec<String> {
        self.act(|s, window, cx| s.open_palette(query, window, cx));
        self.shell.read_with(self.cx, |s, cx| {
            let items = crate::palette::items(query, s, cx);
            items.iter().map(|i| i.label.to_string()).collect()
        })
    }

    fn question(&mut self) -> Option<super::menus::Question> {
        self.shell.read_with(self.cx, |s, _| {
            let open = s.confirm.as_ref().filter(|c| c.open);
            open.map(|c| c.question.clone())
        })
    }
}

#[gpui::test]
fn the_palette_finds_a_chat_and_a_terminal_and_opens_them(cx: &mut TestAppContext) {
    let mut r = rig(cx, two());
    assert_eq!(r.search("week plan"), ["Plan of the week"]);
    r.keys("enter");
    assert_eq!(r.centre(), "chat c2");
    assert_eq!(r.search("zsh"), ["zsh"]);
    r.keys("enter");
    assert_eq!(r.centre(), "terminals orchard t9");
    let active = r.core.read_with(r.cx, |s, _| s.active.clone());
    assert_eq!(
        active,
        Some(ProductRef {
            id: "orchard".into()
        }),
        "its project is the active one"
    );
}

/// The labels of the search as it is open now.
fn labels(r: &mut Rig<'_>) -> Vec<String> {
    r.shell.read_with(r.cx, |s, cx| {
        let query = s.palette.as_ref().unwrap().query().to_string();
        crate::palette::items(&query, s, cx)
            .iter()
            .map(|i| format!("{}: {}", i.kind.name(), i.label))
            .collect()
    })
}

/// The pause in the typing, and the answers.
fn pause(r: &mut Rig<'_>) {
    r.cx.executor().advance_clock(Duration::from_millis(200));
    r.settle();
}

fn hit(product: &str, id: &str, title: &str) -> Value {
    json!({"product": product, "id": id, "title": title, "at": "2026-12-20T10:00:00Z",
        "snippet": "the words\n around it"})
}

#[gpui::test]
fn the_search_finds_each_kind_of_thing_in_the_order_of_the_groups(cx: &mut TestAppContext) {
    let mut d = two();
    d.hits.insert(
        "minutes".into(),
        vec![hit("lumen", "m1", "The retry of the queue")],
    );
    d.hits
        .insert("story".into(), vec![hit("orchard", "S004", "Retry")]);
    d.hits.insert(
        "ticket".into(),
        vec![hit("lumen", "C014", "Retry a reminder")],
    );
    d.found_files = vec!["src/retry.rs".into()];
    d.found_threads = vec![
        json!({"thread": thread("c3", "lumen", Some("Names for the paid plan"), "idle", "2026-12-22T09:00:00Z"),
        "in_title": false, "messages": [{"seq": 4, "owner": true, "at": "2026-12-22T09:00:00Z",
            "parts": [{"text": "a ", "hit": false}, {"text": "retry", "hit": true}]}]}),
    ];
    let mut r = rig(cx, d);
    r.act(|s, window, cx| s.open_palette("", window, cx));
    r.cx.simulate_input("retry");
    r.settle();
    // What the app knows is there with the key, and nothing waits for the core.
    assert_eq!(labels(&mut r), ["Terminals: claude: retry of the queue"]);
    pause(&mut r);
    assert_eq!(
        labels(&mut r),
        [
            "Chats: Names for the paid plan",
            "Terminals: claude: retry of the queue",
            "Meetings: The retry of the queue",
            "Stories: S004 Retry",
            "Tickets: C014 Retry a reminder",
            "Files: retry.rs",
        ]
    );
    let asked: Vec<_> = r.params_of("search.find");
    assert_eq!(
        asked.len(),
        3,
        "one call for each group, after the pause and not for each key"
    );
    // Enter opens the thing in its place.
    r.keys("down down down enter");
    assert_eq!(r.detail(), Some(ScreenSpec::story("orchard", "S004")));
    assert!(r.shell.read_with(r.cx, |s, _| s.palette.is_none()));
}

#[gpui::test]
fn a_found_chat_meeting_and_file_open_from_the_search(cx: &mut TestAppContext) {
    let mut d = one();
    d.hits.insert(
        "minutes".into(),
        vec![hit("lumen", "m1", "The retry of the queue")],
    );
    d.found_files = vec!["src/retry.rs".into()];
    d.found_threads = vec![
        json!({"thread": thread("c3", "lumen", Some("Names for the paid plan"),
        "idle", "2026-12-22T09:00:00Z"), "in_title": false, "messages": []}),
    ];
    let mut r = rig(cx, d);
    let choose = |r: &mut Rig<'_>, wanted: &str| {
        r.act(|s, window, cx| s.open_palette("retry", window, cx));
        pause(r);
        let at = labels(r).iter().position(|l| l == wanted).unwrap();
        for _ in 0..at {
            r.keys("down");
        }
        r.keys("enter");
        assert!(r.shell.read_with(r.cx, |s, _| s.palette.is_none()));
    };
    choose(&mut r, "Chats: Names for the paid plan");
    assert_eq!(r.centre(), "chat c3");
    choose(&mut r, "Meetings: The retry of the queue");
    assert_eq!(r.detail(), Some(ScreenSpec::minute("lumen", "m1")));
    choose(&mut r, "Files: retry.rs");
    // The file went to the program of the system, so it is a recent target now.
    r.act(|s, window, cx| s.open_palette("", window, cx));
    let shown = labels(&mut r);
    assert!(
        shown
            .iter()
            .any(|l| l.starts_with("Recent: ") && l.ends_with("retry.rs")),
        "{shown:?}"
    );
}

#[gpui::test]
fn a_slow_or_a_failed_part_of_the_search_holds_up_no_other(cx: &mut TestAppContext) {
    let mut d = one();
    d.hits.insert(
        "ticket".into(),
        vec![hit("lumen", "C014", "Retry a reminder")],
    );
    d.silent = vec!["files.find"];
    d.fails.insert("threads.search", "The search is not ready.");
    let mut r = rig(cx, d);
    r.act(|s, window, cx| s.open_palette("reminder", window, cx));
    pause(&mut r);
    assert_eq!(labels(&mut r), ["Tickets: C014 Retry a reminder"]);
    r.keys("enter");
    assert_eq!(r.detail(), Some(ScreenSpec::ticket("lumen", "C014")));
}

#[gpui::test]
fn an_answer_for_an_earlier_query_does_not_show(cx: &mut TestAppContext) {
    let mut d = one();
    d.silent = vec!["search.find"];
    let mut r = rig(cx, d);
    r.act(|s, window, cx| s.open_palette("reminder", window, cx));
    pause(&mut r);
    let of = |r: &Rig<'_>, query: &str| {
        let mut asked = r.fake.asked.iter().filter(|a| {
            a["method"] == "search.find"
                && a["params"]["kind"] == "ticket"
                && a["params"]["query"] == query
        });
        asked.next().map(|a| a["id"].clone())
    };
    let first = of(&r, "reminder").unwrap();
    r.cx.simulate_input(" blue");
    pause(&mut r);
    let second = of(&r, "reminder blue").unwrap();
    let answer = |id: &Value, title: &str| json!({"jsonrpc": "2.0", "id": id, "result": {"hits": [hit("lumen", "C014", title)]}});
    r.fake.reply(&answer(&first, "Old"));
    r.settle();
    assert!(labels(&mut r).is_empty(), "it is the answer of before");
    r.fake.reply(&answer(&second, "New"));
    r.settle();
    assert_eq!(labels(&mut r), ["Tickets: C014 New"]);
    // An empty query asks nothing.
    let before = r.params_of("search.find").len();
    r.act(|s, window, cx| s.open_palette("", window, cx));
    pause(&mut r);
    assert_eq!(r.params_of("search.find").len(), before);
}

#[gpui::test]
fn a_long_group_shows_five_and_the_rest_with_one_press(cx: &mut TestAppContext) {
    let mut d = one();
    let many = (10..20).map(|n| hit("lumen", &format!("C0{n}"), "Reminder"));
    d.hits.insert("ticket".into(), many.collect());
    let mut r = rig(cx, d);
    r.act(|s, window, cx| s.open_palette("reminder", window, cx));
    pause(&mut r);
    // The sixth row shows the rest, and the search stays open.
    r.keys("down down down down down enter");
    assert!(r.shell.read_with(r.cx, |s, _| s.palette.is_some()));
    r.keys("enter");
    assert_eq!(r.detail(), Some(ScreenSpec::ticket("lumen", "C015")));
}

#[gpui::test]
fn a_command_runs_from_the_search(cx: &mut TestAppContext) {
    let mut r = rig(cx, one());
    r.act(|s, window, cx| s.open_palette("open the activity", window, cx));
    r.keys("enter");
    assert_eq!(r.detail(), Some(ScreenSpec::activity("lumen")));
}

#[gpui::test]
fn one_press_on_a_repo_makes_the_first_project_and_opens_a_chat(cx: &mut TestAppContext) {
    let d = Data {
        repos: vec![json!({"path": "/home/ana/code/lumen", "name": "lumen"})],
        ..Data::default()
    };
    let mut r = rig(cx, d);
    r.act(|s, window, cx| s.add_project(window, cx));
    // The page has the focus: the button, the path, its button, the list.
    r.keys("tab tab tab tab tab enter");
    assert_eq!(
        r.params_of("registry.add"),
        [json!({"path": "/home/ana/code/lumen"})]
    );
    assert_eq!(r.centre(), "chat made-1");
    // The chat screen reads it.
    assert_eq!(r.params_of("threads.get")[0]["thread"], "made-1");
    assert_eq!(r.params_of("activity.open"), [json!({"product": "lumen"})]);
    assert!(
        r.params_of("roles.brief_set").is_empty(),
        "no setup comes before the chat"
    );
}

#[gpui::test]
fn a_project_whose_folder_moved_needs_the_owner_and_opens_its_page(cx: &mut TestAppContext) {
    let mut d = one();
    let folder = |state: &str| {
        json!({"id": "lumen", "name": "Lumen", "paths": ["/x"], "status": "active",
            "folders": [{"path": "/x", "state": state}]})
    };
    d.folders = vec![folder("not_found")];
    let mut r = rig(cx, d);
    assert_eq!(r.needs(), ["folder:lumen"]);
    let need = r
        .shell
        .read_with(r.cx, |s, cx| s.sidebar.read(cx).needs(cx).remove(0));
    r.act(|s, window, cx| s.go(need.go, window, cx));
    assert_eq!(r.detail(), Some(ScreenSpec::project("lumen")));
    assert_eq!(r.params_of("registry.candidates").len(), 1);
    assert!(
        r.params_of("registry.relink").is_empty(),
        "nothing changes without the owner"
    );
    // The page stays open behind: it reads again when it comes back.
    r.act(|s, window, cx| s.close_detail(window, cx));
    let before = r.params_of("registry.get").len();
    r.act(|s, window, cx| s.show_screen(ScreenSpec::project("lumen"), window, cx));
    assert!(r.params_of("registry.get").len() > before);
    // The folder is back.
    r.fake.data.folders = vec![folder("found")];
    r.fake.send(
        "data.changed",
        json!({"product": "lumen", "kind": "product"}),
    );
    r.settle();
    assert!(r.needs().is_empty());
}

#[gpui::test]
fn the_state_of_github_follows_the_core(cx: &mut TestAppContext) {
    use agentsi_proto::activity_api::GithubState;
    let mut r = rig(cx, one());
    let state = |r: &mut Rig<'_>| {
        r.core
            .read_with(r.cx, |s, _| s.github.get("lumen").copied())
    };
    assert_eq!(
        state(&mut r),
        Some(GithubState::Ok),
        "it asked when the project opened"
    );
    r.fake.send(
        "activity.github",
        json!({"product": "lumen", "state": "no_login"}),
    );
    r.settle();
    assert_eq!(state(&mut r), Some(GithubState::NoLogin));
}

#[gpui::test]
fn a_commit_of_the_record_opens_in_the_git_screen(cx: &mut TestAppContext) {
    let mut r = rig(cx, one());
    let at = crate::screens::git::GitAt::Commit {
        repo: "/home/ana/code/lumen".into(),
        sha: "a1b2c3d".into(),
    };
    r.act(|s, window, cx| s.show_screen(ScreenSpec::git_at("lumen", &at), window, cx));
    assert_eq!(r.detail(), Some(ScreenSpec::git("lumen")), "one git screen");
    let asked = r.params_of("git.show");
    assert_eq!(asked[0]["commit"], "a1b2c3d");
    assert_eq!(asked[0]["repo"], "/home/ana/code/lumen");
}

#[gpui::test]
fn what_the_owner_opened_comes_first_in_the_palette_and_stays_after_a_relaunch(
    cx: &mut TestAppContext,
) {
    let file = layout_file("recent");
    let doc = Doc::file(&file);
    let mut r = rig_with(cx, one(), Persist::Save(doc.clone()));
    r.act(|s, window, cx| s.show_screen(ScreenSpec::tickets("lumen"), window, cx));
    let first = r.search("").remove(0);
    r.act(|s, _, cx| s.save_now(&doc, cx));
    let mut r = rig_with(cx, one(), Persist::Save(Doc::file(&file)));
    assert_eq!(r.search("").remove(0), first);
    assert!(first.contains("Tickets"), "{first}");
}

#[gpui::test]
fn the_switch_of_a_branch_is_a_second_step_and_escape_goes_back(cx: &mut TestAppContext) {
    let mut r = rig(cx, one());
    assert_eq!(r.search("switch branch"), ["Git: Switch branch…"]);
    r.keys("enter");
    let asks = r
        .shell
        .read_with(r.cx, |s, _| s.asking.as_ref().map(|a| a.what.clone()));
    assert_eq!(asks, Some(super::Ask::SwitchBranch(lumen())));
    assert_eq!(r.params_of("git.branches").len(), 1);
    let prompt = r
        .shell
        .read_with(r.cx, |s, _| s.asking.as_ref().unwrap().prompt.clone());
    let branches = serde_json::from_value(json!({
        "local": [{"name": "main", "head": "abc", "subject": "s", "current": true}],
        "remote": [{"name": "origin/main", "head": "abc", "subject": "s", "current": false}],
        "worktrees": [],
    }))
    .unwrap();
    prompt.update(r.cx, |p, cx| {
        p.set_choices(
            super::palette_actions::branch_choices(&branches),
            0,
            None,
            cx,
        )
    });
    r.settle();
    assert_eq!(
        prompt.read_with(r.cx, |p, _| p.labels()),
        ["main (current)", "origin/main"]
    );
    r.keys("escape");
    r.shell.read_with(r.cx, |s, _| {
        assert!(s.asking.is_none());
        assert_eq!(s.palette.as_ref().map(|p| p.query()), Some("switch branch"));
    });
}

#[gpui::test]
fn a_closed_terminal_opens_again_with_its_program(cx: &mut TestAppContext) {
    let mut r = rig(cx, one());
    r.act(|s, window, cx| s.focus_terminal("t2", window, cx));
    let pane = Target::Pane(super::PaneRef { id: "t2".into() });
    r.act(|s, window, cx| s.run_menu(pane, Cmd::ClosePane, window, cx));
    r.act(|s, window, cx| s.answered(true, window, cx));
    r.act(|s, window, cx| s.reopen_terminal(window, cx));
    let sent = r.params_of("terminal.create");
    assert_eq!(sent[0]["argv"], json!(["/bin/zsh"]));
    assert_eq!(sent[0]["product"], "lumen");
}

#[gpui::test]
fn a_core_of_another_version_shows_a_line_and_a_restart_asks_first(cx: &mut TestAppContext) {
    let mut r = rig(cx, one());
    assert!(!r.shows("band-version"));
    let old = r.core.read_with(r.cx, |s, _| s.link.clone());
    let (end, _other) = std::os::unix::net::UnixStream::pair().unwrap();
    let mut link = crate::link::Link::for_tests(end);
    link.core_version = Some("0.0.0-old".into());
    r.core.update(r.cx, |s, cx| {
        s.link = Arc::new(link);
        cx.notify();
    });
    r.settle();
    assert!(r.shows("band-version"));
    r.core.update(r.cx, |s, _| s.link = old);
    r.act(|s, _, cx| s.ask_restart(cx));
    let text = r.question().unwrap().text;
    assert!(text.contains("2 open terminals end"), "{text}");
    assert!(r.params_of("core.shutdown").is_empty());
    // The list of the terminals failed, so the question does not say that none is open.
    r.core.update(r.cx, |s, _| {
        s.terminals.clear();
        s.terminals_unread = true;
    });
    r.act(|s, _, cx| s.ask_restart(cx));
    assert!(r.question().unwrap().text.contains("Each open terminal"));
}

#[test]
fn a_program_that_an_install_replaced_starts_again_from_its_path() {
    use super::palette_actions::installed;
    let gone = PathBuf::from("/no-such/agentsi-app (deleted)");
    assert_eq!(installed(gone), PathBuf::from("/no-such/agentsi-app"));
    let here = std::env::current_exe().unwrap();
    assert_eq!(installed(here.clone()), here);
}

#[gpui::test]
fn a_setting_that_another_program_changes_shows_in_the_window(cx: &mut TestAppContext) {
    use crate::appearance::{current, install};
    let mut r = rig(cx, one());
    let shelf = crate::shelf::Shelf::empty();
    let core = r.core.clone();
    r.cx.update(|_, cx| {
        install(cx, Some(shelf.doc("appearance")));
        super::palette_actions::keep_settings(&shelf, &core, false, cx);
    });
    r.settle();
    let before = r.params_of("settings.get").len();
    r.fake
        .send("settings.changed", json!({"keys": ["appearance.theme"]}));
    r.settle();
    assert!(r.params_of("settings.get").len() > before);
    let light = json!({"values": {"appearance.theme": "light", "layout.version": 4}});
    let sections = shelf.take(Ok(serde_json::from_value(light).unwrap()));
    r.cx.update(|_, cx| super::palette_actions::apply_settings(&sections, cx));
    let theme = r.cx.update(|_, cx| current(cx).theme);
    assert_eq!(theme, agentsi_ui::appearance::ColorTheme::Light);
}

#[gpui::test]
fn a_new_ticket_asks_its_title_and_a_change_makes_the_open_list_read_again(
    cx: &mut TestAppContext,
) {
    let mut r = rig(cx, one());
    r.act(|s, window, cx| s.show_screen(ScreenSpec::tickets("lumen"), window, cx));
    r.cx.dispatch_action(crate::actions::NewTicket);
    r.settle();
    r.cx.simulate_input("Ship it");
    r.keys("enter");
    assert_eq!(r.params_of("ticket.add")[0]["title"], "Ship it");
    let before = r.params_of("ticket.list").len();
    r.fake.send(
        "data.changed",
        json!({"product": "lumen", "kind": "tickets"}),
    );
    r.settle();
    assert!(r.params_of("ticket.list").len() > before);
}

#[gpui::test]
fn a_project_that_leaves_the_core_leaves_the_window(cx: &mut TestAppContext) {
    let mut r = rig(cx, two());
    r.keys("ctrl-2");
    r.act(|s, window, cx| s.show_screen(ScreenSpec::tickets("orchard"), window, cx));
    r.fake.data.products.pop();
    r.fake.send(
        "data.changed",
        json!({"product": "orchard", "kind": "product"}),
    );
    r.settle();
    assert_eq!(r.centre(), "chat c1");
    assert!(r.detail().is_none_or(|d| d.product == "lumen"));
}

/// Each overlay of the app goes through `agentsi_ui::layer`, so no file of the app picks its
/// own draw order.
#[test]
fn no_file_of_the_app_defers_an_element_by_hand() {
    fn files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("the source folder reads") {
            let path = entry.expect("the entry reads").path();
            if path.is_dir() {
                files(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }
    // Built from parts, so this file does not match itself.
    let needles = [["deferred", "("].concat(), ["with_priority", "("].concat()];
    let mut found = Vec::new();
    let mut sources = Vec::new();
    files(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut sources,
    );
    for path in sources {
        let text = std::fs::read_to_string(&path).expect("the source reads");
        for (n, line) in text.lines().enumerate() {
            if needles.iter().any(|needle| line.contains(needle.as_str())) {
                found.push(format!("{}:{}", path.display(), n + 1));
            }
        }
    }
    assert!(found.is_empty(), "draw order set by hand: {found:?}");
}

/// The progress of a download draws nothing here, and its end reaches the voice.
#[gpui::test]
fn the_end_of_a_download_reaches_the_voice(cx: &mut TestAppContext) {
    let mut d = two();
    d.answers.insert(
        "voice.status",
        json!({"pill": true, "local_voice": false, "espeak": true, "language": "en",
            "engine": "local", "speed": 1.0, "now": null}),
    );
    d.answers
        .insert("models.download", json!({"id": "kokoro", "started": true}));
    d.answers
        .insert("voice.play", json!({"play": "p1", "sentences": [1]}));
    let mut r = rig(cx, d);
    let core = r.core.clone();
    let v = r.cx.update(|_, cx| crate::voice::shared(&core, cx));
    r.settle();
    let part = crate::voice::Part {
        thread: "c1".into(),
        seq: 1,
        agent: "pm".into(),
        text: "Hello.".into(),
    };
    v.update(r.cx, |v, cx| {
        v.play(vec![part], cx);
        v.download(cx);
    });
    r.settle();
    r.fake.asked.clear();
    r.fake.data.answers.get_mut("voice.status").unwrap()["local_voice"] = json!(true);
    r.fake.send("models.done", json!({"id": "kokoro"}));
    r.settle();
    assert!(r.fake.asked.iter().any(|a| a["method"] == "voice.play"));
}
