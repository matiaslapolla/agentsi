# AgentSI terminal speed and terminal settings

**Status:** approved 2026-12-04 · **Source:** `docs/ideas/agentsi-terminal-first.md`, spec 1 (grilling of 2026-12-04, Q3, Q9, Q11, Q15)

## Problem

Terminal speed is the first priority of AgentSI, but only part of it is measured. The terminal bench takes PTY read to paint with p95 ≤ 16 ms and at most 16 panes (`crates/agentsi-app/src/bench.rs`). No bench measures the open time of a terminal, key to pixel, a full-screen TUI or throughput, and no bench compares AgentSI with other terminals. The scrollback setting does not apply to the screen of the core, which keeps a fixed 2 MB (`crates/agentsi-core/src/terminal/mod.rs`, `SCROLLBACK_BYTES`).

## Goal

- With 20 terminals open, AgentSI meets the targets of the table below on the owner's Linux machine.
- One command runs all the terminal benches and writes one JSON report.
- One command runs the same throughput test in AgentSI, Ghostty, Kitty, Alacritty and WezTerm, and writes one table.
- Each terminal setting applies as its row in the settings table says, and the Settings screen tells the truth about when it applies.

| Metric | Target | Load |
|---|---|---|
| Open time: from the "New terminal" action to the first paint of the prompt | p99 < 100 ms | 20 terminals open |
| Key to pixel: from the key event to the paint of its echo | p99 < 16 ms | 20 terminals, 1 in view typing |
| TUI frame: from the PTY read of a full-screen redraw to its paint | p99 < 8 ms | Claude Code, nvim, htop replays |
| Throughput: `cat` of a 100 MB text file | ≥ 80 % of Ghostty, same machine | 1 terminal in view |
| Idle frames | 0 | 20 terminals open, no output, no input |

## Non-goals

- A target against Kitty, Alacritty or WezTerm. The harness reports them, and they block nothing.
- A comparison with Rex. Rex runs on macOS only.
- macOS or Windows numbers.
- A new renderer. If the targets fail, the stop condition of the brief applies: an ADR on the renderer.
- Key-to-pixel numbers of the other terminals. That needs a camera or a screen-capture tool, such as Typometer.

## Terms

- **Terminal bench**: one run of the app with `--bench <kind>`, which opens its own panes, measures, prints one JSON report and quits.
- **TUI replay**: a recorded byte stream of a full-screen program, played into a pane at its recorded pace, so a bench measures a TUI without the program.
- **Bench report**: the JSON file that one run of all the terminal benches writes.

## Design

### Benches in the app

`crates/agentsi-ui/src/bench.rs` gets three new kinds. `crates/agentsi-app/src/bench.rs` gets the plans.

- **`open`**: the plan opens 19 idle `sh` terminals, then opens one more terminal 50 times. It closes it after each paint. The marker takes the time from the action to the first paint that shows the prompt. Pass: p99 < 100 ms.
- **`keys`**: the plan opens 20 terminals with `cat` (an echo program), and one is in view. A driver sends 1000 key events at 30 per second through the normal key path. The marker takes the time from each key event to the paint of its echo. Pass: p99 < 16 ms. `valid` does not count the marked driver events as owner input.
- **`tui`**: the plan plays one TUI replay into one pane in view, with 19 other idle terminals. The pane records PTY read to paint for each redraw. Pass: p99 < 8 ms. A flag selects the replay: `claude`, `nvim` or `htop`.

The existing kinds change:

- `--panes` goes from `1..16` to `1..32`.
- **`terminal`** keeps its p95 ≤ 16 ms and also reports p99.
- **`idle`** runs with `--panes 20`.

### TUI replays

`verification/replays/` keeps three replays, each under 2 MB:

- a Claude Code session that streams an answer and redraws its status line,
- nvim scrolling a 5000-line file,
- htop for 10 seconds.

A script records each one with `script --log-out` and its timing file. A README says how to record them again.

### Throughput harness

`scripts/term-throughput` runs `vtebench`, Alacritty's terminal throughput tool, inside each installed terminal. It also runs a timed `cat` of a fixed 100 MB file, which the script makes from a seed so each run uses the same bytes.

- Each terminal starts with its default config, a fixed window size of 120×40 cells and the same mono font.
- Each test runs 5 times. The table keeps the median of the 5 runs.
- A missing terminal shows as "not installed" in the table and does not fail the run.

The script writes `target/bench/throughput.json` and prints one table. The check fails only when AgentSI is below 80 % of Ghostty on the `cat` test.

### One command for all benches

`scripts/term-bench` runs `open`, `keys`, `tui` (3 replays), `terminal`, `idle` and the throughput harness. It writes the bench report to `target/bench/report.json`, prints one line per check with pass or fail, and exits 1 when a blocking check fails. The bench report records the commit, the machine (CPU, GPU, kernel) and the date.

### Terminal settings repair

| Setting | Today | After this spec |
|---|---|---|
| `scrollback_mb` | Applies to the app pane only. The core screen keeps 2 MB, so a pane that attaches after a restart gets 2 MB of history at most. | `terminal.create` takes `scrollback_bytes` (`agentsi-proto` `terminal_api.rs`). The core screen uses it, so the replay holds the full setting. The core clamps it to 1–100 MB. |
| `scrollback_mb` change | New panes only, and the screen does not say so. | New terminals only. The row in Settings says "Applies to new terminals." |
| `shell` | New panes only, and the screen does not say so. | Same rule and the same note in Settings. An empty or missing path falls back to `$SHELL`, then `/bin/sh`, and shows one line in the notes. |
| `font_size`, `line_height`, `cursor_style`, `cursor_blink`, `palette`, `copy_on_select`, `option_as_meta`, `link_modifier` | Read in `crates/agentsi-term-view/src/pane.rs`. | Each one gets a test that changes the value and asserts that the open panes use it with no restart. A value that fails its test is repaired in this spec. |

## Acceptance criteria

- [ ] `scripts/term-bench` exits 0 on the owner's machine with 20 terminals. Proof: the bench report shows `open` p99 < 100 ms, `keys` p99 < 16 ms, `tui` p99 < 8 ms for each of `claude`, `nvim` and `htop`, and `idle` with 0 frames.
- [ ] `scripts/term-throughput` shows AgentSI at 80 % or more of Ghostty on the 100 MB `cat` test. Proof: `target/bench/throughput.json` and its printed table.
- [ ] The same throughput table lists Kitty, Alacritty and WezTerm with numbers or "not installed", and a slower result in these rows does not change the exit code. Proof: a run with one of them not installed exits 0.
- [ ] Each new bench kind has a unit test of its pass rule in `crates/agentsi-ui/src/bench.rs`. Proof: `cargo test -p agentsi-ui bench`.
- [ ] A terminal with `scrollback_mb = 20` keeps 20 MB of history through an app restart. Proof: a core test writes 25 MB, attaches again and counts the replayed lines against a 20 MB screen.
- [ ] The Settings rows of `scrollback_mb` and `shell` say "Applies to new terminals." Proof: a settings view test reads the row text.
- [ ] Each of the 8 live terminal settings changes the open panes with no restart. Proof: one test for each setting in `agentsi-term-view` or `agentsi-app`.
- [ ] `verification/replays/README.md` says how to record each replay again. Proof: the owner records one replay with it.
