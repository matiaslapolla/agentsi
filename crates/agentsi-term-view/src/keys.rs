//! GPUI keystrokes to key events for the encoder of libghostty-vt, and the keys that the pane keeps.

use agentsi_vt::{Key, KeyAction, KeyEvent, Mods};
use gpui_kit::{App, KeyBinding, Keystroke};

gpui_kit::actions!(
    terminal,
    [
        /// Copies the selection of the focused terminal pane to the clipboard.
        Copy,
        /// Pastes the clipboard into the focused terminal pane.
        Paste,
        /// Selects the scrollback and the screen of the focused terminal pane.
        SelectAll,
    ]
);

/// The key context of the pane.
pub const CONTEXT: &str = "Terminal";

/// A key that the pane handles itself, so the program never sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shortcut {
    Copy,
    Paste,
    SelectAll,
    PageUp,
    PageDown,
    Top,
    Bottom,
}

/// The keys of the clipboard actions: Ghostty's keys on Linux, and the copy and paste keys of
/// the owner's desktop (`Ctrl+Insert`, `Shift+Insert`).
pub const CLIPBOARD_KEYS: [(&str, Shortcut); 7] = [
    ("ctrl-shift-c", Shortcut::Copy),
    ("ctrl-insert", Shortcut::Copy),
    ("super-c", Shortcut::Copy),
    ("ctrl-shift-v", Shortcut::Paste),
    ("shift-insert", Shortcut::Paste),
    ("super-v", Shortcut::Paste),
    ("ctrl-shift-a", Shortcut::SelectAll),
];

/// Binds [`CLIPBOARD_KEYS`] to their actions in the key context of the pane.
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys(CLIPBOARD_KEYS.map(|(keys, sc)| match sc {
        Shortcut::Copy => KeyBinding::new(keys, Copy, Some(CONTEXT)),
        Shortcut::Paste => KeyBinding::new(keys, Paste, Some(CONTEXT)),
        _ => KeyBinding::new(keys, SelectAll, Some(CONTEXT)),
    }));
}

/// The keys of the pane: [`CLIPBOARD_KEYS`], and `Shift` with Page Up, Page Down, Home and End,
/// which move the viewport.
pub fn shortcut(ks: &Keystroke) -> Option<Shortcut> {
    let m = &ks.modifiers;
    let exactly = |control, shift, platform| {
        m.control == control && m.shift == shift && m.platform == platform && !m.alt && !m.function
    };
    let only_shift = exactly(false, true, false);
    let ctrl_shift = exactly(true, true, false);
    let only_ctrl = exactly(true, false, false);
    let only_super = exactly(false, false, true);
    match ks.key.as_str() {
        "c" if ctrl_shift || only_super => Some(Shortcut::Copy),
        "insert" if only_ctrl => Some(Shortcut::Copy),
        "v" if ctrl_shift || only_super => Some(Shortcut::Paste),
        "insert" if only_shift => Some(Shortcut::Paste),
        "a" if ctrl_shift => Some(Shortcut::SelectAll),
        "pageup" if only_shift => Some(Shortcut::PageUp),
        "pagedown" if only_shift => Some(Shortcut::PageDown),
        "home" if only_shift => Some(Shortcut::Top),
        "end" if only_shift => Some(Shortcut::Bottom),
        _ => None,
    }
}

pub fn mods(m: &gpui_kit::Modifiers) -> Mods {
    let mut mods = Mods::NONE;
    if m.shift {
        mods |= Mods::SHIFT;
    }
    if m.alt {
        mods |= Mods::ALT;
    }
    if m.control {
        mods |= Mods::CTRL;
    }
    if m.platform {
        mods |= Mods::SUPER;
    }
    mods
}

/// The key event of a GPUI keystroke, as a press, a repeat or a release.
pub fn key_event(ks: &Keystroke, action: KeyAction) -> KeyEvent {
    let m = &ks.modifiers;
    let name = ks.key.as_str();
    // With Ctrl the encoder makes the control code from the key. Text with a control character is
    // not text (GPUI gives "\r" for Enter, for example).
    let text = ks
        .key_char
        .clone()
        .filter(|s| !s.is_empty() && !s.chars().any(char::is_control) && !m.control);
    let mut chars = name.chars();
    let unshifted = match (chars.next(), chars.next()) {
        (Some(c), None) => c.to_lowercase().next(),
        _ if name == "space" => Some(' '),
        _ => None,
    };
    KeyEvent {
        action,
        key: Key::from_name(name),
        mods: mods(m),
        consumed_mods: if text.is_some() && m.shift {
            Mods::SHIFT
        } else {
            Mods::NONE
        },
        text,
        unshifted,
        composing: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agentsi_vt::{Options, Terminal};

    fn ks(spec: &'static str, key_char: Option<&str>) -> Keystroke {
        let mut k = Keystroke::parse(spec).unwrap_or_else(|_| panic!("{spec} is a keystroke"));
        k.key_char = key_char.map(str::to_string);
        k
    }

    fn encode(t: &mut Terminal, spec: &'static str, key_char: Option<&str>) -> Vec<u8> {
        t.encode_key(&key_event(&ks(spec, key_char), KeyAction::Press))
            .unwrap()
    }

    #[test]
    fn keys_encode_as_a_terminal_sends_them() {
        let mut t = Terminal::new(Options::default()).unwrap();
        assert_eq!(encode(&mut t, "a", Some("a")), b"a");
        assert_eq!(encode(&mut t, "shift-a", Some("A")), b"A");
        assert_eq!(encode(&mut t, "enter", Some("\r")), b"\r");
        assert_eq!(encode(&mut t, "backspace", None), b"\x7f");
        assert_eq!(encode(&mut t, "tab", Some("\t")), b"\t");
        assert_eq!(encode(&mut t, "escape", None), b"\x1b");
        assert_eq!(encode(&mut t, "ctrl-c", None), b"\x03");
        assert_eq!(encode(&mut t, "ctrl-d", None), b"\x04");
        assert_eq!(encode(&mut t, "alt-x", Some("x")), b"\x1bx");
        assert_eq!(encode(&mut t, "up", None), b"\x1b[A");
        assert_eq!(encode(&mut t, "f5", None), b"\x1b[15~");
        assert_eq!(encode(&mut t, "space", Some(" ")), b" ");
        assert_eq!(encode(&mut t, "ctrl-left", None), b"\x1b[1;5D");
        assert_eq!(encode(&mut t, "ä", Some("ä")), "ä".as_bytes());
    }

    #[test]
    fn the_program_modes_change_the_arrow_keys() {
        let mut t = Terminal::new(Options::default()).unwrap();
        t.write(b"\x1b[?1h");
        assert_eq!(encode(&mut t, "up", None), b"\x1bOA");
    }

    #[test]
    fn keys_each_clipboard_key_maps_to_its_action() {
        for (keys, action) in CLIPBOARD_KEYS {
            assert_eq!(shortcut(&ks(keys, None)), Some(action), "{keys}");
        }
        let copy = [Shortcut::Copy; 3];
        let paste = [Shortcut::Paste; 3];
        let of = |keys: [&'static str; 3]| keys.map(|k| shortcut(&ks(k, None)).unwrap());
        assert_eq!(of(["ctrl-shift-c", "ctrl-insert", "super-c"]), copy);
        assert_eq!(of(["ctrl-shift-v", "shift-insert", "super-v"]), paste);
        assert_eq!(
            shortcut(&ks("ctrl-shift-a", None)),
            Some(Shortcut::SelectAll)
        );
    }

    #[test]
    fn keys_of_the_program_go_to_the_program() {
        for keys in [
            "ctrl-c",
            "super-l",
            "ctrl-v",
            "ctrl-a",
            "insert",
            "alt-insert",
            "ctrl-shift-insert",
            "super-shift-c",
            "ctrl-super-v",
            "ctrl-alt-shift-c",
            "pageup",
        ] {
            assert_eq!(shortcut(&ks(keys, None)), None, "{keys}");
        }
        let mut t = Terminal::new(Options::default()).unwrap();
        assert_eq!(encode(&mut t, "ctrl-c", None), b"\x03");
        assert_eq!(encode(&mut t, "ctrl-v", None), b"\x16");
        assert!(!encode(&mut t, "super-l", Some("l")).is_empty());
    }

    #[test]
    fn keys_of_the_viewport_stay() {
        assert_eq!(shortcut(&ks("shift-pageup", None)), Some(Shortcut::PageUp));
        assert_eq!(
            shortcut(&ks("shift-pagedown", None)),
            Some(Shortcut::PageDown)
        );
        assert_eq!(shortcut(&ks("shift-home", None)), Some(Shortcut::Top));
        assert_eq!(shortcut(&ks("shift-end", None)), Some(Shortcut::Bottom));
    }
}
