# Redesign Z1: the close

**Status:** implemented on `redesign/z1-close` · **Source:** decisions ui-1 to ui-5, rel-2, nav-1 to nav-7 and each "goes" and "remove" of `docs/research/redesign-0.3/decisions.md`

The guide and its images are another branch, `redesign/z1-guide`.

## Problem

Two looks lived in one app: eight files still drew with the components of 0.2.0. After an update, nothing told the owner what changed. Code of things that are gone was still there, and the core did not always stop when its socket folder was deleted.

## Design

### One look

- `components`, `style` and most of `tokens` are deleted. `tokens` keeps only what the terminal pane and the pill need: the colors and measures of a terminal, the measures of the pill, the caret blink and the font names.
- `theme.rs` gives the palette and the measures of the kit to the parts of `gpui-component` that ADR 0009 keeps.
- The kit has four new parts, because the moved screens needed them: `glow`, `tint_fade` and `listening` (how a terminal calls the owner), `layout::over` and `layout::question` (a question over the window), `layout::side_column` (a list whose width the owner drags), and `layout::ground`.
- `WorkState`, the order in which states matter, moved to the app (`work.rs`). `shown` gives the state of the kit.
- The meeting screen showed each agent two times: a card, and a panel with its lines. Now each agent has one line with its state, its cost and its error. A run that works shows its last 3 lines, and the line opens the rest, which stays at its end while it grows.

### What's new

- `screens/news.rs` has `CHANGELOG.md` in the program and shows the entry of its version in the detail. The detail does not take the focus. When it has no room beside the centre, a toast offers it, so it never covers the centre at a start. Close gives the screen that was there before back, and the layout does not keep "What's new" as the detail.
- The setting `layout.seen_version` has the last version that the owner saw. With none, the new field `updated_data` of `core.status` decides. It is true when the data was moved from an old folder, or when an update of the schema left its backup. Version 0.2.0 has schema 4, so its update always leaves one.
- An older program after a newer one shows nothing. A bench shows nothing.
- "How to go back" shows only when `go-back.md` names the version of the program.

### The stop of the core

The core did not see the delete. The order was: the core listens, the test deletes the folder, the storage makes its own folder below the same path and so makes the folder again, and then the watch starts, on the new folder. Nothing happens in that folder any more, so no event comes. Now the core looks for its socket one time after the watch is in place.

The test had a second race: the core wrote its data into the folder that the test deleted, so the delete itself failed ("Directory not empty"). The data of that test is in another folder now.

## Acceptance criteria

- [x] No file of the app draws with the old look. Proof: `crates/agentsi-ui/src/components` does not exist, and `tests/screens_on_the_kit.rs` now reads every file of the app, not a list. It has 7 exceptions, each with its reason.
- [x] The moved screens keep their functions. Proof: their tests pass. The tests of the card grid went with the grid.
- [x] Images of each moved screen, in light and dark and with 200% text, were looked at: the meeting (none, running, ended), the running agents (some, none), both kinds of question, the search, the guide, a terminal that waits, "What's new", and the pill in each phase. The text of the pill does not follow the text size.
- [x] "What's new" shows one time after an update, and not in a new install. Proof: `whats_new_opens_once_after_an_update_and_closes`, `a_new_install_shows_no_whats_new`, `it_shows_after_an_update_and_not_in_a_new_install`, `whats_new_gives_the_last_detail_back_and_never_covers_the_centre`, and `updated_data` in `data_home.rs` with a schema 4 database and with a new install.
- [x] A version with no entry shows nothing. Proof: `the_entry_of_a_version_ends_at_the_next_one_and_at_the_links` and the case 9.0.0.
- [x] A layout and the settings of 0.2.0 open with the projects and the terminals, and no terminal gets a kill. Proof: `the_window_of_0_2_0_opens_with_its_projects_and_terminals`, `the_settings_of_0_2_0_apply_and_give_no_note` and `the_settings_files_of_the_window_of_0_2_0_come_with_no_note`. The files are in `crates/agentsi-app/tests/fixtures/version-0.2.0`, with panes, stacks, a rail, pins, folders, tab groups, the screens `setup`, `hosts` and `call`, and an SSH host.
- [x] The core stops when its socket folder is deleted. Proof: 500 runs, 12 at the same time, 0 failures. Before, 22 of 500 runs timed out and 2 failed at the delete. `a_core_stops_when_its_folder_was_replaced_before_the_watch` makes the order by hand, and fails without the fix. No limit is longer, and there is no retry.
- [x] A ticket shows its dates as `28 Dec 2026, 14:32`. A story says "not implemented" and "As an owner". A cut diff gives the command, with a copy button. A test runs the command in a project below the top of its repo. The permission Work names chats in Ask and Auto-edit.
- [x] The protocol has no method that no program calls, except `rpc.discover`. `schema/core.openrpc.json` is regenerated.
- [x] The changelog has one text for the owner of 0.2.0, in five fragments. `changelog.sh release` was tried on a copy.
- [x] The README files say what is true now.

## What stays, and why

- Migrations, and the readers of old data: `agent_overlays`, `listens` ("heard" on old minutes) and the layout of versions 3 and 4.
- Comments that name a `.ts` file. `crates/README.md` says that they mean the code of `v0.2.0`.
- The rows of `look.*`, `favorites.*` and `features.*` in the database, which are data of the owner.
- `README.md` shows eight images of 0.2.0 in a closed part, because a test wants a use for each image of `docs/guide/img`. The branch of the guide owns that folder.

## Images

```sh
AGENTSI_SHOTS=<dir> AGENTSI_SHOTS_ONLY=<part of a name> VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json \
  cargo test -p agentsi-app --bin agentsi-app -- --ignored shell::shots
```

`AGENTSI_SHOTS_TEXT=14` gives 200% text. The pill has the same in `crates/agentsi-pill/README.md`.
