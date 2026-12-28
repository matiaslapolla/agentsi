-- The triggers of the agents: what the owner turned on, the limits, the events that wait and
-- the runs. Spec: docs/specs/redesign-t1-triggers.md.
-- `product` is the project where an agent runs. `agent_product` is the place of the agent
-- itself, empty for an agent for all projects.

-- A row is a trigger that is on. `trigger` is its JSON, so an edited trigger is off again.
create table trigger_on (
  product text not null,
  agent text not null,
  trigger text not null check (json_valid(trigger)),
  agent_product text not null,
  since_ms integer not null,
  primary key (product, agent, trigger)
);

-- A null column takes the default.
create table trigger_limits (
  agent_product text not null,
  agent text not null,
  starts integer check (starts >= 0),
  usd real check (usd > 0),
  tokens integer check (tokens > 0),
  minutes integer check (minutes > 0),
  primary key (agent_product, agent)
);

-- What can start a run, once for each key. `detail` is data from others.
create table trigger_events (
  id integer primary key autoincrement,
  product text not null,
  agent text not null,
  key text not null,
  at_ms integer not null,
  reason text not null check (json_valid(reason)),
  detail text not null,
  state text not null check (state in ('pending','used','dropped')),
  unique (product, agent, key)
);
create index trigger_events_state_idx on trigger_events (state);

create table trigger_runs (
  id integer primary key autoincrement,
  product text not null,
  agent_product text not null,
  agent text not null,
  name text not null,
  provider text not null check (provider in ('claude','codex')),
  reasons text not null check (json_valid(reasons)),
  started_ms integer not null,
  ended_ms integer,
  state text not null check (state in
    ('running','done','nothing','failed','cost_limit','time_limit','stopped')),
  answer text,
  message text,
  cost_usd real,
  tokens integer not null default 0,
  duration_ms integer not null default 0,
  mark text check (mark in ('seen','approved','rejected'))
);
create index trigger_runs_agent_idx on trigger_runs (agent_product, agent, started_ms);
create index trigger_runs_product_idx on trigger_runs (product, id);

-- The switch for all triggers, the note of each agent and the last heads of the watched
-- branches.
create table trigger_state (
  product text not null,
  key text not null,
  value text not null,
  primary key (product, key)
);
