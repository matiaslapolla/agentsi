Added

- Agents can start by themselves: on a schedule, on a commit, on the result of a CI check or when a ticket opens. Each such run is read only, whatever the agent may do otherwise. Every trigger is off until you turn it on, and `agentsi triggers off` stops all of them.
- Each agent has a limit of 6 starts a day, which you can change, and each run has a limit of cost or tokens and of time. `agentsi triggers try <agent>` runs one now, with the same limits, and shows its result and cost.
- `agentsi triggers` lists them, turns them on and off and shows the last runs. An answer of `NOTHING` makes no alert. Runs happen only while the computer is on: a missed schedule runs once if it is less than 12 hours old.
