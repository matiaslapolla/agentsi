# One provider interface for Claude and Codex

**Status:** implemented on `redesign/b4-provider` · **Source:** decisions agentes-2, chat-2, chat-3 and info-1; `R4.md` (Design, R4-3, R4-4), `R5.md` (R5-3)

> Unit C2 changed P3, C6 and C11: see `redesign-c2-permissions.md`. Both providers ask for each action, and the core remembers "Allow in this chat".

## Problem

AgentSI starts only `claude`, with 3 launchers and 4 parsers, and clients get raw Claude JSON. A second provider would double that. Nobody had run a Codex conversation from AgentSI.

## Goal

- One interface and one event type that Claude and Codex both implement.
- A Codex conversation through `codex app-server`, with approvals, interrupts, resume and a token limit.
- A read agent on Codex reads nothing outside the project folder, except the programs of the system.

## Non-goals

- The present callers of `claude` do not move. Unit A1 moved them: `redesign-a1-agents.md`.
- No screen, no protocol method, no stored data.
- `Ask` and `Edit` for Claude need the permission tool of unit C2. Until then `open` refuses them.

## Design

### Interface (`crates/agentsi-agency/src/provider/mod.rs`)

`Provider`: `label`, `health`, `models`, `open`. `Session`: `send`, `next`, `answer`, `interrupt`, `waker`. These are the changes to the sketch of `R4.md`:

- P1. `waker` ends a wait in `next` from another thread. Without it, the owner of a session must poll to see a new message, and the core at rest must not wake.
- P2. `Tool` is now `Step`: id, kind, title, status, time, output, files. The same id comes again when the step ends. No step stays open after its turn.
- P3. `Approval` has a title, the full command or diff, the reason, and `in_chat`: the provider can take "Allow in this chat". `ApprovalGone` closes a card that needs no answer any more.
- P4. `TurnEnd` has an outcome: done, interrupted or failed. Each `send` that succeeds gives exactly one `TurnEnd`, also after a crash. `Usage` is of the turn, never a total.
- P5. `Fault` has a kind, a text for the owner, and the time when a usage limit ends.
- P6. `Notice` is for a retry or an unreadable message, which do not end the turn.
- P7. `Limit` is tokens of a turn (Codex) or dollars of a session (Claude). A provider refuses a limit that it cannot apply.
- P8. An interrupt has 5 s. Then AgentSI kills the process and gives `TurnEnd` and `Closed`. The caller resumes the session by its id.

### Codex (`provider/codex/`)

- C1. One child `codex app-server` for each session, with JSON lines on stdio. The oldest version is 0.180.0. A newer one is permitted, because C5 checks the result at each start.
- C2. The settings go with `thread/start` and `thread/resume`. AgentSI does not write the owner's `config.toml`.
- C3. The permission profile `agentsi-session` gives read access to `:minimal` (system programs and libraries), to the project folder and to the Codex program itself. It denies the Codex home and the network. If the Codex program is inside the Codex home, it denies everything next to the program instead. `Edit` can write in the project folder, except `.git`.
- C4. The owner's MCP servers get `enabled: false`. Plugins, apps, hooks, memories, sub-agents, web search and the configuration of the project folder are off. Commands get only the core variables of the environment.
- C5. After the start, AgentSI compares the active profile, the approval policy, the reviewer, the sandbox and the MCP servers with what it asked for. A difference stops the session with `Unsafe`.
- C6. `Read` never asks. `Ask` and `Edit` ask the owner, and never a model (`approvalsReviewer: user`).
- C7. A token count that passes the limit interrupts the turn. The count comes after each model call, so the last call can pass the limit.
- C8. When a turn ends with a command that runs, AgentSI stops the command. An interrupt of Codex does not.
- C9. A resumed thread keeps its first prompt, so the first turn after a resume sends the present prompt as `additionalContext`. Codex adds it only when it changed.
- C10. A request of Codex that AgentSI does not know gets an error. Without an answer, the turn would wait forever.
- C11. For a command, Codex offers "allow once" and a permanent rule in the settings of the owner, but no "allow in this chat". So `in_chat` is false on these cards. Unit C2 can remember the answer in AgentSI.

### Evidence for the read limit (`openai/codex`, tag `rust-v0.180.0`, under `codex-rs/`)

- The built-in profile `:read-only` reads the full disk.
- `config` in `thread/start` can define a profile, and `permissions` selects it: `app-server/tests/suite/v2/thread_start.rs:538`.
- `:minimal` is `/bin`, `/sbin`, `/usr`, `/etc`, `/lib`, `/lib64` and the Nix folders: `linux-sandbox/src/bwrap.rs:54`.
- The Linux sandbox starts the Codex program again inside itself (`linux-sandbox/src/linux_run_main.rs:601`). Without read access to it, each command fails with `bwrap: execvp`.
- An allow rule in the owner's `rules/*.rules` runs a command outside the sandbox (`core/src/exec_policy.rs:498`), unless the profile denies a read (`core/src/tools/sandboxing.rs:269`). The deny of the Codex home closes that hole. The test `a_read_session_reads_the_project_and_nothing_else` has such a rule. Without the deny, the same command read the secret.

### Claude (`provider/claude.rs`)

- A1. One `claude -p` with stream-json on both sides, `--restricted`, and the read tools. `--restricted` keeps the file tools inside the project folder.
- A2. The cost of a turn is `model_usage_since_last_result` when Claude Code gives it. It is also correct after an interrupt and after a resume. Else it is the difference of the totals, and `None` for the first turn after a resume.
- A3. `--system-prompt-snapshot off`, so a resumed session uses the present prompt.
- A4. An interrupt is the line `{"type":"control_request","request_id":"…","request":{"subtype":"interrupt"}}`. The session goes on after it.
- A5. A turn that AgentSI must kill has no token count and no cost, because Claude Code gives both only at the end.

## Tests

- `provider/codex/tests/schema.rs`: our types against `tests/fixtures/codex/schema.json`, a copy of the parts of the Codex schema that AgentSI uses.
- `provider/codex/tests/fake.rs`: conversations with a fake server. Each line of both sides is checked against that schema.
- `provider/codex/tests/real.rs`: the installed `codex` with a local model server, so it needs no login. CI has no Codex, so these tests are `ignored`. `cargo test -p agentsi-agency --lib provider::codex -- --ignored` runs them.
- `provider/claude.rs`: lines recorded from Claude Code 2.1.358 with a local model server.

## Acceptance criteria

- [x] Both adapters implement `Provider` and `Session`, and no present caller changed.
- [x] A test fails when Codex renames a field that AgentSI uses, or adds a status.
- [x] A fake conversation covers text deltas, a tool, an approval, an interrupt, a usage limit, a crash, a malformed line and an unknown message type.
- [x] With the real Codex, a read session cannot read a file next to the project folder, also when an allow rule of the owner names the command.
- [x] With the real Codex, only the tools of `agentsi mcp` that the spec names are there.
- [x] A token limit stops a run.
- [x] `provider_probe` passes with both real programs and a local model server, and writes nothing in the folder.
- [ ] `provider_probe codex` and `provider_probe claude` pass on a machine with a login (coordinator).
