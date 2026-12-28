### Added

- One provider interface for Claude and OpenAI Codex (Experimental), in `agentsi-agency`. No screen uses it yet. The Codex adapter runs `codex app-server`, limits what an agent reads to the project folder, permits only the `agentsi mcp` server, and stops a run at its token limit.
- `AGENTSI_CODEX_BIN` names the `codex` program that AgentSI starts.
- The example `provider_probe` runs one short read-only conversation with `claude` or `codex` and prints its events.
