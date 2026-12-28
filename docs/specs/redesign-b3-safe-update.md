# Safe update

**Status:** approved 2026-12-28 · **Source:** decision rel-5 of `docs/research/redesign-0.3/decisions.md`, R8-10, R8-12 and R8-13

## Problem

A new program migrates the database at the first open, with no backup. An older program then refuses the file and names no way back. After an update with the app open, the old core keeps running, and nothing says so.

## Goal

- No migration without a complete and checked backup, which no pruning deletes.
- A crash at any moment leaves a database that opens.
- An error says what happened, that nothing changed, and what to do.
- The app says when the core has another version, and offers to restart it.
- The guide has the exact steps back.

## Non-goals

- A command or a button that goes back. The guide has the steps.
- A migration down.
- The version check in the CLI and in the pill.

## Design

### The upgrade (`crates/agentsi-store/src/upgrade.rs`)

`db::migrate` runs it for each file. An empty new file gets no backup.

1. Read `user_version`. A newer file is refused. A current file needs nothing.
2. Take the write lock (`begin immediate`), and wait up to 5 minutes for it. Read the version again: another process can have done the work.
3. Copy the database with the online backup API, from a second connection, to a temporary name in `backups/`. Turn off the WAL mode of the copy, so it is one file.
4. Check the copy: `integrity_check`, the schema version, and the row count of each table against the source.
5. Sync the copy and the copy of the registry, and give them their names. The database goes last.
6. Run all the migrations in the transaction that holds the lock, then commit.

The names are `backups/agentsi-schema-<version>-<UTC date>.db` and `backups/agentsi.config-schema-<version>-<UTC date>.json`. The pruning reads only `agentsi-<date>.db`, also in the older programs. A second upgrade on one date with other data adds `-2`. With the same data as an earlier backup of that schema, on any date, it uses that one.

`data.clear` keeps these backups, also for "Backups" and "Everything". The screen says so.

### Errors

- `Error::TooNew` names the newest backup with a schema that the program knows and that passes `integrity_check`. The check opens the backup as immutable, so it writes nothing next to it.
- `Error::Blocked` has the reason and the next step: free space, permission, a damaged file, a busy database, or a failed migration.
- The core keeps such an error until it restarts, because each new try copies the whole database. Each method that needs the store then gives the same words.

### The app

- `Link` keeps the version of `core.hello`. The notices of the sidebar show both versions when they are not equal, and the button "Restart core…".
- The button also shows when the products were not read, because a new core tries again.
- The button opens the present question. It gives the number of terminals that end, and "Keep the core running" is the first choice.

## Acceptance criteria

- [x] A schema 4 file with a row in each table and a schema 1 file get a backup with the same rows, then the new schema.
- [x] A failed backup or a damaged source gives no migration and an unchanged file, and the error says what to do.
- [x] 40 daily backups with `keep` 1 leave the backup of the upgrade.
- [x] A process that aborts in the copy, before the check, after the rename, in the migration or after the commit leaves a file that opens with all its rows. The next start ends the upgrade.
- [x] 6 processes that open one file at the same time migrate it once and make one backup.
- [x] An older program says that the data is newer, and names the backup.
- [x] A core of another version shows a note, and its button asks before the restart and gives the number of terminals.
- [x] `docs/guide/go-back.md` says what is lost before the steps, and the Guide screen shows it.
