//! The settings `terminal.*`, in the form of the old `terminal.toml`: the terminal settings.
//!
//! ```toml
//! font_size = 13            # 9 to 24 px
//! line_height = 1.25        # 1.0 to 1.6, in steps of 0.05
//! cursor_style = "program"  # program, block, bar or underline
//! cursor_blink = "program"  # program, on or off
//! scrollback_mb = 10        # 1 to 100, for new terminals
//! shell = ""                # empty uses $SHELL, for new terminals
//! palette = "follow-theme"  # agentsi-dark, agentsi-light or follow-theme
//! copy_on_select = false
//! option_as_meta = true
//! link_modifier = "ctrl"   # ctrl or none: what a click on a link needs to open it
//! ```
//!
//! - No setting means the defaults. An unknown key or a bad value
//!   gives the default for that part and one line in [`note`]. The app starts anyway.
//! - [`change`] applies a value at once and saves it.
//! - A `shell` that names no program on this device gives `$SHELL`, else `/bin/sh`, and one line
//!   in [`note`].

use crate::shelf::Doc;
use std::path::Path;

use agentsi_ui::appearance::{
    CursorBlink, CursorStyle, LinkModifier, TerminalPalette, TerminalSettings,
};
use gpui_kit::{App, Global, SharedString};
use toml_edit::{Item, value};

/// The value of a line height, when it is one of the steps of 0.05 from 1.0 to 1.6.
fn line_height_of(item: &Item) -> Option<f32> {
    let v = item
        .as_float()
        .or_else(|| item.as_integer().map(|n| n as f64))?;
    let steps = v * 20.;
    let on_step = (steps - steps.round()).abs() < 1e-6;
    let v = (steps.round() / 20.) as f32;
    (on_step && TerminalSettings::LINE_HEIGHTS.contains(&v)).then_some(v)
}

/// The settings of `from`, and one line for the owner when something in them cannot be used.
pub fn read(from: &Doc) -> (TerminalSettings, Option<String>) {
    let doc = from.read();
    let mut problems = Vec::new();
    let mut t = TerminalSettings::default();
    for (key, item) in doc.iter() {
        let mut bad = |why: String| problems.push(format!("{key} {why}"));
        match key {
            "font_size" => match item.as_integer().and_then(|n| u8::try_from(n).ok()) {
                Some(n) if TerminalSettings::FONT_SIZES.contains(&n) => t.font_size = n,
                _ => bad("must be a whole number from 9 to 24.".into()),
            },
            "line_height" => match line_height_of(item) {
                Some(v) => t.line_height = v,
                None => bad("must be a number from 1.0 to 1.6, in steps of 0.05.".into()),
            },
            "cursor_style" => match item.as_str().and_then(CursorStyle::from_key) {
                Some(v) => t.cursor_style = v,
                None => bad(format!(
                    "must be one of {}.",
                    CursorStyle::ALL.map(CursorStyle::key).join(", ")
                )),
            },
            "cursor_blink" => match item.as_str().and_then(CursorBlink::from_key) {
                Some(v) => t.cursor_blink = v,
                None => bad(format!(
                    "must be one of {}.",
                    CursorBlink::ALL.map(CursorBlink::key).join(", ")
                )),
            },
            "scrollback_mb" => match item.as_integer().and_then(|n| u16::try_from(n).ok()) {
                Some(n) if TerminalSettings::SCROLLBACK_MB.contains(&n) => t.scrollback_mb = n,
                _ => bad("must be a whole number from 1 to 100.".into()),
            },
            "shell" => match item.as_str() {
                Some(s) => t.shell = SharedString::from(s.trim().to_string()),
                None => bad("must be text: a path, or empty for $SHELL.".into()),
            },
            "palette" => match item.as_str().and_then(TerminalPalette::from_key) {
                Some(v) => t.palette = v,
                None => bad(format!(
                    "must be one of {}.",
                    TerminalPalette::ALL.map(TerminalPalette::key).join(", ")
                )),
            },
            "copy_on_select" => match item.as_bool() {
                Some(b) => t.copy_on_select = b,
                None => bad("must be true or false.".into()),
            },
            "option_as_meta" => match item.as_bool() {
                Some(b) => t.option_as_meta = b,
                None => bad("must be true or false.".into()),
            },
            "link_modifier" => match item.as_str().and_then(LinkModifier::from_key) {
                Some(v) => t.link_modifier = v,
                None => bad(format!(
                    "must be one of {}.",
                    LinkModifier::ALL.map(LinkModifier::key).join(", ")
                )),
            },
            other => problems.push(format!("{other}: no setting has this name.")),
        }
    }
    let note = (!problems.is_empty()).then(|| {
        format!(
            "{} The default stays for each of these.",
            problems.join(" ")
        )
    });
    (t, note)
}

/// The settings and the line about them, kept as a global so the settings screen shows them.
#[derive(Clone, Debug, Default)]
pub struct Setting {
    doc: Option<Doc>,
    note: Option<String>,
}

impl Global for Setting {}

/// Makes the settings of `doc` the terminal settings of the app. The app calls this
/// once, at start.
/// Reads the settings of `install` again and applies them.
pub fn reload(cx: &mut App) {
    let doc = cx.try_global::<Setting>().and_then(|s| s.doc.clone());
    install(cx, doc);
}

pub fn install(cx: &mut App, doc: Option<Doc>) {
    let (settings, note) = match &doc {
        Some(d) => read(d),
        None => (TerminalSettings::default(), None),
    };
    let note = join(note, shell_of(&settings.shell, env_shell().as_deref()).1);
    cx.set_global(Setting { doc, note });
    settings.apply(cx);
}

/// The line about the settings, or none when they are whole.
pub fn note(cx: &App) -> Option<String> {
    cx.try_global::<Setting>().and_then(|s| {
        s.note
            .clone()
            .or_else(|| s.doc.as_ref().and_then(Doc::error))
    })
}

/// Applies `f` to the settings in effect and saves the result. The panes change at once, even
/// when the save fails. The error is one line for the owner, and [`note`] shows it too.
pub fn change(cx: &mut App, f: impl FnOnce(&mut TerminalSettings)) -> Result<(), String> {
    let mut next = TerminalSettings::get(cx);
    f(&mut next);
    next.clone().apply(cx);
    let saved = match cx.try_global::<Setting>().and_then(|s| s.doc.clone()) {
        Some(doc) => write(&doc, &next),
        None => Err("The settings are not open, so the terminal settings cannot be saved.".into()),
    };
    let mut setting = cx.try_global::<Setting>().cloned().unwrap_or_default();
    setting.note = join(
        saved.clone().err(),
        shell_of(&next.shell, env_shell().as_deref()).1,
    );
    cx.set_global(setting);
    saved
}

/// The program of a new shell on this device: the shell of the settings, else `$SHELL`, else
/// `/bin/sh`.
pub fn local_shell(cx: &App) -> String {
    shell_of(&TerminalSettings::get(cx).shell, env_shell().as_deref()).0
}

fn env_shell() -> Option<String> {
    std::env::var("SHELL").ok()
}

/// The shell of a new terminal for the setting `shell` and `$SHELL`, and the line for the owner
/// when the setting names no program. Each candidate must be a program on this device.
fn shell_of(shell: &str, env: Option<&str>) -> (String, Option<String>) {
    if !shell.is_empty() && is_program(shell) {
        return (shell.to_string(), None);
    }
    let fallback = env
        .filter(|s| !s.is_empty() && is_program(s))
        .unwrap_or("/bin/sh")
        .to_string();
    let note = (!shell.is_empty())
        .then(|| format!("The shell {shell} is not a program here. New terminals use {fallback}."));
    (fallback, note)
}

/// True for an executable file: a path, or a name in the `PATH`.
fn is_program(name: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let executable = |p: &Path| {
        p.metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    if name.contains('/') {
        return executable(Path::new(name));
    }
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| executable(&dir.join(name))))
}

/// Two lines for the owner as one.
fn join(a: Option<String>, b: Option<String>) -> Option<String> {
    match (a, b) {
        (Some(a), Some(b)) => Some(format!("{a} {b}")),
        (a, b) => a.or(b),
    }
}

/// The scrollback of a new pane, in bytes.
pub fn scrollback_bytes(cx: &App) -> usize {
    usize::from(TerminalSettings::get(cx).scrollback_mb) * 1_000_000
}

fn write(to: &Doc, t: &TerminalSettings) -> Result<(), String> {
    to.edit(|doc| {
        doc["font_size"] = value(i64::from(t.font_size));
        // The steps of 0.05 keep two decimals, so the file shows 1.25 and not 1.2500000476837158.
        doc["line_height"] = value((f64::from(t.line_height) * 100.).round() / 100.);
        doc["cursor_style"] = value(t.cursor_style.key());
        doc["cursor_blink"] = value(t.cursor_blink.key());
        doc["scrollback_mb"] = value(i64::from(t.scrollback_mb));
        doc["shell"] = value(t.shell.as_ref());
        doc["palette"] = value(t.palette.key());
        doc["copy_on_select"] = value(t.copy_on_select);
        doc["option_as_meta"] = value(t.option_as_meta);
        doc["link_modifier"] = value(t.link_modifier.key());
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tempdir(name: &str) -> std::path::PathBuf {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "agentsi-terminal-{name}-{}-{n}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn of(text: &str) -> (TerminalSettings, Option<String>) {
        read(&Doc::text("terminal", text))
    }

    #[test]
    fn the_choices_and_the_defaults_are_the_ones_of_the_cli() {
        let doc = Doc::text("terminal", "");
        write(&doc, &TerminalSettings::default()).unwrap();
        doc.agrees_with_the_catalogue(|d| read(d).1);
    }

    #[test]
    fn no_file_gives_the_defaults_of_the_spec_and_no_note() {
        let (t, note) = read(&Doc::file(&tempdir("missing").join("terminal.toml")));
        assert_eq!(note, None);
        assert_eq!(t, TerminalSettings::default());
        assert_eq!(
            (t.font_size, t.line_height, t.scrollback_mb),
            (13, 1.25, 10)
        );
        assert_eq!(
            (t.cursor_style, t.cursor_blink, t.palette),
            (
                CursorStyle::Program,
                CursorBlink::Program,
                TerminalPalette::FollowTheme
            )
        );
        assert!(t.shell.is_empty());
        assert!(!t.copy_on_select && t.option_as_meta);
        assert_eq!(t.link_modifier, LinkModifier::Ctrl);
    }

    #[test]
    fn each_key_reads_its_value() {
        let (t, note) = of(
            "font_size = 16\nline_height = 1.4\ncursor_style = \"bar\"\ncursor_blink = \"off\"\n\
             scrollback_mb = 50\nshell = \"/usr/bin/fish\"\npalette = \"agentsi-light\"\n\
             copy_on_select = true\noption_as_meta = false\nlink_modifier = \"none\"\n",
        );
        assert_eq!(note, None);
        assert_eq!(
            t,
            TerminalSettings {
                font_size: 16,
                line_height: 1.4,
                cursor_style: CursorStyle::Bar,
                cursor_blink: CursorBlink::Off,
                scrollback_mb: 50,
                shell: "/usr/bin/fish".into(),
                palette: TerminalPalette::AgentsiLight,
                copy_on_select: true,
                option_as_meta: false,
                link_modifier: LinkModifier::None,
            }
        );
        assert_eq!(of("line_height = 1").0.line_height, 1.0);
    }

    #[test]
    fn a_bad_value_falls_back_to_its_default_with_one_note_line() {
        let (t, note) = of("font_size = 30\ncursor_style = \"beam\"\nfont_family = \"x\"\n");
        assert_eq!(t, TerminalSettings::default());
        let note = note.expect("a note");
        assert_eq!(note.lines().count(), 1, "{note}");
        assert!(
            note.contains("font_size must be a whole number from 9 to 24"),
            "{note}"
        );
        assert!(note.contains("cursor_style must be one of program, block, bar, underline"));
        assert!(note.contains("font_family: no setting has this name"));
        for bad in [
            "line_height = 1.33",
            "line_height = 1.7",
            "line_height = \"tall\"",
        ] {
            let (t, note) = of(bad);
            assert_eq!(t.line_height, 1.25, "{bad}");
            assert!(note.unwrap().contains("steps of 0.05"), "{bad}");
        }
        let (t, note) = of("link_modifier = \"alt\"");
        assert_eq!(t.link_modifier, LinkModifier::Ctrl);
        assert!(
            note.unwrap()
                .contains("link_modifier must be one of ctrl, none")
        );
        let (t, note) = of("scrollback_mb = 0\ncopy_on_select = \"yes\"\nfont_size = 12\n");
        assert_eq!(
            (t.scrollback_mb, t.copy_on_select, t.font_size),
            (10, false, 12)
        );
        assert!(
            note.unwrap()
                .contains("copy_on_select must be true or false")
        );
    }

    #[test]
    fn a_saved_value_reads_back() {
        let path = tempdir("save").join("terminal.toml");
        std::fs::write(&path, "font_size = 15\n").unwrap();
        let t = TerminalSettings {
            font_size: 18,
            line_height: 1.35,
            shell: "/bin/zsh".into(),
            palette: TerminalPalette::AgentsiDark,
            ..TerminalSettings::default()
        };
        write(&Doc::file(&path), &t).unwrap();
        assert_eq!(read(&Doc::file(&path)), (t, None));
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("line_height = 1.35"), "{text}");
    }

    #[test]
    fn a_shell_that_is_not_a_program_falls_back_to_shell_then_bin_sh_with_one_note() {
        assert_eq!(shell_of("/bin/sh", None), ("/bin/sh".into(), None));
        assert_eq!(shell_of("sh", None), ("sh".into(), None));
        assert_eq!(shell_of("", Some("/bin/sh")), ("/bin/sh".into(), None));
        assert_eq!(
            shell_of("", Some("/no/such/shell")),
            ("/bin/sh".into(), None)
        );
        assert_eq!(shell_of("", None), ("/bin/sh".into(), None));
        let (shell, note) = shell_of("/no/such/fish", Some("/bin/sh"));
        assert_eq!(shell, "/bin/sh");
        let note = note.expect("a note");
        assert_eq!(note.lines().count(), 1, "{note}");
        assert!(note.contains("/no/such/fish"), "{note}");
        // A folder is not a program.
        assert_eq!(shell_of("/tmp", Some("/no/such")).0, "/bin/sh");
    }

    #[gpui::test]
    fn a_bad_shell_in_the_file_gives_one_note_line(cx: &mut gpui::TestAppContext) {
        let path = tempdir("shell").join("terminal.toml");
        std::fs::write(&path, "shell = \"/no/such/fish\"\nfont_size = 99\n").unwrap();
        cx.update(agentsi_ui::init);
        cx.update(|cx| install(cx, Some(Doc::file(&path))));
        let line = cx.update(|cx| note(cx)).expect("a note");
        assert_eq!(line.lines().count(), 1, "{line}");
        assert!(line.contains("font_size must be"), "{line}");
        assert!(
            line.contains("The shell /no/such/fish is not a program"),
            "{line}"
        );
        assert_ne!(cx.update(|cx| local_shell(cx)), "/no/such/fish");
    }
}
