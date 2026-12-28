-- One place for all the data: the settings, the registry, the role files and the voice text
-- move from files into the database. Spec: docs/specs/redesign-s1-data.md.
-- The rows of the old files come after this, from `agentsi-agency::import`.

-- One setting: `<section>.<name>`, where the section is the name of the old file.
create table settings (
  key text primary key check (key glob '?*.?*'),
  value text not null check (json_valid(value)),
  updated_at text not null
);

-- The old files that the program looked at. A `failed` one is tried again at the next start.
create table imports (
  source text primary key,
  path text not null,
  state text not null check (state in ('done','absent','failed')),
  note text,
  at text not null
);

-- A product with no roster is not in the registry: only its rows remain.
alter table products add column position integer;
alter table products add column roster text check (json_valid(roster));
alter table products add column stories text check (json_valid(stories));
-- The keys of an old registry entry that this program does not know.
alter table products add column extra text check (json_valid(extra));

-- A folder of a product. `path` is relative to $HOME, or absolute for a folder outside it.
create table product_folders (
  product text not null,
  position integer not null,
  path text not null,
  -- What finds the repo again after a move: the remote `origin` with no user and no password,
  -- the first commit, and the place of the folder in its repo.
  remote text,
  root_commit text,
  inside text,
  primary key (product, position)
);
-- The paths are absolute here. The import makes them relative, because SQL does not know $HOME.
insert into product_folders (product, position, path)
  select p.id, j.key, j.value from products p, json_each(p.paths) j
  where json_type(p.paths) = 'array' and j.type = 'text';
alter table products drop column paths;

create table role_files (
  name text primary key,
  body text not null,
  updated_at text not null
);

-- A Claude Code session outside the app with voice mode on. `touched_at` is in Unix seconds.
create table voice_sessions (
  id text primary key,
  touched_at integer not null
);

create table voice_transcripts (
  session text primary key,
  body text not null,
  updated_at integer not null
);
