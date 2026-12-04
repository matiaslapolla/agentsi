# AgentSI: the subagent tree

**Status:** approved 2026-12-04 · **Source:** grilling of 2026-12-04, brief `docs/ideas/agentsi-terminal-first.md` (decision 8)

## Problem

The core reads OSC 7501 records, but it keeps only the record of the program itself: a record with an id falls through (`crates/agentsi-core/src/terminal/mod.rs:687-697`). The Claude Code hooks send no subagent event, so the core does not know when a subagent starts or stops.

## Goal

- Each terminal has an agent tree.
- The terminal navigation shows a badge on each terminal: the count of its working subagents and the worst state among them.
- The Agents pane shows the tree of each terminal of the active product: state, task, duration and tokens. It shows no cost (owner, 2026-12-04: a stale price table gives false numbers).
- Any program that sends OSC 7501 records with ids shows in the tree, with no AgentSI code for it.
- For Claude Code, which sends no OSC 7501, the AgentSI plugin hooks make the records.

## Non-goals

- Hooks for Codex, OpenCode or another CLI. Each gets its own spec later.
- The transcript of a subagent in the app.
- Live token counts while a subagent works. Tokens show when it stops.
- The place, size and stacking of the Agents pane and the terminal navigation. `docs/specs/agentsi-layout-v4.md` defines them.

## Terms

- **Agent record**: one node of the tree of a terminal: an id, a parent, the app, a task, a state, a start time and, after the stop, its tokens.
- **Agent tree**: the agent records of one terminal. The root is the program itself.
- **Agents pane**: the pane that shows the agent trees of the active product.

## Design

### Facts of Claude Code 2.1.336

Read from the installed binary on 2026-12-04:

- `SubagentStart` gives `agent_id` and `agent_type`.
- `SubagentStop` gives `agent_id`, `agent_type`, `agent_transcript_path` and `last_assistant_message`.
- `PreToolUse` of the tool `Agent` gives `tool_input.description` and `tool_input.subagent_type`.
- The transcript of a subagent has the `usage` of each model reply and the model name.

- The shared hook input has `agent_id` and `agent_type` only when the hook fires inside a subagent. Thus `PreToolUse` of `Agent` inside a subagent names the calling agent, and that agent is the parent of the next subagent. `SubagentStart` replaces `agent_id` with the id of the new subagent, so it does not name the parent.
- `agent_transcript_path` can be an empty string.
- The transcript writes one line for each content block of a model reply. The lines of one reply repeat its `message.id` and its `usage`.

The fixtures in `crates/agentsi-core/tests/fixtures/agents/` follow the hook schemas of the binary (2026-12-04). They are documented, not captured: no session ran to make them. A queued owner job captures real payloads.

### Bridge and hook kinds

- `HookKind` (`crates/agentsi-proto/src/voice_api.rs:282`) gets `SubagentStart`, `SubagentStop` and `PreToolUse`.
- `plugin/hooks/hooks.json` registers the three, with the matcher `Agent|Task` for `PreToolUse`. Each calls `agentsi-core hook <event>`.
- The bridge (`crates/agentsi-core/src/hook.rs`) keeps its budget of 200 ms. It forwards the transcript path and never reads the transcript.
- Outside the app (`AGENTSI_TERMINAL` unset), the bridge ignores the three new kinds.

### Agent records in the core

- The terminal keeps an agent tree next to its state. Two sources write to it:
  - OSC 7501 records with an id. The id path gives the parent: `a/b` hangs from `a`.
  - Hook events. The id is the Claude Code `agent_id`, under the parent of the calling agent if U1 finds it.
- OSC 7501 records with ids own the tree, and then the hooks do not write to it, as `hook_state` does for the root today.
- `PreToolUse` of `Agent` queues the task text by `subagent_type`. The next `SubagentStart` of that type takes the oldest queued text.
- `SubagentStop` sets the state to done. A blocking job of the core then reads the transcript and sums the `usage` tokens.
- A record that is done or in error stays until the next `UserPromptSubmit` of its terminal. When the program stops, the tree clears.
- The limit is 256 records, as in `StatusRecords`.
- The core sends the event `terminal.agents` with the full tree of one terminal when the tree changes, at most once each 100 ms for each terminal.
- The method `terminal.agents` gives the trees of all terminals, so an app that attaches late gets them.

### App

- `model.rs` keeps the tree of each terminal from the event and the method.
- **Badge**: the terminal navigation shows the badge on a terminal that has at least one subagent. The badge has the count of working subagents. Its color is the worst state: blocked, then error, then working, then done.
- **Agents pane**: one tree for each terminal of the active product that has subagents, the focused terminal first.
  - Each row has the state mark, the agent type, the task text, the duration, and the tokens when they are known.
  - A click on a row focuses its terminal.
- A tree that does not change draws no frame.

## Acceptance criteria

- [ ] Real payloads of a session with 2 subagents and 1 nested subagent are test fixtures. Proof: the files are in `crates/agentsi-core/tests/fixtures/agents/`, and "Facts" has no Unknown.
- [ ] Replayed fixtures make a tree with the right parents, states and task texts. Proof: `cargo test -p agentsi-core --test agents`.
- [ ] `SubagentStop` with a fixture transcript gives the sum of its `usage` tokens, and no record has a cost field. Proof: the same test.
- [ ] OSC 7501 records with the ids `a` and `a/b` make a tree with 2 levels, and the hooks then do not change it. Proof: a test in `crates/agentsi-core/tests/terminal.rs`.
- [ ] The bridge exits in 200 ms or less for each new kind with no core running. Proof: `cargo test -p agentsi-core --test hook`.
- [ ] Finished records clear on the next `UserPromptSubmit`, and the tree clears when the program stops. Proof: a core test.
- [ ] The badge count and color follow the tree. Proof: a unit test in `crates/agentsi-app`.
- [ ] With the Agents pane open and no change, the idle bench of `crates/agentsi-ui/src/bench.rs` gives 0 frames.
- [ ] Owner check: in a Claude Code session in AgentSI that starts 3 subagents, the badge and the Agents pane show each subagent within 1 s of its start, and show its tokens after its stop.
