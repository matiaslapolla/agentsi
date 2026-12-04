# TUI replays

A TUI replay is a recorded byte stream of a full-screen program. The `tui` terminal bench plays one replay into a pane at its recorded pace, so the bench measures a TUI without the program.

Each replay has two files:

- `<name>.out`: the bytes that the program wrote, from `script --log-out`.
- `<name>.timing`: the time of each write, from `script --log-timing`.

| Name | Program | What it does |
|---|---|---|
| `claude` | Claude Code | Streams an answer and redraws its status line. |
| `nvim` | nvim | Scrolls a 5000-line file from the top to the end. |
| `htop` | htop | Redraws every 0.2 s for 10 s. |

Each replay must be less than 2 MB.

## Record a replay again

You need `script` and `scriptreplay` (util-linux) and the program of the replay.

1. Open a terminal of at least 120 × 40 cells.
2. From the repo root, run `scripts/record-replay <name>`, for example `scripts/record-replay nvim`.
3. For `nvim` and `htop`, wait. The program quits by itself.
4. For `claude`, ask one question that streams a long answer. When the answer ends, type `/exit`.
5. The script writes `verification/replays/<name>.out` and `verification/replays/<name>.timing`. If the replay is more than 2 MB, the script writes nothing and exits with 1. Then record a shorter session.
6. Commit the two files.

## Play a replay

- To see a replay in a terminal, run `scriptreplay --log-timing verification/replays/nvim.timing --log-out verification/replays/nvim.out`.
- To measure it, run the bench: `agentsi-app --bench tui --replay nvim --panes 20 --seconds 30 --json`. The `--seconds` value must cover the length of the replay.
