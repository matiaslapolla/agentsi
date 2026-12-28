Added

- AgentSI keeps an activity record for each project: commits, branch changes, what agents in terminals and the chat do, tickets, stories and meetings. `agentsi activity` shows it, with filters by type and by agent. It keeps the newest 2,000 entries of each project. It starts with what happens from now on: older commits are not added.
- CI results and pull requests of a GitHub repo, through the `gh` program that you are signed in to. AgentSI asks when a project opens, after a push, and each minute only while a check runs. `agentsi activity github off` stops every call. Until a screen opens projects through the record, nothing calls GitHub.
- The core wakes less at rest: it no longer looks each second for changes that did not happen.
