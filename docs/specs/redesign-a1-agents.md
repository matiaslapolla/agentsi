# Agents: one concept, with versions, on Claude or Codex

**Status:** approved 2026-12-28 · **Source:** decisions agentes-1, agentes-2 and agentes-3 of `docs/research/redesign-0.3/decisions.md`, R4-1 to R4-7, R5-3 · **Builds on:** `redesign-b4-provider.md`, `redesign-s1-data.md`, `redesign-b3-safe-update.md` · **Changes:** `agentsi-roles.md`, `agentsi-desktop-global-roles.md`

## Problem

A role had three layers: a global file, an overlay of a product, and a custom role. The owner had to know them to change a prompt, no change could be undone, and only Claude could run a role.

## Goal

- One concept, the agent, that the owner creates, edits, duplicates, archives and restores, for one project or for all.
- Each present role becomes an agent, and the model gets the same prompt and memory as before.
- An agent runs on Claude or on OpenAI Codex (Experimental).
- Each save is a version, and any version can come back.
- A protocol that the screen of unit U2 can use with no more work in the core.

## Non-goals

- The new screen (unit U2). The present screens of roles stay and work.
- An agent that starts by itself (unit T1). The triggers are stored, and nothing reads them.
- The owner's edit of a memory item, and a switch for the learning of one agent.
- Codex in a terminal pane, and a permission question in a conversation (unit C2).

## Design

### Storage (`crates/agentsi-store/sql/0007_agents.sql`)

- `agents`: `product` (empty: for all projects), `id`, `template`, `version`, `created_at`, `archived_at`, `was_on`.
- `agent_versions`: one row for each save, with `at`, `author`, `note` and the whole content. No code changes or deletes a row, except a delete of all the data of a product or of everything.
- "Clear role learning" keeps the agents. A delete of the product deletes them.
- `products.roster` stays: it says where an agent is on, and in which order. An archive takes the agent out of it, and `was_on` keeps where it was, with its line of the brief.
- The memory stays in `memory`, by product and agent id. An agent for all projects has a memory in each project.
- A voice stays in the settings, by agent id. It is not a part of a version. Two agents with one id share it.
- `desk_sessions` also keeps the provider and the id of its conversation.

An agent of a project hides the one for all with the same id in that project. It holds its whole prompt, so a later change of the agent for all does not reach it.

### Migration (`crates/agentsi-agency/src/agents/bring.rs`)

SQL adds the tables. The source `agents` of `imports` fills them, after the sources of the role files, under the rules of `redesign-s1-data.md`: one transaction, read back and compared, and tried again at the next start when it fails.

| Before | After |
|---|---|
| A file of a global or general role | An agent for all projects |
| An overlay, also of a specialist | An agent of the project, with the assembled prompt |
| A custom role | An agent of the project |
| A role of the roster with no file | The agent for all projects from the template |
| An overlay that extends a role that is gone, or with a bad id | An archived agent with its text, and one line in the import report |
| A role file that cannot be read | The agent from the template, tried again until the file reads. Nothing that the owner saved is replaced |
| Roster, model, effort, memory, voice | The same values |
| A prompt proposal that waits | It stays valid if its text did not change |

A later run, after a file that could not be read, deletes nothing. It adds what is new, and saves a new version only of an agent that nobody saved since.

The rows of `role_files` and `agent_overlays` stay as they were. Nothing reads them after the migration. The backup before the migration and the daily backup hold all the tables.

A first install gets the five templates as agents for all projects. They are off until a project turns them on.

### Provider of an agent (`crates/agentsi-agency/src/provider/`)

Meeting, ask, reflection, story and front desk call `Provider`. The provider comes from the agent, and nothing falls back to the other one. Setup has no agent yet, so its draft runs on Claude.

| | Claude | OpenAI Codex (Experimental) |
|---|---|---|
| Limit of an answer | USD, as before | Tokens, input included: 400,000, or 20,000 to 10,000,000 from the agent |
| Limit of a story session | USD, as before | 4,000,000 tokens |
| Reads | The tools of the agent, as before | A permission profile: the project and the system folders. A call with no tools runs in an empty folder |
| Writes | Story worktree | Story worktree, with no question |
| Cost | USD | Null, with the tokens |
| Web search, code graph | As before | No |

- A meeting, a reflection and a story check each program that they need before the first paid call.
- A replay of a reflection counts the whole limit of a call that gives no cost.
- The front desk that changes its provider starts a new conversation there, with a new id, and says so. The model and effort of the settings of the desk are for Claude only.
- A state is `unknown`, `ready`, `missing`, `signed_out`, `outdated`, `usage_limit` or `failed`, with one sentence that says what to do. The core keeps the last one, a run that fails or works changes it, and only `agents.providers` starts the programs for it.

### Permissions

`read` is the default. `work` also lets an agent write an approved story in its worktree. A migrated agent has `work`, because each role could own a story. A draft and a new agent have `read`.

### Protocol (`crates/agentsi-proto/src/agents_api.rs`)

| Method | For |
|---|---|
| `agents.list`, `agents.get` | The agents with the state of their provider, where they are on, and their memory |
| `agents.templates` | The five contents to start from |
| `agents.providers` | State, models, efforts and default limit. `recheck` asks again |
| `agents.create`, `agents.update`, `agents.duplicate` | A save. `update` needs `base_version`; another present version is `conflict` |
| `agents.archive`, `agents.restore`, `agents.enable` | `pm` cannot go from a project that uses it, nor the last agent that is on |
| `agents.versions`, `agents.revert` | Each version with its text. A revert is a new version |
| `agents.draft`, `agents.try` | One paid call each. Nothing is saved. The answer has the cost |

Each write sends `data.changed` with the kind `roles`. A new state of a provider sends the kind `providers`. Show `provider.name` as it is: it has the word Experimental.

`roles.*` and `role.general.*` stay for the present screens and for setup. They read and write the same rows: a write is a version, and a reset or a delete is an archive. A text with `extends` keeps the shared part of the prompt as the agent has it, also after an edit of the owner.

### CLI

`agentsi agents` replaces `agentsi roles`. The old command gives the same output and one line on stderr with the new name. `draft --json` gives a file that `try --draft` and `new --draft` take.

### Hook

The deadline and the end of the hook set one flag, and the first of them writes the line of the log. Unit U4 found the same fault, and its fix stays.

## Limits

- The runner of a story runs the tests itself, because Codex cannot read a tool that is outside the worktree and the system folders.
- An owner who reads the words "overlay" and "role" in the present screens reads old names until unit U2.

## Acceptance criteria

- [ ] The owner creates, edits, duplicates, archives and restores an agent, for one project and for all, on the protocol and on the CLI.
- [ ] After the migration each kind of role gives the same prompt and memory, from a schema 4 database and from the present one (`crates/agentsi-agency/tests/agents_migration.rs`).
- [ ] A migration that fails keeps the old rows, and the next start tries again and replaces nothing that the owner saved.
- [ ] The daily backup holds the agents and their versions.
- [ ] Meeting, ask, reflection, story and front desk run on the provider of the agent. An agent on Claude gives the same arguments and the same output as before.
- [ ] Each answer that offers Codex has the word Experimental.
- [ ] A Codex answer stops at its limit of tokens and cannot read a file outside its profile.
- [ ] A provider that is missing, signed out or too old gives a state with a sentence for each agent, and no other provider runs.
- [ ] A draft and a try save nothing and give their cost.
- [ ] Each save and each approved prompt proposal makes a version, and a version comes back as a new one.
- [ ] `agentsi roles` works and names `agentsi agents`.
- [ ] The hook writes one line when the core does not answer.
- [ ] The present screens of roles build and work.
