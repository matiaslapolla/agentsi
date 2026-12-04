# Plan: AgentSI layout v4

Spec: `docs/specs/agentsi-layout-v4.md`. The checks use today's test commands; the build flow changes before this plan runs (owner, 2026-12-04).

## U1 — Layer stack
- **Files:** `crates/agentsi-app/src/shell.rs`, `shell/menu_actions.rs`, `crates/agentsi-ui/src/tokens.rs`
- **Steps:**
  1. Add `layers()` in `shell.rs` that returns toasts, menus, palette and prompt as deferred children.
  2. Add the priorities `TOAST`, `MENU`, `PALETTE`, `PROMPT` in one place.
  3. Replace the toast `px(420.)` with a token.
  4. Add the GPUI test of the layer order.
- **Check:** `cargo test -p agentsi-app layers` passes.

## U2 — Panes and stacks model
- **Files:** `crates/agentsi-app/src/panes.rs`
- **Steps:**
  1. Add `Agents`, `Meetings`, `Tickets` to `PaneKind` and `Bottom` to `Side`.
  2. Replace `Entry` with `Stack` and a set of open panes.
  3. Change `place_at` and `move_to` to take `Drop::Join` or `Drop::Split`.
  4. Set the defaults of D3, and add the bottom height clamp.
  5. Add the unit tests of the first acceptance criterion.
- **Check:** `cargo test -p agentsi-app panes` passes.

## U3 — Layout file version 4
- **Files:** `crates/agentsi-app/src/layout.rs`, `panes.rs`
- **Steps:**
  1. Set `VERSION` and `OLDEST` to 4.
  2. Store stacks, bottom height and folders in `panes`.
  3. Rename an older file to `layout.v3.json.bak`, then return `None`.
  4. Delete `split_spaces` and `sidebar_mode` reading, now dead.
  5. Add the backup test and the round-trip test.
- **Check:** `cargo test -p agentsi-app layout` passes.

## U4 — Draw stacks and the bottom column
- **Files:** `crates/agentsi-app/src/shell.rs`, `shell/pane_actions.rs`, `pane_bar.rs`
- **Steps:**
  1. Draw the bottom column under the dock with a top resize edge.
  2. Draw a stack header with pane tabs as drag sources.
  3. Add the join drop target and its outline.
  4. Add the six toggles to the pane bar, with empty states for the three new panes.
  5. Add the GPUI overlap test at three widths.
- **Check:** `cargo test -p agentsi-app pane_actions` passes, and the app shows a stack of two panes.

## U5 — Terminal navigation setting
- **Files:** `crates/agentsi-app/src/appearance.rs`, `screens/settings.rs`, `tab_bar.rs`, `sidebar.rs`, `tree.rs`
- **Steps:**
  1. Add `navigation` to `appearance.toml`, default `sidebar`.
  2. Add the select in Settings, Appearance.
  3. Sidebar mode: hide the tab bar, keep a thin split header.
  4. Top mode: draw the product select before the tabs; drop terminal rows from the tree.
  5. Add the GPUI test of both modes.
- **Check:** `cargo test -p agentsi-app navigation` passes, and a change of the select applies with no restart.

## U6 — Folders
- **Files:** `crates/agentsi-app/src/tree.rs`, `sidebar.rs`, `menus.rs`, `layout.rs`
- **Steps:**
  1. Add the folder rows to the Products tree, with arrow, name and count.
  2. Add "New folder…" and "Move to folder…" to the row menu.
  3. Move a row into a folder by drag.
  4. Save the folders in `layout.json`.
- **Check:** `cargo test -p agentsi-app folder` passes.

## U7 — Owner check and docs
- **Files:** `docs/guide/README.md`, `CONTEXT.md`, the spec
- **Steps:**
  1. Copy the spec terms to `CONTEXT.md`, and update Pane, Column and Pane bar.
  2. Update the guide on panes and navigation.
  3. The owner does the owner check of the spec.
- **Check:** each acceptance item of the spec is ticked.
