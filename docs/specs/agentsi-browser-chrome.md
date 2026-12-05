# AgentSI: browser chrome and the last redesign points

**Status:** approved 2026-12-05 · **Source:** owner test of the pages-and-sidebars build (2026-12-05), answers of 2026-12-05 (one top row, zone header only with splits, the ☰ menu holds the pane toggles). Corrects `agentsi-pages-and-sidebars.md` (D5, the pane bar, the top bar).

## Problem

- A terminal shows two header rows: the zone header (`tab_bar.rs` `split_header`) and the terminal header (`pane.rs` `PaneHeader`). In top bar mode the window has three rows over the terminal: the pane bar, the top bar and the zone header.
- The pane bar holds the Products, Files and Alerts toggles, so the top row is not the same list as the sidebar.
- The item rows of an open product do not show that they belong to the product.
- A pane stack of one pane shows its title as plain text, not as a tab.
- Each area has a 1 px border (80 `border_*` calls). The surfaces do not use their tones, shadows or highlights to separate areas.
- In Compact density the meta line of a sidebar row draws over the title, and the density preview in Settings goes out of its box.
- The Guide section of Settings shows only an "Open" button.
- The Health section shows every row of `core.doctor` with all its text.
- On the front desk page the title "Ask the front desk" draws over "New conversation" at narrow widths.
- With Files open, the file tree never shows the files of the focused product.
- The scroll areas (Settings sections, the font lists, the trees) show no scrollbar.

## Goal

The window works like a web browser. The top bar (top bar mode) and the Products pane (sidebar mode) are two views of the same list: products, pinned terminals and open things. One top row holds the app icon, the navigation of top bar mode, the palette hint and the app menu ☰. A zone shows a header only when the main area has two zones or more. The look separates areas with surface tones, shadows and highlights, not with borders.

## Non-goals

- New pages or new behavior inside a page.
- Theme or palette changes. The tokens keep their colors; only where each surface is used changes.
- Goldens in CI.

## Terms

- **Top row**: the one row at the top of the window. It replaces the pane bar and, in top bar mode, holds the top bar.
- **App menu**: the menu that the ☰ button of the top row opens.

## Decisions

- D1. Top bar mode: the top row is `icon · product select · pinned terminals │ open things · + · Ctrl+K · ☰`. Sidebar mode: `icon · AgentSI · Ctrl+K · ☰`, and the Products pane is the navigation.
- D2. The app menu lists: Products, Files and Alerts with their keys and their open state; New terminal; Settings; Guide; Terminal navigation (sidebar or top bar); Quit. The ☰ button shows the count of unseen alerts, as the Alerts toggle did.
- D3. A main area of one zone draws no zone header. With two zones or more, each zone draws one header: status dot (terminal), label color, title, product and host, closed state, close button. The drag, the context menu and the close of `split_header` stay on it. `PaneHeader` goes.
- D4. The item rows of a product show the nesting: an indent and a 1 px guide line from the product row to its last item row, in `line::border()` at reduced alpha.
- D5. The title of each pane stack is a tab: rounded top corners, the front tab in the pane surface and joined to the pane body, the other tabs muted. A stack of one pane shows its one tab.
- D6. Surfaces, from back to front: `surface::base` (window, top row, sidebars), `surface::panel` (zones), `surface::raised` (cards, rows on hover, the front tab), `surface::overlay` with a shadow (menus, palette, prompt, popovers). Borders stay only on inputs, the focus ring, and the split line between two zones. A sidebar meets the main area with a tone change, not a border.
- D7. In Compact density a two-line row (sidebar item row, product row, list rows of the pages) hides its meta line. The density preview in Settings clips to its box.
- D8. The Guide section of Settings draws the guide Markdown in place, with the same renderer as the Guide screen. The palette entry "Guide" and the app menu open the Guide screen.
- D9. The Health section shows one summary line ("All checks pass" or "2 checks need attention"), then only the rows that are not ok, each with its name, status and one line of what it blocks. "Show all checks" shows the other rows. "Check again" stays.
- D10. The front desk header truncates the title before it moves "New conversation"; under a minimum width the title goes and the button stays.
- D11. Files: find why the tree stays empty with Files open and a product focused, with a failing test first, then fix it.
- D12. Every vertical scroll area draws a scrollbar, through one helper of `agentsi-ui`. The 25 `overflow_y_scroll` sites use it.

## Design

### Top row (`pane_bar.rs` → `top_row.rs`, `shell.rs`, `tab_bar.rs`)

`pane_bar` becomes `top_row`. In top bar mode `Shell::render` gives it the parts of `Shell::top_bar` and draws no second row. The pane toggles leave the row. The ☰ button opens the app menu through `menus.rs` as a menu anchored under the button, with the actions of D2. Each entry calls an existing action (`ToggleProducts`, `ShowFiles`, …).

### Zone header (`tab_bar.rs`, `pane.rs`)

`GroupedTabs::render_tab_bar` returns an empty element when the dock has one zone. `split_header` takes the content of `PaneHeader::render` for a terminal panel. `PaneHeader` and its entity go.

### Sidebar rows (`sidebar.rs`, `tree.rs`)

The item row gets the indent and the guide line of D4. The row height and the meta line read the density; Compact draws the title only.

### Pane stacks (`panes.rs` view, `agentsi-ui` components)

A `PaneTab` component draws the tab of D5. The stack header always draws its tabs.

### Look pass (`agentsi-ui/src/tokens.rs`, components, screens)

Add `shadow::sm()` and `shadow::md()` tokens and a `line::subtle()` highlight (1 px top edge of raised cards in dark themes). Go through each `border_*` call: keep it under D6, or replace it with a tone, a shadow or a gap. Card, Section and list components change first, so the screens follow.

### Settings (`screens/settings/guide.rs`, `health.rs`, `appearance.rs`)

The Guide section embeds the Markdown view of `screens/guide.rs`. Health follows D9. The density preview gets `overflow_hidden` and the Compact rule.

### Front desk (`screens/desk*.rs`)

The header row: the title is `flex_1 min_w_0 truncate`, the button `flex_none`.

### Scrollbars (`agentsi-ui`)

A helper `scroll_y(id, handle)` that returns the scroll area with the gpui-component vertical scrollbar. The theme already sets `scrollbar_thumb`.

## Acceptance criteria

Borders: 81 `border_*` calls on main, 6 after (focus ring, status ring, drop target, glow, attention edge, one test fixture). D3 keeps a notice row for a closed stream and the attention marker; it takes no room otherwise. Golden-backed and owner checks stay open until the owner tests the build.


- [x] In both navigation modes the window has one row over a single-zone terminal: the top row. Proof: a gpui test counts `top-row` and no `split-header` or `pane-header` in each mode.
- [x] With two zones each zone draws one header with the terminal status and title. Proof: a gpui test.
- [x] The top row has no Products, Files or Alerts toggle; the app menu has the three entries, and each toggles its pane. Proof: a gpui test clicks each entry.
- [x] The ☰ button shows the unseen alert count. Proof: a gpui test with 2 unseen alerts.
- [ ] Top bar mode and sidebar mode list the same open things of the focused product. Proof: a test compares the two lists.
- [x] An item row draws the guide line and the indent under its product. Proof: a sidebar test reads the debug bounds; owner check.
- [x] A pane stack of one pane draws one tab. Proof: a gpui test.
- [x] The number of `border_*` calls in `agentsi-app` and `agentsi-ui` goes down, and each one left is an input, a focus ring or a zone split line. Proof: `grep -c` before and after in the PR; owner check of the look.
- [x] In Compact density no sidebar row draws its meta line, and the density preview stays in its box. Proof: a gpui test of the row bounds; golden of the Appearance section.
- [x] The Guide section of Settings draws the guide headings with no button. Proof: a settings test finds a guide heading.
- [x] Health with 1 failing check of 8 shows the summary and 1 row; "Show all checks" shows 8. Proof: a settings test.
- [x] The front desk header has no overlap at 3 widths. Proof: desk goldens.
- [x] With Files open from the start and a product focused, the tree lists the product's top folder. Proof: the failing test of D11 passes; owner check.
- [x] Each `overflow_y_scroll` area uses the helper. Proof: `grep overflow_y_scroll` finds it only in the helper; owner check of the Settings font list.
- [ ] Owner checks the build: one top row, the menu, the nesting, the tabs, the look, Compact, the Guide, Health, the desk and Files.
