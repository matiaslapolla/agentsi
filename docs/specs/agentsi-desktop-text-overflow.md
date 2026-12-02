# Text overflow audit

**Status:** approved 2026-12-02 · **Source:** owner request, 2026-12-02 ("hay varias partes donde el texto se sale de su contenedor y se pisa con otras partes de la ui, tiene que ser un análisis exhaustivo")

## Problem

In some screens, text with a variable length goes out of its box and draws over other parts of the UI. GPUI gives text a min-content width equal to its full one-line width (`gpui-pre-0.3.11/src/elements/text.rs:658-664`), and it does not clip by default. Thus a text child of a flex row with no `min_w_0()` does not shrink, and a row with a fixed height lets wrapped text spill into the next row.

## Goal

- Each element that shows text with a variable length has one overflow rule from the list in Design, and a test or a screenshot proves it.
- The rules live in `agentsi-ui`, so a screen uses a named helper and not a chain of style calls.
- The audit covers every row of the inventory below, and finds the rows that the inventory misses.

## Non-goals

- No change to the content of a text, except an ellipsis.
- No change to the terminal grid. `agentsi-desktop-terminal-clipboard.md` covers the terminal.
- No change to `apps/web`, because the Makefile deletes it.

## Terms

- **Overflow rule**: what one element does when its text is longer than its box. The rules are truncate, truncate the start, wrap, clamp and scroll.
- **Fixed row**: a row with a fixed height (`h(...)`), for example a toolbar, a diff header or a prompt choice.

## Design

### The rules, in `crates/agentsi-ui/src/style.rs`

Add helpers to `StyleExt`:

- `shrink_text()` = `min_w_0().truncate()`. For names, titles and labels in a row.
- `shrink_path()` = `min_w_0()` plus `text_ellipsis_start` (`styled.rs:97`). For paths, where the end is the important part.
- `wrap_text()` = `min_w_0()` with a definite width. For messages, errors and notes in a column.
- `clamp_text(n)` = `min_w_0().line_clamp(n)`. For a long text in a fixed row that must show more than one line.

`ListRow`, `ProductRow` and `ItemRow` already obey these rules (`card.rs:215-235`, `tree.rs:252-283`). They are the model, and they change to use the helpers.

### Rules for each kind of element

- **A text in a fixed row** uses `shrink_text`, `shrink_path` or `clamp_text`. It never wraps without a clip.
- **A text next to buttons or tags in a flex row** uses `shrink_text`. The buttons and tags stay `flex_none`.
- **A message, an error or a note in a column** uses `wrap_text`.
- **A `mono` id or command** uses `shrink_text`. **A `mono` path** uses `shrink_path`. A diff line keeps the wrap.
- **A tab of the dock** gets `Tab::max_width` (`tab_bar.rs:504`). Then the inner `truncate()` of the titles (`pane.rs:998`, `screens/mod.rs:727`) takes effect.
- **Each truncated text** has a tooltip with the full text, if the element has no other place that shows it.

### Shared parts first

Change the shared parts before the screens, because one change repairs many call sites:

- `screens/parts.rs:166` `mono()` (104 call sites) gets a path variant `mono_path()`.
- `screens/settings.rs:1255` `pair()` and `screens/settings/data.rs:808` `pair_row()` get `min_w_0` on both sides, and `shrink_text` on the value.
- `screens/parts.rs` `section`, `stat`, `flash_line`, `failed_text` and `notice` get `wrap_text`.

### The audit

1. Make a seed with long text in each field: a product name of 80 chars, a branch name of 120 chars, a path of 200 chars, an SSH host of 60 chars, a choice label of 100 chars, and an unbroken word of 300 chars. Add it to `scripts/guide-shots/seed.sql` as a second seed, `long.sql`.
2. Run `make guide-shots` with the long seed at two window widths: 1280 and 800 px.
3. For each shot, list each overlap or spill in `docs/research/text-overflow-audit.md`, with the shot, the element and the `file:line`.
4. Add each element that the inventory misses to the inventory in that file.
5. Correct each row. Then run the shots again and attach the before and after shots to the PR.

### Inventory (from the code, 2026-12-02)

These elements have no overflow control, or a partial one:

| Area | Element | File:line |
|---|---|---|
| Shared | `Button` label | `agentsi-ui/components/button.rs:149-199` |
| Shared | `mono()` | `screens/parts.rs:166` |
| Shared | `section`, `stat`, `flash_line`, `failed_text`, `notice` | `screens/parts.rs:76-270` |
| Shared | `pair`, `pair_row` | `settings.rs:1255`, `settings/data.rs:808` |
| Dock | Tab, no `max_width` | `tab_bar.rs:504-518` |
| Dock | Drag preview, no ellipsis | `tab_bar.rs:280-293` |
| Terminal | Header place, `flex_none` | `pane.rs:787-798` |
| Sidebar | `host_header` | `sidebar.rs:1068-1085` |
| Sidebar | Notices block | `sidebar.rs:1049`, `:1121-1131` |
| Files | Note row in a fixed row | `files.rs:858`, `:894` |
| Alerts | Row header | `shell/alert_actions.rs:255-262` |
| Prompt | Choice row in a fixed row | `prompt.rs:256-269` |
| Git | Toolbar: branch, upstream | `screens/git.rs:604-635` |
| Git | Diff header in a fixed row | `screens/git.rs:744-748` |
| Git | Selected-branch bar | `git/branches.rs:238` |
| Git | Worktree rows | `git/branches.rs:390-405` |
| Git | Dirty card | `git/branches.rs:328-341` |
| Git | Commit diff header | `git/history.rs:186-196` |
| Git | Sync dialog | `git/sync.rs:232-314` |
| Git | Config value, no ellipsis | `git_config.rs:309`, `:433` |
| Settings | Model card | `settings.rs:1178-1199` |
| Settings | Voice and host rows | `settings.rs:1273-1373` |
| Settings | Vocabulary and keys rows | `settings.rs:803-831`, `:896`, `:1109` |
| Settings | Health row name | `settings/health.rs:29-68` |
| Settings | Data rows | `settings/data.rs:626-719` |
| Desk | Header: product name, id | `screens/desk.rs:805-824` |
| Desk | Priority, decision, objective cards | `screens/desk.rs:512-1029` |
| Desk | Notes, decision rows, messages | `desk_conversation.rs:882-1243` |
| Meeting | Lines, failure, notes | `meeting.rs:1179`, `:1187`, `:1273` |
| Minute | Titles, topics, decisions, model | `minute.rs:417-860` |
| Ticket | Field value, no ellipsis | `ticket.rs:430-447` |
| Ticket | Header: title, id | `ticket.rs:683-695` |
| Memory | Source, id, target | `memory.rs:408-660` |
| Roles | Name, id, description | `roles.rs:567-993` |
| Roles | Report table, no `min_w_0` | `roles_report.rs:175-223` |
| Call | Question, place, segment | `call.rs:734-816` |
| Setup | Paths and tags | `setup.rs`, `setup_stage.rs` |

## Acceptance criteria

- [ ] `docs/research/text-overflow-audit.md` lists each shot of the long seed at 1280 and 800 px, and each overlap with its `file:line`. Proof: the owner reads it.
- [ ] Each row of the inventory and of the audit has a rule from Design. Proof: `rg -n 'shrink_text|shrink_path|wrap_text|clamp_text|max_width'` finds each `file:line`, or the audit says why the row needs no change.
- [ ] A gpui test for each shared part puts a 300-char text in a box of 200 px, and the text bounds stay inside the box. Proof: `cargo test -p agentsi-ui` and `cargo test -p agentsi-app` pass, with the pattern of `desk_views.rs:1466`.
- [ ] A gpui test opens 10 tabs with titles of 120 chars, and each tab is no wider than its `max_width`. Proof: `cargo test -p agentsi-app tab_bar`.
- [ ] With the long seed, no shot shows text over other text or out of its box. Proof: the before and after shots in the PR, and an owner check on the installed app.
- [ ] `rg 'px\(' crates/agentsi-app/src` prints nothing.
- [ ] `devflow check` passes.
