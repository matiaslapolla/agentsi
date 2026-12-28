# Conversations: the core

**Status:** approved 2026-12-28 · **Source:** decisions chat-1 and chat-2 of `docs/research/redesign-0.3/decisions.md`, R5-1, R5-2, R5-5, R5-8, R5-14, R5-15 · **Builds on:** `redesign-a1-agents.md`, `redesign-b4-provider.md`, `redesign-s1-data.md`, `redesign-b3-safe-update.md` · **Changes:** `agentsi-desktop-conversation.md`, `agentsi-desktop-desk-model.md`

## Problem

A project had one conversation. "New conversation" deleted it. A message during an answer got `busy`, Stop killed the program and lost the text up to there, and a message was one line of text.

## Goal

- A project has many conversations, each with one agent in charge, that the owner creates, renames, archives, restores, searches and deletes.
- Several run at the same time, and a failure of one touches no other.
- Files, tickets, skills and images go with a message. A draft and a queue survive a restart.
- The present conversation goes on after the update, with every row.
- A protocol that units N1 and U1 can use with no more work in the core.

## Non-goals

- A screen.
- Permission questions, modes and sessions of a terminal (unit C2). An agent still only reads.
- `@all` (unit M1): see `redesign-m1-meetings.md`.
- The one tool `show` with 12 components, and the colors of code (info-2). They are of unit U1.
- A stop of an agent that reads a secret file by itself. The check here is on what the owner attaches.

## Design

### Storage (`crates/agentsi-store/sql/0008_threads.sql`)

| Table | Holds |
|---|---|
| `threads` | The project, the agent in charge, title, times, archive mark, parent, own model and effort, draft |
| `thread_agents` | One row for each agent of a conversation: its id for `agentsi mcp`, its provider, and the id of the session there. A meeting adds rows |
| `thread_items` | The items, with the run that they belong to, and the agent, provider and model that wrote each one |
| `thread_queue` | The messages that wait |
| `thread_images` | The images, so one backup has them too |

`threads_fts` and `thread_messages_fts` index the titles and the messages. They keep no second copy of the text. `threads.n` and `thread_items.id` are explicit keys, because a `VACUUM` can change an implicit one.

`thread_items.kind` has no check. A body that a program does not know becomes a `text` item when it is read, and the row stays as it is.

### Migration

The desk session of each project becomes a conversation with the agent `pm`. Its id is the id of the desk session. Each item keeps its number, body, time and mark, so the cost of each answer stays. The provider goes on with the same session. Then the two old tables go: the backup before the update has them.

The provider of an old answer is Claude when the desk was on Claude. When it was on Codex, it stays unknown, because no row said which provider wrote an answer.

### Runs (`crates/agentsi-core/src/threads/`)

- Each conversation has a slot with its state, process and limits: 10 min for an answer, and 10 min with no message until the process ends.
- At most 6 processes run. A new run takes the place of a conversation at rest, the one that rests longest. When all work, the conversation is `waiting`, its message is the first of the queue, and it starts when a place is free.
- The conversations that wait are in one line. A new message takes no place that this line needs: its conversation goes to the end. The first one keeps its position until it has its place. A message for a process that is at rest and still fits goes to that process, and so does the queue after a run that ended well. A new `@all` does not wait: its meeting starts at once, also with a line, and counts as one of the processes. Those that wait stay in their order.
- Each end of a process, and each turn that leads to nothing (a stop, a delete, an error before the start, an empty queue, a process that does not end within 10 s), looks for the next one in the line.
- A new process waits until the old one of its conversation is gone. Two processes never have one session.
- One lock covers the slots, the rows and the events, so the events come in the order of the rows. A login check, a read of an attachment and the start of a program run with no lock.
- The thread of a process waits with a deadline. A command and a line of the program end the wait. Nothing polls.
- An error of AgentSI in one of these threads ends that conversation only.

### Stop

Stop sends an interrupt. The text up to there becomes a `reply` with `partial`, and the `end` item has `stopped`. A program that does not end the run within 5 s is killed, and the next message resumes the session.

When the provider does not have the session any more, the core starts a new one, gives it the last messages (24,000 characters at most), and says so in an `info` item. The same copy goes to an agent that moves to another provider.

A kill of the core itself loses the text of the message that streams, not the items before it.

### Queue

A message during a run goes to the queue. The queue goes on by itself only after a run that ended well. After a stop, a failure or a restart it waits for `threads.queue_run` or for the next message, which goes first. `threads.queue_run` with an id during a run is "send now": it stops the run and sends that message.

### `@name`

`@` with the id or the name of another agent, at the start of a word, opens a conversation with it. The message goes there, with a copy of the last messages of this one as context, and not to the agent in charge. Both conversations get a `link` item. The agent in charge hears of it with the next message. If the agent cannot run, the message is the draft of the new conversation.

`@all` is a meeting in this conversation: see `redesign-m1-meetings.md`.

### Attachments

| Kind | The agent gets | Refused |
|---|---|---|
| File | Its path, to read it | Outside the project, also through a link. A secret by its name, also at the end of a link |
| Ticket | Its present text | One that is gone |
| Skill | The text of `SKILL.md`, so it works the same with both providers | A link of a project skill that leaves the project |
| Image | The image | More than 5 MB. Not PNG, JPEG, GIF or WebP by its bytes |

`threads.suggest` gives the list for `@` and `/`. The core keeps the files of up to 4 projects in memory. A list older than 5 s still answers, and a new one is read behind it.

### Notes

A change of the project makes one row, in the newest conversation with a message. Each other conversation copies the changes since its last message when the owner writes there.

### Protocol

`crates/agentsi-proto/src/threads_api.rs` and the topic `threads`. `threads.changed` has the whole row of the list, and `threads.item` an item that is new or that changed, by its `seq`. `threads.delta` has the offset of its text, so a client that reads in the middle of an answer drops what it has.

`threads.show` is for `agentsi mcp`, which finds its conversation by its own session id. It stores the component of the tool `show` (`show_api.rs`). Data that is no component, or that names a thing that the project does not have, is stored as a `text` item, and the answer says why. Unit U1 removed `desk.*`, the topic `desk` and `threads.check`.

### For the later units

- T1 adds a migration at the same time. The one that merges second takes the next number. This one needs only `desk_sessions` as 0007 leaves it.
- C2 sets `Spec::access`, takes `Event::Approval` in `threads/actor.rs`, and adds a state.

## Acceptance criteria

- [x] Create, rename, archive, restore, search, delete, a title from the first message, and a list by pages (`threads`: `a_project_has_many_conversations_…`).
- [x] A desk conversation of schema 4 (0.2.0) and of schema 7 has each row, session and cost after the update (`upgrade`: `the_desk_conversation_becomes_a_conversation_with_each_row`).
- [x] Two conversations of one project run at the same time, and a crash of a third one touches neither (`conversations_run_at_the_same_time_…`).
- [x] With all places in use a conversation waits, and one at rest gives its place (`a_conversation_waits_for_a_place_…`).
- [x] A new message takes no place before those that wait, and each way in which a place becomes free wakes the next one (`a_new_message_takes_no_place_…`, `each_end_of_a_process_…`, `a_turn_…`, `a_process_that_does_not_end_in_time_…`).
- [x] A process at rest ends, and the core wakes for nothing while it rests (`a_conversation_at_rest_gives_its_process_back_…`).
- [x] `@name` opens a conversation with a link in both (`a_name_in_a_message_…`).
- [x] The queue is edited, ordered, emptied and sent, and it and the draft survive a restart (`a_message_during_a_run_…`, `a_restart_keeps_…`).
- [x] A stop keeps the text, the process and the session. A program that takes no interrupt is killed and resumed (`a_stop_keeps_…`, `a_program_that_does_not_stop_…`).
- [x] Files outside the project, secret files and large images are refused (`files_tickets_skills_and_images_…`).
- [x] Both providers get text and images through one interface, and each answer says its provider and model (`an_image_goes_with_its_message`, `a_step_and_a_change_of_the_model_…`, `agents_api`).
- [x] An item of an unknown kind shows as text (`an_item_of_an_unknown_kind_…`).
- [x] A search in 10,000 messages is fast (`search_is_fast_with_ten_thousand_messages`), and a key in a repo of 100,000 files too (`a_key_in_a_repo_…`).
- [x] `agentsi mcp` works on the right conversation (`thread_process`, `mcp_desk`).
- [ ] An interrupt, a kill with a resume, and an image with the real Claude Code and Codex and a login. No test here runs them.
