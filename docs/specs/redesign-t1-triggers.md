# Redesign T1: the triggers of the agents

**Status:** 2026-12-28. Decision `agentes-4`, the core part (R4-9, R4-10). The screen is unit U2, and the list "Needs you" is drawn by unit N1. There is no remote part: agents do not run while the computer is off.

## Conditions

The triggers of an agent are a part of its content, so `agents.update` edits them and each change is a version.

| Trigger | Words | Source |
|---|---|---|
| `schedule {days, at}` | "Each weekday at 09:00" | the clock of the machine |
| `commit {branch?}` | "A commit on the main branch", "A commit on release" | the git watcher of the activity record |
| `ci {result}` | "A check that fails", "... passes", "... ends" | the `ci` entries of the record |
| `ticket {}` | "A ticket that opens" (added or reopened) | the `ticket` entries of the record |

No trigger adds a poll.

- The core reads commits with no transport, no lazy fetch and no signature check, so the config of a repo starts no program in these reads.
- A commit counts when the watched branch, local or of `origin`, gets it. So a fast forward of `main` counts, and a commit on another branch does not. The core keeps the heads of each watched branch. Turning a trigger on keeps the present ones, so no history runs. A rewritten commit keeps its author, its time and its subject, and does not count twice.
- A check is known when the record asks GitHub: when a project opens, after a push and each 60 s while a check runs (L1). With a check trigger on, the core also does the last two with no client. A check that ends on a machine where nothing was pushed is seen the next time the project opens. `agentsi activity github off` also stops these triggers.
- A project with several repos is watched in each one. A run reads the folder of the first repo.

## On, off and which agent

- A trigger is off until `triggers.set` turns it on for one project. An agent for all projects is turned on project by project. It does not need to be on in the meetings of the project.
- The stored row is the trigger itself. An edited trigger is a new one, and it is off. A removed one that comes back with an old version is off too.
- The note of an agent says why the last event or schedule that started nothing did so, with its date. It stays until the owner turns a trigger of the agent on or off. An archived agent starts nothing. An agent of a project that hides the one for all does not take its switches.
- One switch stops all triggers (`triggers.switch`). It is on until the owner turns it off. While off, nothing is collected and what waited is dropped. Turned on again, only what happens after counts. A try still runs.

## Read only

A triggered run, and a try, is one call of the provider of the agent (`agentsi_agency::triggers::run`). Nothing in it follows from the `access` of the agent or from the text of an event.

- Claude: `--tools` has at most `Read`, `Grep` and `Glob`, the ones that the agent has. No `WebSearch`, because a query can carry text of the project away. `--restricted` (the folder of the project only), `--safe-mode` (no hooks, no plugins), `--strict-mcp-config` with no server, `--permission-mode dontAsk`, no permission prompts.
- Codex: an ephemeral thread with the permission profile of a read session: the project is read only, the network is off, the approval policy is `never`, and no MCP server, app, plugin or web search runs.
- A test calls each tool that each program has, in a triggered run of an agent with `access: work`, with an owner and a project that allow everything, and finds the machine unchanged: `triggers::real` (Claude) and `provider::codex::tests::real` (Codex). Both are `ignored`, because CI has neither program. CI checks the arguments and the thread settings with fake programs. The Codex test also fails when the list of its tools changes.

The text of a commit (subject and the start of its diff), of a ticket or of a check goes into the prompt as JSON inside `<events>`, with `<` escaped, so it cannot close the block. The system prompt says that it is data. The protection does not depend on the model obeying that: the tools and the limits are fixed before the text is read.

The answer is text for the owner. Nothing runs it. Approve and reject are records: they start no work.

## Starting

- Events of one agent in one project make one run: it starts 60 s after the first one and takes all that came. Events that come during a run make the next one. A schedule starts at once and takes what waits.
- An agent has one run at a time in a project.
- A run causes no event, because it cannot write. The other work of the same agent does not start it either: a ticket that it wrote, and the commits of a story that it carries out, with the merge that brings only them. The entries of agents in the record are no trigger.

## Schedules, sleep and a core that was off

- Times are local. A schedule runs at most once for each local date. So a clock that goes back an hour, or a zone to the west, makes no second run. A time that summer time skips runs once, an hour later. A zone to the east past the time of today runs at once.
- The thread of the triggers waits on one timer of the wall clock (`timerfd`, absolute, canceled when the clock is set), and, while a schedule is on, on changes in `/etc` for a new time zone. So a computer that slept past a start runs it when it wakes. With no trigger due, nothing wakes the core.
- **Missed schedule:** the newest slot runs once when it is less than 12 h old. Older slots never run: a morning report of yesterday is of no use, and several at once would spend the limit of the day. The agent keeps a note that says so.
- **Missed commits, checks and tickets:** the ones found when the core is back make one run for each agent, when they are less than 12 h old (the time of the commit, the check or the ticket). Older ones stay in the activity record and start nothing, for the same reason. The note says so. A try looks at the project as it is now.
- A commit that the core sees move while it runs counts as new, whatever its date.

## Limits

| Limit | Default | When reached |
|---|---|---|
| Starts in a local day, for each agent over all its projects. A try counts. | 6 | state `daily_limit`, a note; the events are dropped, and a try is refused |
| Cost of one run (Claude) | 0.50 USD | run state `cost_limit` |
| Tokens of one run (Codex) | the limit of the agent, else 400,000 | run state `cost_limit` |
| Time of one run | 10 min | run state `time_limit` |
| Usage limit of the provider account, with a known end | - | state `usage_limit`; the events are dropped with a note |

`triggers.limits` sets them: 0 to 100 starts, 0.01 to 20 USD, 20,000 to 10,000,000 tokens, 1 to 60 min.

A run that failed or hit a limit can give no cost. Its cost is then null.

## Results and Needs you

A run is stored with its reasons, times, state, answer or message, cost and tokens. The states are `running`, `done`, `nothing`, `failed`, `cost_limit`, `time_limit` and `stopped`.

- An answer of the single word `NOTHING` is the state `nothing`: no entry in the record, not in Needs you. It stays in `triggers.runs` with its cost.
- `done`, `failed` and a limit make an entry of type `agent` in the activity record, which opens `{kind: "run", id}`.
- `triggers.needs_you` lists the `done`, `failed` and limit runs with no mark, newest first. `triggers.mark {id, mark}` sets `seen`, `approved` or `rejected`, and the run leaves the list. Approve and reject are for `done`. A try is marked `seen`, because the owner reads it at once.
- The event `triggers.run {run}` comes when a run starts, ends or gets a mark, on the topic `triggers`. A client shows an alert only for a run that needs the owner.

## Protocol

`triggers.list`, `set`, `switch`, `limits`, `try`, `stop`, `runs`, `needs_you`, `mark`, and the event `triggers.run`. A change of a switch, a trigger or a limit sends `data.changed` with the kind `triggers`. `triggers.list` gives, for each agent of each project that has a trigger: each trigger with its words, on or off and the next start; the limits; the starts of today; the state with one sentence; the note; and the last run. `triggers.try` replies when the run ends; `triggers.stop` ends it from another request.

## CLI

`agentsi triggers` lists. `on` and `off` set the switch for all, or with an agent its triggers (`--trigger <n>` for one). `try <agent>`, `runs`, `limits <agent>` and `mark <run>` do the rest.

## Storage

Migration 8 adds `trigger_on`, `trigger_limits`, `trigger_events`, `trigger_runs` and `trigger_state`. They are in the database, so the daily backup holds them. A delete of a project removes its rows. A project keeps its newest 500 runs, and no run that waits for the owner is dropped.

## Not in this unit

A screen (U2) and the drawing of Needs you (N1). A proposal that starts a story (R4-10: "approval starts a story worktree") comes with the permissions of unit C2. The logs of a failed check.

## Acceptance criteria

1. A schedule, a commit on the watched branch, a check with the wanted result and a ticket that opens each start a run, with no new poll.
2. No tool of Claude or of Codex changes anything in a triggered run, and the text of an event changes no argument of it.
3. A trigger starts nothing until it is on, and the switch for all stops each one.
4. The limits of starts, cost or tokens and time hold, and the state or the run says which one was reached.
5. A try runs once with the same limits, gives the result and the cost, and counts.
6. A result is stored with its reasons, cost and time and goes to the record. `NOTHING` makes no entry and is not in Needs you. Other results are in Needs you until a mark.
7. Events in a short time make one run. The work of an agent starts no run of it. A missed schedule runs once when it is less than 12 h old.
8. A change of the time zone or of summer time makes no double run and no lost run. A core at rest waits on one timer.
9. A schema 4 database gets the new tables and keeps each row.
10. The CLI lists, turns on and off, tries and shows the last runs, and a backup holds the triggers.
