### Fixed

- The desk conversation stores the cost of each reply. Before, it stored the running total of the Claude Code process, so each reply in a process also counted the replies before it.
- Costs that are already stored do not change. In an old conversation, the cost of a reply is still the running total at that time, so do not add those costs together.
- A desk conversation that continues after a restart uses the present role, rules and brief. Before, a current Claude Code kept the text of its first message. The fix needs Claude Code 2.1.257 or later. With an older version the desk works as before.

### Added

- `agentsi doctor` and the Health section check that Claude Code is 2.1.257 or later. An older version does not fail the run.
