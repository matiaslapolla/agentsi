# Redesign B1: the release base

**Status:** built 2026-12-28 · **Source:** decisions rel-1, rel-8 (the test fixes) and rel-2 (the 0.2.0 entry and the fragments) of `docs/research/redesign-0.3/decisions.md`, report `R8.md`

## Problem

The programs report 0.0.0, the plugin says 0.2.0 and the changelog describes only the web app. Three tests fail in CI. The code before the redesign becomes the tag `v0.2.0`.

## Goal

- One version, checked by tests.
- A CI run that does not fail for the three known reasons.
- A changelog that says what a user got, and one fragment for each later branch.

## Non-goals

- Any change of behavior, except the bug fix of the phonemizer.
- "What's new" in the app, the release workflow and the other path filters of the Rust workflow.

## Design

- The workspace version in `Cargo.toml` is the source. `agentsi --version` prints it.
- **Phonemizer:** a program that ends before it reads its input gives a broken pipe. The error now comes from its exit status and stderr.
- **Stop test:** the git watcher of the core also runs `git` at start. The test took that `git` for the one of `knowledge.index` and sent SIGTERM to a core with no work yet. The fake `git` now acts only for the index, and it holds until the test releases it. The limits of the second core go from 2 s to 8 s, because a process start can take more than 2 s on a loaded machine. Both waits end when their condition holds.
- **Hook test:** the bridge gives up after 170 ms, and a loaded core can answer later. The test runs the hook again until one run logs nothing. Each log line that is not the time limit still fails the test.
- **Fragments:** `changelog.d/README.md` gives the format. `scripts/changelog.sh release <version>` folds them, and `scripts/changelog.sh check <base>` runs in CI on each pull request without the label `no-changelog`.

## Acceptance criteria

- [x] `agentsi --version` prints `agentsi 0.2.0`.
- [x] A test fails when `plugin.json` or the newest release of `CHANGELOG.md` differs from the workspace version.
- [x] A phonemizer that fails early reports its own stderr.
- [x] Each of the three tests passes at least 30 runs under CPU load.
- [x] `CHANGELOG.md` has a 0.2.0 entry and a 0.1.0 entry.
- [x] The release script and the check have tests.
- [ ] The check runs on a pull request in GitHub Actions.
