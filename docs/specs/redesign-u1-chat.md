# Redesign U1: the chat

**Status:** approved 2026-12-28 · **Source:** decisions chat-2, chat-3, info-1, info-2, info-3, reu-1 and reu-3 of `docs/research/redesign-0.3/decisions.md`, `R3.md`, `R5.md` (R5-4 to R5-10, R5-15), `R6.md` (R6-2 to R6-9)

## Problem

The front desk put one conversation in a side column, beside a list of facts. The owner wrote one line at a time and lost a message that came during a run. An agent wrote HTML pages for its views. A meeting had its own screen, and its audio needed minutes to render.

## Goal

The chat is the center of the app. The owner writes, sees what an agent does, says yes or no, decides, holds a meeting and listens, in one place and with the keyboard alone.

## Non-goals

- The agent editor, the triggers and what an agent learned (unit U2).
- The project home, the search, the activity record and the local sessions (unit U3).
- A system notification for a permission request. "Needs you" and the mark of the chat show it.
- The shell. N1 owns it; this unit registers its screens and actions there.

## Design

### The conversation

- `screens/chat/mod.rs` reads the last items with `threads.get`, and older ones when the owner scrolls near the start. Events change the rows after that. A lost event, or a part of a message that did not come, reads the chat again, and the old rows stay on the screen. Events that come during a read apply after its answer, because the answer can be older.
- `rows.rs` turns items into rows. A row has a key, so an event redraws only the rows that changed. Only the rows in view draw (`kit::Transcript`).
- Steps that follow each other fold into one block. A message between two groups of steps stays in its place, so a turn can have more than one block. A failed step stays in view. A live block shows its last 3 steps.
- The text that streams is one `kit::Prose` until its stored item comes, and the stored item keeps it. A `Prose` is a row of parts, each with some finished blocks and its own `TextViewState`. New text goes only to the last part. A finished part keeps its height, and out of view it is only that height.
- A part ends only at an empty line where the next block cannot belong to the one before it (`prose_cut.rs`). A case that is not sure is no cut: that costs time, and a wrong cut changes the text.
- All parts are drawn while the window has a selection, while the keyboard is in the messages, and for a screen reader. Each of them needs the text that is out of view.

### The composer

- `@` finds agents, `@all`, files and tickets; `/` finds skills. A file or a ticket goes with the message as an attachment.
- An image comes by paste or by file. A file must be inside the project, because the agent reads nothing outside it.
- The draft goes to the core 0.6 s after the last key, so it stays after a restart.
- A message during a run goes to the queue of the core. After Stop or an error the queue waits for the owner.
- Tab leaves the text. Esc closes the list, then stops the voice, then stops the agent.

### Permissions and changes

- The menu "Mode" has the modes of `mode.can`. `mode.why` shows when some are missing.
- An answer to a card applies at once. The agent waits for it, so a delay of 5 s would only cost time, and "Deny" is one press away.
- The card shows the command or the diff that the core received, not the words of the agent. Those are a quote.
- "Changes" shows the diff with the version that the core gave. Apply and Discard open a dialog and send the version that showed when it opened. Other changes close the dialog, and the core also refuses an old version.

### The components

- `show` is one MCP tool with one argument, `view`. It offers 12: question, plan, changes, checks, decisions, story, tickets, table, chart, file, and two that the app makes itself, the permission and the meeting card.
- `ThreadItem::read` also reads what the old `show_*` tools stored: priorities, diff, checklist and page. An old page shows its source as text.
- Data that does not fit a component becomes text, and the tool tells the agent why.
- The components are parts of the app. Nothing in them runs code. An image in the text of an agent does not load, and only a web or mail link opens. A `file` shows only from inside the project.
- Highlighting uses the tree-sitter grammars of `gpui-component`. `syntect` was the other choice; it brings a crate with no maintainer, which `deny.toml` refuses.

### One press decides

Each kind of decision has one mechanism:

| What | Who holds the 5 s |
|---|---|
| A decision of a meeting or of the owner: chat, card, minutes, "Decisions" | The core: `delay_ms` of `decision.decide`, and `decision.undo` |
| A story proposal, a plan | The app: `delayed.rs`, which sends what waits when the app closes. A newer plan takes back a yes that waits |
| Merge, delete, spend | A dialog, no delay |

### Meetings

`@all` and a question start one. The item `meeting` has the state of each agent. The answers come as messages, then the card. It shows up to 3 decisions; "See all of them" opens the minutes in Detail. The brief before the first meeting has one field for each question, and Skip.

### Voice

`voice.rs` holds what plays, once for the app. It follows `voice.state`, so the mark is on the sentence that sounds. A meeting is a play with one part for each answer and one for the card. `voice.fallback` shows its message once.

### What went away

- The desk screens and the call screen. `chime.rs` plays through `sound.rs`.
- The `desk.*` methods, the `show_*` tools and the render of a call, as `redesign-v1-voice.md` lists.
- The list of decisions of the desk is now the screen "Decisions", because "Needs you" must open a place to answer.

## Look at the screens

```sh
AGENTSI_SHOTS=/tmp/shots cargo test -p agentsi-app --bin agentsi-app -- --ignored shots_of_the
```

It needs a Vulkan driver, and no display. `AGENTSI_SHOTS_ONLY=<part of a name>` limits the images.

## Acceptance criteria

The tests are in `crates/agentsi-app/src/screens/chat/tests.rs` when no other file is named.

- [x] A message has several lines, `@`, `/`, files, tickets and images, and a refused message stays. `enter_sends_the_message_and_a_refused_one_stays`, `a_mark_lists_agents_files_and_tickets_and_the_keys_choose`, `a_pasted_image_goes_with_the_message`, `a_file_outside_the_project_is_refused_with_the_reason`
- [x] Each chat keeps its draft. `the_draft_comes_back_and_follows_the_text_after_a_pause`
- [x] A message that waits can change, go and leave. `a_message_that_waits_can_change_and_go`
- [x] Esc stops the voice first and then the agent. `esc_stops_the_voice_first_and_then_the_agent`
- [x] A mode goes to the core, and a missing lockfile is a notice. `a_mode_goes_to_the_core_and_a_missing_lockfile_shows`
- [x] A permission card answers at once, also with the keyboard alone, and a failure can be answered again. `a_permission_card_answers_at_once_and_a_failure_can_be_answered_again`, `the_keyboard_alone_reaches_and_answers_a_permission_card`
- [x] Apply and Discard ask first, and send the version that the owner saw. `apply_asks_first_and_sends_the_version_that_shows`
- [x] Steps fold, a live block shows 3, and an error stays in view. `screens/chat/rows.rs`, `a_block_opens_its_steps_and_a_step_opens_its_output`
- [x] The components draw, invalid data becomes text, and old views read. `each_component_draws_and_reads_its_things`, `crates/agentsi-proto/src/show_api.rs`
- [x] One press decides with the delay of the core, and Undo takes it back. `one_press_decides_with_the_delay_of_the_core_and_undo_takes_it_back`
- [x] The brief needs each answer or a Skip, and Play on a meeting speaks the answers and then the card. `the_brief_needs_each_answer_or_a_skip`, `play_on_the_question_of_a_meeting_speaks_the_answers_and_then_the_card`
- [x] A read never overwrites a newer event, and a lost part reads the chat again one time. `what_came_during_a_read_stays_after_its_answer`, `a_part_that_did_not_come_reads_the_chat_again_one_time`
- [x] No text of the owner gets lost: a card adds to the draft, and a change of a message that went stays. `what_the_owner_wrote_is_never_lost`
- [x] A question takes one answer, and a yes to an old plan does not count for a new one. `a_question_takes_one_answer_and_opens_again_when_it_did_not_go`, `a_newer_plan_takes_back_a_yes_that_waits`
- [x] Without a local voice, Play offers the download and then speaks. `without_a_local_voice_play_offers_the_download_and_then_speaks`, `the_end_of_a_download_reaches_the_voice` in `shell/tests.rs`
- [x] A failed read says why and offers "Try again". `a_failed_read_says_why_and_a_new_one_shows_the_chat`
- [x] 2,000 items open and stream, and a chat at rest asks for no frame. `two_thousand_items_open_scroll_and_stream_in_little_time`, `a_chat_at_rest_asks_for_no_frame_and_reads_nothing`, `agentsi-app --bench stream --wheel`
- [x] A new part of a long reply does no work for its finished blocks. The test counts the bytes that are laid out. `a_new_part_of_a_long_reply_does_no_work_for_its_finished_blocks`
- [x] A reply that ends becomes its stored item with no jump, also with text at 200% and when the stored text differs. `a_reply_that_ends_becomes_the_stored_item_with_no_jump`, `a_stored_text_that_differs_from_the_stream_shows_whole_at_once`, and the images `chat-long-stream` and `chat-long-whole`, which are equal
- [x] The view follows a long reply, and a scroll up stops that. `the_view_follows_a_long_reply_until_the_owner_scrolls_up`
- [x] The parts select, copy and read as one text. `the_parts_of_a_reply_select_and_copy_as_one_text`, `a_press_between_two_blocks_puts_the_focus_in_the_reply`, `the_parts_of_a_reply_read_as_the_whole_text`
- [x] The keyboard reaches each link and each copy button of a long reply. `the_keyboard_reaches_each_link_and_each_code_button_of_a_long_reply`
- [x] A part never ends inside a list, a block of code or HTML. `crates/agentsi-ui/src/kit/prose_cut.rs`
- [x] The screens read well at 420, 680 and 880 px, in light and dark, and with text at 200%. The images of the section above, by eye

## Speed

The line of the project is a frame p95 of 16 ms in `stream`. All the numbers are from release builds on 2026-12-28.

**Before the parts of a reply**, main at `7e5f7e3a`, on an AMD Ryzen 5 5600G with an NVIDIA RTX 3050, in a headless sway of 1440x900:

| Bench | Frame p95 | Render and layout p95 |
|---|---|---|
| `stream` (2,000 items), 4 runs | 26 to 39 ms | 22 to 33 ms |
| `stream --items 0` | 26 ms | |
| `stream --wheel` | 5.9 ms | |

**Before and after**, on a cloud machine: Intel Xeon 2.30 GHz, 4 threads, a headless sway of 1440x900, and the CPU as the GPU (llvmpipe, Mesa 25.2.8). Old is `7e5f7e3a`. The two builds took turns, with `--seconds 10 --unfocused`. Each number is the median of its runs.

| Bench | Runs of each | Frame p95, old and new | Render and layout p50, old and new | Render and layout p95, old and new | Ratio of the p95 |
|---|---|---|---|---|---|
| `stream` (2,000 items) | 3 | 35.9 and 14.1 ms | 12.8 and 3.3 ms | 24.4 and 4.8 ms | 5.1 |
| `stream --items 0` | 3 | 35.1 and 13.6 ms | 14.3 and 3.2 ms | 24.3 and 4.7 ms | 5.2 |
| `stream --wheel` | 2 | 10.6 and 9.7 ms | 2.2 and 2.1 ms | 3.2 and 2.9 ms | 1.1 |

`--bench keys --panes 20 --seconds 36`, one run of each: the p95 from a key to its echo is 18.7 ms old and 18.8 ms new. The bench calls both runs not valid, because the output is headless. Compare them only with each other.

A profile of the old build showed the cause. Each frame built, laid out and painted all the blocks of the reply, also those out of view. The Markdown was not the cause: the renderer parses only the last block again and keeps the shapes of the lines, and the colors of the code took about 3% of the time.

The slowest frame of each run with no wheel still has 27 to 36 ms of render and layout. It was 32 to 47 ms in the old build. Its cause is not known. Nobody measured the new build on a real GPU.

## Limits

- One block that is very long, such as a list or a block of code of 40 KB, is one part, and each frame lays it out whole. So is the rest of a reply after a line that starts with `<` or after a footnote.
- A selection that stays while a reply streams makes each frame lay out the whole reply.
- A long reply that was read from the core, and did not stream here, is one part.
- The images come from a software renderer and a fake core. Nobody used the screen with a real agent, a real voice or a screen reader.
- A pie chart draws as bars, and an area chart as a line.
- A GIF shows as a name, not as an image.
