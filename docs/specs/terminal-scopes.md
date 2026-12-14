# Each terminal in its own systemd scope

**Status:** potentially future task · **Source:** OOM kill of `agentsi-core.service` on 2026-12-07 08:54:55, owner request of 2026-12-07

## Problem

The core starts each terminal as a child process. Thus each terminal, and each process that it starts, is in the cgroup of `agentsi-core.service`.

On 2026-12-07, a `pnpm lint; pnpm test` in one terminal used most of the memory. `systemd-oomd` monitors `app.slice` with `ManagedOOMSwap=kill`. It saw `agentsi-core.service` as one candidate of 5.8 GB, and it killed the whole unit: 263 processes. As a result, the core and all the terminals of the app stopped, not only the terminal that used the memory.

Other launchers on this machine do not have this problem. tmux puts each session in its own `tmux-spawn-*.scope`.

## Goal

- Each terminal runs in its own transient scope, below one slice for each core.
- When `systemd-oomd` must free memory, it kills the scope of one terminal. The core and the other terminals continue.
- The journal names the terminal that `systemd-oomd` killed.
- A core without a systemd user manager starts terminals as it does now.

## Non-goals

- Memory limits for each terminal (`MemoryMax`, `TasksMax`). A later spec can add them as terminal settings.
- A pane message that says "killed for memory". The pane shows the exit as it does now.
- Scopes for the processes of stories, meetings and reflections (`claude`, `git`, `bwrap` from `agentsi-agency`). They are a follow-up with the same mechanism.
- macOS.

## Terms

- **Terminal scope**: the transient systemd unit `agentsi-term-<terminal id>.scope` that holds one terminal and its descendants.
- **Core slice**: the slice `app-agentsi-<socket mark>.slice` that holds the terminal scopes of one core. The socket mark is the first 8 hex characters of a hash of the socket path. Thus an isolated core for tests does not touch the terminals of the real core.

## Design

### Probe (`crates/agentsi-core/src/terminal/scope.rs`, new)

- S1. At start, the core finds `systemd-run` in its PATH. Then it runs `systemd-run --user --scope --quiet --collect --expand-environment=no --slice=<core slice> true` one time.
- S2. If S1 succeeds, terminal scopes are on for this core. If S1 fails, the core writes one line to its log, with the error, and starts terminals without a scope.

### Cleanup at start

- S3. When terminal scopes are on, the core runs `systemctl --user stop <core slice>` before it accepts clients. This stops the terminal scopes of an earlier core with the same socket. Those terminals have no PTY master, so no client can attach to them.

### Spawn (`Terminals::create`, `crates/agentsi-core/src/terminal/mod.rs:182`)

- S4. The core resolves `argv[0]` in the PATH of the child before the spawn. If `argv[0]` is not found, `terminal.create` returns the same `invalid` error as now.
- S5. When terminal scopes are on, the core gives `Pty::spawn` this argv:
  `systemd-run --user --scope --quiet --collect --expand-environment=no --slice=<core slice> --unit=agentsi-term-<id> --description="AgentSI terminal <id>" -- <resolved argv[0]> <argv[1..]>`
- S5a. `--expand-environment=no` is necessary. Without it, `systemd-run` 262 changes each `$` in the arguments: `sh -c 'echo $$'` printed `$`. A test of the core must prove that an argument with `$` arrives without change.
- S6. `systemd-run --scope` creates the scope with its own pid and then calls `exec` for the program. Thus the pid, the session and the process group of the program do not change. `terminal.kill`, `Pty::drop` and `wait_loop` do not change.
- S7. `agentsi-pty` does not change. The scope is a concern of the core.

### Exit

- S8. When the program of a terminal stops, its scope has no processes. systemd removes the scope because of `--collect`.
- S9. When `systemd-oomd` kills a terminal scope, the program gets SIGKILL. `wait_loop` sees the exit, and the pane closes as for each other exit.

### Docs

- S10. `CONTEXT.md` gets the terms "Terminal scope" and "Core slice".
- S11. The comment in `packaging/agentsi-core.service` says that terminals run in their own scopes.

## Risks

- `systemd-run --scope` adds time to each `terminal.create`. On this machine, 20 scoped starts of `true` took 5 ms each on average. The acceptance criteria set a limit.
- `systemd-oomd` must consider the terminal scopes as candidates. `oomctl dump` lists only the monitored cgroup (`app.slice`), not its candidates. Criterion 3 proves this from the source of systemd 262.

## Acceptance criteria

- [ ] 1. A terminal that the app opens is in `app.slice/app-agentsi.slice/app-agentsi-<socket mark>.slice/agentsi-term-<id>.scope`. A probe on 2026-12-07 gave this path. **Proof:** open a pane, then read `/proc/<pid>/cgroup` of its shell.
- [ ] 2. A process that the shell of a terminal starts is in the same terminal scope. **Proof:** in a pane, run `sleep 600 &` and read `/proc/<pid>/cgroup` of `sleep`.
- [ ] 3. `systemd-oomd` takes a terminal scope as a candidate, not only the core slice. **Proof:** cite the lines of the systemd 262 source (`src/oom/oomd-util.c`) that collect the candidates below a monitored cgroup. If the source shows that oomd stops at the first level, this spec changes before the build.
- [ ] 4. A kill of one terminal scope stops only that terminal. **Proof:** with 3 panes open, run `systemctl --user kill -s KILL agentsi-term-<id>.scope`. The pane of that terminal shows the exit, the other 2 panes still work, and `systemctl --user is-active agentsi-core` gives `active`.
- [ ] 5. `terminal.kill` stops the program, and systemd removes its scope. **Proof:** a test of the core, plus `systemctl --user list-units 'agentsi-term-*'` after a pane closes.
- [ ] 6. A core restart stops the terminal scopes of the earlier core. **Proof:** open a pane that runs `sh -c 'trap "" HUP; sleep 600'`, restart `agentsi-core`, then `systemctl --user list-units 'agentsi-term-*'` shows no unit.
- [ ] 7. An isolated core with another socket does not stop the scopes of the real core. **Proof:** start a core with a test socket while the real core has panes open. The panes of the real core still work.
- [ ] 8. Without a user manager, terminals start as before and the log has one line about it. **Proof:** a test of the core with `PATH` that has no `systemd-run`.
- [ ] 9. An unknown `argv[0]` gives the same `invalid` error as before. **Proof:** the existing test of `terminal.create` passes without change.
- [ ] 9a. An argument with `$` reaches the program without change. **Proof:** a test of the core creates a terminal with `sh -c 'printf %s "$0"' '$HOME'` and reads `$HOME` in the output.
- [ ] 10. `terminal.create` with a scope takes at most 20 ms more than without a scope, as the median of 20 runs. **Proof:** `crates/agentsi-app/src/bench.rs`, or a timed test, run with scopes on and off.
- [ ] 11. The checks of the repo pass. **Proof:** `devflow check` output.
