# Redesign 0.3: the accepted decisions

**Status:** approved 2026-12-28 by the owner, one by one.

This file is the contract. If a report (`R1.md` to `R8.md`, same folder) says something else, this file wins, because two fact checks corrected the reports. Paths such as `app/` mean `crates/agentsi-app/src/`. Line numbers are of commit `3349dc0`.

## Data

- **datos-1** Data always lives in `$XDG_DATA_HOME/agentsi/data`, default `~/.local/share/agentsi/data`. The program computes the path. `AGENTSI_HOME` stays for tests. The first start reads the old `home` file once, copies the data with the SQLite backup API, compares the counts, and never edits or deletes the old folder. (R1-2)
- **datos-2** A project folder is a path relative to `$HOME`, plus the git remote and the root commit. A moved repo shows "folder not found", and the app offers a relink with one click. It never relinks alone. A folder outside `$HOME` stays absolute. A project can have several folders. (R1-3)
- **datos-3** All configuration goes into `agentsi.db`: 13 settings files, voices, lexicon, roles, transcripts and the registry. Files that stay: backups, logs, voice models, audio cache, and what the system requires. `agentsi settings get|set` replaces hand edits. The app and the pill read settings through the core. This changes ADR 0003 and 0006, so it needs a new ADR. (R1-4, R1-5)
- **datos-4** AgentSI never runs `git commit` on its own data. (R1-0)
- **datos-5** Worktrees go to `$XDG_STATE_HOME/agentsi/worktrees/<project>/<id>`. Only the branch stays in the repo. **Owner's change:** if a project has a manifest but no lockfile, and the tests may need one, the app says so before the run, with the file that is missing and the command that creates it. (R1-8)
- **datos-6** No absolute path in installed files: systemd uses `%h`, the desktop entry uses the program name, and the plugin comes from GitHub. (R1-9)

## Network

- **red-1** Remove SSH hosts: `app/hosts/`, `proto/hosts_api.rs`, `core/methods/hosts.rs`, `core/relay.rs`, the Hosts section and every host field. (R1-1)
- **red-2** Remove the Postgres import and `docker-compose.yml`, after rel-3. (R1-10)

## Agents

- **agentes-1** One concept, Agent: name, purpose, provider, model, prompt, memory, permissions. pm, dev, qa, scout and social become templates. Existing roles migrate with their prompt and memory. (R4-1, R4-2)
- **agentes-2** One provider interface for Claude and Codex. Claude moves first, then Codex through `codex app-server`. Codex uses a token cap, because it has no cost cap, and a permission profile that limits what it reads. **Owner's change:** every place that offers OpenAI or Codex shows the label "Experimental". (R4-3, R4-4, R5-3)
- **agentes-3** The owner writes one sentence. AgentSI drafts name, prompt and triggers from the project facts. The owner edits, tries and saves. Each save is a version, and any version can come back. (R4-6, R4-7)
- **agentes-4** Agents can run on a schedule, a commit, a CI result or a ticket. Always read only: they can propose, never change the repo. Off by default, with a Try button and a start limit of 6 runs a day. `NOTHING` makes no alert. (R4-9, R4-10)
- **agentes-5** Store the cost of each turn, not the running total. A resumed session uses the current prompt (`--system-prompt-snapshot off`, Claude Code 2.1.257 or later, checked by `agentsi doctor`). A failing test comes first. (R4-5)

## Navigation

- **nav-1** One fixed left sidebar in this order: Search, Needs you, Projects, Settings. Under a project: its conversations and terminals. Panes, stacks, rail, pins, favorites, groups, labels, colors and feature toggles go. (R2-1, R2-5, R2-6)
- **nav-2** The centre holds a chat or terminals. The right side holds one Detail panel. **Owner's answer, which wins over the original text: the terminal grid stays.** The centre can show up to four terminals of one project side by side, as today. Zones for other pages, tab groups and the top bar mode go. (R2-2, R2-3)
- **nav-3** Needs you is one list: blocked, failed, decisions, ready to review. An answered item leaves. (R2-4)
- **nav-4** A project is a folder. The app detects repos and suggests them. The brief is optional, and the first meeting asks for it. (R2-7)
- **nav-5** Search finds conversations, minutes, stories, tickets, files and commands, without prefixes. (R2-10)
- **nav-6** 17 keys, 9 of them for projects. The palette moves to `Ctrl+Shift+P`. `Ctrl+K` and `Ctrl+T` reach the terminal. New terminal: `Ctrl+Shift+N`. (R2-12)
- **nav-7** The interface says Project, Chat, Terminal, Agent, Approve. The code keeps `product`. (R3)

## Conversation

- **chat-1** The conversation is the main screen. A project has many, with archive and search. Each has one agent in charge. `@name` opens a conversation with that agent. The present conversation migrates. (R5-1, R5-2, R5-14)
- **chat-2** Composer with several lines, `@` files and tickets, `/` skills, images, drafts. A message sent during a run waits in a queue. Stop interrupts and keeps the session; the fallback is kill and resume. (R5-5, R5-8)
- **chat-3** Modes Read, Ask, Auto-edit. The last two work in a worktree. Permission cards: Allow, Allow in this chat, Deny. A merge always asks. The card says that uncommitted changes are not in the worktree. (R5-6)
- **chat-4** A project lists its local Claude Code and Codex sessions. Resume opens a fork in a terminal by default. A session that cannot be read says why. (R3-4)

## Information

- **info-1** The work of an agent folds into one block: "40 steps, 3 min, 2 files". Live: the last 3 steps. Errors stay visible. (R5-4)
- **info-2** 12 components behind one MCP tool, `show`. Invalid input becomes text. Old conversations still render. Code has colors and a copy button. (R5-10, R5-15)
- **info-3** One click decides, everywhere, with a 5 s delay and Undo. If the app closes in the 5 s, the decision applies. Confirm stays for merge, delete and spend. (R5-7, R6-2)

## Live updates

- **vivo-1** An activity record for each project: commits, branches, agents, tickets, stories, meetings. One line in the sidebar, which changes at most every 15 s. **Owner's change:** the record has its own view, with filters by type and agent. (R5-11, R5-13)
- **vivo-2** CI and pull requests through `gh`: when a project opens, after a push, and every 60 s while a check runs. One switch turns it off. (R5-12)
- **vivo-3** The window always opens, reconnects by itself, and shows the error with "Try again". Stale data is marked. (R2-9)

## Meetings and voice

- **reu-1** A meeting is `@all <question>` in the conversation. The answers come into the thread, then one card: summary, up to 3 decisions, disagreements. Source checks stay. More than 3: the card says so, and Detail shows them. (R6-3, R6-4, R6-8)
- **reu-2** Marks go; Approve and Reject stay. Each decision stores the role that proposed it. The metric is the share of approved decisions. **Owner's change:** the learning of each agent has a view that shows what it learned, when and from which decision. The owner can edit or delete one item, and turn learning off, for each agent. Off means: no new memory is written and the stored memory is not used. (R6-5)
- **reu-3** A Play button on each message and card, by sentence, with the voice of each agent. On `@all` it plays the meeting. Esc stops. No render, no call screen. **Owner's change:** speed controls (0.75x to 2x, saved, no change of pitch). (R6-6, R6-7, R6-9)
- **reu-4** The voice speaks the owner's language. Kokoro stays, with 3 Spanish voices. **Owner's change:** an ElevenLabs integration in Settings: API key (add, test, replace, remove), voice for each agent, model, use this month, and a switch. The key goes into the system keyring, or a `0600` file if there is no keyring. It never goes into the database, a backup, a log or an error. The screen says that the text leaves the machine. If ElevenLabs fails, the local voice speaks and the app says so. Off by default. (R6-1, R6-10)
- **reu-5** Two controls: Dictate and Talk. The Node voice hook goes. (R6-11, R1-7)

## Component system

- **ui-1** GPUI stays, with an own kit on `gpui-base`. Upgrade to official `gpui` and `gpui-kit` 1.1. (R7-1, R7-2, R7-10)
- **ui-2** Ledger structure: lines and space in place of boxes, ink buttons, one accent for selection, focus and running work. Font: Atkinson Hyperlegible Next, accepted. **Owner's change:** the palette is open. Research gives a series of new palettes, and the owner picks. A palette is one data file, so a change touches no component. **Owner's choice, 2026-12-28:** Tinta (`tinta` in `palettes/palettes.json`), light and dark, with its tints and its 16 terminal colors. The file is `crates/agentsi-ui/palette.json`. (R7-3, R7-4)
- **ui-3** 19 components with every state. Empty: one sentence and one button. Error: what failed, why, try again. (R7-6, R2-8)
- **ui-4** Appearance keeps theme, text size and motion. (R7-5)
- **ui-5** A gallery writes images with no display. Tests check contrast, long text and raw values. Images are looked at, never compared. (R7-7, R7-8)

## Release

- **rel-1** The code before the redesign is `v0.2.0`. The redesign is `0.3.0`. A test keeps programs, plugin and changelog on one number. (R8-1, R8-2)
- **rel-2** A complete changelog from 0.2.0 to 0.3.0, with fragments in `changelog.d/`. The app shows "What's new" once after an update. (R8-3, R8-4)
- **rel-3** Delete the TypeScript code. (R8-6)
- **rel-4** Everything is Apache 2.0 (ADR 0008). (R8-7)
- **rel-5** A backup that is never pruned comes before each migration. No backup, no migration. The app says when the core is old. The guide says how to go back. (R8-10, R8-12, R8-13)
- **rel-6** One command installs programs, services and plugin. It says what it changes before it changes it. (R3-2)
- **rel-8** Fix the three CI failures. A tag builds, tests, and publishes the package with checksum and notes. (R8-5, R8-9)

**Later:** rel-7, macOS. **Release:** the owner approved publishing 0.3.0 on GitHub.
