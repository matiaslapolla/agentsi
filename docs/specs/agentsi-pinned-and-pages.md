# AgentSI pinned terminals and feature pages

**Update (0.3.0):** `redesign-n1-shell.md` replaces the shell of this spec.

**Status:** approved 2026-12-04 · **Source:** brief `docs/ideas/agentsi-terminal-first.md`, grilling of 2026-12-04 (decisions 2 and 6). Depends on `agentsi-layout-v4.md`.

## Problem

A pinned tab stays pinned only in the bar of its own space (`layout.rs` `take_pinned`, `mark_pinned`). The owner cannot reach a pinned terminal of another product without switching products. The desk, Git, voice, setup, roles, memory, hosts and guide show in the Products tree and the palette at all times, though the owner's focus is terminals.

## Goal

- One global Pinned section lists the pinned terminals of every product.
- Each of the eight features is a feature page. Each has a toggle in Settings, off by default. A feature that is off shows nowhere in the layout, and the palette still opens it.

## Non-goals

- Pinned screens or pinned products. Only terminals pin.
- Deleting code of a feature. A feature that is off keeps its code and its data.
- New content in a feature page.

## Terms

- **Pinned terminal**: a terminal that the owner pinned. It shows in the Pinned section from every space. It replaces the pinned tab for terminals; a screen tab cannot pin.
- **Pinned section**: the first section of the terminal navigation. It lists the pinned terminals in pin order, each with its product color and state mark.
- **Feature page**: a screen of one feature that is not a priority of the brief: Desk, Git, Voice, Setup, Roles, Memory, Hosts or Guide.
- **Feature toggle**: the setting that shows or hides the entry points of one feature page.

## Decisions

- D1. A click on a pinned terminal of another product shows the space of that product and focuses the terminal. The terminal does not move between spaces.
- D2. Sidebar mode: the Pinned section is the first block of the Products pane, above Favorites. Top bar mode: the pinned terminals are the first tabs of the top bar, before the product select, and they stay when the product changes.
- D3. The pin is global. `layout.json` keeps `pinned: [terminal id]` at the top level, in pin order. A pinned terminal that the core does not know at start is dropped from the list.
- D4. A feature toggle that is off hides: the screen item rows of the feature in the Products tree, its context menu entries, its Settings sections (Voice models, Vocabulary, Voices, Dictation key go with Voice; Git with Git; Hosts with Hosts; Guide with Guide), and its pane bar or status entries. The palette keeps each page under the "Pages" source.
- D5. A tab of a feature page that is open when its toggle goes off stays open until the owner closes it.
- D6. Settings gets a section "Features" with the eight toggles and one line on each feature.

## Design

### Pin (`tabs.rs`, `tab_bar.rs`, `layout.rs`, `sidebar.rs`)

The pin state moves from the dock panel entry (`"pinned": true`) to a `Vec<String>` of terminal ids in `Shell`. "Pin" and "Unpin" stay in the tab menu and the row menu; on a screen tab they do not show. `sidebar.rs` draws the Pinned section from that list with `item_row`. `tab_bar.rs` draws the pinned tabs in top bar mode from the same list. A close of a pinned terminal keeps the Confirm of today.

### Feature toggles (`appearance.rs` or a new `features.rs`, `screens/settings.rs`, `tree.rs`, `palette/`)

A new file `<config>/agentsi/features.toml` with one bool for each feature, all `false` when absent. `tree::items` filters `ItemKey::Screen` by the toggle of its `ScreenKind` (Desk, Git, Roles, Memory, Setup, Guide). The Settings `Section` list filters its sections by toggle. A palette source "Pages" lists each feature page whatever its toggle.

### Settings repair in this area

Each toggle applies with no restart. A unit test per section proves that a hidden section does not draw and that its file is not written.

## Acceptance criteria

- [ ] A unit test pins three terminals of two products, writes `layout.json`, reads it with one terminal unknown to the core, and gets the other two in pin order.
- [ ] A GPUI test in sidebar mode shows the Pinned section first in the Products pane with the pinned terminal of another product; a click shows that product's space with the terminal focused.
- [ ] A GPUI test in top bar mode shows the pinned terminals as the first tabs, and they stay after a product change.
- [ ] A unit test reads a missing `features.toml` and gets all eight toggles off.
- [ ] A GPUI test with all toggles off finds no Desk, Git, Roles, Memory, Setup or Guide row in the Products tree and no Voice, Git, Hosts or Guide section in Settings.
- [ ] A GPUI test opens each of the eight feature pages from the palette with all toggles off.
- [ ] Owner check: the owner turns Git on in Settings, sees the Git row in the Products tree with no restart, turns it off, and the row goes.
