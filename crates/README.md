# crates

The code of AgentSI. The decisions of version 0.3 are in `docs/research/redesign-0.3/decisions.md`, and each part has its spec in `docs/specs/redesign-*.md`.

## Licenses

Each crate declares `license = "Apache-2.0"` (ADR 0008). The rest of the repo uses the same license. No crate links GPL code.

## Crates

| Crate | Output | Contents |
|---|---|---|
| `agentsi-proto` | lib | Protocol types, framing, OpenRPC schema |
| `agentsi-store` | lib | SQLite schema, migrations, stores |
| `agentsi-agency` | lib | The agency: projects, agents, providers, meetings, stories, triggers, reflection |
| `agentsi-pty` | lib | Own PTY code |
| `agentsi-vt` | lib | libghostty-vt FFI, `build.rs`, safe wrapper |
| `agentsi-core` | bin `agentsi-core` | Daemon |
| `agentsi-cli` | bin `agentsi` | CLI client |
| `agentsi-models` | lib | Model catalog and downloads |
| `agentsi-voice` | lib | Speech in and out |
| `agentsi-ui` | lib | The kit: the components and the palette |
| `agentsi-term-view` | lib | GPUI terminal pane |
| `agentsi-app` | bin `agentsi-app` | Window and screens |
| `agentsi-pill` | bin `agentsi-pill` | Pill window and voice |

Each binary prints `<name> <version>` for `--version`. A comment that names `packages/` or a `.ts` file means the TypeScript code of the tag `v0.2.0`.

## Rules

- Pin shared crates in `[workspace.dependencies]` of the root `Cargo.toml`. A crate uses `dep = { workspace = true }`.
- `gpui`, `gpui_platform`, `gpui_renderer_wgpu` and `gpui-kit` stay pinned with `=` and move together (ADR 0009). The `wayland` feature is required.
- Set `CARGO_TARGET_DIR=~/.cache/agentsi-target`.
- Before a commit, run `cargo check`, `cargo clippy --workspace -- -D warnings`, `cargo nextest run --workspace` and `cargo test --doc --workspace`.
