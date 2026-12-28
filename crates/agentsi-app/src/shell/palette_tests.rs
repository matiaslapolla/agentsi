//! The palette over the real shell and sidebar, with a fake core: the prefixes, the recent
//! targets, the second step, and the new entries.

use gpui::{TestAppContext, VisualTestContext};
use serde_json::{Value, json};

use super::tests::{
    Fixture, active_tab, at, click, fixture, folder, panel_of, redraw, terminal, with_tabs,
};
use super::{Ask, Persist};
use crate::actions;
use crate::layout;
use crate::model::{ProductRef, test_core::received};
use crate::palette::{self, FIND_DELAY, Kind, tests::OLD_ENTRIES};
use crate::prompt::PromptEvent;
use crate::screens::ScreenSpec;
use crate::screens::settings::{OpenedSection, Section};
use crate::shelf::Doc;
use crate::tabs::SpaceId;

fn product(id: &str) -> ProductRef {
    ProductRef { id: id.into() }
}

/// Opens the palette and types `query` in it.
fn type_in(f: &Fixture, cx: &mut VisualTestContext, query: &str) {
    if f.shell.read_with(cx, |s, _| s.palette.is_none()) {
        cx.dispatch_action(actions::TogglePalette);
        redraw(cx);
    }
    let state = f
        .shell
        .read_with(cx, |s, _| s.palette.as_ref().unwrap().state.clone());
    state.update_in(cx, |s, window, cx| {
        s.set_query(query.to_string(), window, cx)
    });
    redraw(cx);
}

/// The labels and the sources of the items that the palette shows now.
fn rows(f: &Fixture, cx: &mut VisualTestContext) -> Vec<(String, Kind)> {
    f.shell.read_with(cx, |s, cx| {
        let query = s.palette.as_ref().map(|p| p.query().to_string()).unwrap();
        palette::items(&query, s, cx)
            .into_iter()
            .map(|i| (i.label.to_string(), i.source))
            .collect()
    })
}

fn labels(f: &Fixture, cx: &mut VisualTestContext) -> Vec<String> {
    rows(f, cx).into_iter().map(|(l, _)| l).collect()
}

fn keys(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    redraw(cx);
}

fn palette_query(f: &Fixture, cx: &mut VisualTestContext) -> Option<String> {
    f.shell
        .read_with(cx, |s, _| s.palette.as_ref().map(|p| p.query().to_string()))
}

fn asking(f: &Fixture, cx: &mut VisualTestContext) -> Option<Ask> {
    f.shell
        .read_with(cx, |s, _| s.asking.as_ref().map(|a| a.what.clone()))
}

fn methods(sent: &[Value]) -> Vec<&str> {
    sent.iter().filter_map(|r| r["method"].as_str()).collect()
}

#[gpui::test]
fn a_tab_prefix_lists_the_tab_of_each_product_and_enter_focuses_it_in_its_space(
    cx: &mut TestAppContext,
) {
    let dir = folder("palette-tabs");
    let (f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    f.core.update(cx, |s, _| {
        s.put(terminal("tb-a", "a", "build"));
        s.put(terminal("tb-b", "b", "build"));
    });
    for (id, p) in [("tb-a", "a"), ("tb-b", "b")] {
        f.shell.update_in(cx, |s, window, cx| {
            s.add_terminal_panel_in(SpaceId::Product(product(p)), id.into(), window, cx)
        });
    }
    redraw(cx);
    f.shell.update_in(cx, |s, window, cx| {
        s.show_space(SpaceId::Product(product("a")), window, cx)
    });
    redraw(cx);

    type_in(&f, cx, "@build");
    assert_eq!(
        rows(&f, cx),
        [
            ("build · a".to_string(), Kind::Tabs),
            ("build · b".to_string(), Kind::Tabs)
        ]
    );
    keys(cx, "down enter");
    assert_eq!(palette_query(&f, cx), None, "the palette closed");
    assert_eq!(
        f.shell.read_with(cx, |s, _| s.shown_space().clone()),
        SpaceId::Product(product("b"))
    );
    assert_eq!(active_tab(&f, cx), "terminal:tb-b");
    let tb = panel_of(&f, "tb-b", cx);
    let focused = f
        .shell
        .update_in(cx, |s, window, cx| s.active_tab(window, cx));
    assert_eq!(focused, Some(tb), "the tab has the focus");
}

#[gpui::test]
fn a_settings_prefix_lists_the_terminal_section_and_enter_opens_it(cx: &mut TestAppContext) {
    let dir = folder("palette-settings");
    let (f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    type_in(&f, cx, "#term");
    assert_eq!(
        rows(&f, cx),
        [("Settings: Terminal".to_string(), Kind::Settings)]
    );
    keys(cx, "enter");
    assert_eq!(palette_query(&f, cx), None);
    assert_eq!(
        cx.update(|_, cx| cx.try_global::<OpenedSection>().map(|s| s.0)),
        Some(Section::Terminal)
    );
    assert_eq!(active_tab(&f, cx), "screen:settings");
}

#[gpui::test]
fn a_file_prefix_asks_the_core_once_after_the_typing_and_lists_the_files_it_found(
    cx: &mut TestAppContext,
) {
    let dir = folder("palette-files");
    let (mut f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    type_in(&f, cx, "/");
    assert!(labels(&f, cx).is_empty());
    let _ = received(&mut f.core_end);
    type_in(&f, cx, "/mai");
    type_in(&f, cx, "/main.rs");
    assert!(
        !methods(&received(&mut f.core_end)).contains(&"files.find"),
        "no request before the pause"
    );
    cx.executor().advance_clock(FIND_DELAY);
    redraw(cx);
    let finds: Vec<Value> = received(&mut f.core_end)
        .into_iter()
        .filter(|r| r["method"] == "files.find")
        .collect();
    assert_eq!(finds.len(), 1, "one request for the last query: {finds:?}");
    assert_eq!(
        finds[0]["params"],
        json!({"product": "a", "query": "main.rs", "limit": 50})
    );

    let paths = vec!["src/main.rs".to_string(), "app/src/main.rs".to_string()];
    f.shell.update(cx, |s, cx| {
        // An answer to an older query changes nothing.
        s.files_found(&product("a"), "mai", Ok(found(vec!["x".into()])), cx);
        s.files_found(&product("a"), "main.rs", Ok(found(paths.clone())), cx);
    });
    redraw(cx);
    assert_eq!(
        rows(&f, cx),
        [
            ("src/main.rs".to_string(), Kind::Files),
            ("app/src/main.rs".to_string(), Kind::Files)
        ]
    );
    // A product with no folder on this device opens nothing and records nothing. The test
    // platform cannot open a file with the system, so no file opens here.
    f.shell.update_in(cx, |s, window, cx| {
        s.open_file(product("b"), "src/main.rs".into(), window, cx)
    });
    assert!(f.shell.read_with(cx, |s, _| s.recent.0.is_empty()));
}

fn found(paths: Vec<String>) -> agentsi_proto::files_api::FilesFindResult {
    agentsi_proto::files_api::FilesFindResult {
        paths,
        truncated: false,
    }
}

#[gpui::test]
fn with_no_query_the_recent_targets_come_first_and_the_layout_keeps_them(cx: &mut TestAppContext) {
    let dir = folder("palette-recent");
    let (layout_file, look_file) = (dir.join("layout.json"), dir.join("look.toml"));
    {
        let (f, cx) = fixture(cx, Persist::Save(Doc::file(&layout_file)), &look_file);
        f.shell.update(cx, |s, _| s.restored = true);
        for spec in [ScreenSpec::git("a"), ScreenSpec::tickets("b")] {
            f.shell
                .update_in(cx, |s, window, cx| s.show_screen(spec, window, cx));
        }
        redraw(cx);
        type_in(&f, cx, "");
        let rows = rows(&f, cx);
        assert_eq!(
            rows[..2],
            [
                ("Tickets · b".to_string(), Kind::Recent),
                ("Git · a".to_string(), Kind::Recent)
            ]
        );
        let first_action = rows.iter().position(|r| r.1 == Kind::Actions).unwrap();
        assert!(rows[..first_action].iter().all(|r| r.1 == Kind::Recent));
        assert_eq!(rows[first_action].0, actions::ENTRIES[0].label);
        f.shell
            .read_with(cx, |s, cx| s.save_now(&Doc::file(&layout_file), cx));
    }
    let saved = layout::read(&Doc::file(&layout_file)).unwrap().unwrap();
    assert_eq!(saved.recent[0].target, "tickets");
    assert_eq!(saved.recent[1].target, "git");
    let (f, cx) = fixture(cx, Persist::Save(Doc::file(&layout_file)), &look_file);
    f.shell.update_in(cx, |s, window, cx| s.restore(window, cx));
    type_in(&f, cx, "");
    assert_eq!(rows(&f, cx)[1], ("Git · a".to_string(), Kind::Recent));
}

#[gpui::test]
fn switch_branch_shows_the_branches_as_a_second_step_and_escape_goes_back(cx: &mut TestAppContext) {
    let dir = folder("palette-branch");
    let (mut f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    type_in(&f, cx, "switch branch");
    assert_eq!(labels(&f, cx), ["Git: Switch branch…"]);
    let _ = received(&mut f.core_end);
    keys(cx, "enter");
    assert_eq!(palette_query(&f, cx), None);
    assert_eq!(asking(&f, cx), Some(Ask::SwitchBranch(product("a"))));
    let sent = received(&mut f.core_end);
    assert!(methods(&sent).contains(&"git.branches"), "{sent:?}");

    let prompt = f
        .shell
        .read_with(cx, |s, _| s.asking.as_ref().unwrap().prompt.clone());
    let branches: agentsi_proto::git_api::GitBranchesResult = serde_json::from_value(json!({
        "local": [
            {"name": "main", "head": "abc", "subject": "s", "current": true},
            {"name": "feat", "head": "def", "subject": "t", "current": false},
        ],
        "remote": [{"name": "origin/main", "head": "abc", "subject": "s", "current": false}],
        "worktrees": [],
    }))
    .unwrap();
    prompt.update(cx, |p, cx| {
        p.set_choices(
            super::palette_actions::branch_choices(&branches),
            0,
            None,
            cx,
        )
    });
    redraw(cx);
    assert_eq!(
        prompt.read_with(cx, |p, _| p.labels()),
        ["main (current)", "feat", "origin/main"]
    );

    keys(cx, "escape");
    assert_eq!(asking(&f, cx), None);
    assert_eq!(
        palette_query(&f, cx).as_deref(),
        Some("switch branch"),
        "Escape goes back to the first step with its query"
    );

    // The answer of the second step switches on the git screen.
    keys(cx, "enter");
    // The owner goes to another product while the question is open.
    cx.dispatch_action(actions::NextSpace);
    redraw(cx);
    let _ = received(&mut f.core_end);
    f.shell.update_in(cx, |s, window, cx| {
        s.asked(PromptEvent::Answer("feat".into()), window, cx)
    });
    redraw(cx);
    let sent = received(&mut f.core_end);
    let switch = sent.iter().find(|r| r["method"] == "git.switch");
    assert_eq!(
        switch.map(|r| (r["params"]["product"].clone(), r["params"]["name"].clone())),
        Some((json!("a"), json!("feat"))),
        "the switch acts on the product that the question named"
    );
    assert_eq!(active_tab(&f, cx), "screen:git");
}

#[gpui::test]
fn move_to_product_from_the_palette_is_a_second_step_too(cx: &mut TestAppContext) {
    let dir = folder("palette-move");
    let (f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    with_tabs(&f, cx);
    let t2 = panel_of(&f, "t2-a", cx);
    f.shell
        .update_in(cx, |s, window, cx| s.select_tab(t2, window, cx));
    type_in(&f, cx, "tab to a product");
    assert_eq!(labels(&f, cx), ["Move the active tab to a product"]);
    keys(cx, "enter");
    assert!(matches!(asking(&f, cx), Some(Ask::MoveTab(_))));
    keys(cx, "escape");
    assert_eq!(palette_query(&f, cx).as_deref(), Some("tab to a product"));
}

#[gpui::test]
fn reopen_closed_tab_opens_the_last_closed_screen_and_terminal_in_their_space(
    cx: &mut TestAppContext,
) {
    let dir = folder("palette-reopen");
    let (mut f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    with_tabs(&f, cx);
    f.shell.update_in(cx, |s, window, cx| {
        s.show_screen(ScreenSpec::git("b"), window, cx)
    });
    redraw(cx);
    let git = f
        .shell
        .update_in(cx, |s, window, cx| s.active_tab(window, cx))
        .unwrap();
    f.shell
        .update_in(cx, |s, window, cx| s.close_tabs(vec![git], window, cx));
    redraw(cx);
    let t2 = panel_of(&f, "t2-a", cx);
    f.shell
        .update_in(cx, |s, window, cx| s.close_tabs(vec![t2], window, cx));
    // t2-a runs a program: the Confirm of the tabs comes first.
    f.shell.update_in(cx, |s, window, cx| {
        s.asked(PromptEvent::Answer("close".into()), window, cx)
    });
    redraw(cx);
    let _ = received(&mut f.core_end);

    cx.dispatch_action(actions::ReopenClosedTab);
    redraw(cx);
    let create = received(&mut f.core_end)
        .into_iter()
        .find(|r| r["method"] == "terminal.create")
        .expect("a new terminal");
    assert_eq!(create["params"]["argv"], json!(["sh"]));
    assert_eq!(create["params"]["cwd"], json!("/"));
    assert_eq!(create["params"]["product"], json!("a"));

    f.shell.update_in(cx, |s, window, cx| {
        s.show_space(SpaceId::Product(product("a")), window, cx)
    });
    cx.dispatch_action(actions::ReopenClosedTab);
    redraw(cx);
    assert_eq!(
        f.shell.read_with(cx, |s, _| s.shown_space().clone()),
        SpaceId::Product(product("b")),
        "the screen opens in its own space"
    );
    assert_eq!(active_tab(&f, cx), "screen:git");
}

#[gpui::test]
fn next_and_previous_space_go_round_the_products(cx: &mut TestAppContext) {
    let dir = folder("palette-spaces");
    let (f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    let shown = |cx: &mut VisualTestContext| f.shell.read_with(cx, |s, _| s.shown_space().clone());
    f.shell.update_in(cx, |s, window, cx| {
        s.select_product(&product("a"), window, cx)
    });
    cx.dispatch_action(actions::NextSpace);
    redraw(cx);
    assert_eq!(shown(cx), SpaceId::Product(product("b")));
    cx.dispatch_action(actions::NextSpace);
    redraw(cx);
    assert_eq!(shown(cx), SpaceId::Product(product("a")));
    cx.dispatch_action(actions::PreviousSpace);
    redraw(cx);
    assert_eq!(shown(cx), SpaceId::Product(product("b")));
}

#[gpui::test]
fn go_to_tab_opens_the_palette_at_the_tab_prefix_and_restart_asks_first(cx: &mut TestAppContext) {
    let dir = folder("palette-entries");
    let (mut f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    type_in(&f, cx, "go to tab");
    assert_eq!(labels(&f, cx), ["Go to tab…"]);
    keys(cx, "enter");
    assert_eq!(palette_query(&f, cx).as_deref(), Some("@"));

    let _ = received(&mut f.core_end);
    cx.dispatch_action(actions::RestartCore);
    redraw(cx);
    assert_eq!(asking(&f, cx), Some(Ask::RestartCore));
    f.shell.update_in(cx, |s, window, cx| {
        s.asked(PromptEvent::Answer(String::new()), window, cx)
    });
    redraw(cx);
    assert!(
        !methods(&received(&mut f.core_end)).contains(&"core.shutdown"),
        "Keep stops nothing"
    );
}

#[gpui::test]
fn each_old_entry_is_found_by_its_old_keywords_in_the_real_palette(cx: &mut TestAppContext) {
    let dir = folder("palette-old");
    let (f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    type_in(&f, cx, "");
    f.shell.read_with(cx, |s, cx| {
        for (label, keywords) in OLD_ENTRIES {
            for k in keywords.iter().copied().chain([*label]) {
                for query in [k.to_string(), format!(">{k}")] {
                    let found = palette::items(&query, s, cx);
                    assert!(
                        found.iter().any(|i| i.label == *label),
                        "{query:?} does not find {label:?}"
                    );
                }
            }
        }
    });
}

#[gpui::test]
fn the_desk_entries_are_found_and_with_no_front_desk_open_they_say_so(cx: &mut TestAppContext) {
    let dir = folder("palette-desk-none");
    let (f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    type_in(&f, cx, "desk: choose");
    assert_eq!(
        labels(&f, cx),
        ["Desk: Choose model…", "Desk: Choose effort…"]
    );
    keys(cx, "enter");
    assert_eq!(asking(&f, cx), None);
    let notices = f.core.read_with(cx, |c, _| c.notices.clone());
    assert_eq!(notices, ["Open the front desk first."]);
}

#[gpui::test]
fn the_desk_model_and_effort_entries_open_a_second_step_with_the_lists_of_the_selects(
    cx: &mut TestAppContext,
) {
    use crate::screens::desk::DeskScreen;
    use agentsi_proto::desk_session_api::DeskChoice;
    use gpui_kit::AppContext as _;

    let dir = folder("palette-desk-pick");
    let (mut f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    let core = f.core.clone();
    let desk = cx.new(|cx| DeskScreen::new("a".into(), core, cx));
    let conversation = desk.read_with(cx, |d, _| d.conversation().clone());
    conversation.update(cx, |c, cx| {
        c.settings_done(
            Ok(DeskChoice {
                model: Some("sonnet".into()),
                effort: None,
                role_model: "claude-opus-5-5".into(),
                role_effort: Some("high".into()),
            }),
            cx,
        )
    });

    type_in(&f, cx, "desk: choose model");
    keys(cx, "enter");
    assert_eq!(asking(&f, cx), Some(Ask::DeskModel));
    let prompt = f
        .shell
        .read_with(cx, |s, _| s.asking.as_ref().unwrap().prompt.clone());
    assert_eq!(
        prompt.read_with(cx, |p, _| p.labels()),
        [
            "Role default (claude-opus-5-5)",
            "Fable",
            "Opus",
            "Sonnet",
            "Haiku"
        ]
    );
    keys(cx, "escape");
    assert_eq!(palette_query(&f, cx).as_deref(), Some("desk: choose model"));

    // An answer stores the pick and keeps the other field.
    keys(cx, "enter");
    let _ = received(&mut f.core_end);
    f.shell.update_in(cx, |s, window, cx| {
        s.asked(PromptEvent::Answer("haiku".into()), window, cx)
    });
    redraw(cx);
    let sent = received(&mut f.core_end);
    let configure = sent.iter().find(|r| r["method"] == "desk.configure");
    assert_eq!(
        configure.map(|r| r["params"].clone()),
        Some(json!({"product": "a", "model": "haiku", "effort": null}))
    );

    type_in(&f, cx, "desk: choose effort");
    keys(cx, "enter");
    assert_eq!(asking(&f, cx), Some(Ask::DeskEffort));
    let prompt = f
        .shell
        .read_with(cx, |s, _| s.asking.as_ref().unwrap().prompt.clone());
    assert_eq!(
        prompt.read_with(cx, |p, _| p.labels()),
        [
            "Role default (high)",
            "low",
            "medium",
            "high",
            "xhigh",
            "max"
        ]
    );
}

#[gpui::test]
fn a_core_of_another_version_shows_a_note_and_its_button_asks_before_the_restart(
    cx: &mut TestAppContext,
) {
    let dir = folder("palette-old-core");
    let (mut f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    let app = env!("CARGO_PKG_VERSION");
    let set = |f: &Fixture, cx: &mut VisualTestContext, version: &str| {
        let (end, _) = std::os::unix::net::UnixStream::pair().unwrap();
        let mut link = crate::link::Link::for_tests(end);
        link.core_version = Some(version.into());
        f.core.update(cx, |c, cx| {
            c.link = std::sync::Arc::new(link);
            cx.notify();
        });
        redraw(cx);
    };
    let old = f.core.read_with(cx, |c, _| c.link.clone());
    set(&f, cx, app);
    assert_eq!(f.core.read_with(cx, |c, _| c.version_note()), None);
    assert!(at(cx, "button:restart-core").is_none());

    set(&f, cx, "0.0.0-old");
    let note = f.core.read_with(cx, |c, _| c.version_note()).unwrap();
    assert!(note.contains("0.0.0-old") && note.contains(app), "{note}");
    // The note shows also with the Products pane hidden.
    cx.dispatch_action(actions::ToggleProducts);
    redraw(cx);
    assert!(at(cx, "button:restart-core").is_some());
    f.core.update(cx, |c, _| c.link = old);
    let _ = received(&mut f.core_end);
    f.core
        .update(cx, |c, _| c.products_error = Some("x".into()));
    click(cx, "button:restart-core");
    assert_eq!(asking(&f, cx), Some(Ask::RestartCore));
    let hint = f.shell.read_with(cx, |s, cx| {
        s.asking.as_ref().unwrap().prompt.read(cx).hint_text()
    });
    assert!(hint.contains("ends 3 open terminals"), "{hint}");
    assert!(!methods(&received(&mut f.core_end)).contains(&"core.shutdown"));
}

#[test]
fn a_program_that_an_install_replaced_starts_again_from_its_path() {
    use super::palette_actions::installed;
    let gone = std::path::PathBuf::from("/no-such/agentsi-app (deleted)");
    assert_eq!(
        installed(gone),
        std::path::Path::new("/no-such/agentsi-app")
    );
    let here = std::env::current_exe().unwrap();
    assert_eq!(installed(here.clone()), here);
}

#[gpui::test]
fn the_restart_question_never_says_that_no_terminal_is_open_when_the_list_failed(
    cx: &mut TestAppContext,
) {
    let dir = folder("palette-unread");
    let (f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    for (unread, words) in [(false, "No terminal is open"), (true, "each open terminal")] {
        f.core.update(cx, |c, _| {
            c.terminals.clear();
            c.terminals_unread = unread;
        });
        cx.dispatch_action(actions::RestartCore);
        redraw(cx);
        let hint = f.shell.read_with(cx, |s, cx| {
            s.asking.as_ref().unwrap().prompt.read(cx).hint_text()
        });
        assert!(hint.contains(words), "{hint}");
    }
}

/// Another program changes a setting: the window takes it with no restart.
#[gpui::test]
fn a_change_of_a_setting_by_the_cli_shows_in_the_window(cx: &mut TestAppContext) {
    use crate::appearance::{current, install};
    use crate::shelf::Shelf;
    use agentsi_ui::appearance::ColorTheme;
    let dir = folder("settings-changed");
    let (mut f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    let shelf = Shelf::empty();
    cx.update(|_, cx| {
        install(cx, Some(shelf.doc("appearance")));
        super::keep_settings(&shelf, &f.core, false, cx);
    });
    let _ = received(&mut f.core_end);
    let changed = serde_json::json!({
        "jsonrpc": "2.0", "method": "settings.changed", "params": {"keys": ["appearance.theme"]}
    });
    f._events
        .unbounded_send(crate::link::LinkEvent::Notification(
            serde_json::from_value(changed).unwrap(),
        ))
        .unwrap();
    redraw(cx);
    let asked = received(&mut f.core_end);
    assert!(methods(&asked).contains(&"settings.get"), "{asked:?}");

    let light = serde_json::json!({"values": {"appearance.theme": "light", "layout.version": 4}});
    let sections = shelf.take(Ok(serde_json::from_value(light).unwrap()));
    cx.update(|_, cx| super::palette_actions::apply_settings(&sections, cx));
    assert_eq!(cx.update(|_, cx| current(cx).theme), ColorTheme::Light);
}
