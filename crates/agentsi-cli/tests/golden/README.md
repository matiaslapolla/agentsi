# Golden tests of the CLI

`cargo test -p agentsi-cli --test golden` runs each case of `cases.tsv` with the Rust CLI on a fixed database. It compares the output with the file `<case>.golden` of this folder.

It also runs the MCP sessions of `mcp-cases.tsv` (`agentsi mcp` on stdio) and compares the `documents` table that the Rust indexer left with `documents.golden`.

The TypeScript CLI of version 0.2.0 wrote these files on the same data. They prove that the Rust CLI kept its output. That CLI and its script `make-golden.sh` are gone (tag `v0.2.0`). Since then, a change of the output is a change of the golden file by hand. See "Change a golden file".

## Row files

A `fresh` case with `rows` in the fifth column of `cases.tsv` also has a `<case>.rows` file. The test reads the rows from `agentsi.db` with `support.rs::sqlite_rows` and compares. A command that fails has a rows file too: it must leave the rows as they were.

The rows are the tables `minutes` (id and `data`), `priorities`, `decisions` and `archive_records`. `support.rs::rows_text` sorts the keys and prints the JSON. It has one normalization of time. A `decided_at` after 2026-10-31 was set by the run and prints as `<NOW>`. Fixture dates are all before that day.

The rows check leaves `documents` out. `knowledge.index` refreshes the minutes documents, not a mark.

An argument in double quotes keeps its spaces in `cases.tsv`.

`backup`, `voice` and `web` have no golden case. `tests/ops.rs` holds their expected text. The backup test restores the file and compares the rows of each table with the source.

A case with `reflect-rows` in the fifth column has a `.rows` file of another shape. It holds the tables `memory`, `reflections` and `decisions`, and under `overlays` the agents that belong to one product, each with its present prompt and its author. It also holds the counts of the tables that a reflection must not touch. `support.rs::reflect_sqlite_rows` reads it. `@reflect-rows` prints the same text in the middle of a case.

## What a file holds

```
exit: <exit code>
--- stdout
<stdout>
--- stderr
<stderr>
```

The text has one more newline after each part. The output passes through `normalize` in `support.rs`.

## The data

All data is synthetic. The repo will be public.

- `fixture/root/` is the data root: the old registry `agentsi.config.json` and three global role files. The core imports them at its first start.
- `fixture/repos/` holds the folders of the products. `alpha` has no git repo and rich data. `beta` is a git repo with docs, a journal and three commits, and thin data. The three commits get dates 3, 2 and 1 minutes before the fixed git date, so "the last commit" has no tie. `gamma` is an archived product.
- `fixture/data.sql` is the database. It loads into SQLite.
- `{{WORK}}` in the registry and in `data.sql` is the work folder of one run. `dot-claude/` becomes `.claude/` in the work folder, because the repo ignores `.claude/`.

`support.rs::prepare` builds the work folder: it copies the fixture, fills `{{WORK}}`, makes the git repo of `beta` and loads `data.sql` into `root/agentsi.db`.

## Change a golden file

1. Change the program.
2. Run `AGENTSI_GOLDEN_NEW=1 cargo test -p agentsi-cli --test golden`. It writes `<case>.golden.new` and `<case>.rows.new` next to the golden files.
3. Compare each new file with the old one. Only the lines that you want to change may differ.
4. Copy the changed files over the old ones, and delete the `.new` files.

A golden file that the program wrote proves only that the output did not change later. So read it, and check that it holds what the command should print.

`agentsi index` and `agentsi desk` write the index, so their cases come after the shared cases in `cases.tsv`. The MCP sessions of `mcp-cases.tsv` run after them. All cases run with `TZ=UTC`, because the MCP text prints local times.

## Cases that write

A case with `fresh` in the fourth column of `cases.tsv` writes. It runs on a new work folder and a new database, with its own core. Its steps are separated by ` ;; `, and the golden file holds `## <step>` before the output of each step. A step that starts with `@` is a harness step: `@registry` prints the registry of the database in the form of the old `agentsi.config.json`, `@commits` prints the subjects of the commits of the data root, and proves that no command adds one, and `@story-branch` makes the branch of the story S001, and `@tree` prints the files under `root` and `repos` (no `.git`, no `backups`, no database, no `move.lock`).

The data root is a git repo with one commit. Each run gets a fixed git identity and a fixed git date in 2099, so each commit hash is the same in each run: `story accept` prints the hash of its merge (U23). A date in the future keeps the commits in the 14 days of the snapshot. `prepare` also runs git with `core.excludesFile=/dev/null`: `GIT_CONFIG_GLOBAL` does not turn off the default `~/.config/git/ignore`, and one that ignores `.claude/` gives `beta` other hashes.

`beta` has a stories block. `prepare` makes the commits of the branch `story/S001-filter-mail` and removes the branch, because the indexer reads each branch and the cases of other commands must not see it. The harness step `@story-branch` makes it again. `prepare` writes the hashes of these commits into `data.sql` in place of `{{BETA_MAIN}}`, `{{BETA_STORY_TESTS}}` and `{{BETA_STORY}}`. In `cases.tsv`, `{BETA_MAIN}` is the head of `main` of `beta`. No case starts a Claude session: `story new`, `suggest`, `changes` and `run` have cases only for the errors that come before the model call. `fixture/stages/` holds the stage folders of `roles apply`.

## Cases of a reflection

A reflection has no question, and its calls run at the same time. So these cases use three more steps:

- `@sql-<name>` loads `fixture/sql/<name>.sql` into the database of the run. `reflect.sql` replaces the data of `alpha` with made-up evidence. Its JSON keys are in Postgres `jsonb` order, because the order of the agents shows in the output.
- `@scenario-<name>` writes the file `claude-scenario`, which names the folder of `replies/` for the fake `claude`. With that file, the fake records each call under its key and a checksum of its system and its prompt. So two calls at the same time do not overwrite each other, and a different prompt gives another order of the calls.
- `{LAST_REFLECTION}` in a step is the id of the last reflection that is not a revert.

`decide 9` in these cases is the decision of the proposal: the fixture ends at id 8.

## What is normalized

These rules are in `support.rs`:

1. The work folder is `<WORK>`.
2. A commit line of the snapshot (`- <hash> <date> <subject>`) keeps the subject only. Git makes the hash and the date at the time of the run.
3. The seconds at the end of the index line of `desk` and `index` are `<SECONDS>`.
4. `generated_at` of the audit is `<NOW>`.
5. The date after `Last commit:` of `status` is `<DATE>`. A commit of the run has the date of the run.
6. The minutes in `indexed <n> min ago` of `status` are `<N>`. They depend on the speed of the run.
7. The id of a reflection is `r-<STAMP>`, and a time after 2026-10-31 is `<NOW>`. In a run with an `@sql-` step, each memory id of hexadecimal digits is `m-<NEW>`. The fixture ids of `reflect.sql` have a letter that is not hexadecimal, so they stay. A run with no `@sql-` step keeps each id, because a new id can look like `m-0001`.
8. The checksum in the name of a call of a reflection goes away. The calls keep the order that it gave.

The MCP golden files pass through `mcp_golden`. It sorts the answers by id and sorts the keys. It also removes the snippet line of each search hit, because the golden files come from another search engine. It replaces the 12-character hash of a commit ref, and the time after `updated=`.

`documents.golden` holds one JSON object for each row, sorted. The hash and the date of a commit, and the time of a file, are replaced, because they come from the run. The golden test fails when the indexer leaves another title, body, scope or ref.

Nothing else is normalized. The dates in the data are fixed. The objective that is overdue has the due date 2020-01-01, so it stays overdue.

## Add a command

1. Add the cases to `cases.tsv`: `name<TAB>cwd<TAB>arguments`. The `cwd` is `alpha`, `beta` or `outside`. `{WORK}` in an argument is the work folder.
2. Add the rows that the command reads to `fixture/data.sql`.
3. Write the new files as "Change a golden file" says. Read each one. Check that it holds what the command should print, and not an error.
4. If a field changes at each run, fix it in the data. Add a rule to `normalize` only if you cannot, and write it in the list above.
