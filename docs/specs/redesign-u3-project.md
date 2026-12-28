# Redesign U3: the project

**Status:** implemented on `redesign/u3-project` · **Source:** decisions nav-4, nav-5, chat-4, vivo-1 and vivo-2 of `docs/research/redesign-0.3/decisions.md`, R2-7, R2-10, R3-4, R5-11 to R5-13 · **Builds on:** `redesign-n1-shell.md`, `redesign-l1-activity.md`, `redesign-s1-data.md`, `redesign-c1-threads.md`, `redesign-c2-permissions.md` · **Replaces:** `agentsi-desktop-setup.md`, and the sources and prefixes of `agentsi-desktop-palette-more.md`

## Problem

A new project needed four steps and a brief before the first message. The search found names and commands, and no content. The core kept an activity record, the state of GitHub and the local sessions, and no screen showed them. A project whose folder moved said nothing.

## Goal

- One click makes a project, and the chat is open.
- One field finds everything, with no prefix.
- The owner sees what happened, what GitHub says and which sessions are on this computer, and each thing opens in its place.

## Non-goals

- The question for the brief before the first meeting (M1), the chat (U1) and the agents (U2).
- A search in the text of the files, and in the files of the projects that are not open.
- The place of a found message in its chat. The chat opens, and U1 can use `messages[].seq` of `threads.search`.

## Design

### Add a project (`screens/add_project.rs`, `agentsi-agency/src/projects.rs`)

- `registry.suggest` looks in the usual folders of the home folder (`code`, `src`, `projects`, `Documents` and others), beside the present projects, and in the home folder itself. A place is searched 3 folders deep, the last two 1 deep. It stops after 2 s or 5,000 folders, gives at most 50 repos with the last changed first, and says when it is not complete. It follows no link below a place and starts no program. On macOS it leaves `Documents` and `Desktop` out, because a read asks the owner for a permission. A worktree and a submodule are no suggestion.
- `registry.add {path}` takes any folder. The project gets the name of the folder, the agents `pm`, `dev` and `qa`, and no brief. A folder that a project has gives that project, out of the archive when it was there. Nothing is written in the folder.
- Both run off the event loop of the core.

### The page of a project (`screens/project.rs`)

- Name, folders, brief and stories. The wizard was the only place in the app that turned stories on, so the page has that too.
- `roles.brief_set` writes the brief in code. What the form does not have stays, for example the job of each agent. A brief that does not pass the check changes nothing.
- `story.configure` writes the test command, the checks and the limit, or turns stories off.
- A folder that is not at its place is an item of "Needs you". Its page asks `registry.candidates`, and `registry.relink` runs only after a press. Another repo needs a second yes. The app reads the state of the folders at a connection, when the owner opens a project, and after a change of a project. No event tells that a folder moved.

### Search (`palette.rs`, `palette/sources.rs`, `palette/remote.rs`)

| Group | From |
|---|---|
| Recent | The layout, only with an empty field |
| Projects, Terminals, Commands | The app |
| Chats | The titles that the app knows, then `threads.search` |
| Meetings, Stories, Tickets | `search.find`, one call for each kind |
| Files | `files.find` of the open project, from two letters |

- The groups keep this order: Projects, Chats, Terminals, Meetings, Stories, Tickets, Files, Commands. What the app knows shows with the key. The core is asked after a pause of 150 ms.
- An answer for an earlier query is dropped. A part that fails gives one line, and the others stay.
- The cursor stays on the first result until the owner moves it, and then on its row, also when results come above it.
- `search.find` reads the rows and compares the words in code: a title before a text, with no accents and no case. It needs no index that can be old.

### Activity (`screens/activity.rs`)

- `activity.list` by pages of 50, with a filter by type and by agent. The next page loads near the end.
- An `activity.entry` event goes in above. The list keeps the entry at its top, and a button says how many are new. A changed entry keeps its place until the next read.
- "GitHub" shows the open pull requests and the newest 10 checks of the record. The state comes from the answer of `activity.open`, which the shell calls when a project opens and after a new connection, and from `activity.github`. Each state but `ok` is a sentence. With no answer and no entry, the page does not say that there is no pull request.
- The switch is in Settings, "GitHub" (unit U4).
- An entry of a decision opens its minutes. One with no meeting opens "Decisions" (U1).
- An entry of a web page opens only an `https` address, and only with a press.

### Local sessions (`screens/sessions.rs`)

- `sessions.list` each time that the screen opens. A press chooses a session, and "Resume a copy" is the main button.
- `LocalSession.branch` is new. Claude Code writes the branch in each message, so the last one counts. Codex writes the one of the start.

### Removed

`setup.scan`, `setup.draft` and `setup.outcome`, `screens/setup.rs`, `screens/setup_stage.rs`, and the prefixes of the palette. `roles.apply` stays for the CLI and the plugin. `logs/setup.jsonl` stays on the disk, and nothing reads it.

There is no migration.

## Limits

- At 280 px with 200% text, rows and long buttons end with "…".
- The record has the last 2,000 entries, so an older pull request that is still open is there only after GitHub gives it again.
- Local sessions in a folder of the home folder that no project has are not listed.

## Acceptance criteria

- [x] The repos of the usual places are suggested, with a limit in time and depth and with no link followed (`projects::tests`).
- [x] One press adds a repo, any folder can be added, and the chat opens with no brief (`agentsi-core/tests/projects.rs`, `shell::tests::one_press_on_a_repo_…`).
- [x] An edit of a brief keeps what the form does not have (`roles::brief::tests`, `project::tests::an_edit_of_the_brief_…`).
- [x] A folder that moved says so and is relinked only by the owner (`shell::tests::a_project_whose_folder_moved_…`, `project::tests::a_folder_that_moved_…`, `another_repo_needs_a_second_yes`).
- [x] One field finds each kind in the order of the groups, and Enter opens it (`shell::tests::the_search_finds_each_kind_…`, `a_found_chat_meeting_and_file_open_from_the_search`).
- [x] A slow or a failed part holds up no other, and an old answer does not show (`a_slow_or_a_failed_part_…`, `an_answer_for_an_earlier_query_…`).
- [x] The files that git ignores are not in the results (`files.rs`: the walk of `files.find`).
- [x] The record has filters and pages, each entry opens what it names, and a new entry moves nothing (`activity::tests`).
- [x] GitHub is asked when a project opens, and each state is a sentence (`the_state_of_github_follows_the_core`, `each_state_of_github_…`).
- [x] The sessions have a title, a time and a branch, a copy is the first choice, and one with a problem does not run (`local_sessions::tests::a_session_has_the_branch_…`, `sessions::tests`).
- [x] Text of others is only text (images with markup, `only_a_web_page_opens`).
- [x] The setup wizard and its methods are gone.
- [x] Images at 280, 520 and 880 px, light and dark, and with 200% text, of each state were looked at. The search field is in the images of the window (`search*`, 420, 900 and 1280 px).
- [x] The keyboard alone adds a project, opens an entry of the record and of the search, and resumes a session. No test drives the forms of the brief with the keyboard alone.
- [ ] A real `gh`, and a resume with the real Claude Code and Codex. The tests use fakes.

## Images

```sh
AGENTSI_SHOTS=<dir> VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json \
  cargo test -p agentsi-app --bin agentsi-app -- --ignored shots --test-threads 1
```
