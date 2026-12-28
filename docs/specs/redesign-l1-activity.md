# Redesign L1: the activity record

**Status:** 2026-12-28. Decisions `vivo-1` and `vivo-2`, the core part (R5-11 to R5-13). The view of the record is unit U3, the sidebar line is unit N1.

## What is recorded

Each entry has a time, a type, the agent or the person when known, a short text, a state where one fits, and a reference that opens it. The types are:

| Type | Source | Actor | Opens |
|---|---|---|---|
| `commit` | the git watcher | the author, or `Claude` or `Codex` from a `Co-Authored-By` trailer | the commit |
| `branch` | the git watcher: created, deleted, switched | none | the branch |
| `agent` | terminal states (hooks, OSC 7501): blocked, done, error; a reply or a failure of the chat | the agent | the terminal or the chat |
| `ticket` | a ticket that is added or changes its state | the last writer | the ticket |
| `story` | a story that changes its phase | the owner role or the owner | the story |
| `meeting` | new minutes | none | the minutes |
| `ci` | `gh run list` and the checks of pull requests, one entry for each commit | none | the run |
| `pr` | `gh pr list`, one entry for each pull request | the author | the pull request |

## Once, and no flood

- The core keeps the refs of each repo after each read, in the same transaction as the entries. A read lists the commits that the new refs reach and the kept refs do not. So a restart records what happened meanwhile, once.
- The key of a commit is its author address, author time and subject. A rebase or a cherry-pick keeps them, so it adds nothing, and the entry opens the new commit.
- A commit counts only when its author time is at or after the first read of its repo. So a first read, a new remote or a fetch of old branches adds no history. A commit that a teammate made before the first read and that arrives later is left out too.
- One read takes at most the newest 200 new commits.
- Tickets, stories and meetings count when their time is at or after the first read of the project. At that read the core keeps the state of each older ticket and story, so a later edit of one adds nothing.
- A cancelled check counts as failed only when nothing else passed on the commit.
- A first read of GitHub keeps the open pull requests, the checks that run and the checks of the head commit.

## Limit

The record keeps the newest 2,000 entries of each project. A limit of rows bounds the size whatever the rate is, needs no timer, and does not empty the record of a project that rests, as a limit of age would. The entries go in the transaction that adds the new ones. The core keeps the newest time that went, and records nothing that old again.

## Protocol

Topic `activity`.

- `activity.list {product, types?, agent?, before?, limit?}` gives `{entries, next, agents}`, newest first.
- `activity.lines` gives the line of each project.
- `activity.open {product}` says that the owner opened a project. It reads GitHub in the background and replies at once with the state before.
- `activity.settings {github?}` reads or sets the switch.
- Events: `activity.entry` (new, or a change of the entry with the same id), `activity.line`, `activity.github {product, state}`.

The line shows one fact, by rank: an agent needs the owner, CI failed on the head commit or an agent failed, agents work, the last commit. It carries the CI state of the head commit. The core sends at most one change for a project in 15 s, and `activity.lines` gives the last one that it sent.

## GitHub

The core runs `gh` when a project opens, after a push, and every 60 s while a check runs. A push is a remote-tracking ref whose last log line is `update by push`. When a pushed commit has no check yet, the core asks one time more. A check runs when GitHub says queued or running, on a branch or an open pull request, with news in the last 24 hours. Without a client of the topic it does not ask. One stored switch, on until the owner turns it off, stops each call.

| State | Meaning |
|---|---|
| `off` | the switch is off |
| `unchecked` | not asked yet |
| `ok` | GitHub answered |
| `no_gh` | `gh` is not installed |
| `no_login` | `gh` is not signed in |
| `no_remote` | no repo of the project has a GitHub remote |
| `offline` | GitHub did not answer |
| `failed` | `gh` failed for another reason |

A state is sent when it changes. A failure is not tried again, except a read of a running check that does not reach GitHub, at most three times.

## At rest

The threads of the record, of the git watcher and of the file watcher wait for an event. A deadline exists only while a read or a line waits for its gap, a check runs, or a product cannot be watched and is polled. The desk actor waits for its process and is woken by a command, in place of a look each 50 ms. The core watches the folder of its socket, in place of a look each second. The backup timer of 15 min stays.

A slow `gh` runs on a thread of its own. A slow git read of the record runs on the watcher thread. No request waits for either.

## CLI

`agentsi activity [--product <id>] [--type <type>]... [--agent <name>] [--limit <n>] [--json]` shows the record. `agentsi activity lines` shows the line of each project. `agentsi activity github [on|off]` reads or sets the switch.

## Storage

Migration 5 adds `activity` (unique on product and key) and `activity_state` (kept refs, first reads, the limit, the switch). A delete of a product removes both, and a delete of meetings or stories removes their entries. A delete of everything keeps the switch. A delete plan does not count these rows, because the record grows by itself.

## Not in this unit

A screen and a sidebar line (U3, N1). Entries in a conversation and alerts from the record. Decisions as a type. `gh api` with ETags.

## Acceptance criteria

1. A commit, a branch change, a ticket, a story phase, minutes, a blocked, done or failed agent and a check each make one entry with a time, a type, the actor when known, a text and a reference.
2. A commit is recorded once after a restart, a rebase and a fetch. A first read records no commit.
3. `activity.list` filters by type and by agent and pages with no repeat. New entries come as `activity.entry`.
4. Two `activity.line` events of a project are at least 15 s apart.
5. `gh` runs on an open, after a push and each 60 s only while a check runs. With the switch off no `gh` runs.
6. No `gh`, no login, no GitHub remote and no network each give their state one time.
7. A core at rest with a client, a repo and a watched folder wakes no thread.
8. A slow `gh` delays no request.
9. The record of a project never holds more than 2,000 entries, and a dropped entry does not come back.
10. A schema 4 database with rows gets migration 5 and keeps each row.
