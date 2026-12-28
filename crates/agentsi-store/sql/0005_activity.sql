-- The activity record of each project, and what the core keeps to record a thing once.
-- Spec: docs/specs/redesign-l1-activity.md.

create table activity (
  id integer primary key autoincrement,
  product text not null,
  at text not null,
  type text not null,
  key text not null,
  actor text,
  actor_kind text check (actor_kind in ('agent','person')),
  text text not null,
  state text,
  ref text not null check (json_valid(ref)),
  unique (product, key)
);
create index activity_product_at_idx on activity (product, at desc, id desc);

-- `product` is empty for a value of the whole machine.
create table activity_state (
  product text not null,
  key text not null,
  value text not null,
  primary key (product, key)
);
