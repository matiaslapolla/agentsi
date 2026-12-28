-- One concept, Agent, in place of the global roles, the overlays, the specialists and the custom
-- roles. Spec: docs/specs/redesign-a1-agents.md.
-- The rows come after this, from `agentsi-agency::agents::bring`, because the merge of the old
-- texts needs more than SQL. `role_files` and `agent_overlays` keep the old texts as they were.
-- Nothing reads them after that.

-- `product` is empty for an agent for all projects.
create table agents (
  product text not null,
  id text not null,
  template text,
  -- The present version.
  version integer not null check (version > 0),
  created_at text not null,
  archived_at text,
  -- The projects where the agent was on when the owner archived it.
  was_on text not null default '[]' check (json_valid(was_on)),
  primary key (product, id)
);

-- Each save. A row never changes.
create table agent_versions (
  product text not null,
  agent text not null,
  version integer not null check (version > 0),
  at text not null,
  author text not null check (author in ('owner','migration','template','draft','reflection')),
  note text,
  name text not null,
  purpose text not null,
  provider text not null check (provider in ('claude','codex')),
  model text,
  effort text,
  access text not null check (access in ('read','work')),
  tools text check (json_valid(tools)),
  turn_tokens integer check (turn_tokens > 0),
  triggers text not null check (json_valid(triggers)),
  prompt text not null,
  primary key (product, agent, version)
);

-- `session` is the id of the desk conversation for `agentsi mcp`. The provider that answered last
-- has its own id for it, which is the same one for Claude.
alter table desk_sessions add column provider text not null default 'claude'
  check (provider in ('claude','codex'));
alter table desk_sessions add column thread text;
-- Claude Code saves a conversation at the end of a reply.
update desk_sessions set thread = session where exists (
  select 1 from desk_items i where i.product = desk_sessions.product and i.kind = 'end'
);
