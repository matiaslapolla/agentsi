# Changelog

All notable changes to AgentSI are in this file. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the versions follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

A branch does not edit this file. It adds a fragment to [`changelog.d/`](changelog.d/README.md).

## [Unreleased]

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

[Unreleased]: https://github.com/matiaslapolla/agentsi/compare/v0.2.0...HEAD
[0.2.0]: https://github.com/matiaslapolla/agentsi/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/matiaslapolla/agentsi/releases/tag/v0.1.0
