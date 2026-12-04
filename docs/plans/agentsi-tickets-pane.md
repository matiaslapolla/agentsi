# Plan: the Tickets pane

Spec: `docs/specs/agentsi-tickets-pane.md`. It starts after `docs/specs/agentsi-layout-v4.md` ships, because the pane slot, the stack and `layout.json` version 4 come from it. The build and check commands follow the build flow of the day (the owner changes it before spec 1).

## U1 — Shared ticket and story rows
- **Files:** `crates/agentsi-app/src/screens/ticket_rows.rs` (new), `screens/tickets.rs`, `screens/stories.rs`, `screens/desk_tickets.rs`, `screens/mod.rs`
- **Steps:**
  1. Move `visible`, `meta` and the row builders of tickets and stories into `ticket_rows.rs`, with their tests.
  2. Make the screens and the desk part call the shared rows.
  3. Add the width rules: one-line title with ellipsis, meta drops first, then tags, title keeps 12 characters.
- **Check:** `cargo test -p agentsi-app` passes, and a new layout test draws a 120-character title at three widths with no overlap.

## U2 — Pane kind and layout fields
- **Files:** `crates/agentsi-app/src/panes.rs`, `crates/agentsi-app/src/layout.rs`
- **Steps:**
  1. Add `PaneKind::Tickets`, name "Tickets", key id `toggle-tickets`, hidden by default.
  2. Add the section open states to the saved pane.
  3. Unit test: a layout with the Tickets pane round-trips.
- **Check:** `cargo test -p agentsi-app panes` passes.

## U3 — Tickets pane view
- **Files:** `crates/agentsi-app/src/tickets_pane.rs` (new), `crates/agentsi-app/src/shell.rs`
- **Steps:**
  1. Draw the header, add field, Tickets section and Planning section with the shared rows.
  2. Read `ticket.list` and `story.list` for the active product, only while the pane is open.
  3. Read again on `data.changed` kinds `tickets` and `stories` and on a product change.
  4. Enter and click send the `ScreenRequest` of the Ticket or Story screen.
- **Check:** gpui tests for product change, `data.changed`, open request and no read while hidden pass.

## U4 — Keys, menus and palette
- **Files:** `crates/agentsi-app/src/actions.rs`, `crates/agentsi-app/src/menus.rs`, `crates/agentsi-app/src/shell/palette_tests.rs`, `docs/guide/README.md`
- **Steps:**
  1. Bind `Ctrl+Shift+I` to toggle the Tickets pane.
  2. Keep the palette "Open tickets" on the Tickets screen.
  3. "New ticket" focuses the pane add field when the pane is open.
  4. Update the guide section on tickets.
- **Check:** key and palette tests pass, and the guide names the pane.

## U5 — Goldens and owner check
- **Files:** the golden set of `docs/specs/agentsi-ui-goldens.md`, `docs/plans/agentsi-tickets-pane.md` (this file, log)
- **Steps:**
  1. Add the Tickets pane to the golden screenshots at 3 sizes × 2 themes.
  2. Owner checks by hand: a Claude pane adds a ticket, and it shows within 1 s.
- **Check:** the golden test passes, and the owner marks the check.
