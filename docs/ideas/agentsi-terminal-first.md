# AgentSI terminal first

**Status:** shaped · **Date:** 2026-12-04 · **AI level:** Level 0, no AI

## Idea
AgentSI becomes a fast terminal manager per product, closer to Superlogical Rex. It shows the subagents of each terminal, and the owner reaches tickets and meetings in one click. Every other feature moves to its own page, off by default.

## Problem
- **Who:** the owner.
- **Today:** elements overlap or cut, some settings do not apply, panes do not group, the pane bar and the tab bar both take room, and no subagent is visible.

## Data it reads
Terminals and their OSC 7501 status records, Claude Code hooks, `layout.json`, settings, tickets and meeting minutes.

## AI level
Level 0: layout, rendering and data that exists.

## Pass/fail check
The brief passes when the acceptance criteria of every spec below are met.

## Decisions (grilling of 2026-12-04)
1. Priorities, in order: terminals, layout, UI, tickets, meetings. One spec for each, done in sequence.
2. Desk, Git, voice, setup wizard, roles, memory, hosts and guide each get a page and a toggle in Settings, off by default. The palette opens each page always.
3. Each spec repairs the settings and overlaps of its area.
4. Terminal navigation shows as a sidebar or a top bar, never both. Sidebar is the default.
5. Products, Files, Alerts, Agents, Meetings and Tickets are panes. A pane moves to the left, right or bottom column, resizes, and stacks with other panes as tabs. Items in a pane group into collapsible folders.
6. Pinned terminals show in one global section, from any product.
7. `layout.json` goes to version 4. The app backs up the old file and starts from the default layout.
8. Subagents show as a tree of OSC 7501 records: a badge in the navigation, the detail in the Agents pane. Only Claude Code hooks in this work.
9. UI is proven by golden screenshots (3 window sizes × 2 themes) and an owner check.

## Specs, in order
1. `docs/specs/agentsi-terminal-speed.md`
2. `docs/specs/agentsi-layout-v4.md`, then `docs/specs/agentsi-pinned-and-pages.md` (pinned terminals and the feature pages)
3. `docs/specs/agentsi-subagent-tree.md`
4. `docs/specs/agentsi-ui-goldens.md`
5. `docs/specs/agentsi-tickets-pane.md`
6. `docs/specs/agentsi-meetings-pane.md`

## Conditions to stop
- The terminal benches of spec 1 cannot reach 80 % of Ghostty throughput by 2027-01-15: stop and write an ADR on the renderer.
- Layout v4 costs more than 2 weeks of work: cut the bottom column.

## Next step
Execute the plan of spec 1, `docs/plans/agentsi-terminal-speed.md`. The build flow changes before that (owner, 2026-12-04).
