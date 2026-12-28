# Plan: the 0.3 redesign on cloud agents

The decisions are in `docs/research/redesign-0.3/decisions.md`. Each unit is one branch and one PR from one cloud session. The coordinator opens the PR, reviews it, waits for green CI and merges it. Units of one wave run in parallel.

| Unit | Decisions | Branch | After |
|---|---|---|---|
| B1 release base | rel-1, rel-8 (tests), rel-2 (0.2.0 entry, fragments) | `redesign/b1-release-base` | – |
| B2 GPUI upgrade | ui-1 | `redesign/b2-gpui` | – |
| B3 safe update | rel-5 | `redesign/b3-safe-update` | – |
| B4 provider and Codex | agentes-2, first part | `redesign/b4-provider` | – |
| B5 cost and prompt | agentes-5 | `redesign/b5-cost-prompt` | – |
| B6 palettes | ui-2, research | `redesign/b6-palettes` | – |
| D1 old code | rel-3, rel-4, red-2, datos-4, Node hook of reu-5 | `redesign/d1-old-code` | B1 |
| D2 SSH hosts | red-1 | `redesign/d2-hosts` | B2 |
| D3 packaging | datos-6, rel-6, rel-8 (workflow) | `redesign/d3-packaging` | D1 |
| K1 kit | ui-2 to ui-5 | `redesign/k1-kit` | B2 |
| V1 voice engine | reu-3, reu-4, reu-5, core and pill part | `redesign/v1-voice` | D1 |
| S1 data | datos-1, datos-2, datos-3 | `redesign/s1-data` | B3, D1, D2 |
| L1 activity | vivo-1, vivo-2, core part | `redesign/l1-activity` | D2 |
| A1 agents | agentes-1, agentes-2 (Claude), agentes-3, core part | `redesign/a1-agents` | S1, B4, B5 |
| C1 threads | chat-1, chat-2, core part | `redesign/c1-threads` | A1 |
| C2 permissions | datos-5, chat-3, chat-4, core part | `redesign/c2-permissions` | C1 |
| M1 meetings | reu-1, reu-2, core part | `redesign/m1-meetings` | C1 |
| T1 triggers | agentes-4 | `redesign/t1-triggers` | A1, L1 |
| N1 shell | nav-1 to nav-3, nav-6, nav-7, vivo-3, chat-1 | `redesign/n1-shell` | K1, C1, L1 |
| U1 chat screen | chat-2, chat-3, info-1 to info-3, reu-1, reu-3 | `redesign/u1-chat` | N1, C2, M1 |
| U2 agents screen | agentes-1 to agentes-4, learning of reu-2 | `redesign/u2-agents` | N1, T1 |
| U3 project | nav-4, nav-5, chat-4, view of vivo-1, vivo-2 | `redesign/u3-project` | N1 |
| U4 settings | ElevenLabs of reu-4, voice, appearance | `redesign/u4-settings` | N1, V1 |
| U5 detail | git, files, ticket, story, minutes on the new kit | `redesign/u5-detail` | N1 |
| Z1 close | delete the old kit, guide, images, "What's new", changelog | `redesign/z1-close` | all |
| Z2 checks | upgrade test on a copy, security review, speed | `redesign/z2-checks` | Z1 |

**Stop rule:** if B2 or B4 fails, the coordinator tells the owner before the units that need it start.

## Each unit

1. Read the decisions, the reports they name, and the code. The code is the truth.
2. If the unit is not a deletion, write `docs/specs/redesign-<unit>.md` in the format of the other specs, with `## Acceptance criteria`.
3. Work in small commits. `main` must build and the app must work after the merge.
4. Add `changelog.d/<branch-slug>.md`. Do not edit `CHANGELOG.md`.
5. Run fmt, clippy with `-D warnings`, the workspace tests and the doctests.
6. Review the diff with a fresh context, and fix what it finds.
7. Rebase on `main`, run the checks again if `main` moved, and push the branch.
