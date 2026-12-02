# Terminal copy, paste and selection like Ghostty and kitty

**Status:** approved 2026-12-02 · **Source:** owner request, 2026-12-02 ("hoy no se puede pegar texto ni copiar parece ser, tiene que funcionar igual que kitty, ghostty, etc")

## Problem

The owner cannot copy or paste in a terminal pane. The code binds only Ctrl+Shift+C and Ctrl+Shift+V (`agentsi-term-view/src/keys.rs:17-25`). The owner's desktop copies with Ctrl+Insert and pastes with Shift+Insert (`~/.config/ghostty/config:26-27`), and AgentSI sends those keys to the program. More gaps exist: Super+C and Super+V go to the program, OSC 52 is off, copy sees only rows on screen, and the context menu has no Copy or Paste.

## Goal

- A terminal pane copies, pastes and selects with the same keys and mouse actions as Ghostty on Linux, plus the keys of the owner's desktop.
- A program in the pane can write the clipboard with OSC 52.
- Tests cover the clipboard contents and the bytes of a paste.

## Non-goals

- No IME and no composed input. That is a different spec.
- No paste protection dialog for a multi-line paste.
- No keyboard selection mode (vi mode).

## Terms

- **Clipboard**: the system clipboard, which Ctrl+V reads in other apps.
- **Primary**: the Linux primary selection, which a middle click reads.
- **Terminal pane**: a tab of the dock that holds one `TerminalPane`. It is not a pane of the pane bar.

## Design

### Step 0: reproduce

Before a change, find why copy and paste fail on the owner's machine. Test each key below in the installed app on Omarchy, and write the result in the PR. If Ctrl+Shift+C and Ctrl+Shift+V also fail, find that cause first, because the key table below does not repair it.

### Keys, in `crates/agentsi-term-view/src/keys.rs`

| Action | Keys |
|---|---|
| Copy the selection to the clipboard | Ctrl+Shift+C, Ctrl+Insert, Super+C |
| Paste the clipboard | Ctrl+Shift+V, Shift+Insert, Super+V |
| Paste primary | Shift+middle click is not needed. Middle click stays as it is (`pane.rs:842-845`). |
| Select all | Ctrl+Shift+A |

- If there is no selection, Ctrl+Shift+C does nothing. Ctrl+Insert and Super+C also do nothing. The key does not go to the program, like Ghostty.
- Super+C and Super+V match only when `platform` is set and no other modifier is set. Today `keys.rs:21-22` refuses `platform`.
- `Refusal::PaneKey` (`keys.rs:218`) adds Ctrl+Insert, Shift+Insert, Super+C, Super+V and Ctrl+Shift+A. Update `agentsi-desktop-keys.md` and `agentsi-desktop-ui.md:150`.

### GPUI actions

Add `Copy`, `Paste` and `SelectAll` actions in the `Terminal` key context, with `on_action` handlers in `TerminalPane`. The keys above bind to them. Then the context menu and the palette use the same actions.

### Selection

- `selected_text` (`pane.rs:271-280`) reads the rows from the scrollback and the screen, not only the rows on screen. A selection stays correct when the owner scrolls during the drag.
- Copy removes the trailing spaces of each line and joins wrapped lines without a newline, like Ghostty.
- Select all selects the scrollback and the screen.

### Paste

- Paste keeps `encode_paste` (`terminal.rs:593-611`): bracketed paste when mode 2004 is on, control bytes as spaces.
- If the clipboard has no text, paste does nothing.

### OSC 52

- `install_options` (`terminal.rs:184-213`) sets `CLIPBOARD_WRITE` (`sys.rs:2869`). `Event` gets a `ClipboardWrite` variant, and `TerminalPane` writes the text to the clipboard or to primary.
- `CLIPBOARD_READ` stays off. A program in the pane cannot read the clipboard.
- A new terminal setting `osc52_write`, default `true`, turns the write off.

### Context menu, in `crates/agentsi-app/src/menus.rs:319-350`

Add Copy (disabled with no selection), Paste and Select all at the top of the pane menu.

## Acceptance criteria

- [ ] The PR says why copy and paste failed on the owner's machine (step 0).
- [ ] For each key in the key table, a test in `keys.rs` maps the key to its action, and a test maps Ctrl+C, Super+L and Ctrl+V to the program. Proof: `cargo test -p agentsi-term-view keys`.
- [ ] A gpui test selects two rows, sends each copy key, and reads the clipboard text from the test platform. Proof: `cargo test -p agentsi-term-view`.
- [ ] A gpui test puts `"a\nb"` in the clipboard, sends each paste key with mode 2004 on, and reads `ESC[200~a\rbESC[201~` on the PTY side. With mode 2004 off, it reads `a\rb`.
- [ ] A test selects rows that start in the scrollback, and the copied text contains them.
- [ ] A test feeds `ESC]52;c;aGVsbG8=BEL` to the terminal, and the clipboard holds `hello`. With `osc52_write = false`, the clipboard does not change.
- [ ] The pane menu shows Copy, Paste and Select all. Copy is disabled with no selection. Proof: a gpui test and an owner check.
- [ ] Owner check in the installed app: copy from the pane with Ctrl+Insert, paste in Ghostty, then copy in Ghostty and paste in the pane with Shift+Insert. In `nvim` with bracketed paste, a pasted block keeps its indentation.
- [ ] `devflow check` passes.
