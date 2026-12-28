//! The settings screen as a whole: the list, the narrow form, the order of the changes and what
//! each section asks the core. Each section has its own tests in its file.

use gpui::TestAppContext;
use gpui_kit::component::input::InputEvent;
use serde_json::json;

use super::{OpenedSection, Section, with_current};
use support::{draw, sent, setup};

mod live;

pub(super) mod support {
    use std::cell::Cell;
    use std::path::PathBuf;
    use std::rc::Rc;
    use std::sync::Arc;

    use agentsi_ui::kit::restart_probes;
    use gpui::{
        Bounds, KeyUpEvent, Keystroke, Modifiers, Pixels, TestAppContext, VisualTestContext,
    };
    use gpui_kit::component::Root;
    use gpui_kit::{AppContext as _, Entity};
    use serde_json::Value;

    use crate::actions::{NewClaude, NewTerminal};
    use crate::link::Link;
    use crate::model::CoreState;
    use crate::screens::settings::dictation::{DictationEnv, DictationGlobal};
    use crate::screens::settings::{Section, SettingsScreen};
    use crate::shelf::Doc;

    pub struct Setup {
        pub screen: Entity<SettingsScreen>,
        /// The panel of the dock, when the screen lives in one.
        pub panel: Option<Entity<crate::screens::ScreenPanel>>,
        pub file: PathBuf,
        pub terminals: Rc<Cell<usize>>,
        pub claudes: Rc<Cell<usize>>,
        // The core side of the link: it must stay open.
        pub core_end: std::os::unix::net::UnixStream,
    }

    impl Setup {
        /// Shows `section`.
        pub fn open(&self, cx: &mut VisualTestContext, section: Section) {
            self.screen.update(cx, |s, cx| s.open_section(section, cx));
            draw(cx);
        }

        /// The core answers the request `asked`.
        pub fn answer(&self, cx: &mut VisualTestContext, asked: &Value, result: Value) {
            let link = self
                .screen
                .read_with(cx, |s, cx| s.core.read(cx).link.clone());
            link.take(&serde_json::json!({"jsonrpc": "2.0", "id": asked["id"], "result": result}));
            draw(cx);
        }
    }

    /// Draws until a popup is in its place.
    pub fn draw(cx: &mut VisualTestContext) {
        for _ in 0..3 {
            cx.update(|window, cx| {
                window.simulate_next_frame(cx);
                restart_probes();
                window.draw(cx).clear(cx);
            });
            cx.run_until_parked();
        }
        cx.update(|window, cx| {
            restart_probes();
            window.draw(cx).clear(cx);
        });
    }

    fn bounds(cx: &mut VisualTestContext, name: &str) -> Option<Bounds<Pixels>> {
        // The tests are short-lived, so a leaked name costs nothing.
        cx.debug_bounds(Box::leak(name.to_string().into_boxed_str()))
    }

    /// The controls in the part `name` of the screen, in their order.
    pub fn controls(cx: &mut VisualTestContext, name: &str) -> Vec<Bounds<Pixels>> {
        let part = bounds(cx, name).unwrap_or_else(|| panic!("{name} is drawn"));
        (0..600)
            .filter_map(|i| bounds(cx, &format!("kit-control-{i}")))
            .filter(|c| part.contains(&c.center()))
            .collect()
    }

    /// Clicks the control `at` of the part `name`.
    pub fn press_at(cx: &mut VisualTestContext, name: &str, at: usize) {
        let control = controls(cx, name)[at];
        cx.simulate_click(control.center(), Modifiers::none());
        draw(cx);
    }

    /// Clicks the first control of the part `name`.
    pub fn press(cx: &mut VisualTestContext, name: &str) {
        press_at(cx, name, 0);
    }

    /// Presses keys, one after the other.
    pub fn keys(cx: &mut VisualTestContext, keys: &'static str) {
        for key in keys.split(' ') {
            cx.simulate_keystrokes(key);
            // A press on a control ends when the key goes up.
            let keystroke = Keystroke::parse(key).expect("a key");
            cx.simulate_event(KeyUpEvent { keystroke });
            draw(cx);
        }
    }

    /// Opens the select `name` and presses `with` in its list.
    pub fn pick(cx: &mut VisualTestContext, name: &str, with: &'static str) {
        press(cx, name);
        keys(cx, with);
    }

    /// The requests of the screen since the last read.
    pub fn sent(t: &mut Setup) -> Vec<Value> {
        t.core_end.set_nonblocking(true).unwrap();
        let mut out = Vec::new();
        while let Some(f) = agentsi_proto::frame::read_frame(&mut t.core_end)
            .ok()
            .flatten()
        {
            out.push(serde_json::from_slice(&f.payload).unwrap());
        }
        out
    }

    /// A settings screen in a window, on a key file in a folder of its own. `NewTerminal` and
    /// `NewClaude` count their runs.
    pub fn setup<'a>(
        cx: &'a mut TestAppContext,
        file_text: Option<&str>,
    ) -> (Setup, &'a mut VisualTestContext) {
        setup_with(cx, file_text, None)
    }

    pub fn setup_with<'a>(
        cx: &'a mut TestAppContext,
        file_text: Option<&str>,
        dictation: Option<DictationEnv>,
    ) -> (Setup, &'a mut VisualTestContext) {
        let global = dictation.map(DictationGlobal::Ready);
        build(cx, file_text, global, false)
    }

    /// The same, with any value of the dictation global.
    pub fn setup_global(
        cx: &mut TestAppContext,
        global: DictationGlobal,
    ) -> (Setup, &mut VisualTestContext) {
        build(cx, None, Some(global), false)
    }

    /// The same, with the screen in a `ScreenPanel`, as the dock holds it.
    pub fn setup_panel<'a>(
        cx: &'a mut TestAppContext,
        file_text: Option<&str>,
        dictation: Option<DictationEnv>,
    ) -> (Setup, &'a mut VisualTestContext) {
        let global = dictation.map(DictationGlobal::Ready);
        build(cx, file_text, global, true)
    }

    fn build<'a>(
        cx: &'a mut TestAppContext,
        file_text: Option<&str>,
        dictation: Option<DictationGlobal>,
        in_panel: bool,
    ) -> (Setup, &'a mut VisualTestContext) {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "agentsi-settings-{}-{}",
            std::process::id(),
            N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("keys.toml");
        if let Some(text) = file_text {
            std::fs::write(&file, text).unwrap();
        }
        let (terminals, claudes) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
        cx.update(agentsi_ui::init);
        cx.update(|cx| {
            if let Some(env) = dictation {
                cx.set_global(env);
            }
            crate::actions::bind_from(cx, Some(Doc::file(&file)));
            crate::appearance::install(
                cx,
                Some(Doc::file(&file.with_file_name("appearance.toml"))),
            );
            let t = terminals.clone();
            cx.on_action(move |_: &NewTerminal, _| t.set(t.get() + 1));
            let r = claudes.clone();
            cx.on_action(move |_: &NewClaude, _| r.set(r.get() + 1));
        });
        let (end, core_end) = std::os::unix::net::UnixStream::pair().unwrap();
        let core = cx.new(|_| CoreState::new(Arc::new(Link::for_tests(end))));
        let slot = Rc::new(Cell::new(None));
        let made = slot.clone();
        let (_, cx) = cx.add_window_view(move |window, cx| {
            let (panel, screen, view) = if in_panel {
                let spec = crate::screens::ScreenSpec::settings();
                let panel = cx.new(|cx| crate::screens::ScreenPanel::new(spec, core, window, cx));
                let screen = panel.read(cx).settings().unwrap();
                (Some(panel.clone()), screen, panel.into())
            } else {
                let screen = cx.new(|cx| SettingsScreen::new(core, cx));
                (None, screen.clone(), gpui_kit::AnyView::from(screen))
            };
            made.set(Some((panel, screen)));
            Root::new(view, window, cx)
        });
        let (panel, screen) = slot.take().unwrap();
        // Each section fits, so a test needs no scroll.
        cx.simulate_resize(gpui::size(Pixels::from(1280.), Pixels::from(4000.)));
        draw(cx);
        (
            Setup {
                screen,
                panel,
                file,
                terminals,
                claudes,
                core_end,
            },
            cx,
        )
    }
}

fn page(cx: &mut gpui::VisualTestContext, section: Section) -> bool {
    let name = format!("settings-page:{}", section.id());
    cx.debug_bounds(Box::leak(name.into_boxed_str())).is_some()
}

fn methods(t: &mut support::Setup) -> Vec<String> {
    sent(t)
        .iter()
        .map(|r| r["method"].as_str().unwrap().to_string())
        .collect()
}

#[gpui::test]
fn a_click_in_the_list_shows_only_that_section_and_the_keys_move_in_the_list(
    cx: &mut TestAppContext,
) {
    let (_t, cx) = setup(cx, None);
    assert!(page(cx, Section::You), "the first section");
    let at = Section::ALL
        .iter()
        .position(|s| *s == Section::Git)
        .unwrap();
    support::press_at(cx, "settings-nav", at);
    assert!(page(cx, Section::Git) && !page(cx, Section::You));
    assert_eq!(
        cx.update(|_, cx| cx.try_global::<OpenedSection>().copied()),
        Some(OpenedSection(Section::Git))
    );
    // The click gave the list its cursor. The Tab key gives it the focus.
    support::keys(cx, "tab");
    support::keys(cx, "down enter");
    assert!(page(cx, Section::GitHub));
    support::keys(cx, "home enter");
    assert!(page(cx, Section::You));
}

#[gpui::test]
fn a_section_asks_the_core_only_when_it_opens(cx: &mut TestAppContext) {
    let (mut t, cx) = setup(cx, None);
    assert_eq!(methods(&mut t), ["registry.get"]);
    t.open(cx, Section::Appearance);
    assert!(methods(&mut t).is_empty());
    t.open(cx, Section::Health);
    assert_eq!(methods(&mut t), ["core.doctor"]);
    t.open(cx, Section::ElevenLabs);
    let asked = methods(&mut t);
    assert!(asked.contains(&"elevenlabs.get".to_string()));
    assert!(
        !asked.iter().any(|m| m.starts_with("elevenlabs.key")
            || m == "elevenlabs.voices"
            || m == "elevenlabs.usage"),
        "no request can leave the machine before the switch is known: {asked:?}"
    );
}

#[gpui::test]
fn a_narrow_area_has_a_choice_in_place_of_the_list_and_every_section_fits(cx: &mut TestAppContext) {
    let (t, cx) = setup(cx, None);
    for (width, text_offset) in [(420., 0), (1000., 14), (420., 14)] {
        cx.update(|_, cx| agentsi_ui::appearance::Appearance { text_offset }.apply(cx));
        cx.simulate_resize(gpui::size(
            gpui::Pixels::from(width),
            gpui::Pixels::from(6000.),
        ));
        draw(cx);
        assert!(
            cx.debug_bounds("settings-nav").is_none(),
            "{width} px at +{text_offset}: the list is gone"
        );
        for section in Section::ALL {
            t.open(cx, section);
            assert!(page(cx, section), "{section:?}");
            let edge = gpui::Pixels::from(width + 0.5);
            for i in 0..600 {
                for kind in ["text", "control"] {
                    let name = format!("kit-{kind}-{i}");
                    let Some(b) = cx.debug_bounds(Box::leak(name.clone().into_boxed_str())) else {
                        continue;
                    };
                    assert!(
                        b.left() >= gpui::Pixels::ZERO && b.right() <= edge,
                        "{section:?} at {width} px and +{text_offset}: {name} is {b:?}"
                    );
                }
            }
        }
    }
    cx.update(|_, cx| agentsi_ui::appearance::Appearance::default().apply(cx));
}

#[gpui::test]
fn the_tab_key_reaches_each_control_and_brings_it_into_view(cx: &mut TestAppContext) {
    let (t, cx) = setup(cx, None);
    for section in [Section::Keys, Section::Terminal, Section::Data] {
        t.open(cx, section);
        let high = gpui::Pixels::from(500.);
        cx.simulate_resize(gpui::size(gpui::Pixels::from(1280.), high));
        cx.update(|window, cx| window.blur(cx));
        draw(cx);
        let mut stops = std::collections::BTreeSet::new();
        for stop in 0..60 {
            support::keys(cx, "tab");
            // The first stop is the list. A text field and a terminal show a caret of their own.
            let Some(ring) = cx.debug_bounds("kit-focus-ring") else {
                continue;
            };
            let focus = cx.update(|window, cx| format!("{:?}", window.focused(cx)));
            if !stops.insert(focus) {
                break;
            }
            assert!(
                ring.top() >= gpui::Pixels::ZERO && ring.bottom() <= high,
                "{section:?}, stop {stop}: {ring:?}"
            );
        }
        assert!(stops.len() > 8, "{section:?}: {} stops", stops.len());
    }
}

#[gpui::test]
fn the_page_keys_scroll_the_section_from_the_page_and_from_the_list(cx: &mut TestAppContext) {
    let (t, cx) = setup(cx, None);
    t.open(cx, Section::Keys);
    let size = gpui::size(gpui::Pixels::from(1280.), gpui::Pixels::from(360.));
    cx.simulate_resize(size);
    draw(cx);
    let at = |cx: &mut gpui::VisualTestContext| {
        t.screen
            .read_with(cx, |s, _| f32::from(-s.scroll.offset().y))
    };
    let focus = t.screen.read_with(cx, |s, _| s.focus_handle());
    cx.update(|window, cx| window.focus(&focus, cx));
    support::keys(cx, "pagedown");
    let page = at(cx);
    assert!(page > 160., "{page}");
    support::keys(cx, "end");
    let end = at(cx);
    assert!(end > page);
    support::keys(cx, "pagedown");
    assert_eq!(at(cx), end, "the end stops it");
    support::keys(cx, "home");
    support::keys(cx, "pageup");
    assert_eq!(at(cx), 0., "the top stops it");
    // The Tab key goes to the list, and the same keys scroll the page.
    cx.update(|window, cx| window.blur(cx));
    support::keys(cx, "tab");
    support::keys(cx, "pagedown");
    assert_eq!(at(cx), page);
    t.open(cx, Section::Terminal);
    assert_eq!(at(cx), 0., "a section starts at its top");
}

#[gpui::test]
fn an_answer_that_came_during_a_change_is_asked_again(cx: &mut TestAppContext) {
    use agentsi_proto::settings_api::{SettingsSet, SettingsSetParams};
    let (mut t, cx) = setup(cx, None);
    t.screen.update(cx, |s, cx| {
        s.write::<SettingsSet>("a", SettingsSetParams::default(), cx)
    });
    t.open(cx, Section::GitHub);
    sent(&mut t);
    t.screen.update(cx, |s, cx| s.next_write(cx));
    assert_eq!(methods(&mut t), ["activity.settings"]);
}

#[gpui::test]
fn a_key_that_waits_for_its_test_is_not_stored_after_the_owner_leaves(cx: &mut TestAppContext) {
    let (mut t, cx) = setup(cx, None);
    t.open(cx, Section::ElevenLabs);
    t.screen.update(cx, |s, cx| {
        s.eleven.settings = super::Load::Ready(
            serde_json::from_value(json!({"enabled": false, "text_leaves_machine": true,
                "privacy": "", "key": null, "model": "m", "default_voice": null, "agents": {}}))
            .unwrap(),
        );
        cx.notify();
    });
    draw(cx);
    let line = t
        .screen
        .read_with(cx, |s, _| s.eleven.typed().cloned())
        .unwrap();
    line.update_in(cx, |l, window, cx| l.set_value("sk_0123456789", window, cx));
    sent(&mut t);
    support::press(cx, "key-add");
    let asked = sent(&mut t);
    assert_eq!(asked[0]["method"], "elevenlabs.key.test");
    t.open(cx, Section::You);
    t.screen.read_with(cx, |s, _| {
        assert!(s.eleven.typed().is_none() && !s.eleven.storing)
    });
    sent(&mut t);
    // The answer comes after that.
    t.answer(cx, &asked[0], json!({"ok": true, "message": "ok"}));
    assert!(methods(&mut t).is_empty(), "no key.set");
}

#[gpui::test]
fn changes_go_to_the_core_one_by_one_and_a_refusal_shows_under_its_control(
    cx: &mut TestAppContext,
) {
    use agentsi_proto::settings_api::{SettingChange, SettingsSet, SettingsSetParams};
    let (mut t, cx) = setup(cx, None);
    sent(&mut t);
    let change = |key: &str| SettingsSetParams {
        changes: vec![SettingChange {
            key: key.into(),
            value: json!(1),
        }],
    };
    t.screen.update(cx, |s, cx| {
        s.write::<SettingsSet>("a", change("a"), cx);
        s.write::<SettingsSet>("b", change("b"), cx);
    });
    assert_eq!(methods(&mut t), ["settings.set"], "the second one waits");
    t.screen.update(cx, |s, cx| {
        s.refused.insert("a".into(), "Use text.".into());
        s.next_write(cx);
        assert_eq!(s.refusal("a").as_deref(), Some("Use text."));
        assert!(s.writing);
        s.next_write(cx);
        assert!(!s.writing);
    });
    // After the last one the screen reads what the core has.
    assert_eq!(methods(&mut t), ["settings.set", "registry.get"]);
}

#[gpui::test]
fn a_name_applies_with_enter_and_an_empty_one_is_refused(cx: &mut TestAppContext) {
    let (mut t, cx) = setup(cx, None);
    sent(&mut t);
    let registry = serde_json::from_value(json!({
        "owner": {"name": "Ana", "language": "English"}, "products": []
    }))
    .unwrap();
    t.screen.update(cx, |s, cx| s.you_loaded(Ok(registry), cx));
    draw(cx);
    let name = t.screen.read_with(cx, |s, _| s.you.name());
    assert_eq!(name.read_with(cx, |l, _| l.value().to_string()), "Ana");
    for (text, asked) in [("", 0), ("Eva", 1), ("Eva", 0)] {
        name.update_in(cx, |l, window, cx| {
            l.set_value(text, window, cx);
            cx.emit(InputEvent::Blur);
        });
        draw(cx);
        let now = sent(&mut t);
        assert_eq!(now.len(), asked, "{text:?}: {now:?}");
        if asked > 0 {
            assert_eq!(now[0]["params"], json!({"owner": {"name": "Eva"}}));
        }
    }
    // The language is a choice, and it applies at once. It waits for the change before it.
    support::press_at(cx, "language", 1);
    t.screen.update(cx, |s, cx| s.next_write(cx));
    let now = sent(&mut t);
    assert_eq!(now[0]["params"], json!({"owner": {"language": "Spanish"}}));
}

#[test]
fn a_value_that_the_choice_does_not_have_goes_in_at_its_place() {
    assert_eq!(with_current(&[1, 5, 10], 5), (vec![1, 5, 10], 1));
    assert_eq!(with_current(&[1, 5, 10], 7), (vec![1, 5, 7, 10], 2));
    assert_eq!(with_current(&[1, 5, 10], 99), (vec![1, 5, 10, 99], 3));
}

#[test]
fn a_word_of_an_older_layout_opens_the_section_that_has_its_settings() {
    for (id, section) in [
        ("owner", Section::You),
        ("fonts", Section::Appearance),
        ("voice-models", Section::Voice),
        ("voices", Section::Voice),
        ("vocabulary", Section::Talk),
        ("dictation-key", Section::Talk),
    ] {
        assert_eq!(Section::from_id(id), Some(section), "{id}");
    }
    for gone in ["guide", "features", "old-layout"] {
        assert_eq!(Section::from_id(gone), None, "{gone}");
    }
}
