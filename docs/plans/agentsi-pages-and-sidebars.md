# Plan: pages, two sidebars and the focused product

Spec: `docs/specs/agentsi-pages-and-sidebars.md`. Units run in order on one branch.

## U1 — Pages
- **Files:** `nav.rs`, `screens/mod.rs`, `screens/minutes.rs`, `screens/tickets.rs`, `agents.rs`, `meetings_pane.rs`, `tickets_pane.rs`, `actions.rs`, `palette/`
- **Steps:**
  1. Add `ScreenKind::Agents` that draws the view of `agents.rs`.
  2. Move the live and start rows of the Meetings pane into the Minutes screen.
  3. Move the Planning section of the Tickets pane into the Tickets screen.
  4. Point `Ctrl+Shift+I`, `Ctrl+Shift+G` and the palette entries at the pages.
  5. Open or focus a page by kind and product (D1).
- **Check:** nav test, shell test of D1.

## U2 — Three panes, two sidebars
- **Files:** `panes.rs`, `layout.rs`, `shell/pane_actions.rs`, `pane_bar.rs`, `shell.rs`
- **Steps:**
  1. Drop `PaneKind::Agents`, `Meetings`, `Tickets` and their pane files.
  2. Drop `Side::Bottom`, `PANE_BOTTOM_MAX` and the bottom row.
  3. `read` moves bottom stacks to the right side.
- **Check:** `cargo test -p agentsi-app panes`, layout test.

## U3 — One list
- **Files:** `sidebar.rs`, `tree.rs`
- **Steps:**
  1. List open pages under their product, in tab order, with no closed page rows.
  2. A product click shows its space; an open-thing click focuses it.
- **Check:** sidebar test.

## U4 — Top bar and zones
- **Files:** `tab_bar.rs`, `shell.rs`
- **Steps:**
  1. Top bar: select, pinned terminals, open things of the focused product.
  2. Each zone draws only `split_header` in both modes.
  3. Cap the dock at four zones; add "Split right" and "Split down" to the menu.
- **Check:** gpui tests in both modes, the fifth split test.

## U5 — Focused product
- **Files:** `shell.rs`, `files.rs`, `alerts.rs`, `shell/alert_actions.rs`
- **Steps:**
  1. Emit one event when the shown space changes, from every source.
  2. Files reads the folder of the focused product on it.
  3. Alerts filters by it, with the switch "All products".
- **Check:** one test per source.

## U6 — Front desk
- **Files:** `screens/desk.rs`, `screens/desk_views.rs`, `shell/golden_tests.rs`
- **Steps:**
  1. Minimum widths for both columns; stack under their sum.
  2. Desk goldens at 3 widths.
- **Check:** `cargo test -p agentsi-app golden_tests`.

## U7 — Docs and owner check
- **Files:** `CONTEXT.md`, `docs/guide/README.md`
- **Steps:**
  1. Copy the terms; drop Column, Bottom column and the pane entries of Agents, Meetings, Tickets.
  2. Owner check of the last criterion.
- **Check:** owner check.
