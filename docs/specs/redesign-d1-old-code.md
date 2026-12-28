# Redesign D1: the old code

**Status:** built 2026-12-28 · **Source:** decisions rel-3, rel-4, red-2, datos-4 and the Node hook of reu-5 in `docs/research/redesign-0.3/decisions.md`, reports `R1.md`, `R6.md` and `R8.md`

## Problem

The repo holds two products. The TypeScript code has no user since the Rust programs do the same work, but it needs its own tests, its own CI and a second and a third license. AgentSI also runs `git commit` on private data, which can sit in a public checkout.

## Goal

- One codebase, one test run and one license.
- No feature of the app, the CLI, the pill or the plugin is lost.
- No git commit in the data folder.

## Non-goals

- The SSH hosts (unit D2), the packaging design (unit D3), and the controls Dictate and Talk (unit V1).
- An edit of history: research reports, old specs, old plans, ideas and ADRs still name the old code.
- The comments in the crates that name a `.ts` file as the source of a rule. `crates/README.md` says that they mean the tag `v0.2.0`.

## What still used the old code

| User | Used | Now |
|---|---|---|
| `agentsi-voice`, `agentsi-core` | `packages/voice/voices.toml`, `lexicon.toml` | Moved to `crates/agentsi-voice/` |
| Plugin, `PreToolUse` | `push-guard.mjs` on Node | `agentsi hook pre-tool-use`, with the same table of verdicts |
| Plugin, `UserPromptSubmit` and `Stop` | `voice-mode.mjs` on Node | `agentsi-core hook`, which already served both events |
| Packaging | `packaging/hooks.json`, a copy of the plugin hooks with no Node | It is now `plugin/hooks/hooks.json`. `scripts/dist.sh` copies the plugin as it is |
| `sandbox_parity.rs` | `packages/core/src/sandbox.ts` at run time. CI skipped it | `sandbox_args.rs` holds the full argument list, and it always runs. The two lists were compared before the delete |
| Golden tests of the CLI | `make-golden.sh`, `fts-check.sh`, `golden_tool.rs` ran the old CLI on Postgres | The golden files stay as fixtures. The scripts are gone |
| `import_postgres.rs` | `packages/core/sql` | Gone with the import. Its two backup tests are in `crates/agentsi-core/tests/backup.rs` |
| Guide shots | `scripts/guide-demo.ts`, only for the web app | Gone. `scripts/guide-shots.sh` never used it |
| CI | Jobs `node` and `voice` of `ci.yml` | Gone. Two of their tests also read the plugin. They are now in `crates/agentsi-cli/tests/packaging.rs` (the archive commands of the skill) and `crates/agentsi-agency/src/roles/files.rs` (the role template) |

No Rust program, prompt or test read anything else in `packages/`, `apps/` or `prototypes/`.

## Design

- **Data folder:** the results of `roles.apply`, `roles.reset`, `roles.roster` and `role.general.*` have no `commit` field, and `decision.decide` has no `commit_error`. The schema calls the protocol unstable until M2, so its number stays 1. The app and the core come from one package. An app of 0.2.0 that is still open reports an error after a role write, and the write is done.
- **Golden files:** the commit lines, the two web links of `meet` and the help text changed. Nothing else did. The case `reflect-commit-fail` is gone, because it tested a commit that git refuses.
- **`agentsi data`:** it stays, and says that 0.2.0 is the last version that imports.
- **License:** `LICENSE` is the Apache 2.0 text. `NOTICE` loses the packages that only the old code used.

## Acceptance criteria

- [x] No tracked file is TypeScript, JavaScript or Python package code, and no Node or pnpm file is left.
- [x] Each plugin hook runs only `agentsi` or `agentsi-core`. A test checks it.
- [x] The push guard gives the verdict of the Node guard for each row of its table.
- [x] A session outside the app with voice mode on still gets the rules, the speech and the transcript.
- [x] The five roles keep their voices.
- [x] A role write, a roster write, a reset and an approved proposal make no commit in a data folder that is a git repo. Tests check the history for each of them, and the git index for the roster and the general roles.
- [x] The daily backup still runs, and a restored backup has the same rows.
- [x] `agentsi-core import-postgres` is gone, and so are the `postgres` crate and `docker-compose.yml`.
- [x] The guide and the changelog say that 0.2.0 is the last version that imports from Postgres.
- [x] Each manifest and text of the repo says Apache 2.0, except third-party notices and history.
- [x] README, CONTRIBUTING, CONTEXT, ROADMAP, SECURITY and the guide name no deleted program or path. The guide names Postgres only in "Old data in Postgres".
- [ ] The Rust workflow passes on the pull request.
