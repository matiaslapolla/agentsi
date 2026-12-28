-- The mode of a conversation, the questions of its agent, what the owner allowed for the rest of
-- it, and its work copy. Spec: docs/specs/redesign-c2-permissions.md.

-- Every present conversation only reads.
alter table threads add column mode text not null default 'read'
  check (mode in ('read','ask','auto_edit'));

create table thread_permissions (
  id text primary key,
  thread text not null,
  -- The item of the conversation that shows it.
  seq integer not null,
  -- The request as the protocol gives it, without its state.
  body text not null check (json_valid(body)),
  state text not null check (state in ('waiting','allowed','allowed_in_chat','denied','ended')),
  at text not null
);
create index thread_permissions_waiting_idx on thread_permissions (at) where state = 'waiting';
create index thread_permissions_thread_idx on thread_permissions (thread);

create table thread_allowed (
  id integer primary key autoincrement,
  thread text not null,
  -- The exact actions, as `agentsi-agency::permit` names them.
  keys text not null check (json_valid(keys)),
  text text not null,
  at text not null,
  unique (thread, keys)
);

create table thread_work (
  thread text primary key,
  path text not null,
  branch text not null,
  -- The commit where the changes of the conversation start.
  base text not null,
  not_in_copy integer not null,
  created_at text not null
);
