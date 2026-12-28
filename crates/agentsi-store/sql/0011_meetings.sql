-- A meeting in a conversation, the agent of each decision, and what an agent learned as the
-- owner sees it. Spec: docs/specs/redesign-m1-meetings.md.

-- The agent that proposed the decision. Null: nothing says it.
alter table decisions add column agent text;
-- Why the owner approved or rejected it.
alter table decisions add column reason text;

-- The old minutes say it with the priorities that a decision links. When these name one agent,
-- that agent proposed it.
update decisions set agent = (
  select case when count(*) > 0 and count(p.owner_role) = count(*)
      and min(p.owner_role) = max(p.owner_role) and min(p.owner_role) <> ''
    then min(p.owner_role) end
  from minutes m
    join json_each(m.data, '$.decisions') d
    join json_each(case d.type when 'object' then d.value else '{}' end, '$.priorities') l
    left join priorities p on p.minutes_id = m.id and p.idx = l.value
  where m.id = decisions.minutes_id
    and d.key = (select count(*) from decisions b
      where b.minutes_id = decisions.minutes_id and b.id < decisions.id)
    and case d.type when 'object' then json_extract(d.value, '$.text') end = decisions.text
) where kind = 'minutes' and minutes_id is not null;

-- A verdict that waits for the end of its delay, so an undo costs nothing.
create table decision_delays (
  decision integer primary key,
  status text not null check (status in ('approved','rejected')),
  reason text,
  due_at text not null
);

-- The conversation of a meeting, and its owner message there. Null for a meeting of the CLI.
alter table minutes add column thread text;
alter table minutes add column turn integer;

-- A row: the owner turned the learning of this agent off in this project.
create table learning_off (
  product text not null,
  agent text not null,
  at text not null,
  primary key (product, agent)
);

-- What a lesson of a reflection comes from.
create table memory_evidence (
  product text not null,
  agent text not null,
  item text not null,
  -- The minutes, or the reflection that the owner took back.
  ref text not null,
  kind text not null,
  detail text not null,
  decision integer
);
create index memory_evidence_item_idx on memory_evidence (product, agent, item);

-- Each edit and each delete of an item. The old text also stops a later reflection from
-- learning it again.
create table memory_changes (
  id integer primary key autoincrement,
  product text not null,
  agent text not null,
  item text not null,
  action text not null check (action in ('edited','deleted')),
  before text not null,
  after text,
  source text not null,
  author text not null,
  at text not null
);
create index memory_changes_agent_idx on memory_changes (product, agent, id);

-- A start of the core looks for a meeting that a crash left.
create index thread_items_meeting_idx on thread_items (thread, seq) where kind = 'meeting';

-- The search of the conversations also finds the answers and the cards of a meeting.
drop trigger thread_items_fts_insert;
drop trigger thread_items_fts_delete;
drop trigger thread_items_fts_update;
drop view thread_messages;
create view thread_messages as
  select id, json_extract(body, '$.text') as text from thread_items
  where kind in ('owner','reply','answer','card');
create trigger thread_items_fts_insert after insert on thread_items
when new.kind in ('owner','reply','answer','card') begin
  insert into thread_messages_fts (rowid, text) values (new.id, json_extract(new.body, '$.text'));
end;
create trigger thread_items_fts_delete after delete on thread_items
when old.kind in ('owner','reply','answer','card') begin
  insert into thread_messages_fts (thread_messages_fts, rowid, text)
    values ('delete', old.id, json_extract(old.body, '$.text'));
end;
create trigger thread_items_fts_update after update of body on thread_items
when new.kind in ('owner','reply','answer','card') begin
  insert into thread_messages_fts (thread_messages_fts, rowid, text)
    values ('delete', old.id, json_extract(old.body, '$.text'));
  insert into thread_messages_fts (rowid, text) values (new.id, json_extract(new.body, '$.text'));
end;
