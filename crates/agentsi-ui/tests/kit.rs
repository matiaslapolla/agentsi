//! The kit, measured and driven with no display. The specimens are the ones of the gallery.
#[path = "../examples/gallery/specimens.rs"]
mod specimens;

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;
use std::time::Duration;

use agentsi_ui::appearance::{Appearance, ColorTheme, Motion};
use agentsi_ui::kit::{self, *};
use agentsi_ui::palette::{Palette as Colors, current_palette};
use gpui::{KeyUpEvent, Keystroke, TestAppContext, VisualTestContext};
use gpui_kit::component::Root;
use gpui_kit::{
    App, AppContext as _, Bounds, Context, InteractiveElement as _, IntoElement, Modifiers,
    ParentElement as _, Pixels, Render, SharedString, Styled as _, Window, div, point, px,
};
use specimens::{Build, STATES, Specimen};

/// One element in a column of the width `width`.
struct Host {
    width: f32,
    build: Build,
}

impl Render for Host {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(
            div()
                .id("host")
                .debug_selector(|| "host".into())
                .relative()
                .w(px(self.width))
                .min_h(px(400.))
                .child((self.build)(window, cx)),
        )
    }
}

fn host(cx: &mut TestAppContext, width: f32, build: Build) -> &mut VisualTestContext {
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let host = cx.new(|_| Host { width, build });
        Root::new(host, window, cx)
    });
    settle(cx);
    cx
}

fn show<E: IntoElement>(
    cx: &mut TestAppContext,
    build: impl Fn(&mut Window, &mut App) -> E + 'static,
) -> &mut VisualTestContext {
    cx.update(agentsi_ui::init);
    // A popup is there at once, with its full color.
    cx.update(|cx| Motion::Reduced.apply(cx));
    host(
        cx,
        600.,
        Rc::new(move |window, cx| build(window, cx).into_any_element()),
    )
}

/// Draws until a popup is in its place.
fn settle(cx: &mut VisualTestContext) {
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

fn press(cx: &mut VisualTestContext, keys: &'static str) {
    for key in keys.split(' ') {
        cx.simulate_keystrokes(key);
        // A press on a control ends when the key goes up.
        let keystroke = Keystroke::parse(key).expect("a key");
        cx.simulate_event(KeyUpEvent { keystroke });
        settle(cx);
    }
}

fn bounds(cx: &mut VisualTestContext, name: String) -> Option<Bounds<Pixels>> {
    // The tests are short-lived, so a leaked name costs nothing.
    cx.debug_bounds(Box::leak(name.into_boxed_str()))
}

/// Each text or control that the last draw has.
fn probes(cx: &mut VisualTestContext, kind: &str) -> Vec<Bounds<Pixels>> {
    (0..400)
        .filter_map(|i| bounds(cx, format!("kit-{kind}-{i}")))
        .collect()
}

/// A line of 2 px in the accent: the focus ring, or the border of a tab.
fn shows_focus(cx: &mut VisualTestContext) -> bool {
    let accent = current_palette().accent.hsla();
    cx.update(|window, _| {
        let width = 2. * window.scale_factor();
        window
            .painted_quads()
            .iter()
            .any(|q| q.border_widths.top.0 >= width && q.border_color == accent)
    })
}

#[test]
fn the_gallery_has_each_component_in_each_of_its_states() {
    let mut have = BTreeSet::new();
    for s in specimens::all() {
        assert!(
            have.insert((s.component, s.state)),
            "{s:?} is there twice",
            s = (s.component, s.state)
        );
    }
    let want: BTreeSet<_> = STATES
        .iter()
        .flat_map(|(c, states)| states.iter().map(move |s| (*c, *s)))
        .collect();
    assert_eq!(have, want);
}

/// 200 characters in each text, at 3 widths and at the largest text size: nothing leaves the
/// column, and each control holds its text.
#[gpui::test]
fn long_text_stays_in_its_place(cx: &mut TestAppContext) {
    cx.update(agentsi_ui::init);
    cx.update(|cx| Motion::Reduced.apply(cx));
    specimens::use_long_text(true);
    let all: Vec<Specimen> = specimens::all().into_iter().filter(|s| !s.scene).collect();
    let mut failures = Vec::new();
    for text_offset in [0, 4] {
        cx.update(|cx| Appearance { text_offset }.apply(cx));
        for width in [280., 520., 880.] {
            for s in &all {
                let cx = host(cx, width, s.build.clone());
                let what = format!("{} {}, {width} px, +{text_offset}", s.component, s.state);
                let texts = probes(cx, "text");
                let controls = probes(cx, "control");
                let floats = s.room > 0.;
                for b in texts.iter().chain(&controls) {
                    // What floats can be wider than its button. It stays in the window.
                    let edge = if floats { px(1920.) } else { px(width) };
                    if b.left() < px(-0.5) || b.right() > edge + px(0.5) {
                        failures.push(format!("{what}: {:?} to {:?}", b.left(), b.right()));
                    }
                }
                for t in &texts {
                    let (w, h) = (f32::from(t.size.width), f32::from(t.size.height));
                    if w > 0. && w < 40. && h > 40. {
                        failures.push(format!("{what}: a text of {w} px breaks at each letter"));
                    }
                }
                for c in &controls {
                    for t in &texts {
                        let over = c.intersect(t);
                        let outside = !c.contains(&t.center());
                        if !floats
                            && outside
                            && over.size.width > px(1.)
                            && over.size.height > px(1.)
                        {
                            failures.push(format!("{what}: {:?} is over {:?}", c, t));
                        }
                        let inside = t.left() >= c.left()
                            && t.right() <= c.right()
                            && t.center().y > c.top()
                            && t.center().y < c.bottom();
                        if inside && (t.top() < c.top() || t.bottom() > c.bottom()) {
                            failures.push(format!("{what}: a control of {:?} cuts {:?}", c, t));
                        }
                    }
                }
                cx.update(|window, _| window.remove_window());
            }
        }
    }
    specimens::use_long_text(false);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The Tab key reaches the controls of each component, and each stop shows the focus.
#[gpui::test]
fn each_component_works_with_the_tab_key_and_shows_the_focus(cx: &mut TestAppContext) {
    cx.update(agentsi_ui::init);
    cx.update(|cx| Motion::Reduced.apply(cx));
    let still = ["text", "status", "header", "progress"];
    for s in specimens::all() {
        let normal = ["normal", "selected"].contains(&s.state);
        if !normal || still.contains(&s.component) || s.component == "palette" {
            continue;
        }
        let cx = host(cx, 600., s.build.clone());
        let what = format!("{} {}", s.component, s.state);
        assert!(!shows_focus(cx), "{what}: no focus at first");
        for stop in 0..3 {
            press(cx, "tab");
            let focused = cx.update(|window, cx| window.focused(cx).is_some());
            assert!(focused, "{what}: stop {stop} takes the focus");
            assert!(shows_focus(cx), "{what}: stop {stop} shows the focus");
        }
        cx.update(|window, _| window.remove_window());
    }
}

#[gpui::test]
fn with_reduced_motion_no_component_asks_for_a_frame(cx: &mut TestAppContext) {
    cx.update(agentsi_ui::init);
    cx.update(|cx| Motion::Reduced.apply(cx));
    for s in specimens::all() {
        let cx = host(cx, 600., s.build.clone());
        // The pointer and a key change the state of what is under them.
        for control in probes(cx, "control").into_iter().take(2) {
            cx.simulate_mouse_move(control.center(), None, Modifiers::none());
            cx.update(|window, cx| window.draw(cx).clear(cx));
            let frames = cx.update(|window, cx| window.simulate_next_frame(cx));
            assert_eq!(frames, 0, "{} {}", s.component, s.state);
        }
        cx.update(|window, _| window.remove_window());
    }
}

#[gpui::test]
fn a_hover_moves_with_full_motion_and_then_the_window_rests(cx: &mut TestAppContext) {
    let cx = show(cx, |_, _| Button::primary("b", "Merge").on_press(|_, _| {}));
    // The pointer of a test starts at the corner, which is on the button.
    cx.simulate_mouse_move(point(px(500.), px(300.)), None, Modifiers::none());
    settle(cx);
    cx.update(|_, cx| Motion::Full.apply(cx));
    let button = probes(cx, "control")[0];
    cx.simulate_mouse_move(button.center(), None, Modifiers::none());
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let frames = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let frames = window.simulate_next_frame(cx);
            window.draw(cx).clear(cx);
            frames
        })
    };
    assert!(frames(cx) > 0, "the fill moves");
    cx.executor().advance_clock(Duration::from_secs(1));
    frames(cx);
    assert_eq!(frames(cx), 0, "nothing moves at rest");
}

/// Counts what a specimen reports.
#[derive(Clone, Default)]
struct Log(Rc<RefCell<Vec<String>>>);

impl Log {
    fn on(&self, what: &str) -> impl Fn(&mut Window, &mut App) + 'static {
        let (log, what) = (self.clone(), what.to_string());
        move |_, _| log.add(&what)
    }
    fn add(&self, what: &str) {
        self.0.borrow_mut().push(what.into());
    }
    fn take(&self) -> Vec<String> {
        self.0.take()
    }
}

#[gpui::test]
fn enter_and_space_press_a_button_and_a_button_that_is_off_takes_nothing(cx: &mut TestAppContext) {
    let log = Log::default();
    let l = log.clone();
    let cx = show(cx, move |_, _| {
        layout::column(Gap::Small)
            .child(
                Button::primary("off", "Off")
                    .disabled(true)
                    .on_press(l.on("off")),
            )
            .child(
                Button::primary("busy", "Busy")
                    .loading(true)
                    .on_press(l.on("busy")),
            )
            .child(Button::primary("on", "On").on_press(l.on("on")))
    });
    for b in probes(cx, "control") {
        cx.simulate_click(b.center(), Modifiers::none());
    }
    assert_eq!(log.take(), ["on"]);
    cx.update(|window, cx| window.blur(cx));
    // The first stop is the button that works. It keeps the focus while it is busy.
    press(cx, "tab");
    press(cx, "enter");
    assert!(log.take().is_empty(), "a busy button takes no key");
    press(cx, "tab");
    press(cx, "enter");
    press(cx, "space");
    assert_eq!(log.take(), ["on", "on"]);
}

#[gpui::test]
fn the_arrows_move_in_a_list_and_enter_opens_the_row(cx: &mut TestAppContext) {
    let log = Log::default();
    let l = log.clone();
    let cx = show(cx, move |_, _| {
        Rows::new("rows", "Projects").rows(["a", "b", "c", "d"].map(|id| {
            Row::new(id, id)
                .disabled(id == "b")
                .selected(id == "c")
                .on_open(l.on(id))
        }))
    });
    press(cx, "tab enter");
    assert_eq!(log.take(), ["c"], "the cursor starts on the selected row");
    press(cx, "home enter");
    press(cx, "down enter");
    press(cx, "end enter");
    press(cx, "down space");
    press(cx, "up enter");
    assert_eq!(log.take(), ["a", "c", "d", "a", "d"]);
    let row = probes(cx, "control")[1];
    cx.simulate_click(row.center(), Modifiers::none());
    assert!(log.take().is_empty(), "a row that is off does not open");
}

#[gpui::test]
fn a_menu_opens_runs_an_item_and_closes_with_the_keys(cx: &mut TestAppContext) {
    let log = Log::default();
    let l = log.clone();
    let cx = show(cx, move |_, _| {
        Menu::new("menu", "Actions")
            .item(MenuItem::new("Off", l.on("off")).disabled(true))
            .item(MenuItem::new("Rename", l.on("rename")))
            .item(MenuItem::new("Delete", l.on("delete")).danger())
    });
    let open = |cx: &mut VisualTestContext| probes(cx, "control").len() > 1;
    press(cx, "tab");
    assert!(!open(cx));
    press(cx, "enter");
    assert!(open(cx));
    press(cx, "down enter");
    assert_eq!(log.take(), ["delete"]);
    assert!(!open(cx), "an item closes the menu");
    assert!(shows_focus(cx), "the focus is back on the button");
    press(cx, "space");
    assert!(open(cx));
    press(cx, "escape");
    assert!(!open(cx));
    assert!(log.take().is_empty());
}

#[gpui::test]
fn a_select_opens_with_down_finds_by_letter_and_chooses(cx: &mut TestAppContext) {
    let chosen = Rc::new(Cell::new(None));
    let c = chosen.clone();
    let cx = show(cx, move |_, _| {
        let set = c.clone();
        Select::new("s", "Model", ["Opus", "Sonnet", "Haiku"], c.get())
            .on_choose(move |i, _, _| set.set(Some(i)))
    });
    let open = |cx: &mut VisualTestContext| probes(cx, "control").len() > 1;
    press(cx, "tab");
    press(cx, "down");
    assert!(open(cx));
    press(cx, "h");
    press(cx, "enter");
    assert_eq!(chosen.get(), Some(2));
    assert!(!open(cx));
    press(cx, "enter");
    assert!(open(cx));
    press(cx, "up enter");
    assert_eq!(chosen.get(), Some(1));
    press(cx, "down");
    press(cx, "escape");
    assert!(!open(cx));
    assert_eq!(chosen.get(), Some(1));
}

#[gpui::test]
fn a_select_with_a_search_chooses_from_what_it_finds(cx: &mut TestAppContext) {
    let chosen = Rc::new(Cell::new(None));
    let c = chosen.clone();
    let cx = show(cx, move |_, _| {
        let set = c.clone();
        Select::new("s", "Branch", ["main", "develop", "domain"], c.get())
            .searchable()
            .on_choose(move |i, _, _| set.set(Some(i)))
    });
    press(cx, "tab");
    press(cx, "down");
    cx.simulate_input("main");
    settle(cx);
    press(cx, "down");
    press(cx, "enter");
    assert_eq!(chosen.get(), Some(2), "\"domain\" is the second match");
}

#[gpui::test]
fn the_arrows_and_space_change_a_choice(cx: &mut TestAppContext) {
    let (theme, watch, tests) = (
        Rc::new(Cell::new(0)),
        Rc::new(Cell::new(false)),
        Rc::new(Cell::new(false)),
    );
    let state = (theme.clone(), watch.clone(), tests.clone());
    let cx = show(cx, move |_, _| {
        let (t, w, c) = state.clone();
        let (now, on, checked) = (t.get(), w.get(), c.get());
        layout::column(Gap::Small)
            .child(Choice::one_of(
                "theme",
                "Theme",
                ["Light", "Dark", "System"],
                now,
                move |i, _, _| t.set(i),
            ))
            .child(Choice::switch("watch", "Watch CI", on, move |on, _, _| {
                w.set(on)
            }))
            .child(Choice::check("tests", "Tests", checked, move |on, _, _| {
                c.set(on)
            }))
    });
    press(cx, "tab");
    press(cx, "right");
    assert_eq!(theme.get(), 1);
    press(cx, "left");
    press(cx, "left");
    assert_eq!(theme.get(), 2, "the choice goes round");
    press(cx, "tab");
    press(cx, "space");
    press(cx, "tab");
    press(cx, "enter");
    assert_eq!((watch.get(), tests.get()), (true, true));
}

#[gpui::test]
fn tabs_choose_and_close_with_the_keys(cx: &mut TestAppContext) {
    let log = Log::default();
    let l = log.clone();
    let cx = show(cx, move |_, _| {
        let chose = l.clone();
        Tabs::new("tabs", "Open", 0, move |i, _, _| chose.add(&format!("{i}")))
            .tab(Tab::new("a", "a"))
            .tab(Tab::new("b", "b").on_close(l.on("close b")))
    });
    press(cx, "tab");
    press(cx, "right");
    press(cx, "enter");
    press(cx, "ctrl-w");
    press(cx, "ctrl-tab");
    assert_eq!(log.take(), ["1", "close b", "1"]);
    // The close button does not choose the tab under it.
    let close = *probes(cx, "control").last().unwrap();
    cx.simulate_click(close.center(), Modifiers::none());
    assert_eq!(log.take(), ["close b"]);
}

#[gpui::test]
fn a_dialog_keeps_the_focus_and_gives_it_back(cx: &mut TestAppContext) {
    let log = Log::default();
    let open = Rc::new(Cell::new(false));
    let (l, o) = (log.clone(), open.clone());
    let cx = show(cx, move |_, _| {
        let (show, close) = (o.clone(), o.clone());
        layout::column(Gap::Small)
            .child(
                Button::secondary("ask", "Merge").on_press(move |window, _| {
                    show.set(true);
                    window.refresh();
                }),
            )
            .child(
                Dialog::new("d", "Merge?", o.get())
                    .action(Button::secondary("no", "Cancel").on_press(l.on("no")))
                    .action(Button::primary("yes", "Merge now").on_press(l.on("yes")))
                    .on_close(move |window, _| {
                        close.set(false);
                        window.refresh();
                    }),
            )
    });
    press(cx, "tab");
    press(cx, "enter");
    assert!(open.get());
    press(cx, "tab");
    press(cx, "enter");
    press(cx, "tab");
    press(cx, "enter");
    press(cx, "tab");
    press(cx, "enter");
    assert_eq!(log.take(), ["no", "yes", "no"], "Tab stays in the dialog");
    press(cx, "escape");
    assert!(!open.get());
    press(cx, "enter");
    assert!(open.get(), "the focus is back on the button that opened it");
}

fn area_with(text: &'static str, window: &mut Window, cx: &mut App) -> kit::Area {
    window.use_keyed_state("text", cx, |window, cx| {
        gpui_kit::component::input::TextareaState::new(window, cx)
            .auto_grow(2, 8)
            .default_value(text)
    })
}

#[gpui::test]
fn the_composer_sends_with_enter_and_stops_with_esc(cx: &mut TestAppContext) {
    let log = Log::default();
    let now = Rc::new(RefCell::new(Composing::Ready));
    let (l, n) = (log.clone(), now.clone());
    let cx = show(cx, move |window, cx| {
        let text = area_with("hello", window, cx);
        let sent = l.clone();
        Composer::new(
            "c",
            &text,
            n.borrow().clone(),
            move |text: SharedString, _, _| sent.add(&text),
        )
        .on_stop(l.on("stop"))
    });
    let set = |state: Composing, cx: &mut VisualTestContext| {
        now.replace(state);
        cx.update(|window, _| window.refresh());
        settle(cx);
    };
    press(cx, "tab");
    press(cx, "enter");
    assert_eq!(log.take(), ["hello"]);
    press(cx, "escape");
    assert!(log.take().is_empty(), "nothing runs");
    set(Composing::Running, cx);
    press(cx, "enter");
    press(cx, "escape");
    assert_eq!(
        log.take(),
        ["hello", "stop"],
        "a message can wait in the queue"
    );
    for state in [Composing::Sending, Composing::Blocked("no".into())] {
        set(state, cx);
        press(cx, "enter");
        assert!(log.take().is_empty());
    }
    set(Composing::Failed("no network".into()), cx);
    press(cx, "end shift-enter");
    assert!(log.take().is_empty(), "Shift+Enter makes a new line");
    press(cx, "enter");
    assert_eq!(log.take().len(), 1);
}

#[gpui::test]
fn the_palette_moves_with_the_arrows_runs_with_enter_and_closes(cx: &mut TestAppContext) {
    let log = Log::default();
    let l = log.clone();
    let cx = show(cx, move |window, cx| {
        let query = window.use_keyed_state("q", cx, gpui_kit::component::input::InputState::new);
        let found = ["one", "two"].map(|t| Found::new(t, "Command", l.on(t)));
        Palette::new("p", &query, found, l.on("close"))
    });
    press(cx, "tab");
    press(cx, "down");
    press(cx, "enter");
    assert_eq!(log.take(), ["close", "two"]);
    press(cx, "up enter");
    assert_eq!(log.take(), ["close", "one"]);
    press(cx, "escape");
    assert_eq!(log.take(), ["close"]);
}

#[gpui::test]
fn a_decision_takes_one_press_and_undo(cx: &mut TestAppContext) {
    let log = Log::default();
    let now = Rc::new(RefCell::new(Decision::Pending));
    let (l, n) = (log.clone(), now.clone());
    let cx = show(cx, move |_, _| {
        let said = l.clone();
        DecisionBlock::new("d", "Move it", n.borrow().clone(), move |v, _, _| {
            said.add(&format!("{v:?}"))
        })
        .on_undo(l.on("undo"))
    });
    press(cx, "tab");
    press(cx, "enter");
    press(cx, "tab");
    press(cx, "enter");
    assert_eq!(log.take(), ["Approve", "Reject"]);
    for (state, want) in [
        (Decision::Saving(Verdict::Reject), vec!["undo"]),
        (
            Decision::Failed(Verdict::Reject, "no".into()),
            vec!["Reject"],
        ),
        (Decision::Approved, vec![]),
    ] {
        now.replace(state);
        cx.update(|window, _| window.refresh());
        settle(cx);
        if let Some(b) = probes(cx, "control").first() {
            cx.simulate_click(b.center(), Modifiers::none());
        }
        assert_eq!(log.take(), want);
    }
}

#[gpui::test]
fn a_tool_line_opens_with_enter(cx: &mut TestAppContext) {
    let cx = show(cx, |_, _| {
        ToolLine::new("t", "Ran the tests", Work::Done).output("ok")
    });
    let texts = probes(cx, "text").len();
    press(cx, "tab");
    press(cx, "enter");
    assert_eq!(probes(cx, "text").len(), texts + 1);
    press(cx, "space");
    assert_eq!(probes(cx, "text").len(), texts);
}

#[gpui::test]
fn esc_cancels_a_field(cx: &mut TestAppContext) {
    let log = Log::default();
    let l = log.clone();
    let cx = show(cx, move |window, cx| {
        let text = window.use_keyed_state("q", cx, gpui_kit::component::input::InputState::new);
        Field::line("f", "Name", &text).on_cancel(l.on("cancel"))
    });
    press(cx, "tab");
    assert!(shows_focus(cx));
    press(cx, "escape");
    assert_eq!(log.take(), ["cancel"]);
}

#[gpui::test]
fn a_notice_waits_before_it_says_that_something_loads(cx: &mut TestAppContext) {
    let cx = show(cx, |_, _| Notice::loading("n", "Loading the tickets"));
    assert!(probes(cx, "text").is_empty());
    cx.executor().advance_clock(Duration::from_millis(310));
    cx.run_until_parked();
    settle(cx);
    assert_eq!(probes(cx, "text").len(), 1);
}

#[gpui::test]
fn an_info_toast_leaves_and_an_error_stays(cx: &mut TestAppContext) {
    cx.update(agentsi_ui::init);
    let toasts = cx.new(|_| Toasts::default());
    toasts.update(cx, |t, cx| {
        t.show(Toast::info("The backup is ready."), cx);
        t.show(Toast::error("S001 did not merge", "A conflict"), cx);
    });
    cx.executor().advance_clock(Duration::from_secs(7));
    cx.run_until_parked();
    assert_eq!(toasts.read_with(cx, |t, _| t.len()), 1);
    toasts.update(cx, |t, cx| {
        for _ in 0..3 {
            t.show(Toast::info("News"), cx);
        }
    });
    cx.executor().advance_clock(Duration::from_secs(7));
    cx.run_until_parked();
    let left = toasts.read_with(cx, |t, _| t.len());
    assert_eq!(left, 1, "news does not push an error out");
    toasts.update(cx, |t, cx| {
        for _ in 0..5 {
            t.show(Toast::error("Again", "A conflict"), cx);
        }
        assert_eq!(t.len(), Toasts::MAX);
    });
    let shown = toasts.clone();
    let cx = host(
        cx,
        600.,
        Rc::new(move |_, _| shown.clone().into_any_element()),
    );
    press(cx, "tab");
    press(cx, "enter");
    assert_eq!(toasts.read_with(cx, |t, _| t.len()), Toasts::MAX - 1);
}

#[test]
fn each_state_has_its_own_word_and_its_own_icon() {
    let words: BTreeSet<_> = Work::ALL.iter().map(|w| w.word()).collect();
    let icons: BTreeSet<_> = Work::ALL
        .iter()
        .map(|w| format!("{:?}", w.icon()))
        .collect();
    assert_eq!((words.len(), icons.len()), (5, 5));
}

#[gpui::test]
fn a_new_theme_reaches_the_kit(cx: &mut TestAppContext) {
    let cx = show(cx, |_, _| Button::primary("b", "Merge").on_press(|_, _| {}));
    for (theme, palette) in [
        (ColorTheme::Light, Colors::light()),
        (ColorTheme::Dark, Colors::dark()),
    ] {
        cx.update(|_, cx| {
            Motion::Reduced.apply(cx);
            theme.apply(cx);
        });
        cx.simulate_mouse_move(point(px(500.), px(300.)), None, Modifiers::none());
        settle(cx);
        let fill = palette.text.hsla();
        let drawn = cx.update(|window, _| {
            let quads = window.painted_quads();
            quads.iter().any(|q| q.background == fill.into())
        });
        assert!(
            drawn,
            "{theme:?}: the main button has the color of the text"
        );
    }
}

/// The focus ring is drawn, and it is inside the 400 px of the host.
fn ring_in_view(cx: &mut VisualTestContext) -> bool {
    let ring = bounds(cx, "kit-focus-ring".into()).expect("a focus ring");
    shows_focus(cx) && ring.top() >= px(0.) && ring.bottom() <= px(400.)
}

/// The palette has its field over a list of at most 440 px. The 30 rows need more than that.
fn ring_in_palette(cx: &mut VisualTestContext) -> bool {
    let ring = bounds(cx, "kit-focus-ring".into()).expect("a focus ring");
    shows_focus(cx) && ring.top() >= px(0.) && ring.bottom() <= px(490.)
}

fn many() -> Vec<String> {
    (0..30).map(|i| format!("item {i}")).collect()
}

#[gpui::test]
fn the_cursor_of_a_long_list_stays_in_view(cx: &mut TestAppContext) {
    let shown = show(cx, |_, _| {
        div().h(px(200.)).child(
            Rows::new("rows", "Many")
                .rows(
                    many()
                        .into_iter()
                        .map(|n| Row::new(SharedString::from(n.clone()), n)),
                )
                .scrolls(),
        )
    });
    press(shown, "tab");
    press(shown, "end");
    let ring = bounds(shown, "kit-focus-ring".into()).unwrap();
    assert!(shows_focus(shown) && ring.bottom() <= px(201.), "{ring:?}");

    let shown = show(cx, |_, _| Select::new("s", "Many", many(), Some(25)));
    press(shown, "tab");
    press(shown, "down");
    assert!(ring_in_view(shown), "the chosen option is in view");
    press(shown, "home");
    assert!(ring_in_view(shown));
    press(shown, "end");
    assert!(ring_in_view(shown));

    let shown = show(cx, |window, cx| {
        let query = window.use_keyed_state("q", cx, gpui_kit::component::input::InputState::new);
        let found = many().into_iter().map(|n| Found::new(n, "Item", |_, _| {}));
        Palette::new("p", &query, found, |_, _| {})
    });
    press(shown, "tab");
    press(shown, "up");
    assert!(ring_in_palette(shown), "up goes round to the last one");
}

#[gpui::test]
fn a_select_closes_with_a_second_click_and_forgets_its_search(cx: &mut TestAppContext) {
    let chosen = Rc::new(Cell::new(Some(2)));
    let c = chosen.clone();
    let cx = show(cx, move |_, _| {
        let set = c.clone();
        Select::new("s", "Many", ["a", "bx", "cx", "dx"], c.get())
            .searchable()
            .on_choose(move |i, _, _| set.set(Some(i)))
    });
    let button = probes(cx, "control")[0].center();
    let options = |cx: &mut VisualTestContext| probes(cx, "control").len() - 1;
    let click = |cx: &mut VisualTestContext| {
        cx.simulate_click(button, Modifiers::none());
        settle(cx);
    };
    click(cx);
    assert_eq!(options(cx), 4);
    click(cx);
    assert_eq!(options(cx), 0, "the second click closes it");
    click(cx);
    cx.simulate_input("x");
    settle(cx);
    assert_eq!(options(cx), 3);
    press(cx, "enter");
    assert_eq!(chosen.get(), Some(1), "Enter takes the first match");
    click(cx);
    assert_eq!(options(cx), 4, "the old search is gone");
}

#[gpui::test]
fn the_palette_goes_to_the_first_result_of_a_new_search(cx: &mut TestAppContext) {
    let log = Log::default();
    let l = log.clone();
    let cx = show(cx, move |window, cx| {
        let query = window.use_keyed_state("q", cx, gpui_kit::component::input::InputState::new);
        let text = query.read(cx).value();
        let found = many().into_iter().filter(|n| n.contains(text.as_ref()));
        let found: Vec<_> = found
            .map(|n| Found::new(n.clone(), "Item", l.on(&n)))
            .collect();
        Palette::new("p", &query, found, |_, _| {})
    });
    press(cx, "tab");
    press(cx, "down down down");
    cx.simulate_input("2");
    settle(cx);
    press(cx, "enter");
    assert_eq!(log.take(), ["item 2"]);
}

#[gpui::test]
fn results_that_come_later_do_not_move_the_row_that_the_owner_chose(cx: &mut TestAppContext) {
    let log = Log::default();
    let late = Rc::new(Cell::new(false));
    let (l, more) = (log.clone(), late.clone());
    let cx = show(cx, move |window, cx| {
        let query = window.use_keyed_state("q", cx, gpui_kit::component::input::InputState::new);
        let found = |n: &'static str, group: &'static str| Found::new(n, "", l.on(n)).group(group);
        let mut all = vec![found("cmd 1", "Commands"), found("cmd 2", "Commands")];
        if more.get() {
            all.splice(0..0, [found("chat 1", "Chats"), found("chat 2", "Chats")]);
        }
        all.push(found("more", "Commands").stays());
        Palette::new("p", &query, all, l.on("close"))
    });
    press(cx, "tab");
    let arrive = |cx: &mut VisualTestContext, on| {
        late.set(on);
        cx.update(|window, _| window.refresh());
        settle(cx);
    };
    arrive(cx, true);
    press(cx, "enter");
    assert_eq!(log.take(), ["close", "chat 1"], "the best one comes first");
    arrive(cx, false);
    press(cx, "down");
    arrive(cx, true);
    press(cx, "enter");
    assert_eq!(log.take(), ["close", "cmd 2"]);
    press(cx, "down enter");
    assert_eq!(log.take(), ["more"], "it stays open");
}

#[gpui::test]
fn a_select_in_the_composer_keeps_its_own_keys(cx: &mut TestAppContext) {
    let log = Log::default();
    let l = log.clone();
    let cx = show(cx, move |window, cx| {
        let text = area_with("hello", window, cx);
        let (sent, chose) = (l.clone(), l.clone());
        Composer::new("c", &text, Composing::Running, move |_, _, _| {
            sent.add("send")
        })
        .on_stop(l.on("stop"))
        .child(
            Select::new("model", "Model", ["Opus", "Sonnet"], Some(0))
                .searchable()
                .on_choose(move |i, _, _| chose.add(&format!("model {i}"))),
        )
    });
    press(cx, "tab tab");
    press(cx, "down");
    press(cx, "down");
    press(cx, "enter");
    assert_eq!(log.take(), ["model 1"]);
    press(cx, "down");
    press(cx, "escape");
    assert!(
        log.take().is_empty(),
        "Esc closes the list and stops nothing"
    );
}

#[gpui::test]
fn the_keyboard_stays_in_a_decision_after_a_verdict(cx: &mut TestAppContext) {
    let log = Log::default();
    let now = Rc::new(RefCell::new(Decision::Pending));
    let (l, n) = (log.clone(), now.clone());
    let cx = show(cx, move |_, _| {
        let (said, state, back) = (l.clone(), n.clone(), n.clone());
        let undone = l.clone();
        DecisionBlock::new("d", "Move it", n.borrow().clone(), move |v, window, _| {
            said.add(&format!("{v:?}"));
            state.replace(Decision::Saving(v));
            window.refresh();
        })
        .on_undo(move |window, _| {
            undone.add("undo");
            back.replace(Decision::Pending);
            window.refresh();
        })
    });
    press(cx, "tab");
    press(cx, "enter");
    assert!(shows_focus(cx), "Undo has the focus");
    press(cx, "enter");
    press(cx, "tab");
    press(cx, "enter");
    press(cx, "enter");
    assert_eq!(log.take(), ["Approve", "undo", "Reject", "undo"]);
}

#[gpui::test]
fn the_keyboard_scrolls_a_long_output(cx: &mut TestAppContext) {
    let cx = show(cx, |_, _| {
        let long = (0..80).map(|i| format!("line {i}\n")).collect::<String>();
        ToolLine::new("t", "Ran the tests", Work::Done)
            .output(long)
            .start_open()
    });
    let top = |cx: &mut VisualTestContext| probes(cx, "text").last().unwrap().top();
    let before = top(cx);
    press(cx, "tab tab");
    assert!(shows_focus(cx));
    press(cx, "pagedown");
    let paged = top(cx);
    assert!(paged < before);
    press(cx, "end");
    assert!(top(cx) < paged);
    press(cx, "home");
    assert_eq!(top(cx), before);
}

#[gpui::test]
fn the_content_of_a_popover_can_close_it(cx: &mut TestAppContext) {
    let cx = show(cx, |_, _| {
        Popover::new("p", "Cost", |close, _, _| {
            Button::primary("ok", "OK").on_press(move |window, cx| close(window, cx))
        })
        .start_open()
    });
    assert_eq!(probes(cx, "control").len(), 2);
    let ok = probes(cx, "control")[1];
    cx.simulate_click(ok.center(), Modifiers::none());
    settle(cx);
    assert_eq!(probes(cx, "control").len(), 1);
}

#[gpui::test]
fn a_click_on_a_row_moves_the_cursor(cx: &mut TestAppContext) {
    let log = Log::default();
    let l = log.clone();
    let cx = show(cx, move |_, _| {
        Rows::new("rows", "Few")
            .rows(["a", "b", "c", "d"].map(|id| Row::new(id, id).on_open(l.on(id))))
    });
    let row = probes(cx, "control")[2];
    cx.simulate_click(row.center(), Modifiers::none());
    settle(cx);
    press(cx, "down enter");
    assert_eq!(log.take(), ["c", "d"]);
}

/// The messages and the composer under them are one column in the middle of a wide area.
#[gpui::test]
fn the_messages_stand_in_the_middle_over_the_composer(cx: &mut TestAppContext) {
    cx.update(agentsi_ui::init);
    let place = Rc::new(RefCell::new(None));
    let build: Build = Rc::new(move |_, _| {
        let mut place = place.borrow_mut();
        let place = place.get_or_insert_with(|| {
            let p = Place::new(|_, _| {});
            p.splice(0..0, 1);
            p
        });
        let row = |_, _: &mut Window, _: &mut App| {
            div()
                .debug_selector(|| "message".into())
                .w_full()
                .child("Hello")
                .into_any_element()
        };
        let foot = div().debug_selector(|| "composer".into()).w_full();
        div()
            .h(px(400.))
            .flex()
            .flex_col()
            .child(layout::rest().child(Transcript::new("t", "Messages", place, row)))
            .child(layout::foot().child(foot.child("Write")))
            .into_any_element()
    });
    let cx = host(cx, 880., build);
    let (message, composer) = (
        cx.debug_bounds("message").unwrap(),
        cx.debug_bounds("composer").unwrap(),
    );
    assert_eq!(message.left(), composer.left());
    assert_eq!(message.right(), composer.right());
    assert!(message.left() > px(100.), "{message:?}");
}
