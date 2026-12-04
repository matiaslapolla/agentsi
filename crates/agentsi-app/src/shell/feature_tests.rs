//! The feature toggles over the real shell and sidebar, with a fake core: a feature page that is
//! off shows no row in the Products tree and no Settings section, and the palette still opens it.

use gpui::{TestAppContext, VisualTestContext};

use super::Persist;
use super::tests::{Fixture, active_tab, at, fixture, folder, redraw};
use crate::actions;
use crate::features::{Feature, Features};
use crate::model::ProductRef;
use crate::screens::ScreenSpec;
use crate::screens::settings::{OpenedSection, Section};

fn apply(cx: &mut VisualTestContext, features: Features) {
    cx.update(|_, cx| features.apply(cx));
    redraw(cx);
}

fn with(feature: Feature) -> Features {
    let mut f = Features::default();
    f.set(feature, true);
    f
}

/// The rows of feature pages in the Products tree, and the sections of feature pages in the
/// Settings list.
const PAGE_ROWS: [&str; 6] = [
    "tree-row:product-a-screen-desk",
    "tree-row:product-a-screen-git",
    "tree-row:product-a-screen-roles",
    "tree-row:product-a-screen-memory",
    "tree-row:product-a-screen-setup",
    "tree-row:home-screen-guide",
];
const PAGE_SECTIONS: [&str; 5] = [
    "tree-row:settings-section-voice-models",
    "tree-row:settings-section-vocabulary",
    "tree-row:settings-section-voices",
    "tree-row:settings-section-git",
    "tree-row:settings-section-guide",
];

#[gpui::test]
fn feature_pages_all_off_hide_their_rows_and_settings_sections_and_git_comes_back_with_no_restart(
    cx: &mut TestAppContext,
) {
    let dir = folder("feature-pages-off");
    let (f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    apply(cx, Features::default());
    let a = ProductRef {
        host: None,
        id: "a".into(),
    };
    f.shell.update_in(cx, |s, window, cx| {
        for spec in [
            ScreenSpec::desk(&a),
            ScreenSpec::git("a"),
            ScreenSpec::roles("a"),
            ScreenSpec::memory("a"),
            ScreenSpec::setup("a"),
            ScreenSpec::guide(),
            ScreenSpec::settings(),
        ] {
            s.show_screen(spec, window, cx);
        }
    });
    redraw(cx);
    assert_eq!(active_tab(&f, cx), "screen:settings");
    assert!(
        at(cx, "tree-row:home-screen-settings").is_some(),
        "a screen of no feature page keeps its row"
    );
    assert!(at(cx, "tree-row:settings-section-terminal").is_some());
    for row in PAGE_ROWS.into_iter().chain(PAGE_SECTIONS) {
        assert!(at(cx, row).is_none(), "{row} is hidden");
    }

    // Git on: its row and its section come back, the open tabs stayed open.
    apply(cx, with(Feature::Git));
    assert!(at(cx, "tree-row:product-a-screen-git").is_some());
    assert!(at(cx, "tree-row:settings-section-git").is_some());
    assert!(at(cx, "tree-row:product-a-screen-desk").is_none());
    apply(cx, Features::default());
    assert!(at(cx, "tree-row:product-a-screen-git").is_none());
    assert!(at(cx, "tree-row:settings-section-git").is_none());
}

/// Opens the palette, types `query` and presses Enter.
fn run_palette(f: &Fixture, cx: &mut VisualTestContext, query: &str) {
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
    let found = f.shell.read_with(cx, |s, cx| {
        crate::palette::items(query, s, cx)
            .into_iter()
            .map(|i| i.label.to_string())
            .collect::<Vec<_>>()
    });
    assert_eq!(found, [query], "one item for {query}");
    cx.simulate_keystrokes("enter");
    redraw(cx);
}

fn opened_section(cx: &mut VisualTestContext) -> Option<Section> {
    cx.update(|_, cx| cx.try_global::<OpenedSection>().map(|s| s.0))
}

#[gpui::test]
fn feature_pages_open_from_the_palette_with_all_toggles_off(cx: &mut TestAppContext) {
    let dir = folder("feature-pages-palette");
    let (f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    apply(cx, Features::default());
    for (page, tab) in [
        ("Desk", "screen:desk"),
        ("Git", "screen:git"),
        ("Setup", "screen:setup"),
        ("Roles", "screen:roles"),
        ("Memory", "screen:memory"),
        ("Guide", "screen:guide"),
    ] {
        run_palette(&f, cx, &format!("Page: {page}"));
        assert_eq!(active_tab(&f, cx), tab, "the page {page}");
    }
    run_palette(&f, cx, "Page: Voice");
    assert_eq!(active_tab(&f, cx), "screen:settings");
    assert_eq!(opened_section(cx), Some(Section::VoiceModels));
    assert!(
        at(cx, "settings-page:voice-models").is_some(),
        "the section shows though its toggle is off"
    );
    run_palette(&f, cx, "Page: Hosts");
    assert_eq!(active_tab(&f, cx), "screen:settings");
    assert_eq!(opened_section(cx), Some(Section::Hosts));
}

#[gpui::test]
fn the_features_section_turns_git_on_and_off_with_no_restart_and_keeps_the_open_git_tab(
    cx: &mut TestAppContext,
) {
    let dir = folder("feature-pages-section");
    let file = dir.join(crate::features::FILE_NAME);
    cx.update(|cx| crate::features::install(cx, Some(file.clone())));
    let (f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    f.shell.update_in(cx, |s, window, cx| {
        s.show_screen(ScreenSpec::git("a"), window, cx);
        s.show_screen(ScreenSpec::settings_at(Section::Features), window, cx);
    });
    redraw(cx);
    assert!(at(cx, "settings-page:features").is_some());
    assert!(at(cx, "tree-row:product-a-screen-git").is_none());

    let toggle = at(cx, "feature-toggle:git").expect("the Git toggle is drawn");
    cx.simulate_click(toggle.center(), gpui::Modifiers::none());
    redraw(cx);
    assert!(cx.update(|_, cx| Features::get(cx).on(Feature::Git)));
    assert!(at(cx, "tree-row:product-a-screen-git").is_some());
    assert!(at(cx, "tree-row:settings-section-git").is_some());
    let saved = crate::features::read(&file).0;
    assert!(saved.on(Feature::Git) && !saved.on(Feature::Desk));

    let toggle = at(cx, "feature-toggle:git").expect("the Git toggle is drawn");
    cx.simulate_click(toggle.center(), gpui::Modifiers::none());
    redraw(cx);
    assert!(at(cx, "tree-row:product-a-screen-git").is_none());
    let git_tab = f.shell.read_with(cx, |s, cx| {
        s.tab_rows(cx)
            .values()
            .flatten()
            .any(|r| r.key == crate::tree::ItemKey::Screen(crate::screens::ScreenKind::Git, None))
    });
    assert!(git_tab, "the open Git tab stays open");
}
