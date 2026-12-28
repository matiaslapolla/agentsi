//! The look of the terminals, with a live sample, and what a new terminal starts with. A change
//! applies to each open terminal at once (see `crate::terminal_settings`), except where a hint
//! says other.

use std::time::Instant;

use agentsi_term_view::{PaneOptions, TerminalPane};
use agentsi_ui::appearance::{
    CursorBlink, CursorStyle, LinkModifier, TerminalPalette, TerminalSettings,
};
use agentsi_ui::kit::{self, Gap, Work, layout};
use gpui_kit::*;

use super::{SettingsScreen, named, problem, said, with_current};

/// The 4 lines of the sample: the text styles and the 16 colors.
const SAMPLE: &[u8] = b"\x1b[1mAgentSI\x1b[0m terminal \x1b[2m(faint)\x1b[0m \x1b[3mitalic\x1b[0m\r\n\
\x1b[31mred \x1b[32mgreen \x1b[33myellow \x1b[34mblue \x1b[35mmagenta \x1b[36mcyan \x1b[37mwhite\x1b[0m\r\n\
\x1b[91mred \x1b[92mgreen \x1b[93myellow \x1b[94mblue \x1b[95mmagenta \x1b[96mcyan \x1b[97mwhite\x1b[0m\r\n\
\x1b[32m~/dev/project\x1b[0m $ ";

const HISTORY: [u16; 6] = [1, 5, 10, 25, 50, 100];

#[derive(Default)]
pub(super) struct TerminalState {
    /// The first draw of the section makes both, with the window.
    sample: Option<Entity<TerminalPane>>,
    shell: Option<kit::Line>,
    /// The program that the field got from the settings.
    shell_shown: SharedString,
}

/// The line heights in hundredths, from 1.00 to 1.60.
fn line_heights() -> Vec<u16> {
    (20..=32).map(|n| n * 5).collect()
}

impl SettingsScreen {
    fn change_terminal(
        &mut self,
        control: &'static str,
        f: impl FnOnce(&mut TerminalSettings),
        cx: &mut Context<Self>,
    ) {
        match crate::terminal_settings::change(cx, f) {
            Ok(()) => self.refused.remove(control),
            Err(e) => self.refused.insert(control.into(), e),
        };
        cx.notify();
    }

    /// One of many values, with its refusal.
    fn terminal_select<T: Copy + 'static>(
        &self,
        id: &'static str,
        label: &'static str,
        (all, now): (Vec<T>, usize),
        name: impl Fn(T) -> String,
        set: fn(&mut TerminalSettings, T),
        cx: &mut Context<Self>,
    ) -> Div {
        let names: Vec<String> = all.iter().map(|v| name(*v)).collect();
        let choose = self.on(cx, move |this, i: usize, _, cx| {
            this.change_terminal(id, |t| set(t, all[i]), cx)
        });
        named(
            id,
            kit::Select::new(id, label, names, Some(now)).on_choose(choose),
        )
        .children(problem(self.refusal(id)))
    }

    /// One of a few words, with its refusal.
    fn terminal_choice<T: Copy + PartialEq + 'static, const N: usize>(
        &self,
        id: &'static str,
        label: &'static str,
        (all, now): ([T; N], T),
        name: fn(T) -> &'static str,
        set: fn(&mut TerminalSettings, T),
        cx: &mut Context<Self>,
    ) -> kit::Choice {
        let at = all.iter().position(|v| *v == now).unwrap_or(0);
        let choose = self.on(cx, move |this, i: usize, _, cx| {
            this.change_terminal(id, |t| set(t, all[i]), cx)
        });
        kit::Choice::one_of(id, label, all.map(name), at, choose).error(self.refusal(id))
    }

    fn terminal_switch(
        &self,
        id: &'static str,
        label: &'static str,
        now: bool,
        set: fn(&mut TerminalSettings, bool),
        cx: &mut Context<Self>,
    ) -> kit::Choice {
        let change = self.on(cx, move |this, on: bool, _, cx| {
            this.change_terminal(id, |t| set(t, on), cx)
        });
        kit::Choice::switch(id, label, now, change).error(self.refusal(id))
    }

    fn shell_line(&mut self, window: &mut Window, cx: &mut Context<Self>) -> kit::Line {
        let line = match &self.terminal.shell {
            Some(line) => line.clone(),
            None => {
                let line = kit::line("Your login shell", window, cx);
                self.on_text(&line, window, cx, |this, shell, cx| {
                    // A field that the owner did not change writes nothing.
                    if this.terminal.shell_shown != shell.as_str() {
                        this.terminal.shell_shown = shell.clone().into();
                        this.change_terminal("shell", |t| t.shell = shell.into(), cx)
                    }
                });
                self.terminal.shell = Some(line.clone());
                line
            }
        };
        let now = TerminalSettings::get(cx).shell;
        if self.terminal.shell_shown != now && !line.focus_handle(cx).is_focused(window) {
            self.terminal.shell_shown = now.clone();
            line.update(cx, |l, cx| l.set_value(now, window, cx));
        }
        line
    }

    fn sample_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<TerminalPane> {
        self.terminal
            .sample
            .get_or_insert_with(|| {
                cx.new(|cx| {
                    let mut pane = TerminalPane::new(PaneOptions::default(), window, cx);
                    pane.feed(SAMPLE, Instant::now(), cx);
                    pane
                })
            })
            .clone()
    }

    pub(super) fn terminal_section(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let t = TerminalSettings::get(cx);
        let shell = self.shell_line(window, cx);
        let sample = self.sample_pane(window, cx);
        let sizes: Vec<u8> = TerminalSettings::FONT_SIZES.collect();
        let height = (t.line_height * 100.).round() as u16;
        let look = kit::Section::new("Look")
            .child(named("terminal-sample", layout::frame().child(sample)))
            .child(
                layout::form()
                    .child(self.terminal_select(
                        "font-size",
                        "Text size",
                        with_current(&sizes, t.font_size),
                        |v| format!("{v} px"),
                        |t, v| t.font_size = v,
                        cx,
                    ))
                    .child(self.terminal_select(
                        "line-height",
                        "Line height",
                        with_current(&line_heights(), height),
                        |v| format!("{:.2}", f32::from(v) / 100.),
                        |t, v| t.line_height = f32::from(v) / 100.,
                        cx,
                    ))
                    .child(named(
                        "colors",
                        self.terminal_choice(
                            "colors",
                            "Colors",
                            (TerminalPalette::ALL, t.palette),
                            TerminalPalette::label,
                            |t, v| t.palette = v,
                            cx,
                        ),
                    ))
                    .child(named(
                        "cursor",
                        self.terminal_choice(
                            "cursor",
                            "Cursor",
                            (CursorStyle::ALL, t.cursor_style),
                            CursorStyle::label,
                            |t, v| t.cursor_style = v,
                            cx,
                        ),
                    ))
                    .child(self.terminal_choice(
                        "blink",
                        "Blink of the cursor",
                        (CursorBlink::ALL, t.cursor_blink),
                        CursorBlink::label,
                        |t, v| t.cursor_blink = v,
                        cx,
                    )),
            );
        let work = kit::Section::new("Work").child(
            layout::form()
                .child(
                    self.terminal_switch(
                        "copy-on-select",
                        "Copy what you select",
                        t.copy_on_select,
                        |t, v| t.copy_on_select = v,
                        cx,
                    )
                    .hint("A selection with the mouse goes to the clipboard."),
                )
                .child(named(
                    "links",
                    self.terminal_choice(
                        "links",
                        "Open a link with",
                        (LinkModifier::ALL, t.link_modifier),
                        LinkModifier::label,
                        |t, v| t.link_modifier = v,
                        cx,
                    )
                    .hint("A web address opens in the browser, and a file in your editor."),
                ))
                .child(
                    self.terminal_switch(
                        "option-as-meta",
                        "Option works as Alt",
                        t.option_as_meta,
                        |t, v| t.option_as_meta = v,
                        cx,
                    )
                    .hint("Only for a Mac keyboard."),
                ),
        );
        let new = kit::Section::new("New terminals").child(
            layout::form()
                .child(
                    kit::Text::ui("The terminals that are open now keep what they have.").quiet(),
                )
                .child(self.terminal_select(
                    "history",
                    "History",
                    with_current(&HISTORY, t.scrollback_mb),
                    |v| format!("{v} MB"),
                    |t, v| t.scrollback_mb = v,
                    cx,
                ))
                .child(
                    kit::Field::line("shell", "Program", &shell)
                        .hint("Empty: your login shell. Press Enter or leave the field to use it.")
                        .error(self.refusal("shell")),
                ),
        );
        layout::column(Gap::Page)
            .children(
                crate::terminal_settings::note(cx)
                    .map(|n| named("terminal-note", said(Work::NeedsYou, n))),
            )
            .child(look)
            .child(work)
            .child(new)
    }
}

#[cfg(test)]
mod tests {
    use agentsi_ui::appearance::{CursorStyle, LinkModifier, TerminalSettings};
    use gpui::TestAppContext;

    use super::line_heights;
    use crate::screens::settings::Section;
    use crate::screens::settings::tests::support::{draw, pick, press_at, setup};
    use crate::shelf::Doc;

    #[test]
    fn the_line_heights_are_the_ones_that_the_core_takes() {
        let all = line_heights();
        assert_eq!((all[0], all[all.len() - 1], all.len()), (100, 160, 13));
    }

    #[gpui::test]
    fn the_section_applies_each_change_at_once_and_saves_it(cx: &mut TestAppContext) {
        let (t, cx) = setup(cx, None);
        let file = t.file.with_file_name("terminal.toml");
        cx.update(|_, cx| crate::terminal_settings::install(cx, Some(Doc::file(&file))));
        t.open(cx, Section::Terminal);
        assert!(
            cx.debug_bounds("terminal-sample").is_some(),
            "the live sample"
        );
        pick(cx, "font-size", "down down enter");
        press_at(cx, "cursor", 2);
        press_at(cx, "links", 1);
        let now = cx.update(|_, cx| TerminalSettings::get(cx));
        assert_eq!((now.font_size, now.cursor_style), (15, CursorStyle::Bar));
        assert_eq!(now.link_modifier, LinkModifier::None);
        assert_eq!(
            agentsi_ui::tokens::terminal::font_size(),
            gpui::Pixels::from(15.)
        );
        assert_eq!(
            crate::terminal_settings::read(&Doc::file(&file)),
            (now, None)
        );
    }

    #[gpui::test]
    fn the_program_follows_a_change_from_outside_and_a_look_at_it_writes_nothing(
        cx: &mut TestAppContext,
    ) {
        use gpui_kit::component::input::InputEvent;
        let (t, cx) = setup(cx, None);
        let file = t.file.with_file_name("terminal.toml");
        cx.update(|_, cx| crate::terminal_settings::install(cx, Some(Doc::file(&file))));
        t.open(cx, Section::Terminal);
        std::fs::write(&file, "shell = \"/bin/fish\"\n").unwrap();
        let line = t
            .screen
            .read_with(cx, |s, _| s.terminal.shell.clone().unwrap());
        // The owner leaves the field before it shows the new program.
        cx.update(|_, cx| crate::terminal_settings::reload(cx));
        line.update(cx, |_, cx| cx.emit(InputEvent::Blur));
        draw(cx);
        let shell = |cx: &mut gpui::VisualTestContext| {
            cx.update(|_, cx| TerminalSettings::get(cx).shell.to_string())
        };
        assert_eq!(shell(cx), "/bin/fish");
        assert_eq!(
            line.read_with(cx, |l, _| l.value().to_string()),
            "/bin/fish"
        );
        line.update_in(cx, |l, window, cx| {
            l.set_value("/bin/zsh", window, cx);
            cx.emit(InputEvent::Blur);
        });
        draw(cx);
        assert_eq!(shell(cx), "/bin/zsh");
    }

    #[gpui::test]
    fn a_bad_value_in_the_file_shows_one_note_line(cx: &mut TestAppContext) {
        let (t, cx) = setup(cx, None);
        let file = t.file.with_file_name("terminal.toml");
        std::fs::write(&file, "font_size = 99\n").unwrap();
        cx.update(|_, cx| crate::terminal_settings::install(cx, Some(Doc::file(&file))));
        t.open(cx, Section::Terminal);
        assert_eq!(cx.update(|_, cx| TerminalSettings::get(cx).font_size), 13);
        let note = cx.debug_bounds("terminal-note").expect("the note shows");
        assert!(note.size.height > gpui::Pixels::ZERO);
        let text = cx
            .update(|_, cx| crate::terminal_settings::note(cx))
            .unwrap();
        assert_eq!(text.lines().count(), 1, "{text}");
    }
}
