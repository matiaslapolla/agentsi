# Plan: the subagent tree

Spec: `docs/specs/agentsi-subagent-tree.md`. The Agents pane slot and the terminal navigation come from `docs/specs/agentsi-layout-v4.md`. U6 waits for that spec to ship. U1 to U5 do not wait.

## U1 — Capture real payloads
- **Files:** `crates/agentsi-core/tests/fixtures/agents/*.json`, `docs/specs/agentsi-subagent-tree.md`
- **Steps:**
  1. Add a temporary hook that appends stdin to a file for each new event kind.
  2. Run a Claude Code session with 2 subagents and 1 nested subagent.
  3. Keep the payloads and one subagent transcript as fixtures. Remove private text.
  4. Write the answer about the `agent_id` of the calling agent in the section "Facts".
- **Check:** the fixtures are in git, and the spec has no Unknown.

## U2 — Hook kinds and bridge
- **Files:** `crates/agentsi-proto/src/voice_api.rs`, `crates/agentsi-core/src/hook.rs`, `plugin/hooks/hooks.json`, `crates/agentsi-core/tests/hook.rs`
- **Steps:**
  1. Add `SubagentStart`, `SubagentStop` and `PreToolUse` to `HookKind` and `ALL`.
  2. Register the three events in `hooks.json`. `PreToolUse` uses the matcher `Agent|Task`.
  3. Make the bridge skip the new kinds outside the app.
- **Check:** `cargo test -p agentsi-core --test hook` passes, including the 200 ms test for each new kind.

## U3 — Agent tree in the core
- **Files:** `crates/agentsi-core/src/terminal/agents.rs` (new), `crates/agentsi-core/src/terminal/mod.rs`, `crates/agentsi-core/src/methods/voice.rs`, `crates/agentsi-core/tests/agents.rs`
- **Steps:**
  1. Add the agent tree type, its parent rules and the limit of 256 records.
  2. Feed OSC 7501 records with ids into the tree. These records own the tree.
  3. Feed the hook events: queue the task text, start, stop, and clear on `UserPromptSubmit`.
  4. Clear the tree when the program stops.
- **Check:** `cargo test -p agentsi-core --test agents` replays the U1 fixtures, and the OSC test in `tests/terminal.rs` passes.

## U4 — Tokens
- **Files:** `crates/agentsi-core/src/terminal/agents.rs`
- **Steps:**
  1. On `SubagentStop`, read the transcript in a blocking job and sum the `usage` tokens.
- **Check:** the token tests of `--test agents` pass with the fixture transcript.

## U5 — Protocol
- **Files:** `crates/agentsi-proto/src/events.rs`, `crates/agentsi-proto/src/terminal_api.rs`, `schema/`
- **Steps:**
  1. Add the event `terminal.agents` with the full tree of one terminal.
  2. Send it at most once each 100 ms for each terminal.
  3. Add the method `terminal.agents` for all trees, and regenerate the schema.
- **Check:** `cargo test -p agentsi-proto` and the schema check pass.

## U6 — Badge and Agents pane
- **Files:** `crates/agentsi-app/src/model.rs`, the navigation and pane files of the layout v4 spec, `crates/agentsi-app/src/agents.rs` (new)
- **Steps:**
  1. Keep the trees in the model from the event and the method.
  2. Draw the badge, with its count and its worst state, in the terminal navigation.
  3. Draw the Agents pane: one tree for each terminal, focused terminal first, and a click that focuses the terminal.
  4. Run the idle bench with the pane open.
- **Check:** `cargo test -p agentsi-app agents` passes, and the idle bench gives 0 frames.

## U7 — Owner check
- **Files:** `docs/plans/agentsi-subagent-tree.md`
- **Steps:**
  1. The owner runs a session with 3 subagents in AgentSI.
  2. Record the result of the last acceptance criterion here.
- **Check:** the owner marks the last criterion of the spec.
