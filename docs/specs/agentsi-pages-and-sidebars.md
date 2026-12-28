# AgentSI: pages, two sidebars and the focused product

**Update (0.3.0):** `redesign-n1-shell.md` replaces the shell of this spec.

**Status:** approved 2026-12-04 · **Source:** owner test of the terminal-first build (2026-12-04) and the UI sketch https://claude.ai/artifact/8DeEDv6HdE3rNz2wUUaDMt. Corrects `agentsi-layout-v4.md`, `agentsi-tickets-pane.md`, `agentsi-meetings-pane.md` and the Agents pane of `agentsi-subagent-tree.md`.

## Problem

The owner meant each module as a full page, like a route of a website. The build made Agents, Meetings and Tickets panes in the columns. The top bar holds only the product select while each split keeps its own tab bar. Files follows the row selected in the tree, and Alerts shows every product.

## Goal

- Agents, Meetings and Tickets are pages in the dock, like Desk, Git, Roles and Memory. No pane holds them.
- The window has two sidebars at most, left and right. Products, Files and Alerts move between them and stack as tabs.
- The Products sidebar is the one list of products and of what is open: each product with its open terminals and pages under it, and Pinned first.
- In top bar mode one row shows the product select, the pinned terminals, then the open terminals and pages of the focused product.
- Files and Alerts always show the focused product.
- The main area splits into four zones at most. A zone shows one open thing.
- The front desk page draws no block over another at any window width.

## Non-goals

- New behavior inside the pages. The Tickets, Minutes, Meeting and Agents views keep their content.
- Floating sidebars or sidebars in their own window.
- Goldens in CI.

## Terms

- **Page**: a screen in the dock with one kind and one product, such as Tickets of agentsi. It replaces "feature page" and the panes Agents, Meetings and Tickets.
- **Sidebar**: the left or the right side of the window. It holds Products, Files and Alerts as tabs. It replaces Column; a sidebar with no tab takes no width.
- **Focused product**: the product of the shown space. Files, Alerts and the top bar follow it.
- **Zone**: one part of a split main area. It replaces "split" in the owner's words.

## Decisions

- D1. Opening a page that is open for the same product focuses it. A page of another product is another entry.
- D2. The keys `Ctrl+Shift+I` (Tickets) and `Ctrl+Shift+G` (Meetings) open or focus the page. Agents gets a palette entry and no default key.
- D3. Alerts shows the focused product, with a switch "All products". The unseen count on the pane bar counts all products.
- D4. The bottom column goes. A `layout.json` of version 4 with panes on the bottom moves them to the right sidebar.
- D5. A zone has a thin header with the title of what it shows, and no tab bar. What a zone shows is chosen from the Products list, the top bar or the palette.

## Design

### Pages (`nav.rs`, `screens/`)

`ScreenKind` gets `Agents`. The Agents page draws the view of `agents.rs`. The Meetings page is the Minutes screen with the live meeting row and the start row of `meetings_pane.rs` above its list. The Tickets page is the Tickets screen with the Planning section of `tickets_pane.rs`. `PaneKind` keeps only `Products`, `Files` and `Alerts`; the pane views of Agents, Meetings and Tickets move into their screens, and the pane files go. `ScreenRequest` handling checks D1 before it opens a tab.

### Sidebars (`panes.rs`, `shell/pane_actions.rs`, `layout.rs`)

`Side` keeps `Left` and `Right`. `PANE_BOTTOM_MAX` and the bottom row in the window go. `layout.json` stays version 4; `read` moves bottom stacks to the right side (D4). The pane bar shows three toggles.

### One list (`sidebar.rs`, `tree.rs`)

Under each product the tree shows its open terminals and its open pages, in tab order, and no row for a page that is not open. Pinned stays first. A click on a product shows its space; a click on an open thing focuses it. The Agents badge stays on terminal rows.

### Top bar (`tab_bar.rs`)

In top bar mode the top bar draws the product select, the pinned terminals, then one tab for each open thing of the focused product. Each zone draws `split_header` only, in both modes.

### Focused product (`shell.rs`, `files.rs`, `alerts.rs`)

`Shell` emits one event when the shown space changes, from any source: the main area, the Products list, the top bar, the palette, a pinned terminal. Files reads the folder of the focused product on that event, not the tree selection. Alerts filters by the focused product unless "All products" is on.

### Zones (`shell.rs`, dock)

The dock keeps its splits, capped at four zones. "Split right" and "Split down" in the menu of an open thing, and a drop on a zone edge, make a zone.

### Front desk (`screens/desk*.rs`)

The conversation column and the side column get minimum widths. Under the width of both, the side column moves under the conversation. Goldens of the desk page at 3 widths.

## Acceptance criteria

- [ ] `PaneKind` has 3 kinds, and `ScreenKind::Agents` exists. Proof: `cargo test -p agentsi-app panes` and a nav test.
- [ ] Opening Tickets of agentsi twice leaves one tab and focuses it; Tickets of senda adds a tab. Proof: a shell test.
- [ ] A version 4 file with Alerts on the bottom opens with Alerts on the right. Proof: a layout test.
- [ ] The Products list shows a product's open terminal and open page, and no closed page. Proof: a sidebar test.
- [ ] In top bar mode the top bar shows the select, a pinned terminal and the open things of the focused product, and no zone has a tab bar. Proof: a gpui test in both modes.
- [ ] Focusing a terminal of senda from each source (main area, list, top bar, palette, pinned) shows the folder of senda in Files and only senda alerts in Alerts. Proof: one test per source.
- [ ] A fifth split is refused. Proof: a shell test.
- [ ] The goldens of the desk page at 3 widths have no overlap or cut fault. Proof: `cargo test -p agentsi-app golden_tests`.
- [ ] The owner opens each page from the list and the palette, moves Files to the left sidebar, and sees no overlap. Proof: owner check.
