Changed

- All of AgentSI now uses the Apache License 2.0. The code of version 0.2.0 and older keeps the license that it had.
- The Claude Code plugin needs no Node. The question before `git push` and `gh pr create` now comes from the program `agentsi`, so `agentsi` must be on the `PATH` of Claude Code. If you installed the plugin from a checkout, update it with `claude plugin marketplace update agentsi` and `claude plugin update agentsi@agentsi`.
- `agentsi help` lists `clear`, and it no longer speaks of Postgres and of the web app.
