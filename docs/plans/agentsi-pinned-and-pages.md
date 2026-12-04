# Plan: AgentSI pinned terminals and feature pages

Spec: `docs/specs/agentsi-pinned-and-pages.md`. Runs after `docs/plans/agentsi-layout-v4.md`. The checks use today's test commands; the build flow changes before this plan runs.

## U1 — Global pin state
- **Files:** `crates/agentsi-app/src/layout.rs`, `tabs.rs`, `shell.rs`
- **Steps:**
  1. Add a top-level `pinned` list of terminal ids to `Layout`.
  2. Delete `take_pinned` and `mark_pinned`, and the panel flag.
  3. Keep the list in `Shell`; drop ids the core does not know at start.
  4. Hide Pin and Unpin on screen tabs.
  5. Add the pin round-trip unit test.
- **Check:** `cargo test -p agentsi-app pinned` passes.

## U2 — Pinned section and pinned tabs
- **Files:** `crates/agentsi-app/src/sidebar.rs`, `tab_bar.rs`, `shell.rs`
- **Steps:**
  1. Draw the Pinned section first in the Products pane with `item_row`.
  2. A click on another product's pinned terminal shows that space and focuses it.
  3. In top bar mode draw the pinned terminals as the first tabs.
  4. Add the GPUI tests of both modes.
- **Check:** `cargo test -p agentsi-app pinned_section` passes.

## U3 — Feature toggles
- **Files:** new `crates/agentsi-app/src/features.rs`, `main.rs`
- **Steps:**
  1. Read and write `features.toml`, eight bools, all `false` when absent.
  2. Expose a global with the current toggles, refreshed on save.
  3. Add the unit test of the missing file.
- **Check:** `cargo test -p agentsi-app features` passes.

## U4 — Hide the entry points
- **Files:** `crates/agentsi-app/src/tree.rs`, `screens/settings.rs`, `menus.rs`, `palette/`
- **Steps:**
  1. Filter screen items in `tree::items` by toggle.
  2. Filter Settings sections by toggle.
  3. Filter row and tab menu entries by toggle.
  4. Add the palette source "Pages" with all eight pages.
  5. Add the GPUI tests: all off hides rows and sections; palette opens each page.
- **Check:** `cargo test -p agentsi-app feature_pages` passes.

## U5 — Settings section "Features"
- **Files:** `crates/agentsi-app/src/screens/settings.rs`, new `screens/settings/features.rs`
- **Steps:**
  1. Add the section with eight toggles and one line each.
  2. Apply a change with no restart.
  3. Leave an open page tab open when its toggle goes off.
- **Check:** the owner turns Git on and off and the Git row comes and goes with no restart.

## U6 — Owner check and docs
- **Files:** `CONTEXT.md`, `docs/guide/README.md`, the spec
- **Steps:**
  1. Copy the terms to `CONTEXT.md`, and replace Pinned tab for terminals.
  2. Update the guide.
  3. The owner does the owner check.
- **Check:** each acceptance item of the spec is ticked.
