# Meetings and learning: the core

**Status:** approved 2026-12-28 · **Source:** decisions reu-1, reu-2, info-3 and nav-4 of `docs/research/redesign-0.3/decisions.md`, R6-2 to R6-6 and R6-8 · **Builds on:** `redesign-c1-threads.md`, `redesign-a1-agents.md`, `redesign-l1-activity.md`, `redesign-v1-voice.md` · **Changes:** `agentsi-mark-wizard.md` (gone), `agentsi-voice-memory.md`, `agentsi-desktop-conversation-views.md`, `agentsi-desktop-protocol.md`, `agentsi-desktop-ui.md`, `agentsi-desktop-actions.md`, `agentsi-desktop-calls.md`

## Problem

A meeting had its own page, away from the conversation. Its result was five tabs with two kinds of verdict: a mark on a priority and an approval of a decision. The owner could not see what an agent learned from them, correct it, or turn it off.

## Goal

- `@all <question>` in a conversation is a meeting: the answers one by one, then one card.
- Approve and Reject are the only verdicts, with a reason, a delay and an undo.
- The owner sees, edits and deletes what an agent learned, and turns its learning off.
- A protocol that units U1 and U2 can use with no more work in the core.

## Non-goals

- A screen. The present screens stay, without the marks.
- The removal of the call screens and of `agentsi render` (unit U1). They show old meetings.
- Images in a meeting. The call of one answer takes text only, so AgentSI refuses the message and says so.

## Design

### The meeting (`crates/agentsi-core/src/threads/meeting.rs`)

A meeting holds the slot of its conversation as the process of an agent does: it has commands, a generation and one place among the actors. So Stop, delete, the queue and the stop of the core reach it with no rule of their own. A message during a meeting waits in the queue, and an `@all` in the queue is a meeting too.

1. The message and an item `meeting` are stored, with each agent that is on.
2. The agents answer at the same time, each on its own provider. The sources of an answer are checked on its thread, and the answer comes as an item `answer`. The item `meeting` comes again with the new state of the agent.
3. The agent `pm` writes the synthesis. When `pm` did not answer, or when its call for the synthesis fails, one of the agents that answered does it. The check and one repair are as before.
4. The minutes, their link to the conversation, the notes for the memory and the log are one transaction, as before.
5. The `card`, the `end` and the new state of the `meeting` are one transaction.

| What happens | Result |
|---|---|
| An agent fails, does not load, or its program is missing | The others go on. `card.missing` has the agent and the reason |
| Every agent fails | No minutes and no card. The `meeting` and the state of the conversation have the reason |
| The synthesis fails | The minutes have the answers. No card, and the reason |
| Stop | The state `stopped`. The answers stay. No minutes and no card |
| The core stops or crashes | The state `interrupted`. After a crash, the next open of the database closes the meeting before any client reads it |
| The core crashes after the minutes and before the card | The next open of the database gives the card |

`@all` wins over another name in the same message. The present front desk screen does not know `@all`: there, the words go to the agent in charge.

### The follow-up

The end of a meeting stores what it said as the `output` of the item `meeting`: the question, each answer, the card with all its decisions, or why there is none. The next message to the agent in charge carries it one time, in the same way as a note.

### The synthesis

The answer has a `summary`, and each decision names its `agent` and its `sources`. The prompt asks for at most 3 decisions, the most important first. More are kept: the card shows 3 and has `decisions_total`. The script is gone from the prompt, the schema and the check. Priorities stay in the minutes, because the search, the CLI, the snapshot and the present screens read them.

Each source of an answer and of a decision has `valid`. A claim or a decision with no valid source has `unsourced`. The check also fails for a decision with no source, with a source that does not resolve, or with an agent that did not answer. Old minutes have none of these fields, and the check does not ask for them.

### The brief

Before the first meeting of a project with no brief and no minutes, the core stores the question of the owner and an item `brief` with three questions. Nothing runs, and nothing waits in the core. `meeting.brief` with the answers makes the brief in code, with no model call, and starts the meeting. Without answers, it skips. The core asks one time for each project. A new `@all` before that starts a meeting at once. What else is in the queue waits for the answer or for the next message.

### Verdicts (`crates/agentsi-agency/src/marks/decide.rs`)

- `decision.decide` takes a `reason` and a `delay_ms`. The delay is in the database (`decision_delays`), so the verdict also applies when the app closes or the core restarts. Until then, the decision is `pending` with `waiting`.
- `decision.undo` takes a verdict back, in the delay or later. An approved prompt change goes back as a new version of the agent. When the agent changed since, the undo is a `conflict`.
- `decisions.agent` is the agent that proposed the decision. The migration sets it for an old decision when the priorities that it links have one owner. In every other case it stays empty.
- `decision.shares` gives `approved` of `approved` and `rejected` for each agent, with the counts. A stale decision does not count.
- The undo keeps its time in `decided_at`, for the activity record. No client gets it.

### Marks

`mark.set`, `mark.pending` and `agentsi mark` are gone. The columns `priorities.mark` and `is_new` stay with their old values, and nothing reads them. A reflection learns from the verdicts, with their reasons. 3 rejected decisions of one agent count as 3 rejected priorities did.

### Learning (`crates/agentsi-agency/src/reflect/learned.rs`)

- `learning.get` gives each item with its text, its date and `from`: the meeting or the decision. A reflection now keeps the signals of each lesson (`memory_evidence`). An older lesson gets all the signals of its reflection.
- `learning.edit` and `learning.delete` keep the old text, the author and the time in `memory_changes`.
- A text that the owner took away does not come back. The same words are refused from any source, in a meeting and in a reflection. From the same meeting or reflection, a text that shares most of its longer words is refused too. The prompt of the reflection also lists these texts.
- `learning.set` is for one agent in one project, as the memory is. A row in `learning_off` means off.

| Path | Off means |
|---|---|
| Meeting | The prompt has no memory and does not ask for notes. No note is stored |
| Question, story, try of an agent, trigger | The prompt has no memory: all use `memory_for_prompt` |
| Conversation | `role_memory`, `search` and `get_doc` do not give the memory |
| Reflection | No call, no change and no prompt proposal for the agent. A switch during the calls stops the write |

A new path must read memory with `memory_for_prompt` and write it with `append_facts`. Both ask the switch.

### Storage (`crates/agentsi-store/sql/0011_meetings.sql`)

New columns: `decisions.agent` and `reason`, `minutes.thread` and `turn`. New tables: `decision_delays`, `learning_off`, `memory_evidence`, `memory_changes`. The search of the conversations also finds answers and cards. "Clear role learning" deletes the evidence and the changes, and keeps the switch. The daily backup has all of it.

## For the screens

**U1**
- Send `@all …` with `threads.send`. Offer `@all` in the list of `@`: `threads.suggest` gives only agents.
- Draw the item `meeting` by its `seq`: it comes again with each change. Then `answer`, `card` and `end`, all with the same `turn`.
- `card` always has the present state of its decisions, and it comes again as `threads.item` after each verdict. More: `meeting.card {minutes}` gives all of them.
- One click: `decision.decide` with `delay_ms: 5000`, and Undo calls `decision.undo`. A close of the app needs no call.
- Play: `answer.text` with its agent, then `card.text` with `pm`.
- `brief`: one field for each question, then `meeting.brief`, or the same call without `answers` for Skip.

**U2**
- `learning.get` has the items, the changes, the switch and the share. Each write gives the new state or sends `data.changed` with the kind `memory`.

## Limits

- A meeting reads the project folder in each mode. Changes in the work copy of its conversation are not in it until the owner applies them.
- A conversation that read the memory of an agent before the switch still has it in its earlier messages at the provider.
- Other words for a deleted item from a new meeting can come back as a new item.
- A `url` source is checked for its form only.
- The cost of a run that failed or was stopped is not known, so no total has it.
- A decision of the owner or of a reflection has no agent.

## Acceptance criteria

- [x] Each agent that is on answers at the same time, and its answer comes before the others end, with provider, model and cost.
- [x] The card has a summary, at most 3 decisions with the total, and who disagrees. One call gives all the decisions.
- [x] A claim and a decision with no valid source are marked.
- [x] A failed agent does not stop the others, and the card has the reason. With no answer there is no card.
- [x] Stop keeps the answers. A crash and a stop of the core leave no meeting that waits.
- [x] The agent in charge gets the answers and the card with the next message, one time.
- [x] The minutes link to the conversation, and the CLI, the search and `agentsi mcp` read old and new minutes.
- [x] The synthesis writes no script. The present screens show old calls.
- [x] No code asks for a mark. A verdict has a reason, a delay that survives a restart, and an undo.
- [x] An old decision gets its agent only where the minutes say it.
- [x] The owner sees, edits and deletes an item, and the change has its author.
- [x] An agent with no learning reads and writes no memory on each path of the table, and uses it again when it is on.
- [x] An edited or deleted item does not come back from the same source.
- [x] The first meeting of a project asks for the brief, and the owner can skip it.
- [x] The activity record has the meeting, its decisions and the verdicts. The daily backup holds all of it.
- [ ] A meeting with the real programs. The tests use a fake `claude`.
