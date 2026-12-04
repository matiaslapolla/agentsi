# Plan: the Meetings pane

Spec: `docs/specs/agentsi-meetings-pane.md`. Starts after `docs/plans/agentsi-layout-v4.md` is merged, because it needs the v4 pane model. The owner answers the open questions of the spec before U2.

## U1 — Role card grid and the rename
- **Files:** `crates/agentsi-app/src/screens/meeting.rs`
- **Steps:**
  1. Rename `pane`, `panes` and `PaneState` of the meeting screen to `role_card`, `role_cards` and `RoleState`.
  2. Replace `PANE_COLUMNS` with a function from the screen width to a column count, minimum card width 280 px.
  3. Make the grid scroll vertically when rows do not fit.
  4. Add a unit test for widths 1200, 800 and 400 px.
- **Check:** `cargo test -p agentsi-app meeting`, and `rg -n "fn pane\b" crates/agentsi-app/src/screens/meeting.rs` gives nothing.

## U2 — The minutes list as one component
- **Files:** `crates/agentsi-app/src/screens/minutes.rs`, a new `crates/agentsi-app/src/minutes_list.rs`
- **Steps:**
  1. Move the virtual list, `cursor_after` and the `call.get` cache into `MinutesList`.
  2. Make the Minutes screen use `MinutesList`, or delete the screen, per the owner's answer.
  3. Move the scroll bench if the screen goes.
  4. Keep the row: one-line question with ellipsis, date and marks at fixed width.
- **Check:** `cargo test -p agentsi-app minutes`, and the scroll bench runs.

## U3 — The Meetings pane kind
- **Files:** `crates/agentsi-app/src/panes.rs`, `crates/agentsi-app/src/pane.rs`, a new `crates/agentsi-app/src/meetings_pane.rs`
- **Steps:**
  1. Add `PaneKind::Meetings`, hidden in the default v4 layout.
  2. Draw the live row, the start row and `MinutesList` for the active product.
  3. Send `ScreenRequest::meeting`, `::minute` and `::call` on clicks.
  4. Send `meeting.start` from the start row. Disable it while a meeting runs.
  5. Add unit tests: default layout, product change, clicks, live row from a `MeetingEvent`, start row with a fake core.
- **Check:** `cargo test -p agentsi-app meetings_pane panes`.

## U4 — Key, palette and the data clear
- **Files:** `crates/agentsi-app/src/actions.rs`, `crates/agentsi-app/src/keys.rs`, `crates/agentsi-app/src/palette/sources.rs`, `crates/agentsi-app/src/screens/settings/data.rs`
- **Steps:**
  1. Add the action "Toggle Meetings" on `Ctrl+Shift+C`; the palette keeps "Open meeting" for the screen.
  2. Add the palette target "Meetings pane".
  3. Refresh the pane after a Data clear of meetings.
  4. Add an integration test with seeded minutes and a clear before a date.
- **Check:** `cargo test -p agentsi-app keys palette data`.

## U5 — Goldens, terms and owner check
- **Files:** the golden tests of `docs/specs/agentsi-ui-goldens.md`, `CONTEXT.md`, `docs/guide/README.md`
- **Steps:**
  1. Add goldens of the pane and the Meeting screen at 3 sizes × 2 themes.
  2. Copy "Meetings pane" and "Role card" to `CONTEXT.md`.
  3. Document the pane and its key in the guide.
  4. Run `devflow e2e`, flow `decision`.
  5. The owner opens the pane, starts a meeting and opens a minutes and a call.
- **Check:** the golden tests pass, `devflow e2e` passes, and the owner ticks the spec boxes.

Build commands may change before this plan runs (owner, 2026-12-04). Use the check commands of that time.
