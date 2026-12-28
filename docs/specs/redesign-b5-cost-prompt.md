# Cost and prompt of the desk session

**Status:** accepted · **Source:** decision agentes-5, report R4 (R4-5)

## Problem
- The `total_cost_usd` of a `result` line is a running total. The desk stored it as the cost of one reply.
- A resumed session keeps the system prompt of its first request, so a new role text or brief does not reach it.

## Evidence
Claude Code 2.1.358 with the desk arguments and a local stand-in for the API. Each turn costs 0.024 USD.

| Start of the process | Totals of its turns |
|---|---|
| New session | 0.024, 0.048 |
| Resume after SIGKILL | 0.024, 0.048: the count starts at zero |
| Resume after the end of stdin | 0.072, 0.096: the count goes on from the saved 0.048 |
| Resume after SIGTERM | 0.120: the count goes on from the saved 0.096 |
| Resume after a SIGKILL that follows a saved total | 0.120: the count goes on from the last saved total, not from the last total |

- Claude Code saves the total as a `cost-state` line in the transcript when it ends by itself. The core ends it with SIGKILL, which saves nothing. The docs say that `claude -p` restores the total from 2.1.277, and starts at zero before that.
- A resume with another `--system-prompt` sent the first prompt. With `--system-prompt-snapshot off` it sent the present one.
- The docs say that before 2.1.265 a `--system-prompt` turned the recording off, so the old prompt is a problem of 2.1.265 and later. The flag exists from 2.1.257. No version before 2.1.358 was run here.

## Design
- `desk::stream::Reader` keeps the last total of one process and gives the difference. It starts from the saved total of the session if Claude Code is 2.1.277 or later, else from zero.
- A zero total gives a zero cost and keeps the last total. Another total below the last one is a count that started again: the cost is that total. No cost is negative.
- The transcript format is internal to Claude Code. If the saved total does not read, the count starts from zero, and the first reply after such a resume can show too high a cost.
- The actor runs `claude --version` before each start. From 2.1.257, `desk_args` adds `--system-prompt-snapshot off`. An older or unknown version gets no flag.
- `agentsi doctor` has the optional check `claude version`. It is optional because the desk works without the flag.

## Non-goals
- A change of stored costs. The old rows do not say where each process started.

## Acceptance criteria
- [x] Two turns of one process store their own costs (`desk_session`: `each_turn_stores_its_own_cost_and_not_the_running_total`).
- [x] A resume that starts at zero and a resume that starts at a saved total store the cost of each turn, and no cost is negative (same test, and the tests of `desk::stream`).
- [x] A resumed session gets the present prompt (`a_resumed_session_gets_the_present_system_prompt`).
- [x] With Claude Code 2.1.256 the desk answers, without the flag (`an_older_claude_runs_the_desk_without_the_snapshot_flag`).
- [x] `agentsi doctor` names a version before 2.1.257 and says how to update, with exit code 0.
