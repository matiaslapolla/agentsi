# AgentSI layout v4: pane stacks, three columns and the terminal navigation

**Update (0.3.0):** `redesign-n1-shell.md` replaces the shell of this spec.

**Status:** approved 2026-12-04 · **Source:** brief `docs/ideas/agentsi-terminal-first.md`, grilling of 2026-12-04 (decisions 4, 5, 7)

## Problem

Three panes sit in two columns (`panes.rs`) and never share a place. The Products tree and the dock tab bar list the same terminals in two rows. Floating layers have no single order (`shell.rs:2002-2004`, `menu_actions.rs:187-194`), so they can draw under the wrong element.

## Goal

- Six panes: Products, Files, Alerts, Agents, Meetings and Tickets.
- Three columns: left, right and bottom. The owner drags a pane to any column, resizes each column and each place in it, and stacks panes as tabs in one place.
- Items of a pane group in named folders that collapse.
- The terminal navigation shows in the Products pane or in the top bar, never in both.
- `layout.json` version 4 holds all of it. An older file goes to a backup, and the app starts from the default layout.
- No floating layer draws under a pane, the dock or another layer.

## Non-goals

- The content of Agents, Meetings and Tickets. Specs `agentsi-subagent-tree.md`, `agentsi-meetings-pane.md` and `agentsi-tickets-pane.md` fill them. This spec adds each pane with an empty state.
- Pinned terminals and feature pages (`agentsi-pinned-and-pages.md`).
- Floating panes or panes in their own window.

## Terms

- **Pane stack**: one place in a column that holds one or more panes as tabs. One tab is in front. A stack of one pane shows no tab row.
- **Bottom column**: the column under the dock, between the left and the right column. It holds its stacks side by side, and the owner resizes its height.
- **Folder**: a named set of items in one pane that collapses to one row. An item is in one folder at most.
- **Terminal navigation**: the list of the products and their terminals. The setting "Terminal navigation" puts it in the Products pane (sidebar) or in the top bar.
- **Top bar**: the row above the dock that holds the terminal navigation in top bar mode. It replaces the dock tab bar.

## Decisions

- D1. A column holds stacks, not panes. Each stack has a share of its column. A pane is in one stack.
- D2. A drop on the header of a stack adds the pane to that stack as a tab. A drop on the edge of a stack makes a new stack there. The bottom column takes drops on its left and right edges.
- D3. Defaults: left holds Products, Files hidden in the same stack. Right holds Alerts and Agents in one stack, hidden. Bottom is empty and takes no height. Meetings and Tickets are hidden on the right.
- D4. The pane bar stays, with one toggle for each of the six panes.
- D5. Sidebar mode is the default. The Products tree already lists the terminals of each space (`sidebar.rs` `set_tabs`, `tree::with_tabs`). In sidebar mode the dock draws no tab bar. A split keeps a thin header with its title, to drag and close it.
- D6. In top bar mode the top bar shows a product select on the left, then the tabs of the shown space. The Products pane lists products and screens, with no terminals.
- D7. Folders apply to the rows of Products, Tickets and Meetings. In Products a folder lives inside one product, under the product groups.
- D8. All floating layers draw through one layer stack, from below: toasts, menus, palette, prompt.

## Design

### Model (`panes.rs`)

`PaneKind` gets `Agents`, `Meetings` and `Tickets`, and `Side` gets `Bottom`. `Entry` becomes `Stack { side, share, panes, front }` plus a set of open panes. `place_at` and `move_to` take `Drop::Join(stack)` or `Drop::Split { side, before }`. A new `PANE_BOTTOM_MAX` caps the bottom height at 0.5 of the window.

### Drawing (`shell/pane_actions.rs`, `shell.rs:1991-2004`)

The middle of the row [left | dock | right] becomes the dock above the bottom column, with one resize edge between them. A stack header shows its pane tabs as drag sources. The drop lines gain the join target, an outline of the stack.

### Terminal navigation (`tab_bar.rs`, `sidebar.rs`)

A new setting `navigation = "sidebar" | "top"` in `appearance.toml`, a select in Settings, Appearance. It applies with no restart. `tab_bar.rs` reads it as D5 and D6 say.

### Folders (`tree.rs`, `sidebar.rs`)

The row menu gets "New folder…" and "Move to folder…". A folder row has an arrow, a name and a count, and takes row drops.

### Layer stack (`shell.rs`)

One function `layers()` returns the four layers as `deferred` children with rising priorities. The toast width `px(420.)` becomes a token in `tokens.rs`.

### File (`layout.rs`)

`VERSION` = 4. `panes` stores `stacks`, the bottom height and the folders (`folders: { product key: [{ name, open, items }] }`). `read` of a file with version 1 to 3 renames it to `layout.v3.json.bak` and returns `None`, and the app builds the default layout. `OLDEST` = 4.

## Acceptance criteria

- [ ] A unit test in `panes.rs` drops each of the six panes into each column, joins two panes into a stack and splits them again, and checks the order and the shares.
- [ ] A unit test in `layout.rs` reads a version 3 file: the backup `layout.v3.json.bak` exists, its bytes equal the old file, and the app layout is the default.
- [ ] A round-trip test writes and reads a version 4 file with stacks, a bottom column and two folders, and the result is equal.
- [ ] A GPUI test lays out the window at 800, 1280 and 2560 px wide with the bottom column open: no two pane bounds overlap, and the dock keeps at least its minimum width.
- [ ] A GPUI test opens a menu, the palette and a prompt over a pane, and each draws above the one before it.
- [ ] A GPUI test switches the navigation setting: in sidebar mode no tab bar element exists, and in top mode the Products tree lists no terminal row.
- [ ] Owner check: the owner stacks Files with Products, moves Alerts to the bottom, resizes both, restarts, and finds the same layout.
