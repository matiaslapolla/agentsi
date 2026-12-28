-- Many conversations for each project, in place of the one desk conversation.
-- Spec: docs/specs/redesign-c1-threads.md.

create table threads (
  -- The creation order. An explicit key, because the search refers to it and a VACUUM can
  -- change an implicit one.
  n integer primary key,
  id text not null unique,
  product text not null,
  -- The agent in charge.
  agent text not null,
  -- Null until the first message gives it.
  title text,
  created_at text not null,
  -- The last message. A note of the core does not count.
  updated_at text not null,
  archived_at text,
  -- The conversation, and its message, where the owner named this agent.
  parent text,
  parent_seq integer,
  -- What the owner chose for this conversation. It counts only while the agent runs on the
  -- provider `model_for`.
  model text,
  effort text,
  model_for text check (model_for in ('claude','codex')),
  -- The text and the attachments that the owner has not sent.
  draft text not null default '{}' check (json_valid(draft))
);
create index threads_product_idx on threads (product, updated_at desc);

-- Each agent that answers in a conversation. The one in charge is the first. A meeting adds
-- more.
create table thread_agents (
  thread text not null,
  agent text not null,
  -- The id that `agentsi mcp` gives, so the core finds the conversation and the agent.
  session text not null unique,
  provider text not null check (provider in ('claude','codex')),
  -- The id with which the provider goes on. Null: the provider does not know this conversation.
  provider_session text,
  primary key (thread, agent)
);

create table thread_items (
  id integer primary key,
  thread text not null,
  seq integer not null,
  -- The `seq` of the owner message that this item belongs to.
  turn integer,
  -- No check: a later version adds kinds, and this one shows them as text.
  kind text not null,
  -- Who wrote it. Null for the owner and for the core.
  agent text,
  provider text,
  model text,
  body text not null check (json_valid(body)),
  -- The output of a step. It is long, so a page of the history leaves it out.
  output text,
  -- For a note: 1 when the agent got it.
  sent integer not null default 0 check (sent in (0, 1)),
  at text not null,
  unique (thread, seq)
);
create index thread_items_note_idx on thread_items (at) where kind = 'note';
-- A start of the core looks for the steps that a crash left open.
create index thread_items_open_idx on thread_items (id)
  where kind = 'step' and json_extract(body, '$.status') = 'running';

-- The messages that wait for the end of a run.
create table thread_queue (
  id integer primary key autoincrement,
  thread text not null,
  position integer not null,
  body text not null check (json_valid(body)),
  at text not null
);
create index thread_queue_thread_idx on thread_queue (thread, position);

create table thread_images (
  id text primary key,
  thread text not null,
  name text not null,
  mime text not null,
  bytes blob not null,
  at text not null
);
create index thread_images_thread_idx on thread_images (thread);

create virtual table threads_fts using fts5(
  title,
  content='threads', content_rowid='n',
  tokenize='unicode61 remove_diacritics 2'
);
create trigger threads_fts_insert after insert on threads begin
  insert into threads_fts (rowid, title) values (new.n, new.title);
end;
create trigger threads_fts_delete after delete on threads begin
  insert into threads_fts (threads_fts, rowid, title) values ('delete', old.n, old.title);
end;
create trigger threads_fts_update after update of title on threads begin
  insert into threads_fts (threads_fts, rowid, title) values ('delete', old.n, old.title);
  insert into threads_fts (rowid, title) values (new.n, new.title);
end;

create view thread_messages as
  select id, json_extract(body, '$.text') as text from thread_items
  where kind in ('owner','reply');
create virtual table thread_messages_fts using fts5(
  text,
  content='thread_messages', content_rowid='id',
  tokenize='unicode61 remove_diacritics 2'
);
create trigger thread_items_fts_insert after insert on thread_items
when new.kind in ('owner','reply') begin
  insert into thread_messages_fts (rowid, text) values (new.id, json_extract(new.body, '$.text'));
end;
create trigger thread_items_fts_delete after delete on thread_items
when old.kind in ('owner','reply') begin
  insert into thread_messages_fts (thread_messages_fts, rowid, text)
    values ('delete', old.id, json_extract(old.body, '$.text'));
end;
create trigger thread_items_fts_update after update of body on thread_items
when new.kind in ('owner','reply') begin
  insert into thread_messages_fts (thread_messages_fts, rowid, text)
    values ('delete', old.id, json_extract(old.body, '$.text'));
  insert into thread_messages_fts (rowid, text) values (new.id, json_extract(new.body, '$.text'));
end;

-- The desk conversation of each project becomes its first conversation. The front desk was
-- always the agent `pm`.
insert into threads (id, product, agent, created_at, updated_at, model, effort, model_for)
  select s.session, s.product, 'pm', s.created_at,
    coalesce((select max(i.at) from desk_items i where i.product = s.product), s.created_at),
    s.desk_model, s.desk_effort,
    case when s.desk_model is not null or s.desk_effort is not null then 'claude' end
  from desk_sessions s order by s.created_at, s.product;
insert into thread_agents (thread, agent, session, provider, provider_session)
  select session, 'pm', session, provider, thread from desk_sessions;
-- Items with no session. No version writes them, and no row may get lost.
insert into threads (id, product, agent, created_at, updated_at)
  select lower(hex(randomblob(16))), product, 'pm', min(at), max(at) from desk_items
  where product not in (select product from desk_sessions) group by product;
insert into thread_agents (thread, agent, session, provider)
  select id, 'pm', id, 'claude' from threads
  where id not in (select thread from thread_agents);

-- Every answer of a session on Claude came from Claude. One that runs on Codex now can have
-- older answers of Claude, and no row says which ones, so its provider stays unknown.
insert into thread_items (thread, seq, turn, kind, agent, provider, body, sent, at)
  select t.id, i.seq,
    max(case when i.kind = 'owner' then i.seq end) over (partition by i.product order by i.seq),
    i.kind,
    case when i.kind not in ('owner','note') then 'pm' end,
    case when i.kind not in ('owner','note') and a.provider = 'claude' then 'claude' end,
    i.body, i.sent, i.at
  from desk_items i
    join threads t on t.product = i.product
    join thread_agents a on a.thread = t.id
  order by i.product, i.seq;

update threads set title = (
  select case when length(line) > 60 then rtrim(substr(line, 1, 59)) || '…' else line end
  from (
    select trim(substr(text, 1, instr(text || char(10), char(10)) - 1)) as line
    from (
      select trim(json_extract(i.body, '$.text'), char(10) || char(13) || char(9) || ' ') as text
      from thread_items i where i.thread = threads.id and i.kind = 'owner' order by i.seq limit 1
    )
  ) where line <> ''
);

drop table desk_items;
drop table desk_sessions;
