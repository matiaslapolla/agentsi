# AgentSI: the Tickets pane

**Status:** approved 2026-12-04 · **Source:** `docs/ideas/agentsi-terminal-first.md` (spec 5, priority 4), grilling of 2026-12-04

## Problem

Tickets and stories live on full screens in the dock (`screens/tickets.rs`, `screens/stories.rs`), and each open replaces the terminal in view. The front desk, which lists the open tickets for the owner, becomes a hidden page by default (decision 2 of the brief).

## Goal

- A Tickets pane shows the tickets and the stories of the active product, beside the terminals.
- A click on a row opens the Ticket screen or the Story screen in the dock, as today.
- The rows of the pane do not overlap or cut at every pane width that the layout permits.

## Non-goals

- A new field, state, kind or write of a ticket or a story.
- A board, or columns by state.
- Tickets of all products in one list (Q1).
- The pane slot, column, stack and resize: `docs/specs/agentsi-layout-v4.md`.
- Removal of the Tickets and Stories screens. They stay as the full pages.

## Terms

- **Tickets pane:** the pane of kind `tickets` that lists the open tickets and the stories of one product.

## Design

### Pane kind

`PaneKind` (`crates/agentsi-app/src/panes.rs`) gets `Tickets`, key id `toggle-tickets`, hidden by default. This spec fills only its body.

### Body

A new view `crates/agentsi-app/src/tickets_pane.rs` draws, top to bottom:

1. **Header**: the active product name and a button "Open page" that opens the Tickets screen of the active product.
2. **Add field**: the same add field as the Tickets screen. Enter adds a ticket to the active product with the author `owner`.
3. **Tickets**: the open tickets (`open` and `waiting`), in the order of `ticket.list`. Each row is a `ListRow` with the ticket line as title and `tickets::meta` as meta. Done and dropped tickets stay on the Tickets screen.
4. **Planning**: the stories of the active product that are not implemented and not archived, from `story.list`. Each row shows the story id, its type (story or task) and its title. See the decision Q2.

Each section is a collapsible folder of the pane (decision 5 of the brief). Its open state goes to `layout.json` with the pane.

The pane reuses `tickets::visible`, `tickets::meta`, `ticket::kind_tag`, `ticket::state_tag` and the story row of `stories.rs`. They move to `screens/ticket_rows.rs` with their tests.

### Reload

The pane reads again on `data.changed` with kind `tickets` or `stories`, and when the active product changes. A hidden pane reads nothing.

### Open

A click or Enter on a row opens the Ticket screen or the Story screen in the space of the active product. The pane keeps its cursor and scroll.

### Keys and menus

- `Ctrl+Shift+I` toggles the pane (today it opens the Tickets screen). The palette keeps "Open tickets" for the screen.
- "New ticket" in the product menu focuses the pane add field when the pane is open.
- A row's right-click menu is the Tickets screen row menu (`menus::Target`).

### Product

The pane follows the active product, with no setting (owner, 2026-12-04). With no active product, the pane shows "Select a product".

### Width and overlap repair

At any pane width, each row:

- truncates the title with an ellipsis at one line, and never wraps under the meta;
- drops the meta first, then the tags, when the row has no room, so the title keeps at least 12 characters;
- keeps the add field and its button on one line, with the button at its fixed width.

The Tickets screen and the front desk part share these rows and rules.

### Settings

No setting is about tickets today, and this spec adds none (Q3).

## Decisions of the owner (2026-12-04)

- **Q1**: The pane shows the active product only. "All products" is a non-goal.
- **Q2**: Planning is the stories and tasks of the product only. The priorities of the minutes stay out.
- **Q3**: The pane has no setting of its own in this spec.

## Acceptance criteria

- [ ] `PaneKind::Tickets` exists, and `layout.json` of version 4 keeps its open state, and its sections. Proof: a unit test in `panes.rs` round-trips a layout with the Tickets pane.
- [ ] A product change shows the new product's tickets. Proof: a gpui test.
- [ ] A ticket that `add_ticket` writes shows in the open pane within 1 s. Proof: a gpui test sends `data.changed {kind: "tickets"}` and finds the row; one owner check by hand.
- [ ] Enter on a ticket row opens the Ticket screen of that ticket, and Enter on a story row opens the Story screen. Proof: a gpui test reads the `ScreenRequest` that the pane sends.
- [ ] The hidden pane sends no `ticket.list`. Proof: a test counts the requests on the fake core socket.
- [ ] At the minimum pane width, 360 px and 640 px, a 120-character title overlaps no row and draws inside its row. Proof: a layout test, and the pane in the goldens of `docs/specs/agentsi-ui-goldens.md`.
- [ ] `Ctrl+Shift+I` toggles the pane, and the palette "Open tickets" opens the Tickets screen. Proof: a key test and a palette test.
- [ ] `cargo test -p agentsi-app -p agentsi-ui`, clippy and fmt pass. Proof: the command output in the PR.
