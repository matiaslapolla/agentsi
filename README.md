<div align="center">

# AgentSI

**Agent Super Intelligence**

An agency of agents for your own projects.<br>
You chat with them, they meet and rank what to do next, and they change code in a copy of your project.<br>
You approve every change.

[![Rust](https://github.com/matiaslapolla/agentsi/actions/workflows/rust.yml/badge.svg)](https://github.com/matiaslapolla/agentsi/actions/workflows/rust.yml)
[![Release](https://img.shields.io/github/v/release/matiaslapolla/agentsi?include_prereleases&label=release)](https://github.com/matiaslapolla/agentsi/releases)
![Platform](https://img.shields.io/badge/platform-Linux-informational)
![Voice](https://img.shields.io/badge/voice-on%20device-8b5cf6)
[![License](https://img.shields.io/badge/license-Apache--2.0-blue)](LICENSE)

<img width="900" alt="The window with the sidebar at the left and a chat of the project Lumen in the middle. The agent PM answers with two numbered points." src="docs/guide/img/window.png">

[Install](#install) · [Build](#build-from-source) · [Guide](docs/guide/README.md) · [Roadmap](ROADMAP.md)

</div>

## Why AgentSI

- **You decide.** An agent reads and proposes. It changes files only in a copy of the project, and you apply the changes. A merge, a push and a delete always ask.
- **One place for each project.** Chats, terminals, meetings, stories, tickets and git sit in one native Linux app.
- **Voice on your device.** You dictate, and the agents talk back. The speech models run on your machine.
- **It works with Claude Code.** Run `/agentsi` in the repo of a project to work with its agents from your terminal.

## A tour

<table>
  <tr>
    <td width="50%"><img alt="The card of a meeting in a chat, with the answers, one approved decision and a disagreement." src="docs/guide/img/meeting.png"></td>
    <td width="50%"><img alt="A permission card for a command, with the buttons Allow, Allow in this chat and Deny." src="docs/guide/img/permission.png"></td>
  </tr>
  <tr>
    <td><b>Meetings in a chat.</b> Each agent answers one question. A card has the result and the decisions.</td>
    <td><b>You approve.</b> An agent asks before it runs a command.</td>
  </tr>
  <tr>
    <td width="50%"><img alt="The changes of a chat, with a diff and the buttons Discard and Apply." src="docs/guide/img/changes.png"></td>
    <td width="50%"><img alt="The Tickets screen beside a chat." src="docs/guide/img/tickets.png"></td>
  </tr>
  <tr>
    <td><b>Changes in a copy.</b> You read the diff before anything reaches your branch.</td>
    <td><b>Tickets.</b> Notes, todos and questions of a project, from you and from the agents.</td>
  </tr>
  <tr>
    <td width="50%"><img alt="A story that is ready to review, with the buttons Accept and merge and Reject the session." src="docs/guide/img/story.png"></td>
    <td width="50%"><img alt="The sidebar with the list Needs you above the projects." src="docs/guide/img/needs-you.png"></td>
  </tr>
  <tr>
    <td><b>Stories.</b> A story runs in a separate branch and a sandbox.</td>
    <td><b>Needs you.</b> One list of what waits for you in all projects.</td>
  </tr>
</table>

<details>
<summary><b>More screens</b>: terminals, search, triggers, activity, settings</summary>
<br>

| | |
|---|---|
| ![Four terminals of one project side by side.](docs/guide/img/terminals.png) | ![The search box with results in groups.](docs/guide/img/search.png) |
| ![The triggers of an agent.](docs/guide/img/triggers.png) | ![The activity record of a project.](docs/guide/img/activity.png) |
| ![The section ElevenLabs of the Settings.](docs/guide/img/elevenlabs.png) | ![The section Keys of the Settings.](docs/guide/img/keys.png) |

</details>

## What it does

- **Chats** with an agent in charge, in the modes Read, Ask and Auto-edit. Before a command or a change that needs you, you see exactly what it is.
- **"Needs you"**: one list of what waits, failed or is ready to review, in all projects.
- **Agents** from a template or from one sentence, with versions, memory that you can edit, and triggers: a schedule, a commit, a CI result or a ticket.
- **Up to four terminals** side by side, and one detail beside them: files, git, a ticket, a story, minutes or the activity of the project.
- **Voice**: dictation into a terminal, Talk with a Claude Code terminal, and Play on each message. Parakeet, Kokoro and Silero run on your machine. ElevenLabs is an option, and it is off by default because it sends the text away.
- **Codex** can run an agent in place of Claude. This is experimental.
- **MCP tools and a Claude Code plugin**, so a session in your terminal sees the tickets, the minutes and the decisions.

## Status

AgentSI is a personal tool, shared as it is. Linux is the only tested platform. macOS comes later.

## The four programs

| Program | What it does |
|---|---|
| `agentsi` | The command line client of the core. |
| `agentsi-core` | The daemon. It holds the data, the meetings, the stories and the terminals. |
| `agentsi-app` | The desktop app. It starts the core when none runs. |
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
