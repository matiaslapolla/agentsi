# Text overflow audit

**Date:** 2026-12-02 · **Spec:** `docs/specs/agentsi-desktop-text-overflow.md` · **Branch:** `feat/text-overflow`

## How the audit ran

- A cloud session ran the audit. It has no Hyprland, so it could not take the shots.
- Four read-only passes read each file under `crates/agentsi-app/src/` and `crates/agentsi-ui/src/components/` that draws text. Each pass listed each element that shows text with a variable length, its box, and its overflow control.
- Each repair has a `#[gpui::test]`. The test puts long text in the element, in a box of 200 px or in a narrow window, and checks the bounds with `debug_bounds`. The tests are in `crates/agentsi-app/src/overflow_tests.rs`, `crates/agentsi-ui/src/components/tests.rs`, and next to the code of the dock (`shell.rs`), the terminal header (`pane.rs`), the files, the alerts and the git screen.
- The long seed is `scripts/guide-shots/long.sql`. `scripts/guide-shots.sh --seed long` loads it, and adds a branch of 120 chars, a product folder of 200 chars and an SSH host of 60 chars.

## Shots of the long seed

The owner takes the shots with these commands, on the machine with Hyprland:

```sh
make release
make guide-shots GUIDE_SHOTS_ARGS="--seed long --width 1280 --out /tmp/overflow-1280"
make guide-shots GUIDE_SHOTS_ARGS="--seed long --width 800 --out /tmp/overflow-800"
```

Run the same commands on `origin/main` for the before shots. Then list each overlap or spill below, with the shot, the element and the `file:line`.

| Shot | 1280 px | 800 px |
|---|---|---|
| `window-tree` | not taken | not taken |
| `palette` | not taken | not taken |
| `front-desk` | not taken | not taken |
| `minutes-list` | not taken | not taken |
| `minute` | not taken | not taken |
| `priorities` | not taken | not taken |
| `call` | not taken | not taken |
| `meeting` | not taken | not taken |
| `stories` | not taken | not taken |
| `story` | not taken | not taken |
| `memory` | not taken | not taken |
| `roles` | not taken | not taken |
| `git` | not taken | not taken |
| `settings` | not taken | not taken |
| `settings-voice` | not taken | not taken |
| `settings-keys` | not taken | not taken |
| `settings-dictation` | not taken | not taken |
| `settings-data` | not taken | not taken |
| `tickets` | not taken | not taken |
| `ticket` | not taken | not taken |
| `front-desk-new` | not taken | not taken |
| `setup` | not taken | not taken |
| `meeting-roles` | not taken | not taken |
| `story-forms` | not taken | not taken |
| `settings-health` | not taken | not taken |
| `settings-alerts` | not taken | not taken |
| `settings-appearance` | not taken | not taken |
| `alert-toast-glow` | not taken | not taken |
| `alert-log` | not taken | not taken |
| `desk-conversation` | not taken | not taken |
| `tickets-light` | not taken | not taken |
| `ticket-light` | not taken | not taken |
| `front-desk-light` | not taken | not taken |
| `settings-appearance-light` | not taken | not taken |
| `desk-conversation-light` | not taken | not taken |
| `agent-cards` | not taken | not taken |
| `agent-cards-light` | not taken | not taken |

No overlap is listed yet, because no shot was taken.

## Elements and their rules

The source column says where the row comes from. (I) is a row of the inventory of the spec. (A) is a row that this audit found and the inventory missed. The rules are those of the spec: `shrink_text`, `shrink_path`, `wrap_text`, `clamp_text` and `max_width`. "Tooltip" is `TipExt::full_text`. A row with "no change" says why it needs none.

The audit lists 105 elements: 63 of the inventory and 42 that the inventory missed.

| Area | Element | File:line | Rule | Proof |
|---|---|---|---|---|
| Shared (I) | `Button` label | `agentsi-ui/src/components/button.rs:205` | shrink_text, button max_w_full | Test `a_button_with_a_long_label_stays_inside_its_box` |
| Shared (I) | `mono()`, and the new `mono_path`, `mono_line`, `mono_path_line` | `screens/parts.rs:182` | wrap_text in a column; mono_line = shrink_text + tooltip; mono_path = shrink_path | Test `a_mono_id_wraps_in_a_column_and_a_mono_path_keeps_one_line` |
| Shared (I) | `notice` | `screens/parts.rs:88` | wrap_text | Test `the_shared_texts_wrap_a_long_word_inside_the_box` |
| Shared (I) | `section` title | `screens/parts.rs:120` | wrap_text, count flex_none | Same test |
| Shared (I) | `stat` | `screens/parts.rs:156` | wrap_text | Same test |
| Shared (I) | `flash_line` | `screens/parts.rs:294` | wrap_text | Same test |
| Shared (I) | `failed_text` | `screens/parts.rs:309` | wrap_text | Same test |
| Shared (I) | `pair` | `screens/settings.rs:1271` | label shrink_text + tooltip, value side min_w_0, max 2/3 | Test `a_settings_pair_keeps_its_label_and_its_value_inside_the_row` |
| Shared (I) | `pair_row` | `screens/settings/data.rs:808` | min_w_0 on both sides | Same test |
| Shared (A) | `ListRow`, `ProductRow`, `ItemRow`, `GroupHeader`, tags, `StateMark`, `AgentCard` | `agentsi-ui/src/components/tree.rs:259` | shrink_text (they used min_w_0 + truncate) | Tests `each_overflow_rule_keeps_a_long_text_inside_a_narrow_box`, `a_list_row_with_long_texts_stays_inside_its_box` |
| Shared (A) | `ProductRow` folder meta | `agentsi-ui/src/components/tree.rs:126` | shrink_path | Sidebar test |
| Shared (A) | `TabChip` group name, no tooltip | `agentsi-ui/src/components/tab_chip.rs:134` | shrink_text + tooltip | Covered by the dock test |
| Dock (I) | Tab, no `max_width` | `tab_bar.rs:395` | max_width (`TAB_MAX_WIDTH` = 240 px) | Test `a_tab_bar_of_ten_long_titles_keeps_each_tab_within_its_max_width` |
| Dock (I) | Drag preview, no ellipsis | `tab_bar.rs:285` | shrink_text | No test: it shows only during a drag |
| Dock (A) | Terminal tab title, tooltip only with a label | `pane.rs:1000` | shrink_text + tooltip | Dock test |
| Dock (A) | Screen tab title, no tooltip | `screens/mod.rs:730` | shrink_text + tooltip | Dock test |
| Terminal (I) | Header place, `flex_none` | `pane.rs:801` | shrink_text, at most `TRAILING_MAX`, tooltip | Test `the_header_keeps_a_long_title_place_and_question_inside_the_pane` |
| Terminal (A) | Header title, no tooltip | `pane.rs:790` | shrink_text + tooltip | Same test |
| Terminal (A) | Header ended-stream tag and question, no tooltip | `pane.rs:825` | tag shrinks, tooltip | Same test |
| Sidebar (I) | `host_header` name | `sidebar.rs:1089` | shrink_text + tooltip | Test `a_long_host_a_long_notice_and_a_long_folder_stay_inside_the_sidebar` |
| Sidebar (I) | Notices block (`caption`) | `sidebar.rs:1057` | wrap_text | Same test |
| Sidebar (A) | "No products" error caption | `sidebar.rs:1195` | wrap_text (through `caption`) | Same test |
| Sidebar (A) | Product row folder meta, end ellipsis | `sidebar.rs:704` | shrink_path | Same test |
| Sidebar (A) | Drag previews of a product and a favorite, no width bound | `sidebar.rs:104` | max width, tag shrink_text | No test: drag only |
| Files (I) | Note row in a fixed row | `files.rs:897` | shrink_text + tooltip | Test `a_long_name_and_a_long_folder_error_keep_one_row_in_a_narrow_pane` |
| Files (A) | File name | `files.rs:937` | shrink_text | Same test |
| Files (A) | Note of the pane (`self.note`) | `files.rs:985` | wrap_text | No test of its own: same rule as the shared parts |
| Files (A) | Message or root error | `files.rs:995` | wrap_text | Same |
| Alerts (I) | Row header: product and label | `shell/alert_actions.rs:264` | shrink_text + tooltip, time flex_none | Test `a_long_alert_keeps_its_who_its_text_and_open_inside_the_log` |
| Alerts (A) | Alert text in `StateMark`, no tooltip | `shell/alert_actions.rs:279` | tag shrinks, tooltip | Same test |
| Prompt (I) | Choice row in a fixed row | `prompt.rs:272` | shrink_text, row tooltip | Test `a_long_choice_keeps_one_line_and_a_long_title_wraps_in_a_narrow_window` |
| Prompt (A) | Prompt title | `prompt.rs:314` | wrap_text | Same test |
| Prompt (A) | Prompt hint, for example a branch read error | `prompt.rs:326` | wrap_text | Same test |
| Prompt (A) | Prompt box `w(PALETTE_WIDTH)` wider than a narrow window | `prompt.rs:304` | max_w_full | Same test |
| Prompt (A) | Palette row of a tab, file, favorite or recent: the kit row does not truncate | `palette.rs:160` | shrink_text, shrink_path for a file | Test `a_palette_row_keeps_a_long_name_and_a_long_path_on_one_line` |
| Prompt (A) | Palette empty line, for example a files error | `palette.rs:398` | wrap_text | No test of its own |
| Git (I) | Toolbar branch | `screens/git.rs:616` | shrink_text + tooltip | Test `a_long_branch_upstream_and_path_stay_inside_the_toolbar_and_the_diff_header` |
| Git (I) | Toolbar upstream | `screens/git.rs:627` | shrink_text + tooltip | Same test |
| Git (I) | Diff header in a fixed row | `screens/git.rs:751` | shrink_path + tooltip | Same test |
| Git (I) | Selected-branch bar | `screens/git/branches.rs:238` | shrink_text + tooltip | Rule of `mono_line`, tested in the shared test |
| Git (I) | Worktree rows | `screens/git/branches.rs:402` | branch shrink_text at most 1/2, path shrink_path, tooltips | Rule of `mono_path_line` |
| Git (I) | Dirty card | `screens/git/branches.rs:329` | no change: a column, the text and `mono` wrap | Shared test |
| Git (I) | Commit diff header | `screens/git/history.rs:193` | shrink_path + tooltip | Rule of `mono_path_line` |
| Git (I) | Sync dialog | `screens/git/sync.rs:252` | no change: `section` and `mono` wrap in its column | Shared test |
| Git (I) | Config value (editable list) | `screens/git_config.rs:309` | wrap_text: the owner reads the whole value before an edit | Shared test |
| Git (I) | Config result value | `screens/git_config.rs:429` | shrink_text + tooltip | Rule of `mono_line` |
| Git (A) | `section("New branch from {from}")` | `screens/git/branches.rs:284` | wrap_text through `section` | Shared test |
| Settings (I) | Model card name | `screens/settings.rs:1196` | shrink_text + tooltip, actions flex_none | Rule of `shrink_text`; the card needs the core |
| Settings (I) | Voice rows | `screens/settings.rs:1317` | voice shrink_text + tooltip, note wrap_text | Test `a_long_voice_and_a_long_host_stay_inside_their_settings_rows` |
| Settings (I) | Host rows | `screens/settings.rs:1378` | ssh shrink_text + tooltip, notes wrap_text | Same test |
| Settings (I) | Vocabulary heard forms | `screens/settings.rs:813` | shrink_text + tooltip | Rule of `mono_line` |
| Settings (I) | Vocabulary, keys, voices, hosts, models file lines (paths) | `screens/settings.rs:901` | no change: a column, `mono` wraps; a split would change the text | Shared test |
| Settings (I) | Keys rows | `screens/settings.rs:1047` | `pair` label shrink_text | Pair test |
| Settings (I) | Health row name | `screens/settings/health.rs:54` | no change: a fixed width, and GPUI breaks a long word inside it | — |
| Settings (I) | Data rows | `screens/settings/data.rs:531` | no change: a column, `mono` wraps; the right side is `pair_row` | Pair test |
| Settings (A) | Current UI font family | `screens/settings/fonts.rs:197` | shrink_text | Rule of `shrink_text` |
| Settings (A) | Current mono family | `screens/settings/fonts.rs:209` | shrink_text | Same |
| Settings (A) | Keep time read error as a pair value | `screens/settings/keep.rs:187` | wrap_text | Same |
| Settings (A) | Guide row sentence next to a button | `screens/settings/guide.rs:30` | wrap_text | Same |
| Settings (A) | Dictation key and "taken by" tag | `screens/settings/dictation.rs:663` | min_w_0 on the value rows of `pair`, so the tag ends in an ellipsis | Rule of the tag |
| Desk (I) | Header: product name | `screens/desk.rs:1029` | shrink_text + tooltip | Test `a_long_product_name_id_and_status_share_the_desk_header` |
| Desk (I) | Header: product id | `screens/desk.rs:1044` | shrink_text at most 1/3, tooltip | Same test |
| Desk (A) | Header: status tag | `screens/desk.rs:1049` | tag shrink_text, at most 1/3 | Same test |
| Desk (A) | Header: product folder | `screens/desk.rs:810` | shrink_path + tooltip | Rule of `mono_path_line` |
| Desk (I) | Priority, decision, objective cards | `screens/desk.rs:516` | no change: Card columns wrap, and `mono` now shrinks in their rows | Shared test |
| Desk (I) | Notes, decision rows, messages of the conversation | `screens/desk_conversation.rs:883` | wrap_text on notes, the load error and the auth message | Shared rule |
| Desk (A) | Desk view titles, no tooltip | `screens/desk_views.rs:1021` | shrink_text + tooltip | Rule of `shrink_text` |
| Desk (A) | Ticket row trailing tags, clipped with no ellipsis | `screens/desk_views.rs:562` | min_w_0, so the tag ends in an ellipsis | Rule of the tag |
| Desk (A) | Desk ticket row trailing tags | `screens/desk_tickets.rs:121` | Same | Same |
| Meeting (I) | Pane lines | `screens/meeting.rs:1184` | wrap_text | Test `a_long_question_takes_three_lines_and_a_long_note_wraps` |
| Meeting (I) | Pane failure | `screens/meeting.rs:1193` | wrap_text | Same test |
| Meeting (I) | Notes: question, failure, warnings | `screens/meeting.rs:1284` | question clamp_text(3) + tooltip, notes wrap_text | Same test |
| Minute (I) | Priority title | `screens/minute.rs:503` | wrap_text | Test `a_long_decision_role_and_model_stay_inside_their_cards` |
| Minute (I) | Decision text | `screens/minute.rs:598` | wrap_text, tag flex_none | Same test |
| Minute (I) | Role name and model | `screens/minute.rs:648` | shrink_text, model tooltip | Same test |
| Minute (I) | Usage role and model | `screens/minute.rs:701` | shrink_text, model tooltip | Same test |
| Minute (I) | Topics, lists, source tags | `screens/minute.rs:408` | no change: columns wrap, tags shrink | Shared test |
| Ticket (I) | Field value, no ellipsis | `screens/ticket.rs:446` | shrink_text + tooltip | Test `a_long_ticket_field_keeps_one_line_inside_the_box` |
| Ticket (I) | Header title | `screens/ticket.rs:710` | wrap_text | Rule of `wrap_text` |
| Ticket (I) | Header id | `screens/ticket.rs:712` | no change: a column, `mono` wraps | Shared test |
| Ticket (A) | Link label buttons, no tooltip | `screens/ticket.rs:512` | Button shrink_text + tooltip | Button test |
| Ticket (A) | Waiting-on input in a row | `screens/ticket.rs:727` | min_w_0 | — |
| Ticket (A) | Tickets list trailing tags | `screens/tickets.rs:396` | min_w_0, the tag ends in an ellipsis | Rule of the tag |
| Memory (I) | Source | `screens/memory.rs:425` | shrink_text + tooltip | Test `a_long_memory_item_wraps_its_text_and_shrinks_its_id_and_source` |
| Memory (I) | Item id | `screens/memory.rs:446` | shrink_text at most 1/3, tooltip | Same test |
| Memory (A) | Item text in a row with no min width, over the Retire button | `screens/memory.rs:454` | wrap_text | Same test |
| Memory (I) | Prompt target (a path) | `screens/memory.rs:603` | shrink_path + tooltip | Rule of `mono_path_line` |
| Memory (A) | Reflection id and "reverts {target}" tag, row with no min width | `screens/memory.rs:674` | min_w_0, shrink_text + tooltips | Rule of `mono_line` |
| Roles (I) | Agent name, id and model | `screens/roles.rs:575` | shrink_text, tooltips on id and model | Rule of `mono_line` |
| Roles (I) | General role name and id | `screens/roles.rs:665` | shrink_text + tooltips | Same |
| Roles (I) | Description | `screens/roles.rs:686` | no change: a Card column wraps | — |
| Roles (A) | Header product line next to three buttons | `screens/roles.rs:1021` | flex_1 + min_w_0, shrink_text + tooltip | Same |
| Roles (I) | Report table, no `min_w_0` | `screens/roles_report.rs:202` | shrink_text in each cell; the agent keeps a min width and has a tooltip | Test `a_long_agent_name_keeps_the_report_columns_inside_the_box` |
| Call (I) | Question | `screens/call.rs:742` | wrap_text | Rule of `wrap_text` |
| Call (I) | Minutes id | `screens/call.rs:735` | shrink_text + tooltip | Rule of `mono_line` |
| Call (I) | Place | `screens/call.rs:763` | no change: a short figure in a wrapping row | — |
| Call (I) | Segment speaker and text | `screens/call.rs:826` | speaker shrink_text, start flex_none, text wrap_text | Test `a_long_speaker_and_segment_stay_inside_the_card` |
| Setup (I) | Paths of the scan card | `screens/setup.rs:1246` | no change: a column, `mono` wraps | Shared test |
| Setup (A) | Field label row | `screens/setup.rs:1074` | wrap_text, tags shrink | Test `a_long_field_label_wraps_and_a_long_agent_id_keeps_its_box` |
| Setup (A) | Agent id in a fixed box of the models form, over the model input | `screens/setup.rs:1094` | shrink_text + tooltip | Same test |
| Setup (A) | Fix line next to the Review button | `screens/setup.rs:1647` | wrap_text through `failed_text` | Shared test |
| Setup (I) | Tags of the steps (`setup_stage.rs`) | `screens/setup.rs:1320` | no change: `setup_stage.rs` draws nothing, and the stage labels are static | — |
| Shared (A) | Text of the kit `Tag`: a bare text child, clipped with no ellipsis | `agentsi-ui/src/components/display.rs:42` | shrink_text on an inner box | Rule of `shrink_text` |
| Meeting (A) | Pane header: role, figures and state tag | `screens/meeting.rs:1150` | role shrink_text + tooltip, figures and tag flex_none | — |
| Sidebar (A) | "device off" caption in the fixed product row | `sidebar.rs:623` | shrink_text | — |

## Notes

- GPUI breaks a word that is longer than its line, so `wrap_text` holds an unbroken word of 300 chars. The tests check it.
- A text in a column with a definite width already wraps. The rows with "no change" are such texts. `mono` and the shared parts now have `min_w_0`, so they also shrink when a screen puts them in a row.
- A palette row of an action keeps the kit row, because the kit draws the key of the action only in its own row. The labels of actions are static.
- A path inside a sentence of a column, for example `Manifest: <path>` or `<path> · saved when …`, keeps its wrap. A split into a path and a note would change the text.
- A palette row with no key draws its own content. The kit then measures the rows again on each draw of the shell while the palette is open, because it cannot compare a custom row. The palette holds a few tabs, favorites and recent targets, and at most 50 files, so the cost stays small.
- `rg 'px\(' crates/agentsi-app/src` finds 12 lines on `origin/main` before this audit: the scroll of the settings page and two tests. This branch adds none.
