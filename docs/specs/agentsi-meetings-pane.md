# AgentSI desktop: the Meetings pane

**Status:** approved 2026-12-04 · **Source:** grilling session of 2026-12-04, brief `docs/ideas/agentsi-terminal-first.md` (decision 5, spec 6)

## Problem

Meetings work well, but the list of minutes is a dock screen (`screens/minutes.rs`), so the owner must open a tab to see it. A running meeting shows as an item in the Products tree only while it runs (`tree.rs:130`). The meeting screen draws up to 3 role cards in a row at every dock width (`screens/meeting.rs:42,1192`), so a narrow dock can cut their text.

## Goal

- A Meetings pane lists the running meeting and the minutes of the active product, in one place that the owner can keep open.
- A click on a row opens its detail page in the dock: the Meeting, Minute or Call screen that exists today.
- The owner starts a meeting from the pane.
- The meeting screen and the pane show no cut or overlapping text at the 3 window sizes of `docs/specs/agentsi-ui-goldens.md`.

## Non-goals

- Changes to how a meeting runs, to the minutes, the calls or the core API. The owner said that meetings work well.
- The pane slot, the columns, the stacks and the folders of panes. `docs/specs/agentsi-layout-v4.md` defines them. This spec only adds one pane kind to that model.
- Calls played inside the pane.

## Terms

- **Meetings pane**: the pane that lists the running meeting and the minutes of the active product.
- **Role card**: one box of the meeting screen with the live lines of one role. The code calls it a "pane" (`MeetingScreen::pane`), and renames it.

## Design

### The pane kind

`PaneKind` (`panes.rs:14-19`) gets `Meetings`, with the slot rules of `agentsi-layout-v4.md`. The default v4 layout hides it.

### Content

The pane follows the active product, like the Files pane. From top to bottom:

1. **Live row**: only while a meeting of the product runs. It shows the phase and the question (`tree.rs:130-150`). A click opens the Meeting screen.
2. **Start row**: a question field and a Start button that sends `meeting.start`. It is disabled while a meeting runs.
3. **Minutes list**: the rows of `minutes.list`, newest first, with the same row as `MinutesScreen`: question, status, date, marks and the play mark. A click opens the Minute screen. A click on the play mark opens the Call screen.

The list reuses the virtual list, `cursor_after` and the `call.get` cache of `MinutesScreen`, moved into one component. No new core method is needed.

### Detail pages

The Meeting, Minute and Call screens of today open as tabs in the space of the product (`ScreenRequest::meeting`, `::minute`, `::call` in `nav.rs`). Their behavior does not change.

### The running meeting in the Products tree

The tree item stays (`tree.rs:130`), because the owner can hide either pane.

### Keys and palette

- One new action, "Toggle Meetings", with a default key that `keys.rs` checks for conflicts. Its default key is `Ctrl+Shift+G`, which opened the Meeting screen; `Ctrl+Shift+C` is the terminal copy key, which `keys.rs` keeps for the pane. The palette keeps "Open meeting" for the screen, as the Tickets pane does with `Ctrl+Shift+I`.
- The palette gets "Meetings pane".

### Repairs in this area

- **Role card grid**: the count of role cards in a row comes from the width of the screen, not from the fixed constant `PANE_COLUMNS = 3`. A role card has a minimum width of 280 px. When 3 cards do not fit, the grid uses 2, then 1, and the screen scrolls vertically.
- **Pane rows**: a long question ends in an ellipsis on one line. The date and the marks keep their width and do not overlap the question.
- **Settings**: the only settings of meetings are the Data rows "Meetings" and "Call audio" (`screens/settings/data.rs:59,83`). This spec checks them end to end: a clear of meetings before a date removes those rows from the pane on the next read. The Voices section stays read only.

## Acceptance criteria

- [ ] The pane kind `Meetings` exists, and the default v4 layout hides it. Proof: a unit test on the default layout of `panes.rs`.
- [ ] With the pane open, selecting another product shows the minutes of that product. Proof: a unit test with two products.
- [ ] A click on a minutes row opens its Minute screen in the space of the product. A click on its play mark opens its Call screen. Proof: a unit test on the `ScreenRequest` that each click sends.
- [ ] While a meeting runs, the live row shows its phase, and a click opens the Meeting screen. Proof: a unit test that feeds a `MeetingEvent` and reads the row.
- [ ] The Start row starts a meeting with the typed question, and it is disabled while a meeting runs. Proof: a unit test with a fake core.
- [ ] The key "Toggle Meetings" opens and hides the pane, and `keys.rs` reports no conflict. Proof: the key tests of `keys.rs`.
- [ ] The Meeting screen draws 3, 2 or 1 role cards in a row at a dock width of 1200, 800 and 400 px. Proof: a unit test of the column count for each width.
- [ ] At the 3 window sizes × 2 themes of `agentsi-ui-goldens.md`, the pane and the Meeting screen show no cut or overlapping text. Proof: the golden tests of that spec.
- [ ] A Data clear of meetings before a date removes the older rows from the pane on its next read. Proof: an integration test against a test core with seeded minutes.
- [ ] The behavior of meetings does not change. Proof: the e2e flow `decision` of `devflow e2e` passes.
- [ ] "pane" no longer names a role card in the code. Proof: `rg -n "fn pane\b" crates/agentsi-app/src/screens/meeting.rs` gives nothing.

## Decisions of the owner (2026-12-04)

1. The pane shows the active product only, like Files.
2. The Minutes screen stays as a dock tab. The scroll bench keeps using it (`bench.rs:100`).
3. "Toggle Meetings" takes `Ctrl+Shift+G`, the old key of the Meeting screen. `Ctrl+Shift+C` is the terminal copy key (correction of 2026-12-04).
