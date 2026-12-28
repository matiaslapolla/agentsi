# Redesign N1: the shell

**Status:** implemented on `redesign/n1-shell` · **Source:** decisions nav-1, nav-2, nav-3, nav-6, nav-7, vivo-3 and the list part of chat-1 of `docs/research/redesign-0.3/decisions.md`; `R2.md`, `R3.md` (names), `R5.md` (R5-11)

It replaces the shell of `agentsi-desktop-panes.md`, `agentsi-desktop-navigation.md`, `agentsi-desktop-spaces.md`, `agentsi-pages-and-sidebars.md`, `agentsi-pinned-and-pages.md`, `agentsi-sidebar-rail.md` and `agentsi-layout-v4.md`.

## Problem

The window had two sidebars with panes, stacks and a rail, a top bar, pins, favorites, groups, labels, colors, tab groups and a switch for each page. The owner had to learn eleven words before the first result. Without a core, no window opened.

## Goal

One list at the left, one thing in the middle, at most one detail at the right. Each works with the keyboard, in a narrow window and with no core.

## Non-goals

- The chat screen (U1), the agents (U2), the page and the setup of a project (U3). The present screens show in their place.
- The sources of "Needs you" that need the core: permission requests (C2), decisions of meetings (M1), results of agents (T1).
- The images of the guide and `scripts/guide-shots.sh` (Z1). The script drives the window of 0.2.0 with its keys, so it does not work until then.

## Design

### The parts

| Part | File |
|---|---|
| The window, the restore and the save | `shell.rs` |
| The centre: a conversation, or a grid of terminals | `shell/centre.rs`, `grid.rs` |
| The detail | `shell/detail.rs` |
| The connection and the lines over the window | `shell/link.rs`, `connect.rs` |
| The sidebar | `sidebar.rs` |
| "Needs you" | `needs.rs` |
| The conversations | `chats.rs` |
| The saved layout, version 5 | `layout.rs` |

`kit::Frame` decides what has room. Below 720 px the sidebar folds. The detail goes beside the centre when the centre keeps 440 px and the detail 360 px. Without that room it covers the centre, and a choice in the sidebar closes it. With larger text, each limit grows with the text.

### The layout

The layout is version 5. `layout::read` takes each field alone, so a value that it does not know costs only that field. A layout of version 3 or 4 gives its projects, its order of zones and its terminals. The docks of version 1 and 2 are not read, as in 0.2.0, and their terminals stay in the sidebar. Screens that were tabs go, and the terminals stay. A terminal that no layout names is in the sidebar.

The settings `look.*`, `features.*`, `favorites.*` and `appearance.navigation` are gone from the list of settings. Their rows stay in the database and nothing reads them.

### The connection

- The window waits 150 ms for the core, then opens without it.
- After a break it tries after 0.2 s, 1 s, 3 s and 6 s. The last of these tries starts a core. After that it looks each 10 s and starts nothing, so a core that the owner stopped stays stopped. "Try again" starts one.
- A call with no core fails at once. The views keep their data. The rows get the look of old data, and a line says since when.
- After a new connection each terminal attaches again, or leaves when it ended, and the screens read again.
- A core that refuses the subscription (another version) restores nothing and saves nothing. The centre says why, and the line with "Restart the core" shows.
- With no connection, a terminal does not close: the kill would not reach the core.
- `core.status` gives the notices about the data. A notice that the owner closes goes into the layout and does not come back.

### The sidebar

- The line of a project is `activity.lines` and then `activity.line`. The core limits it to one change each 15 s, so the window has no timer.
- The state of a project is the most urgent one of its conversations and terminals.
- "Move up" and "Move down" in the menu of a project set the order. The nine keys follow it.
- `Ctrl+Tab` and the same key with Shift count as one key of the 17.

### The conversations

`desk_thread.rs` translates `threads.*` for the present chat screen. U1 deletes it with that screen. "New conversation" in the chat makes another chat, so it asks nothing.

## How a unit adds a screen

`crates/agentsi-app/src/screens/mod.rs` has the steps at its top. In short:

1. Write the view on the kit. It reads the core with `CoreState::link` at each call.
2. Add a `ScreenKind` with its name, its title and its `Place` (`Centre` or `Detail`), its constructor in `nav.rs`, and its arm in `ScreenView`.
3. Add an entry in `menus::DETAILS` and an action in `actions.rs`.
4. When the screen has its own title, add its kind to `has_title` in `shell/detail.rs`.
5. The test `tests/screens_on_the_kit.rs` reads the new file too: it has no raw value.

To replace a screen, change its arm in `ScreenView`: U1 changes the arm of `ScreenKind::Desk`, whose argument is the id of the conversation. Then delete the line of the unit in `LATER` of `tests/words.rs`.

## How a unit adds a source to "Needs you"

1. Keep the data in `CoreState`: read it in `model::read_facts`, and take its event in `model::take_event`.
2. Write a function in `needs.rs` that gives a `Need` for each thing: an id, the reason (`Why`), the title, the project and where the owner answers (`Go`).
3. Add the function to `SOURCES`.

The list is computed at each draw, so an item leaves when the data says so.

## Acceptance criteria

- [x] One sidebar: Search, Needs you, Projects, Settings. A project has its conversations with their state, the newest first, its archive and its terminals, and one live line. The keyboard alone opens each row, closes a project and opens the menu of a row.
- [x] The panes, stacks, rail, pins, favorites, groups, labels, colors, zones of screens, tab groups, top bar, feature toggles, "Old layout" and the terminal navigation are gone with their code, settings and tests.
- [x] A layout of version 4 with an unknown value opens with its projects and terminals. No terminal gets a kill.
- [x] The centre shows one conversation, or one to four terminals side by side. A fifth zone is refused with a notice.
- [x] The detail opens, closes, goes back and keeps its width. In a narrow window it covers the centre and the sidebar folds.
- [x] New, rename, archive, restore and delete of a conversation work from the sidebar, and a delete asks.
- [x] "Needs you" is one list for all projects, and an answered item leaves.
- [x] 17 keys, 9 for projects. `Ctrl+K` and `Ctrl+T` reach the terminal. A key of the owner stays when its action exists, and wins over a new default.
- [x] No text of the app has an old word, except the files in `LATER` and the texts in `RIGHT` of `tests/words.rs`.
- [x] The window opens with no core, connects again by itself, has "Try again", and marks old data. A notice about the data shows once.
- [x] A relaunch opens the last project, conversation, terminals and detail. The first start shows one sentence and one button.
- [x] A window at rest draws nothing.
- [x] Images of each state, light and dark, at 1280, 900 and 420 px were looked at.

## Images

```sh
AGENTSI_SHOTS=<dir> VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json \
  cargo test -p agentsi-app --bin agentsi-app -- --ignored shell::shots
```

It writes `<state>-<width>-<light|dark>.png`. `AGENTSI_SHOTS_ONLY=<part of a name>` writes only some of them, and `AGENTSI_SHOTS_TEXT=4` uses larger text.

## Speed

Measured on 2026-12-28, release build of commit `19aa229`, on a cloud machine with no screen: Intel Xeon 2.10 GHz, 4 threads, 16 GB, Linux 6.18, Xvfb at 1920x1200 with no window manager, and the CPU as the GPU (llvmpipe, Mesa 25.2.8). The core had one project in an empty data folder. Each bench ran once.

```sh
agentsi-app --bench <name and flags> --unfocused --json
```

`--unfocused` is there because a window never gets the focus without a window manager.

| Bench and flags | Result |
|---|---|
| `start --runs 10` | first paint p50 194 ms, p95 230 ms (line: 400 ms) |
| `idle --seconds 60` | 0 frames, 160 ms of CPU time, RSS 165 MB |
| `idle --seconds 60 --screen desk` | 0 frames, 170 ms of CPU time, RSS 166 MB |
| `idle --panes 8 --seconds 60` | 0 frames, 300 ms of CPU time, RSS 167 MB |
| `alert --seconds 30` | 0 frames after the glow |
| `attention --seconds 12` | state to paint p95 16 ms, 30 samples (line: 100 ms) |
| `open --panes 20 --seconds 60` | open to prompt p50 14 ms, p99 64 ms (line: 100 ms). 49 samples of 50, so the bench says "fail" |
| `keys --panes 20 --seconds 36` | key to echo p50 31 ms, p99 37 ms, 996 samples (line: 16 ms, not met here) |
| `terminal --seconds 10` | PTY read to paint p95 50 ms (line: 16 ms, not met here) |
| `stream --seconds 10` | frame up to the present p95 38 ms, render and layout p95 27 ms (line: 16 ms on a real GPU, not met here) |

The one missing sample of `open` is probably the first terminal, which opens 0.8 s after the start, before the warm-up of 1 s ends. This was not checked.

A grid has at most four zones, so the benches with 20 panes keep them in four zones. Do not compare them with numbers of 0.2.0.

**Not measured.** `tui`: the repo has no recorded replay. `scroll`: it needs about 1,000 minutes, and the screen reported no refresh rate. No build of 0.2.0 was measured on this machine, so these numbers say nothing about a change in speed.

**Needs a real screen with a GPU:** the verdicts of `keys`, `terminal`, `tui`, `stream` and `scroll`, the start time, and the RSS with the real driver. Here the CPU draws each frame.
