# Modes, permission requests, work copies and local sessions

**Status:** implemented on `redesign/c2-permissions` · **Source:** decisions datos-5, chat-3 and chat-4 of `docs/research/redesign-0.3/decisions.md`, R1-8, R3-4, R5-6 · **Builds on:** `redesign-b4-provider.md`, `redesign-a1-agents.md`, unit C1 · **Changes:** ADR 0002 (the place of a story worktree), `redesign-b4-provider.md` (P3, C6, C11)

## Problem

A conversation can only read, so the owner goes to a terminal for each change. Claude refuses the modes that write, and Codex does not keep "Allow in this chat" for a command. Story worktrees are inside the project. AgentSI does not show the sessions that the owner started in a terminal.

## Goal

- The owner chooses Read, Ask or Auto-edit for each conversation. An agent never changes the project folder.
- A question of an agent says exactly what happens, and only a yes of the owner is a yes.
- The owner sees the changes, applies them or discards them. Nothing that is not committed gets lost without a question.
- The screens of units U1 and U3 need no more work in the core.

## Non-goals

- The screens. The present ones keep working, and show a request as one line.
- An agent that starts by itself, and `@all`. Both only read.
- A merge of the owner's new commits into a work copy without an apply. After a conflict, the owner solves it in a terminal in the copy.
- `apply` for stories. `story.accept` stays.

## Design

### Modes

| Mode | Reads | Changes files | Commands |
|---|---|---|---|
| `read`, the default | The project | No | No |
| `ask` | The work copy | Asks, for each file | Asks |
| `auto_edit` | The work copy | Yes. A delete, a move and a guarded file ask | Asks |

The permission of the agent and the mode both count, and the stricter one wins:

| Agent | `read` | `ask` | `auto_edit` |
|---|---|---|---|
| `read` | read | read | read |
| `work` | read | ask | auto_edit |

- `mode.now` of a conversation is the result, `mode.can` has the modes that the agent permits, and `mode.why` says why others are not there. `threads.mode` refuses a mode that is not in `mode.can`.
- A new agent has `read` (unit A1), so the owner gives `work` before it can change a file.
- A wider mode counts from the next message. A stricter one counts at once, also during a run: each action is judged with the stricter one of the mode at the start and the mode now. `read` denies the requests that wait.
- A conversation that `@name` opens starts with `read`.
- A guarded file is one that programs on the computer obey, such as `.claude/`, `CLAUDE.md`, `.husky/`, `.vscode/` or `.envrc`. The list is in `permit.rs`.

### Who decides (`crates/agentsi-agency/src/permit.rs`)

Both programs ask for each action, and this module gives the answer: yes, no, or a card for the owner. It gets the mode, the action, the work copy and what the owner allowed. It gets no text of an agent, a file, a ticket or a web page, so such a text cannot change an answer.

- **Paths:** each path is followed through its links. Outside the work copy and in `.git` the answer is no, with no card.
- **Reads:** a command of a short list (`ls`, `cat`, `head`, `tail`, `wc`, `grep`, `rg`, `sed -n`) with known options runs with no card. Codex asks for each read, so a card for each one would hide the real ones.
- **"Allow in this chat"** keeps the exact text of a command and its folder, or the exact file. Another space, argument, pipe or path is another action. It counts only for a command that runs in the sandbox. It is not offered when the shell can put something into the text (a variable, a list of files, a redirect), when the text has hidden characters, and for a command that can delete, merge or send something, or that starts another program with a text. The word list is broad: it asks too often and not too seldom.
- **Always asks:** a command that can leave the sandbox, a delete, a move, a guarded file, and each command with `git`.
- A command that is longer than 16,000 bytes gets a no, because nobody reads it.

A script that the owner allowed can change later, for example the tests of `cargo test`. The sandbox limits what it can do: it writes only in the work copy, and has no network, no git data, no logins and no way to the core. The sentence of the answer says that the files can change.

### Claude (`provider/claude.rs`)

- L1. The permission tool is the stdio channel of Claude Code: `--permission-prompt-tool stdio`. The question comes on stdout as `can_use_tool`, and the answer goes to stdin. A tool of `agentsi mcp` would have a time limit, and the model would see it.
- L2. `--restricted` stays, so the file tools stay in the folder. Tools: Read, Grep, Glob, Edit, Write, Bash. Any other tool, and an input field that a card does not show, gets a no.
- L3. Bash runs in the sandbox of Claude Code with no network and with the masks of a story and more places with logins. Claude can ask to leave the sandbox (`dangerouslyDisableSandbox`), and the card says it.
- L4. Each command starts in the work copy, and none goes on in the background.
- L5. On Linux the sandbox needs `bubblewrap` and `socat`. Without them, the message says which packages are missing, and nothing runs.

### Codex (`provider/codex/`)

- X1. The policy is `untrusted`: Codex asks for each command and each edit, and runs an allowed command in its sandbox. With `on-request`, a command that deletes files of the copy would not ask.
- X2. The request does not say if a command leaves the sandbox. With no reason from the model, both requests are equal. So AgentSI reads the calls of the model (`experimentalRawEvents`). A command counts as "inside" only with a proof: a direct call with no other sandbox, or a script that is a list of plain calls (`inside.rs`). A script with no proof can go on in the background, so after it no script of that process has a proof.
- X3. Text for a program that runs, more rights for a command, and more rights for a turn get a no.
- X4. AgentSI always answers `accept` or `decline` for one action. Codex would keep a wider answer in the settings of the owner.

`Decision::AllowInChat` and `Approval::in_chat` of unit B4 are gone, because the core remembers.

### Requests (`crates/agentsi-core/src/threads/ask.rs`)

- A request is a row of `thread_permissions` and an item `permission` of the conversation, stored in one transaction. The window can close and open again.
- Only the program that waits can use an answer. When the run ends, the program stops or the core restarts, the request gets the state `ended` with a sentence that ends with "nothing was done".
- One answer counts. A second one is `conflict`.
- The time limit of an answer stands still while a request waits.
- `title` and `warnings` are words of AgentSI. `reason` has the words of the agent, and a screen shows it as a quote.

### Work copies (`crates/agentsi-agency/src/worktrees.rs`)

- Place: `$XDG_STATE_HOME/agentsi/worktrees/<project>/<id>`, for conversations and for stories. Branch: `agentsi/<title>-<id>`, or `story/<id>-<slug>`.
- The first message in a mode that works makes the copy, from the present commit of the project folder. A line in the conversation says how many files with open changes are not in it, and each request has the number too.
- With changes in its copy, a conversation also reads there, so its agent sees its own work. Without changes, `read` reads the project folder.
- The agent can write the file `.git` of the copy. So AgentSI finds the git data from the repo and gives it to git, and never reads that file. Hooks and the file monitor are off, and git never looks into a submodule of a copy, because its settings can name a program.
- A story worktree of a version before 0.3.0 stays in `.worktrees/`: a story keeps its absolute path. `.worktrees/` in `.gitignore` is not necessary any more.
- `threads.changes` gives a `version`, the tree of git with all the files. `apply`, `discard` and `delete` need it, so a yes is for what the owner saw.
- `apply` makes the merge with `git merge-tree`, apart from the folder, and then moves the branch forward. A conflict or an open change in the same file changes nothing, and the answer names the files. It needs git 2.38.
- The two commits of an `apply` have the line `AgentSI-Agent: <id>`, so they start no commit trigger of that agent.
- `apply` refuses when the copy starts from commits that the present branch does not have, because the merge would bring them too. `threads.changes` says it in `problem`. A merge of the owner by hand, in either direction, counts.
- An archive or a delete removes a copy only when it has nothing that the branch of the owner does not have. An archive keeps any other one and says so. A delete refuses, until the owner agrees with `discard`. A copy that AgentSI cannot read stays on the disk.
- A delete of all the data of a project deletes no copy and no branch.

### Lockfiles (`crates/agentsi-agency/src/lockfiles.rs`)

`work.check`, `threads.mode`, the log of a story and `agentsi story run` name each manifest with dependencies and no lockfile in git, with the missing file and the command that creates it. AgentSI does not run the command. Tools: npm, pnpm, yarn, bun, Cargo, uv, Poetry, PDM, Pipenv, Bundler, Composer, Go, Mix, Dart, Swift and Deno.

### Empty folders of a sandbox (`provider/leftovers.rs`)

The sandboxes make `.codex`, `.agents` or `.claude/.cc-writes` to protect the names. After a session, AgentSI removes the ones that were not there before and that are empty. A note in `$XDG_STATE_HOME/agentsi/made` lets the next session clean up after a core that died.

### Local sessions (`crates/agentsi-agency/src/local_sessions.rs`)

- `sessions.list` reads `~/.claude/projects` and `~/.codex/sessions` when somebody asks. It sorts by the time of the file and opens the newest ones until the page is full.
- Not in the list: the conversations of AgentSI, `claude -p`, and the sub-agents of both programs.
- A session with a `problem` cannot be resumed, and the sentence says why. A Codex file that does not say its folder belongs to no project, so it is in `problems` of the answer.
- `sessions.resume` opens a terminal with a copy of the session: `claude --resume <id> --fork-session` or `codex fork <id>`. `same` goes on in the session itself.

### Protocol

| Method or event | For |
|---|---|
| `threads.mode` | Chooses the mode. The answer has the folder: open changes and missing lockfiles |
| `threads.permissions` | The requests that wait, of all projects, for Needs you |
| `threads.permission_answer` | `allow`, `allow_in_chat`, `deny` |
| `threads.permission` (event) | A request is new or has its end |
| `threads.allowed`, `threads.allowed_remove` | What the owner allowed for a chat |
| `threads.changes`, `threads.apply`, `threads.discard` | The changes |
| `threads.archive`, `threads.delete` | They say what happened with the work copy |
| `work.check` | Before a story run |
| `sessions.list`, `sessions.resume` | Local sessions |

`ThreadView` also has `mode`, `permissions` (the number that waits) and `work`. A conversation that waits for the owner has the state `working` with `permissions` above 0. The line of the project says "1 agent needs you".

### Storage (`0010_permissions.sql`)

`threads.mode`, `thread_permissions`, `thread_allowed`, `thread_work`. Every present conversation gets `read`.

## Limits

- A yes for a command outside the sandbox gives it the rights of the owner. It can then do everything that the owner can, also answer requests of AgentSI.
- A race between a check of a path and the edit is possible for a program that runs at the same time. Claude Code checks the path again.
- Codex: a command from a script that is not a list of plain calls asks each time. How often the real models write such scripts is not measured.
- A diff in a request has at most 200,000 bytes, and a warning says when it is cut.
- A submodule is empty in a work copy, and a repo inside a copy is not merged. An archive keeps a copy with something in a submodule. The files that git ignores go with a copy, and nothing names them.

## Acceptance criteria

- [x] A conversation starts with `read`. `ask` and `auto_edit` work in a copy, and the project folder keeps its files, its branch and its state (`crates/agentsi-core/tests/permissions.rs`).
- [x] An agent with `read` never gets a wider mode, also when it loses `work` during a run.
- [x] A request has the action, the exact command or the diff, and the answers. It survives the window, is in one list for all projects, and ends with its program. No end is a yes.
- [x] "Allow in this chat" covers the exact command in the same chat and no hostile variant of it (`permit.rs`, `inside.rs`).
- [x] A merge, a push and a delete ask each time in each mode.
- [x] With the real Codex, an allowed command cannot write or read outside the copy, and a command that leaves the sandbox is never taken for one that stays (`provider/codex/tests/real.rs`, `ignored` in CI).
- [x] With the real Claude Code 2.1.358 and a local model server, a command in the sandbox cannot write in the project, read a masked file or open a socket, and an edit through a link does not leave the copy (`provider/claude/real.rs`, `ignored` in CI).
- [x] An apply merges, and a conflict or an open change leaves the project as it was and names the files.
- [x] A changed `.git` file, a hook and a file monitor run no program.
- [x] No archive and no delete loses a change without the agreement of the owner.
- [x] A missing lockfile is named with its command, and nothing runs it.
- [x] A page of 5,000 local sessions is there in less than a second, and no file changes.
- [x] A story of an earlier version with a worktree in `.worktrees/` is reviewed, accepted and rejected as before.
- [ ] The real models of both providers with a login (coordinator).
