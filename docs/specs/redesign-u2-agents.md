# Redesign U2: the agents screen

**Status:** approved 2026-12-28 · **Source:** decisions agentes-1 to agentes-4, and the learning of reu-2, of `docs/research/redesign-0.3/decisions.md`, `R4.md`, `R6.md` (R6-5) · **Builds on:** `redesign-a1-agents.md`, `redesign-t1-triggers.md`, `redesign-m1-meetings.md`, `redesign-n1-shell.md`, `redesign-u5-detail.md`

## Problem

The app showed agents as "roles" with three layers, and their memory on a second screen. It had no way to make an agent from a sentence, to see or bring back a version, to set a trigger, or to stop an agent from learning. The core does all of it since A1, T1 and M1.

## Goal

- One list of agents and one screen for one agent, in the detail at 280 px and up to the full centre.
- Nothing is saved and nothing costs money without the owner saying so.
- The roles and memory screens are gone.

## Non-goals

- The chat screen (U1), and the pages of U3.
- The voice of an agent: Settings keeps it.
- The tools and the effort of an agent: the screen keeps them as they are. `agentsi agents` changes them.
- An alert or a sound for a triggered run. "Needs you" lists it.

## Design

### Screens

| Screen | Argument | Holds |
|---|---|---|
| `roles` (the name stays, so a saved layout opens it; `memory` opens it too) | - | The list |
| `agent` | the id, or `+new`, with `#triggers`, `#learning` or `#versions` | One agent |

"Agents" in the menu of a project and two entries of the palette open them.

### The list (`screens/agent_list.rs`)

The agents of the project, then the ones for all projects. Each one says its name, purpose, provider and model, permission, whether a trigger is on, and its last triggered run. A provider that cannot run says why and what to do. "…" has Duplicate, Turn off or Turn on, and Delete.

- **Turn off** takes the agent out of the meetings of the project and turns each of its triggers off there. **Turn on** puts it in the meetings; a trigger stays off until its own switch.
- **Delete** asks first. It is `agents.archive`: the versions and the memory stay, and "Show the deleted agents" brings it back.
- "All triggers" is the switch of `triggers.switch`.

### One agent (`screens/agent/`)

- **Agent:** name, purpose, provider, model, prompt, permission with a sentence for each, meetings, memory, triggers, and a try with a question.
- **New agent:** also "Start from" with the templates, the one sentence with "Draft (costs money)", and "Works for" this project or all projects.
- **Cost:** the buttons "Draft (costs money)" and "Try (costs money)" ask one more confirmation (info-3).
- **OpenAI Codex** has "(Experimental)" in each name of the provider, a badge in the list, and the sentence that it has a token cap and no cost cap, with the field of the cap.
- **Versions:** the list, the difference from the chosen version to the present one, line by line, and "Bring back version N".
- **Triggers:** the fields of each trigger, its switch for this project, the state and the note, the limits (6 starts a day by default), "Try (costs money)" of the saved agent, and the last 10 runs with state, cost, reasons and answer. The screen says that an automatic run only reads. An answer can be approved, rejected or marked as seen.
- **Learning:** the switch with what Off does, the share of approved decisions with the counts (under 5 verdicts it says that they are too few to tell, with no percent), each item with its date and its meeting or decision and a button that opens it, Edit, Delete with a confirmation, and the history of the changes.

### Unsaved changes (`screens/agent/draft.rs`)

Nothing is saved before Save. The changes live outside the views, so a panel that closes keeps them, and `agent-drafts.json` in the state folder keeps them over a restart. The list says "Not saved". A paid draft or try that ends after its screen closed still gives its answer. A save on a newer version than the one edited offers "Discard" or "Keep mine".

### Needs you

A triggered run that is done, failed or at a limit, and has no mark, is an item. It opens the triggers of the agent. `NOTHING` is not one. The window follows the topic `triggers`.

### Text of agents

Answers, learned items, reasons and messages are plain text. No screen here renders Markdown, opens a link or runs a command.

### Removed

- The screens `roles`, `roles_report` and `memory`, and their palette entries.
- `roles.roster`, `role.general.*`, `memory.list` and `memory.retire`, with the code that only they used. `learning.delete` retires an item. `agentsi` and the plugin use none of them.
- In the app, the revert of a reflection, "Memory only", the audit and the reset plan. `agentsi` keeps them.

## Acceptance criteria

| # | Criterion | Proof |
|---|---|---|
| 1 | The list has the agents of the project and for all, with each field, and New, Duplicate, Turn off, Delete with a confirmation | Images `agents-*`, `agents-delete-*`; test `turn_off_stops_the_triggers_and_the_meetings_and_delete_waits_for_the_confirm` |
| 2 | One agent has name, purpose, provider, model, prompt, permission with its sentences, memory, triggers and templates | Images `agent-*`, `agent-new-*` |
| 3 | Each place that offers Codex says Experimental, with the token cap and no cost cap; a missing program or login says what to do | Images `agent-codex-*`, `agents-*` |
| 4 | A draft and a try say their cost and wait for the confirmation; nothing is saved before Save; versions show the difference and come back | Tests `a_paid_draft_and_try_wait_for_the_confirm_and_a_new_agent_saves_nothing_before_save`, `a_difference_marks_the_lines_that_went_and_came`; images `agent-ask-*`, `agent-versions-*` |
| 5 | Triggers with switches, limits, try and runs; "only reads"; an answer is in "Needs you"; `NOTHING` is not; one switch for all | Images `agent-triggers-*`; test `an_answer_and_a_failure_of_a_trigger_wait_and_nothing_to_say_does_not` |
| 6 | Learning with sources, edit, delete, history, Off with its meaning, and the share | Images `agent-learning-*`; tests `a_learned_item_is_deleted_only_after_the_confirm`, `a_share_of_few_verdicts_gives_the_counts_and_no_percent` |
| 7 | Text of an agent opens and runs nothing | Test `no_screen_of_an_agent_renders_markdown_or_opens_a_link` |
| 8 | The old screens and methods are gone, and the CLI and the plugin work | The test suite; `schema/core.openrpc.json` |
| 9 | Keyboard, 280 and 880 px, light, dark, 200%, each state, unsaved changes kept | Kit controls only (`screens_on_the_kit`); tests `the_keyboard_alone_opens_a_new_agent`, `a_change_is_sent_only_by_save_and_stays_when_the_screen_closes`; images |

## Images

```sh
AGENTSI_SHOTS=<dir> VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json \
  cargo test -p agentsi-app --bin agentsi-app -- --ignored shots_of_the_agents --test-threads 1
```

## Limits

- One test drives the keyboard: it opens a new agent from the list. The other controls are stops of the Tab key because each one is a kit control.
- At 280 px with 200% text, a long name in the header ends with "…".
- The list shows a last run only for an agent that has a trigger.
- A permission question of a conversation (C2) is not a part of this unit.
