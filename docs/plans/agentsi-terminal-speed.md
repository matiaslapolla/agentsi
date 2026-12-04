# Plan: AgentSI terminal speed and terminal settings

Spec: `docs/specs/agentsi-terminal-speed.md`. Do the units in order.

## U1 — Bench limits and p99
- **Files:** `crates/agentsi-ui/src/bench.rs`, `crates/agentsi-app/src/bench.rs`
- **Steps:**
  1. Widen `--panes` from `1..16` to `1..32`.
  2. Add p99 to the text report of the `terminal` kind. Keep its p95 pass rule.
- **Check:** `cargo test -p agentsi-ui bench` and `cargo test -p agentsi-app bench` pass.

## U2 — `open` and `keys` bench kinds
- **Files:** `crates/agentsi-ui/src/bench.rs`, `crates/agentsi-app/src/bench.rs`, `crates/agentsi-term-view/src/pane.rs`
- **Steps:**
  1. Add the kind `open`. The plan opens 19 idle terminals, then opens and closes one more terminal 50 times.
  2. The marker records the time from the action to the first prompt paint.
  3. Add the kind `keys`. A driver sends 1000 marked key events at 30 per second into a `cat` pane.
  4. The pane records the time from each key event to the paint of its echo.
  5. Add pass rules and their unit tests: p99 < 100 ms for `open`, p99 < 16 ms for `keys`.
- **Check:** `--bench open --panes 20 --json` and `--bench keys --panes 20 --json` print reports with `n`, `p99` and `pass`.

## U3 — TUI replays and the `tui` kind
- **Files:** `verification/replays/` (3 replays and `README.md`), `scripts/record-replay`, `crates/agentsi-ui/src/bench.rs`, `crates/agentsi-app/src/bench.rs`
- **Steps:**
  1. Record the Claude Code, nvim and htop replays with `script --log-out` and timing. Keep each one under 2 MB.
  2. Add the kind `tui --replay <name>`. It plays the replay at its pace into one pane, with 19 other terminals idle.
  3. Add the pass rule p99 < 8 ms and its unit test.
- **Check:** `--bench tui --replay nvim --panes 20 --json` prints a report with `pass`.

## U4 — Throughput harness and one bench command
- **Files:** `scripts/term-throughput`, `scripts/term-bench`
- **Steps:**
  1. Make the seeded 100 MB file.
  2. Run `vtebench` and a timed `cat` in each installed terminal, 5 runs each, at 120×40 cells.
  3. Keep the median of the 5 runs.
  4. Write `target/bench/throughput.json` and print the table.
  5. Fail only when AgentSI is below 80 % of Ghostty.
  6. `scripts/term-bench` runs all kinds and the harness, and writes `target/bench/report.json`.
- **Check:** `scripts/term-bench` prints one pass or fail line per check. A missing WezTerm shows "not installed" and the run exits 0.

## U5 — Scrollback in the core
- **Files:** `crates/agentsi-proto/src/terminal_api.rs`, `crates/agentsi-core/src/terminal/mod.rs`, `crates/agentsi-app/src/shell.rs`, `crates/agentsi-app/src/pane.rs`
- **Steps:**
  1. Add an optional `scrollback_bytes` to `CreateParams`.
  2. The core clamps it to 1–100 MB and gives it to the screen. 2 MB stays the default for clients that do not send it.
  3. The app sends the value of `scrollback_mb`.
  4. Add a core test: write 25 MB, attach again, and count the replayed history.
- **Check:** `cargo test -p agentsi-core terminal` passes, including the new test.

## U6 — Terminal settings tell the truth
- **Files:** `crates/agentsi-app/src/screens/settings/terminal.rs`, `crates/agentsi-app/src/terminal_settings.rs`, `crates/agentsi-term-view/src/pane.rs`
- **Steps:**
  1. The `scrollback_mb` and `shell` rows say "Applies to new terminals."
  2. A bad `shell` path falls back to `$SHELL`, then `/bin/sh`, and writes one note line.
  3. Add one test for each of the 8 live settings: change it, then assert that the open pane uses the new value.
- **Check:** `cargo test -p agentsi-app terminal_settings` and `cargo test -p agentsi-term-view` pass.

## U7 — Meet the targets
- **Files:** each file that a failing bench points to
- **Steps:**
  1. Run `scripts/term-bench` on the owner's machine.
  2. Profile each failing check with `perf`, repair it, and run again.
  3. If throughput stays below 80 % of Ghostty on 2027-01-15, write the renderer ADR.
- **Check:** `scripts/term-bench` exits 0.
