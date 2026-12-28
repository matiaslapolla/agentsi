# Changelog

All notable changes to AgentSI are in this file. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the versions follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

A branch does not edit this file. It adds a fragment to [`changelog.d/`](changelog.d/README.md).

## [Unreleased]

## [0.3.0] - 2026-12-28

The redesign. AgentSI is now a window with chats beside your terminals, where agents can change code in a copy of your project, and you approve each change.

### Data and upgrade

- **Before the update, close AgentSI and each Claude Code session that uses it.**
- **The install does not restart a core that runs**, so your open terminals stay. The app then says that the core has another version and offers to restart it. That restart ends the programs in your terminals.
- **All the data is now in one folder**, `~/.local/share/agentsi/data`. If yours is in another folder, the first start copies it, checks the copy and leaves the old folder as it is. Settings, Data says where the old one is.
- **Before an update changes the form of your data, AgentSI writes a complete backup** and never deletes it. With no backup it changes nothing.
- **To go back to 0.2.0**, follow the guide page "Go back to the previous version". You lose the work since the update.

### Added

**Chats and permissions**

- **Chats.** A project has many chats, each with its own agent, model and draft. You can rename, archive, search and delete them, and several can work at the same time. Write `@` for an agent, a file or a ticket, and `/` for a skill, and paste images. A message that you send while the agent works waits in a list, where you can edit it, remove it or send it now. "Stop" ends the work and keeps the session.
- **An agent can change files from a chat.** The mode of a chat is Read, Ask or Auto-edit, and Read is the default. In Ask and Auto-edit the agent works in a copy of the project. "Changes" shows what it changed, and your folder changes only when you press Apply. A conflict changes nothing and names the files.
- **Permission cards.** An agent asks before a command, a delete or another action that needs you. The card shows the exact command or change, with Allow, "Allow in this chat" and Deny. A merge, a push and a delete always ask.
- **Meetings in a chat.** Write `@all` and a question. The answers come one by one, and then a card with a summary, up to 3 decisions and what the agents do not agree on. A claim with no valid source has a mark. When an agent fails, the others go on, and the card says who is missing.

**Agents**

- **Agents in place of fixed roles.** Make an agent from a template, or from one sentence: AgentSI writes a draft that you edit and try before you save. Each save is a version, and any version can come back. The screen "Agents" has them all, and so does `agentsi agents`.
- **Agents that start by themselves**: on a schedule, on a commit, on the result of a CI check or when a ticket opens. Such a run only reads. Each trigger is off until you turn it on, and an agent starts at most 6 times a day, a limit that you can change. `agentsi triggers off` stops them all.
- **What an agent learned** in each project, with the meeting or the decision that it comes from. You can edit or delete an item, or turn the learning off. You also see the share of its decisions that you approved.
- **OpenAI Codex (Experimental)** can run an agent in place of Claude. It has a limit in tokens, and it reads only the project.

**Projects**

- **"Needs you"**: one list for all projects, with what is blocked, what failed, the decisions and the work that is ready to review. An item leaves when it has its answer.
- **A project from one click.** AgentSI finds your repos and suggests them, and you can choose any folder. The brief is optional.
- When you move the folder of a project, AgentSI shows where the same repo is now. It changes nothing before you choose.
- **Search finds content**: projects, chats and their messages, meetings, stories, tickets, files and commands, in one field.
- **Activity**: a record for each project of its commits, branches, agents, tickets, stories, meetings and decisions, with filters by type and agent. It starts at the update. `agentsi activity` shows it too.
- **CI checks and pull requests** of a GitHub repo, through the `gh` program that you are signed in to. A switch in Settings turns this off.
- **Local sessions**: a project lists the sessions of Claude Code and Codex that you started in a terminal. Resume opens a copy in a terminal of the app.
- The screen "Decisions" lists the decisions that wait, makes a new one and restores one from the archive. A verdict can have a reason, and `agentsi decide <id> undo` takes it back.
- Before a story runs, AgentSI says when the project has no lockfile, with the missing file and the command that makes it.

**Voice**

- **Play** on each message and card, with the voice of its agent. The sentence that plays has a mark. The speed goes from 0.75x to 2x. `Escape` stops.
- **The voice speaks Spanish** when Spanish is your language in Settings, with a voice for each agent. Before, it read Spanish text with an English voice.
- **ElevenLabs** as another voice, off by default. The text that you play then leaves your machine. The key goes into the keyring of your system, or into a file that only you can read. When ElevenLabs does not answer, the local voice speaks.
- **Settings for the voice**: the local voice of each agent, the speed, the microphone and the speaker.
- `agentsi transcript` prints the text of a Talk session.

**Settings and help**

- "What's new" opens one time after an update. The search opens it again.
- `agentsi settings` shows and changes the settings.
- `agentsi doctor` and Settings, Health check that Claude Code is 2.1.257 or later.

### Changed

**The window**

- **The window has one sidebar, one chat or up to four terminals in the middle, and one detail** beside them for files, git, tickets, stories, meetings and agents. Your projects keep their places, and a terminal that still runs opens again.
- **New words.** A product is now a project, a role is an agent, and the front desk is a chat.
- **New keys.** The search is `Ctrl+Shift+P` and a new terminal is `Ctrl+Shift+N`, so `Ctrl+K` and `Ctrl+T` reach the programs in the terminal. `Ctrl+Shift+D` opens the detail, and `Ctrl+Shift+B` the sidebar. A key that you changed stays, if its action still exists.
- **A new look**, in light and in dark, with a font that keeps `I`, `l` and `1` apart. The terminals and the voice window use the same colors.
- The window opens also when the core does not run. It says why, and connects again by itself.
- The Git, Files, ticket, story and minutes screens work in a narrow panel, with the keyboard alone and with large text.
- The guide of the app is one new text for 0.3.0, with new pictures of the present window.

**Chats, agents and stories**

- **The front desk conversation of each project is its first chat**, with every message. A role that you changed is an agent with its prompt, model, memory and voice. `agentsi roles` is now `agentsi agents`, and the old name still works.
- The steps of an agent fold into one line, such as "40 steps, 3 min, 2 files". An error always shows.
- A chat that follows a long reply while it streams now draws only the part of the reply in view. In our test, the layout of a frame takes about a fifth of the time.
- When Claude Code no longer has a conversation, the agent gets a copy of the last messages and goes on.
- Approve and Reject take one press, with 5 seconds to Undo. If you close the app in that time, the decision applies. A merge, a delete and an action that costs money still ask first.
- A story session works in `~/.local/state/agentsi/worktrees/`, so only its branch is in your repo. A worktree that you have now still works.

**Settings and backups**

- **The settings are in the database.** The first start reads each old file once. The files stay, and a later edit of them has no effect.
- Settings has fewer sections, and each choice applies at once.
- **The daily backup now holds all that you typed or chose**, also the settings, the list of projects, the agents and the transcripts of Talk. The audio of old calls is not in it.

**Install and license**

- **One command installs and updates AgentSI**: the programs, the services, the desktop entry and the Claude Code plugin. It lists what it will change and asks. It now starts the services too, and `--no-enable` only installs them. `agentsi-uninstall` removes AgentSI and keeps your data.
- **The Claude Code plugin comes from GitHub**, so Claude Code needs `git`. The plugin does not list a role that you added yourself as a subagent. AgentSI still uses it.
- The Claude Code plugin needs no Node. The question before `git push` and `gh pr create` now comes from the program `agentsi`, so **`agentsi` must be on the `PATH` of Claude Code**. Without it, nothing asks.
- All of AgentSI uses the Apache License 2.0. The code of version 0.2.0 and older keeps its license.
- A build from source needs Rust 1.101.

### Removed

- **The way back from each item of this list is version 0.2.0.** "Data and upgrade" says how. Nothing here deletes your data.
- **The front desk.** Chats replace it, and "Decisions" and "Needs you" have what waits. Its conversations stay.
- **The panes, the second sidebar, the top bar, zones for pages, pinned terminals, favorites, folders, groups, labels and colors.** The one sidebar shows each terminal, and "Move up" and "Move down" set the order of the projects. What you saved stays in the database, and nothing reads it.
- **The screens Setup, Roles, Memory and Alerts.** "Add a project", "Agents" and "Needs you" replace them. Your briefs, agents and stories stay.
- **The switches of Settings, Features, and the choice of where the terminals show.** Each page is always there: in "Details", in the menu of the project and in the search. Your choices stay in the database, and nothing reads them.
- **SSH hosts.** Use the AgentSI of the other machine there. The data of a host stays on that host, and `hosts.toml` stays on the disk. `agentsi-core connect` is gone too.
- **The import from Postgres.** Nothing replaces it. If you still have data in Postgres, import it before this update, with `agentsi-core import-postgres <url>` of version 0.2.0 (tag `v0.2.0`). AgentSI changes nothing in Postgres.
- **The marks of priorities** (Accept, Change, Reject and New) and `agentsi mark`. Approve or reject the decisions: agents learn from that now. The old marks stay in the database.
- **The audio call of a meeting**, with `agentsi render` and `agentsi meet --audio`. Play takes its place. The files of your old calls stay, and "Audio of calls" in Settings, Data deletes them when you want the space.
- **Voice mode**, with its key, `agentsi voice` and `/agentsi:voice`. Talk replaces it in the terminals of the app. Nothing replaces it for a Claude Code session outside the app. Your transcripts stay.
- **The edit of the settings files, of `agentsi.config.json` and of `~/.config/agentsi/home` by hand, and the option `--data-root` of `install.sh`.** Settings and `agentsi settings` replace the files. For another disk, stop AgentSI, move the data folder and set `XDG_DATA_HOME`. The files stay.
- **The settings Density and Corners, and the font of the app.** The new design has one of each. Your choices stay in the old file.
- **The pages that an agent wrote as HTML.** An agent now shows tables, charts, plans and other parts of the app. An old page shows its source as text.
- **The git commits in the data folder.** The daily backup replaces them. The history of your folder stays, and you can still commit by hand.
- **The old web app and command line program in TypeScript.** The desktop app and `agentsi` replace them and read the same data.
- **The timer `agentsi-backup.timer`.** The core makes the daily backup. A timer that you installed still works. To remove it, run `systemctl --user disable --now agentsi-backup.timer`.
- **The variable `AGENTSI_PLUGIN_DIR`.** `agentsi agents edit <agent> --for-all --prompt <file>` replaces it. Your files stay.

### Fixed

- Each reply shows its own cost. Before, it showed the running total of the session. Costs that are already stored do not change, so do not add the costs of an old conversation.
- A conversation that continues after a restart uses the present prompt and brief of its agent. This needs Claude Code 2.1.257 or later.
- Two meetings with the same question in the same minute keep their own minutes. Before, the second one replaced the first one.
- At rest, the core no longer wakes each second.

### Security

- "Allow in this chat" covers exactly the command that you saw. The same command with another argument, pipe or folder asks again.
- A command that Codex wants to run outside its sandbox has a mark, also when Codex does not say it.
- A story run fails when a session or a test makes another git repository in the worktree that git does not ignore. Before, git could read the settings of that repository outside the sandbox. Update if you use Stories mode.
- The tests of a story do not get variables of your session that hold a key or a token. They also cannot read the logins of git, Docker, Kubernetes and other tools in your home folder.
- A link in a repo to a file outside the repo is not read into the search and the meetings any more.
- Hidden characters in the diff of a story and in the git screen show as their code.
- A press on a path in a terminal cannot give a command to vim any more. A `file://` link in a terminal does not open.
- The plugin asks before an `agentsi` command that decides for you or runs a story, also when you allowed all `agentsi` commands.
- A story whose changes do not load shows the reason and cannot be accepted.

## [0.2.0] - 2026-12-28

The last version before the 0.3 redesign.

### Data and upgrade

- Before you update, run `agentsi backup` and copy the backup file to another folder. The core changes the database on its first start and makes no backup before it does. A second backup on the same day (UTC) replaces the first.
- AgentSI 0.1.0 cannot open the database after this change. To go back: stop the core, copy your backup over `agentsi.db`, delete `agentsi.db-wal` and `agentsi.db-shm`, and install 0.1.0 again. You lose the work that you did after the update.
- The saved window layout starts again from the default. The old file stays as `layout.v3.json.bak` in the config folder.
- The pages Desk, Git, Voice, Setup, Roles, Memory, Hosts and Guide are off at first. Turn them on in Settings, Features. The command palette still opens each one.
- Install the Claude Code plugin from the new package, so that the app can see subagents.

### Added

**The window**

- Panes for Products, Files and Alerts in two sidebars. Move them, stack them as tabs, resize them, hide them, or fold a sidebar into a narrow strip of icons.
- One top row with an app menu. A setting shows your terminals in the Products pane or as tabs in the top row.
- Up to four zones side by side in the main area.
- A space for each product, pinned terminals, folders for the rows of a product, and favorites for screens, folders and terminal commands.
- Resize for the side columns of Settings, Git and the front desk.

**Terminals and files**

- A Files pane with the file tree of a product and the git state of each name. Create, rename, find and move to the trash.
- `Ctrl` with a click opens a link in the browser, or a file path with a line in your `$EDITOR`.
- Settings for the terminal: font size, line height, cursor, colors, scrollback and shell, with a sample.
- An Agents page with the tree of subagents of each Claude session and the tokens that each one used.

**Front desk, meetings and tickets**

- A conversation with Claude on the front desk. Answers show decisions, priorities, stories, diffs, tickets, tables and charts, and you act on them there. You choose the model and the effort for each product.
- Tickets for notes, todos and questions, from you, the roles, the story sessions and any Claude Code session. A ticket can become a story or a decision. Meetings see the open tickets.
- A Meetings page with the running meeting, a start row and the minutes.
- A card for each role that shows when it reads, writes and speaks.
- General roles that every product can use. A custom role can become a general one.

**Alerts**

- An alert shows as a colored border, a message in the window, a sound and a system notification. Choose them in Settings.

**Setup and everyday actions**

- A setup screen that creates a product from a folder. Claude can draft the forms, with a cost limit, and you review them before anything is saved.
- Actions that needed a command before: new decisions, marks, archive and restore, reflection, new stories and "Run in Claude".
- A check of the needed tools and "Back up now" in Settings.

**Git**

- Commit history with diffs, branches and worktrees, switch and new branch, fetch, pull (fast-forward only) and push. The app never forces a push.
- The branch and the changes show on each product row and terminal.

**Look, palette and install**

- A light theme, a motion setting, a choice of fonts for the app and the terminals, and a list of sections in Settings.
- The command palette also finds tabs, settings, files, favorites and recent items.
- An app icon and a launcher entry.
- `agentsi --version`.

### Changed

- Zones and the top row replace the tab bar with split docks of 0.1.0.
- Text size is now a number from −2 px to +4 px, in place of Small, Medium and Large. Your choice carries over.
- `Ctrl+Shift+G` opens the Meetings page, not the Meeting screen. If `keys.toml` has your own key for `meeting`, rename it to `meetings`.
- The voice models load when you first use them and leave memory after 5 minutes without use. You can keep them loaded.
- The core and the app find `claude` and other tools with the `PATH` of your login shell. `AGENTSI_CLAUDE_BIN` names another `claude`.
- A second run of `install.sh` restarts the services that run. It does not restart the core while the app is open.
- The programs report their real version in place of 0.0.0.

### Fixed

- A first install with no imported data now works: AgentSI creates the database when it first needs it, and the first product goes into the empty registry.
- The core no longer refuses to start now and then because its old lock was still held.
- When the voice program `espeak-ng` stops early, the error now says why, not "Broken pipe".

## [0.1.0] - 2026-11-08

The first public release, for Linux x86_64 with glibc 2.39 or newer. It is a pre-release. The plugin manifest in this release says 0.2.0, and the programs say 0.0.0.

### Added

- Four programs: the desktop app `agentsi-app`, the background core `agentsi-core`, the `agentsi` command and the voice window `agentsi-pill`, with an install script and services for your user.
- A desktop app with a tree of your products, terminals in tabs that you can group and split, a command palette, keys that you can change, a guide, and settings for density, corners and text size.
- A front desk for each product with its state, pending decisions and last minutes.
- Meetings in which the roles PM, dev, QA, scout and social answer with sources, and the PM writes checked minutes. You mark priorities and approve decisions.
- Calls that play a meeting as audio, with one voice for each role.
- Stories that a session builds in its own branch, inside a sandbox with a cost limit. Nothing merges until you accept it.
- Role memory that you can read and remove, and reflection that proposes prompt changes.
- Voice on your machine: dictation into a terminal, conversation mode and spoken replies.
- A git screen with the changed files, diffs, stage and commit, and a git config for each product.
- A daily backup, and "Clear data" that makes a backup first.
- SSH hosts: the app can show the products of another machine.
- The Claude Code plugin with `/agentsi`, the roles and an MCP server.
- The earlier web app and command line tool in TypeScript are still in the source, not in the release package.

[Unreleased]: https://github.com/matiaslapolla/agentsi/compare/v0.3.0...HEAD
[0.3.0]: https://github.com/matiaslapolla/agentsi/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/matiaslapolla/agentsi/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/matiaslapolla/agentsi/releases/tag/v0.1.0
