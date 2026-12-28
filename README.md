<div align="center">

# AgentSI

**Agent Super Intelligence**

An agency of role agents for your own products.<br>
A PM, a dev, a QA, a scout and a social role read your product, meet and rank what to do next.<br>
You approve every change.

[![Rust](https://github.com/matiaslapolla/agentsi/actions/workflows/rust.yml/badge.svg)](https://github.com/matiaslapolla/agentsi/actions/workflows/rust.yml)
[![Release](https://img.shields.io/github/v/release/matiaslapolla/agentsi?include_prereleases&label=release)](https://github.com/matiaslapolla/agentsi/releases)
![Platform](https://img.shields.io/badge/platform-Linux-informational)
![Voice](https://img.shields.io/badge/voice-on%20device-8b5cf6)
[![License](https://img.shields.io/badge/license-Apache--2.0-blue)](LICENSE)

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/guide/img/desk-conversation-light.png">
  <img width="900" alt="The front desk of the product Lumen. The roles PM, Dev and QA show their state. On the right, a conversation with the front desk shows a pending decision with Approve and Reject, a cost table and an open ticket." src="docs/guide/img/desk-conversation.png">
</picture>

<sub>A conversation, in the version before the present one. You ask Claude about the product, and the answer shows decisions, tables and tickets that you act on.</sub>

[Install](#install) · [Build](#build-from-source) · [Guide](docs/guide/README.md) · [Roadmap](ROADMAP.md)

</div>

## Why AgentSI

- **You decide.** The roles read and propose. Nothing changes in a product until you approve it.
- **One place for each product.** Terminals, meetings, stories, tickets, git and voice sit in one native Linux app.
- **Voice on your device.** You dictate, and the roles talk back. The speech models run on your machine.
- **It works with Claude Code.** Run `/agentsi` in the repo of a product, and the same front desk opens in your terminal.

## A tour

<table>
  <tr>
    <td width="50%"><img alt="A meeting of Lumen. The agent cards of PM, Dev and QA show Working and Speaking. Each role pane shows its tool lines and answer." src="docs/guide/img/agent-cards.png"></td>
    <td width="50%"><img alt="The Tickets screen of Lumen with 12 open tickets. Each row shows its id, author, owner, kind and state." src="docs/guide/img/tickets.png"></td>
  </tr>
  <tr>
    <td><b>Meetings with agent cards.</b> Each role answers one question. Its card shows when it reads, writes and speaks. The PM writes the minutes.</td>
    <td><b>Tickets.</b> Notes, todos and questions from you, the roles and the story sessions. You promote a ticket to a story.</td>
  </tr>
  <tr>
    <td><img alt="The front desk with a toast that says the build failed with 2 errors. In the sidebar, the rows docs and diff have a colored border." src="docs/guide/img/alert-toast-glow.png"></td>
    <td><img alt="The minutes of a meeting with its question, the figures, and the views Priorities, Disagreements, Decisions, Agents and Usage." src="docs/guide/img/minute.png"></td>
  </tr>
  <tr>
    <td><b>Alerts.</b> A blocked pane or a failed build gets a border in its state color, a toast, a tone and a system notification.</td>
    <td><b>Minutes.</b> A meeting ends in priorities and decisions. Play reads it aloud, with one voice for each agent.</td>
  </tr>
  <tr>
    <td><img alt="One story, Send a reminder the day before, with the buttons Accept and merge and Reject the session, and its criteria." src="docs/guide/img/story.png"></td>
    <td><img alt="The setup screen of Lumen in update mode. It shows the facts of the folder, the optional Draft with Claude and the Product form." src="docs/guide/img/setup.png"></td>
  </tr>
  <tr>
    <td><b>Stories.</b> A story runs in a sandboxed git worktree. You review the diff before anything merges.</td>
    <td><b>Setup.</b> Pick a folder. The app reads its facts, and one optional Claude call drafts the forms. A dry run shows the result before anything saves.</td>
  </tr>
</table>

<details>
<summary><b>More screens</b>: settings, health, light theme, git, palette</summary>
<br>

| | |
|---|---|
| ![The Settings screen with the sections Owner and Appearance.](docs/guide/img/settings.png) | ![Settings, section Health. Each check shows ok or fail, with Check again.](docs/guide/img/settings-health.png) |
| ![Settings, section Appearance, in the light theme. Color theme and Motion show below Density, Corners and Text size.](docs/guide/img/settings-appearance-light.png) | ![The Tickets screen in the light theme.](docs/guide/img/tickets-light.png) |
| ![The Git screen of Lumen with the changed files, a diff and a field for the commit message.](docs/guide/img/git.png) | ![The command palette with the letters meet typed.](docs/guide/img/palette.png) |

</details>

## What exists today

The desktop app:

- One sidebar with what needs you in all projects, and with the chats and the terminals of each project.
- One chat or up to four terminals in the middle, and one detail beside it: files, git, a ticket, a story or minutes.
- The window opens with no core, and connects again by itself.
- Chats with your agents. An agent reads the product, and the answer shows plans, decisions, stories, changes, tickets, tables and charts. You approve or reject a decision in place.
- Tickets: notes, todos and questions, with filters. You promote a ticket to a story.
- Meetings in a chat: write `@all` and a question. The answers come one by one, and then a card with the decisions.
- Play on each message, with one voice for each agent.
- Alerts: a border in the state color, toasts, tones, the list "Needs you", and system notifications.
- A setup screen that creates a product from a folder, with a dry run before it saves.
- Actions that needed a command before: new decisions, archive and restore, reflect, and "Run in Claude".
- Settings: owner, appearance (theme, text size, motion), health checks, backups, alerts and "Clear data". "Clear data" makes a backup first.
- A git panel with a git config for each product, and context menus on projects, chats, terminals, stories and meetings.

Voice, on your device:

- Dictation into a terminal pane, by holding a key or by toggle.
- Talk: you speak to a Claude Code pane, and the pill speaks the reply.
- The models are Parakeet for speech in, Kokoro for speech out and Silero for the voice detector. They run on your machine. ElevenLabs is an option for speech out. It is off by default, because it sends the text to elevenlabs.io.

The agency:

- Meetings in which each role answers one question. The PM writes the minutes, and Play reads the answers aloud.
- Stories that run in sandboxed git worktrees. You review the diff before anything merges.
- MCP tools for tickets, so a Claude Code session can add and update tickets.
- The Claude Code plugin. Run `/agentsi` in the repo of a product to open the front desk.

## Status

AgentSI is a personal tool, shared as it is. Linux is the only tested platform. macOS comes later.

## The four programs

| Program | What it does |
|---|---|
| `agentsi` | The command line client of the core. |
| `agentsi-core` | The daemon. It holds the data, the meetings, the stories and the terminals. |
| `agentsi-app` | The desktop app. It starts the core when no core runs. |
| `agentsi-pill` | The small voice window. It listens for dictation and Talk, and it speaks. |

## Install

On Linux x86_64, run this command:

```sh
wget -nv -O- https://github.com/matiaslapolla/agentsi/releases/latest/download/get-agentsi.sh | sh
```

It downloads the package of the newest release, checks its SHA-256, lists what it will change and asks. Then it installs the programs, the systemd user services, the desktop entry and the Claude Code plugin. You need no Rust, no build and no `sudo`.

- Before you run it, install [Claude Code](https://code.claude.com/docs/en/setup) and `git`. The plugin comes from GitHub, and Claude Code needs `git` for that. Without them, the command installs the rest and says what is missing.
- Run the same command again to update. It deletes no data, and it keeps each file that you changed.
- To skip the question, end the command with `| sh -s -- --yes`.
- To remove AgentSI and keep your data, run `agentsi-uninstall`.

[`packaging/INSTALL.md`](packaging/INSTALL.md) has the runtime packages, the steps after the install and the fixes for common failures.

## Build from source

You need these tools:

- The Rust toolchain that `rust-toolchain.toml` pins. Install it with `rustup`.
- Zig 0.17.0. The script `scripts/zig.sh` downloads it when the machine has none.
- Docker, only for `make dist-portable`.

On Ubuntu 24.04, install the system packages:

```sh
sudo apt-get install -y build-essential pkg-config clang curl xz-utils \
  libwayland-dev libxkbcommon-dev libxkbcommon-x11-dev libx11-xcb-dev libxcb1-dev \
  libfontconfig-dev libfreetype-dev libasound2-dev libvulkan-dev libssl-dev
```

On Arch, install `base-devel clang wayland libxkbcommon-x11 fontconfig freetype2 alsa-lib vulkan-icd-loader`. At run time, the programs also need `espeak-ng` and `wl-clipboard`.

Then run these commands from the repo:

```sh
make release
make install
make dist-portable
```

- `make release` builds the four programs in `target/release`. The first build takes several minutes.
- `make install` installs your build in the same way as the command above. It lists the changes and asks. The plugin then comes from the `main` branch on GitHub.
- `make dist-portable` builds in an `ubuntu:24.04` container and packs a tarball in `dist/`. The tarball runs on glibc 2.39 or newer. It has the CPU of the machine that builds it, so an aarch64 machine makes the aarch64 tarball.

`make help` lists all targets. `CONTRIBUTING.md` has the details of the build.

## The guide

The guide of the desktop app is [`docs/guide/README.md`](docs/guide/README.md). The app shows it from the palette entry "Open the guide".

The domain terms are in [`CONTEXT.md`](CONTEXT.md). The voice models and their licenses are in [`VOICES.md`](VOICES.md).

## Links

- [ROADMAP.md](ROADMAP.md): what comes next.
- [CONTRIBUTING.md](CONTRIBUTING.md): how to build, test and send a change.
- [SECURITY.md](SECURITY.md): the threat model and how to report a vulnerability.
- [LICENSE](LICENSE): Apache-2.0. [NOTICE](NOTICE) names the third-party code, fonts and models.

Open source and free forever. Made in Argentina.
