//! The keys of the window: the settings `keys.app` (see `crate::keys`). Also the wait for a key
//! press, which the dictation keys use too.

use agentsi_ui::kit::{self, Gap, Work, layout};
use gpui_kit::component::input::InputEvent;
use gpui_kit::*;

use super::{SettingsScreen, named, problem, said};
use crate::keys::{self, Captured};
use crate::shelf::Doc;

/// A key capture and the ties that end it. The capture ends when this drops: the owner leaves
/// the screen or the window, or the screen loses the focus.
pub(super) struct CaptureGuard {
    _ties: Vec<Subscription>,
}

/// The action that waits for a key press.
struct Capturing {
    id: &'static str,
    _guard: CaptureGuard,
}

#[derive(Default)]
pub(super) struct KeysState {
    /// The first draw of the section makes it.
    pub(super) filter: Option<kit::Line>,
    capture: Option<Capturing>,
    /// The refusal of the last change, with the action it belongs to.
    note: Option<(&'static str, String)>,
}

/// Whether an action shows for the lowercase filter text `query`: it names the action or the key.
fn matches(r: &keys::Row, query: &str) -> bool {
    query.is_empty()
        || r.label.to_lowercase().contains(query)
        || r.id.contains(query)
        || shown(r).to_lowercase().contains(query)
}

/// The key of a row as the owner reads it.
fn shown(r: &keys::Row) -> String {
    match &r.keystroke {
        Some(ks) => keys::display(ks),
        None => "No key".into(),
    }
}

/// The words of a control that waits for a key.
pub(super) const WAITS: &str = "Press the new key. Esc cancels.";

impl SettingsScreen {
    fn filter_line(&mut self, window: &mut Window, cx: &mut Context<Self>) -> kit::Line {
        if let Some(f) = &self.keys.filter {
            return f.clone();
        }
        let line = kit::line("An action or a key", window, cx);
        self._inputs.push(
            cx.subscribe_in(&line, window, |_, _, e: &InputEvent, _, cx| {
                if let InputEvent::Change = e {
                    cx.notify();
                }
            }),
        );
        self.keys.filter = Some(line.clone());
        line
    }

    /// Waits for the next key press, for the action `id`. No other action runs meanwhile.
    fn begin_change(&mut self, id: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        self.keys.note = None;
        self.cancel_captures(cx);
        let guard = self.start_capture(window, cx, |this, captured, cx| {
            this.on_captured(captured, cx)
        });
        self.keys.capture = Some(Capturing { id, _guard: guard });
        cx.notify();
    }

    /// Takes the focus and waits for the next key press. The wait also ends when the screen
    /// loses the focus, the window goes inactive, or the dock hides the screen (`show`).
    pub(super) fn start_capture(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        on: impl Fn(&mut Self, Captured, &mut Context<Self>) + 'static,
    ) -> CaptureGuard {
        let before = window.focused(cx);
        window.focus(&self.focus, cx);
        let wait = keys::capture(cx.weak_entity(), cx, move |this, captured, window, cx| {
            on(this, captured, cx);
            // The keyboard goes on from the button that asked for the key.
            if let Some(before) = &before {
                window.focus(before, cx);
            }
        });
        let blur = cx.on_focus_out(&self.focus, window, |this, _, _, cx| {
            this.cancel_captures(cx)
        });
        let inactive = cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() {
                this.cancel_captures(cx);
            }
        });
        CaptureGuard {
            _ties: vec![wait, blur, inactive],
        }
    }

    /// Ends each key capture of the screen. The keys stay as they were.
    pub(super) fn cancel_captures(&mut self, cx: &mut Context<Self>) {
        let waiting = self.keys.capture.take().is_some();
        let dictating = self.dictation.as_mut().is_some_and(|d| {
            let was = d.waiting();
            d.stop_waiting();
            was
        });
        if waiting || dictating {
            cx.notify();
        }
    }

    fn on_captured(&mut self, captured: Captured, cx: &mut Context<Self>) {
        let Some(Capturing { id, .. }) = self.keys.capture.take() else {
            return;
        };
        if let Captured::Key(key) = captured
            && let Err(why) = keys::change(cx, id, &key)
        {
            self.keys.note = Some((id, why));
        }
        cx.notify();
    }

    fn reset_key(&mut self, id: &'static str, cx: &mut Context<Self>) {
        self.keys.capture = None;
        self.keys.note = keys::reset(cx, id).err().map(|why| (id, why));
        cx.notify();
    }

    pub(super) fn keys_section(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let filter = self.filter_line(window, cx);
        let query = filter.read(cx).value().trim().to_lowercase();
        let (rows, problems) = keys::with(cx, |k| {
            let mut problems = k.problems().to_vec();
            match k.doc() {
                Some(doc) => problems.extend(Doc::error(doc)),
                None => problems.push("The settings are not open, so a key is not saved.".into()),
            }
            (k.rows(), problems)
        });
        let found: Vec<_> = rows.into_iter().filter(|r| matches(r, &query)).collect();
        let empty = found.is_empty().then(|| {
            let clear = self.press(cx, |this, window, cx| {
                if let Some(f) = &this.keys.filter {
                    f.update(cx, |f, cx| f.set_value("", window, cx));
                }
            });
            kit::Notice::empty(
                "no-key",
                "No action has this name or this key.",
                kit::Button::secondary("show-all", "Show all").on_press(clear),
            )
        });
        let rows: Vec<Div> = found.iter().map(|r| self.key_row(r, cx)).collect();
        layout::column(Gap::Wide)
            .children(
                problems
                    .into_iter()
                    .map(|p| named("keys-problem", said(Work::NeedsYou, p))),
            )
            .child(
                layout::form().child(
                    kit::Field::line("keys-filter", "Find a key", &filter)
                        .hint("A key needs Ctrl, Alt or Super, unless it is a function key."),
                ),
            )
            .child(layout::column(Gap::Small).children(rows))
            .children(empty)
    }

    fn key_row(&self, r: &keys::Row, cx: &mut Context<Self>) -> Div {
        let id = r.id;
        let waits = self.keys.capture.as_ref().is_some_and(|c| c.id == id);
        let note = self
            .keys
            .note
            .as_ref()
            .filter(|(n, _)| *n == id)
            .map(|(_, why)| why.clone());
        let change = self.press(cx, move |this, window, cx| {
            this.begin_change(id, window, cx)
        });
        let reset = self.press(cx, move |this, _, cx| this.reset_key(id, cx));
        let row = layout::column(Gap::Tight)
            .child(self.key_line(r.label, waits, Some(shown(r)), |el| {
                el.child(named(
                    format!("key-change:{id}"),
                    kit::Button::secondary(SharedString::from(format!("change-{id}")), "Change")
                        .small()
                        .on_press(change),
                ))
                .children(r.changed.then(|| {
                    kit::Button::quiet(SharedString::from(format!("reset-{id}")), "Use default")
                        .small()
                        .on_press(reset)
                }))
            }))
            .children(problem(note))
            .child(layout::separator());
        if waits {
            // A click in the row that waits keeps the capture.
            row.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        } else {
            row
        }
    }

    /// A name, its key and what the owner can do with it. No key: "No key".
    pub(super) fn key_line(
        &self,
        label: impl Into<SharedString>,
        waits: bool,
        key: Option<String>,
        actions: impl FnOnce(Div) -> Div,
    ) -> Div {
        let shown = match key {
            _ if waits => kit::Status::word(Work::Running)
                .text(WAITS)
                .into_any_element(),
            Some(key) => kit::Text::mono(key).into_any_element(),
            None => kit::Text::meta("No key").into_any_element(),
        };
        layout::line(Gap::Medium)
            .justify_between()
            .child(kit::Text::ui(label))
            .child(actions(layout::line(Gap::Small).child(shown)))
    }
}

#[cfg(test)]
mod tests {
    use gpui::{TestAppContext, VisualTestContext};
    use gpui_kit::AsKeystroke as _;
    use gpui_kit::component::kbd::Kbd;

    use super::matches;
    use crate::actions::NewTerminal;
    use crate::keys;
    use crate::screens::settings::tests::support::{Setup, setup, setup_panel};

    fn change(t: &Setup, id: &'static str, cx: &mut VisualTestContext) {
        t.screen
            .update_in(cx, |s, window, cx| s.begin_change(id, window, cx));
    }

    fn note(t: &Setup, cx: &mut VisualTestContext) -> Option<String> {
        t.screen
            .read_with(cx, |s, _| s.keys.note.as_ref().map(|(_, n)| n.clone()))
    }

    fn waiting(t: &Setup, cx: &mut VisualTestContext) -> bool {
        t.screen.read_with(cx, |s, _| s.keys.capture.is_some())
    }

    fn file_text(t: &Setup) -> String {
        std::fs::read_to_string(&t.file).unwrap_or_default()
    }

    #[gpui::test]
    fn a_changed_key_works_at_once_and_the_old_key_does_nothing(cx: &mut TestAppContext) {
        let (t, cx) = setup(cx, None);
        cx.simulate_keystrokes("ctrl-shift-n");
        assert_eq!(t.terminals.get(), 1, "the default key runs the action");

        change(&t, "new-terminal", cx);
        assert!(waiting(&t, cx));
        cx.simulate_keystrokes("ctrl-alt-y");
        assert!(!waiting(&t, cx));
        assert_eq!(note(&t, cx), None);
        assert_eq!(
            t.terminals.get(),
            1,
            "the key press that sets the key runs nothing"
        );
        assert!(
            file_text(&t).contains("new-terminal = \"ctrl-alt-y\""),
            "{}",
            file_text(&t)
        );

        cx.simulate_keystrokes("ctrl-shift-n");
        assert_eq!(t.terminals.get(), 1, "the old key does nothing");
        cx.simulate_keystrokes("ctrl-alt-y");
        assert_eq!(t.terminals.get(), 2, "the new key runs the action");
    }

    #[gpui::test]
    fn the_palette_hint_and_the_settings_row_show_the_new_key(cx: &mut TestAppContext) {
        let (t, cx) = setup(cx, None);
        let hint = |cx: &mut VisualTestContext| {
            cx.update(|window, _| {
                // The palette row of gpui-component shows this binding.
                assert!(Kbd::binding_for_action(&NewTerminal, None, window).is_some());
                window
                    .highest_precedence_binding_for_action(&NewTerminal)
                    .and_then(|b| {
                        b.keystrokes()
                            .first()
                            .map(|k| Kbd::format(k.as_keystroke()))
                    })
            })
        };
        assert_eq!(hint(cx).as_deref(), Some("Ctrl+Shift+N"));
        change(&t, "new-terminal", cx);
        cx.simulate_keystrokes("ctrl-alt-y");
        assert_eq!(hint(cx).as_deref(), Some("Ctrl+Alt+Y"));
        // The settings row and the sidebar hint read the keys in effect.
        let rows = cx.update(|_, cx| keys::with(cx, |k| k.rows()));
        let row = rows.iter().find(|r| r.id == "new-terminal").unwrap();
        assert_eq!(super::shown(row), "Ctrl+Alt+Y");
        assert!(row.changed);
        assert_eq!(
            cx.update(|_, cx| keys::text(cx, "new-terminal")),
            "Ctrl+Alt+Y"
        );
        t.screen.update_in(cx, |s, window, cx| {
            s.keys_section(window, cx);
        });
    }

    #[gpui::test]
    fn a_key_file_with_bad_entries_keeps_the_good_ones_and_shows_one_line_each(
        cx: &mut TestAppContext,
    ) {
        let (t, cx) = setup(
            cx,
            Some(
                "[app]\nno-such-action = \"ctrl-alt-j\"\nnew-claude = \"ctrl-alt-r\"\ndetail = \"???\"\n",
            ),
        );
        let lines = cx.update(|_, cx| keys::with(cx, |k| k.problems().to_vec()));
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(lines[0].starts_with("[app] no-such-action"), "{lines:?}");
        assert!(lines[1].starts_with("[app] detail"), "{lines:?}");
        cx.simulate_keystrokes("ctrl-alt-r");
        assert_eq!(t.claudes.get(), 1, "the good entry works");
        cx.simulate_keystrokes("ctrl-shift-t");
        assert_eq!(
            t.claudes.get(),
            1,
            "the default key of the changed action is free"
        );
        // The screen draws the lines.
        t.screen.update_in(cx, |s, window, cx| {
            s.keys_section(window, cx);
        });
    }

    #[gpui::test]
    fn the_editor_refuses_each_kind_of_key_on_the_screen_with_its_reason(cx: &mut TestAppContext) {
        let (t, cx) = setup(cx, None);
        for (pressed, reason) in [
            ("y", "needs Ctrl, Alt"),
            ("shift-y", "needs Ctrl, Alt"),
            ("ctrl-shift-c", "key of the terminal ("),
            ("ctrl-shift-v", "key of the terminal ("),
            ("ctrl-c", "key of terminal programs"),
            ("ctrl-d", "key of terminal programs"),
            ("ctrl-w", "key of terminal programs"),
            ("ctrl-shift-p", "is already the key of \"Search\""),
        ] {
            change(&t, "new-claude", cx);
            cx.simulate_keystrokes(pressed);
            let line = note(&t, cx).unwrap_or_else(|| panic!("{pressed} was not refused"));
            assert!(line.contains(reason), "{pressed}: {line}");
            assert!(!waiting(&t, cx), "{pressed}");
        }
        assert_eq!(file_text(&t), "");
        // A function key stands alone.
        change(&t, "new-claude", cx);
        cx.simulate_keystrokes("f9");
        assert_eq!(note(&t, cx), None);
        assert!(file_text(&t).contains("new-claude = \"f9\""));
        // The next change clears the line of the last refusal.
        change(&t, "new-claude", cx);
        assert_eq!(note(&t, cx), None);
    }

    #[gpui::test]
    fn a_capture_ends_when_the_screen_is_hidden_and_the_next_key_reaches_its_action(
        cx: &mut TestAppContext,
    ) {
        let (t, cx) = setup_panel(cx, None, None);
        let panel = t.panel.clone().unwrap();
        panel.update(cx, |p, cx| p.set_shown(true, cx));
        change(&t, "new-claude", cx);
        assert!(waiting(&t, cx));
        // The owner opens a terminal: the shell hides the settings panel.
        panel.update(cx, |p, cx| p.set_shown(false, cx));
        assert!(!waiting(&t, cx));
        cx.simulate_keystrokes("ctrl-shift-n");
        assert_eq!(t.terminals.get(), 1, "the key reaches its action");
        assert_eq!(note(&t, cx), None);
        assert_eq!(file_text(&t), "");
    }

    #[gpui::test]
    fn a_capture_ends_when_the_screen_loses_the_focus(cx: &mut TestAppContext) {
        let (t, cx) = setup(cx, None);
        // The focus events reach a listener only in an active window.
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        change(&t, "new-claude", cx);
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(waiting(&t, cx));
        cx.update(|window, cx| window.blur(cx));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(!waiting(&t, cx));
        cx.simulate_keystrokes("ctrl-shift-n");
        assert_eq!(t.terminals.get(), 1);
        assert_eq!(file_text(&t), "");
    }

    #[gpui::test]
    fn a_mouse_down_outside_the_row_ends_the_capture(cx: &mut TestAppContext) {
        let (t, cx) = setup(cx, None);
        change(&t, "new-claude", cx);
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(waiting(&t, cx));
        cx.simulate_mouse_down(
            gpui::point(gpui::Pixels::from(4.0_f32), gpui::Pixels::from(4.0_f32)),
            gpui::MouseButton::Left,
            gpui::Modifiers::none(),
        );
        assert!(!waiting(&t, cx));
        cx.simulate_keystrokes("ctrl-shift-n");
        assert_eq!(t.terminals.get(), 1);
    }

    #[gpui::test]
    fn a_key_changed_back_to_its_default_leaves_no_entry_and_no_reset(cx: &mut TestAppContext) {
        let (t, cx) = setup(cx, None);
        change(&t, "new-claude", cx);
        cx.simulate_keystrokes("alt-y");
        assert!(
            file_text(&t).contains("new-claude = \"alt-y\""),
            "{}",
            file_text(&t)
        );
        change(&t, "new-claude", cx);
        cx.simulate_keystrokes("ctrl-shift-t");
        assert_eq!(note(&t, cx), None);
        assert!(!file_text(&t).contains("new-claude"), "{}", file_text(&t));
        let rows = cx.update(|_, cx| keys::with(cx, |k| k.rows()));
        assert!(!rows.iter().find(|r| r.id == "new-claude").unwrap().changed);
        cx.simulate_keystrokes("ctrl-shift-t");
        assert_eq!(t.claudes.get(), 1);
    }

    #[gpui::test]
    fn escape_leaves_the_key_as_it_was_and_a_key_press_runs_no_action(cx: &mut TestAppContext) {
        let (t, cx) = setup(cx, None);
        change(&t, "new-claude", cx);
        cx.simulate_keystrokes("ctrl-shift-n");
        assert_eq!(
            t.terminals.get(),
            0,
            "the key of an action runs nothing while a row waits"
        );
        assert!(!waiting(&t, cx));

        change(&t, "new-claude", cx);
        cx.simulate_keystrokes("escape");
        assert!(!waiting(&t, cx));
        assert_eq!(note(&t, cx), None);
        assert_eq!(file_text(&t), "");
        cx.simulate_keystrokes("ctrl-shift-t");
        assert_eq!(t.claudes.get(), 1, "the key is as it was");
        cx.simulate_keystrokes("ctrl-shift-n");
        assert_eq!(t.terminals.get(), 1, "the capture is over");
    }

    #[gpui::test]
    fn reset_removes_the_entry_and_the_default_key_is_back(cx: &mut TestAppContext) {
        let (t, cx) = setup(cx, Some("[app]\nsidebar = \"ctrl-alt-s\"\n"));
        change(&t, "new-claude", cx);
        cx.simulate_keystrokes("ctrl-alt-r");
        assert!(file_text(&t).contains("new-claude = \"ctrl-alt-r\""));
        cx.simulate_keystrokes("ctrl-shift-t");
        assert_eq!(t.claudes.get(), 0);

        t.screen.update(cx, |s, cx| s.reset_key("new-claude", cx));
        let text = file_text(&t);
        assert!(!text.contains("new-claude"), "{text}");
        assert!(text.contains("sidebar"), "{text}");
        cx.simulate_keystrokes("ctrl-alt-r");
        assert_eq!(t.claudes.get(), 0, "the changed key is gone");
        cx.simulate_keystrokes("ctrl-shift-t");
        assert_eq!(t.claudes.get(), 1, "the default key is back");
    }

    #[gpui::test]
    fn the_filter_narrows_the_rows(cx: &mut TestAppContext) {
        let (t, cx) = setup(cx, None);
        let count = |t: &Setup, cx: &mut VisualTestContext| {
            t.screen.update_in(cx, |s, window, cx| {
                s.keys_section(window, cx);
                let q = s.keys.filter.as_ref().unwrap().read(cx).value().to_string();
                keys::with(cx, |k| k.rows())
                    .iter()
                    .filter(|r| matches(r, q.trim().to_lowercase().as_str()))
                    .count()
            })
        };
        assert_eq!(count(&t, cx), crate::actions::KEY_ACTIONS.len());
        t.screen.update_in(cx, |s, window, cx| {
            let f = s.keys.filter.clone().unwrap();
            f.update(cx, |i, cx| i.set_value("terminal", window, cx));
        });
        assert_eq!(count(&t, cx), 2, "the new one and the menu of one");
        t.screen.update_in(cx, |s, window, cx| {
            let f = s.keys.filter.clone().unwrap();
            f.update(cx, |i, cx| i.set_value("ctrl+shift+n", window, cx));
        });
        assert_eq!(count(&t, cx), 1);
    }
}
