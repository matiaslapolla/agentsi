# One place and one database for all the data

**Status:** approved 2026-12-28 · **Source:** decisions datos-1, datos-2 and datos-3 of `docs/research/redesign-0.3/decisions.md`, R1-2 to R1-5, R8 · **Records:** ADR 0010, which changes ADR 0003 and ADR 0006

## Problem

The data folder was where the file `~/.config/agentsi/home` said, often inside a checkout of the code. The registry, 12 settings files, the voices, the lexicon, the role files and the transcripts were files next to the database or in the config folder. No backup had all of them. Each program read the files by itself. An absolute path in the registry broke when a repo moved.

## Goal

- One data folder that the program computes, and one database with all that the owner typed or chose.
- The first start brings the data of version 0.2.0, and a fault at any moment loses nothing.
- One way to read and change a setting, for the app, the pill and the CLI.
- A moved repo says "folder not found", and one call puts it right.
- One backup file is enough.

## Non-goals

- A new screen, also for the relink. A later unit draws it on the calls of this one.
- A way to put a backup back from the app. The guide has the steps.
- The delete of the old folder. The owner does that.

## Design

### The place (`crates/agentsi-store/src/paths.rs`)

`$XDG_DATA_HOME/agentsi/data`, else `~/.local/share/agentsi/data`. `AGENTSI_HOME` replaces it for a test and must name a folder that exists. The core makes the folder with mode 0700.

### The move (`crates/agentsi-store/src/relocate.rs`)

It runs at the first use of the data, under the lock `move.lock`, which also covers the upgrade of the database and the import of the files. A second process waits.

1. Read the folder name in the old `home` file. No file means a first install. The same folder as the new place means that there is nothing to move.
2. Stop if an older core has the old database open. The check reads the lock of SQLite and writes nothing.
3. Copy the bytes of `agentsi.db` and its log into `.move/`. SQLite never opens a file of the old folder, because a connection writes files next to the database.
4. Check that the old files did not change during the copy, and that the copy passes `integrity_check`.
5. Make the new database from that copy with the backup API. Check it again, and compare the row count of each table.
6. Copy the audio of the calls.
7. Write `moved.json`, give the database its name, and complete `moved.json`. The name comes last, so a stop before it leaves the old folder in use. The next start removes `.move/` and begins again.
8. The upgrade of `redesign-b3-safe-update.md` runs on the new database: a checked backup, then the migration.

`moved.json` keeps the size and the time of the old database. A later start that sees another size or time says that an older version changed the old folder. It never joins the two.

| What the start finds | What it does |
|---|---|
| An older core on the old folder, or on the same folder | Stops, and says to close AgentSI and restart the core |
| No old folder, an unreadable one, or one with no data | Stops, and says to connect the disk, to give the permission, or to delete the file `home` for a start with no data |
| A damaged old database | Stops, and names the newest good backup |
| No space or no permission in the new place | Stops, and says how much space it needs |
| Data in the new place and in the old folder, and no record of a move | Stops, names both, and says how to choose |
| No data here, and data in the folder of the last start (another `XDG_DATA_HOME`) | Stops, names both, and says how to choose. `$XDG_STATE_HOME/agentsi/data-folder` has the folder of the last start |
| A record of a move and no database | Stops, and names the newest good backup. It does not copy the old data again |

When the database is gone and its log is not, the start renames the log. SQLite would write it into the backup that the owner puts in its place.

In each of these cases nothing changes, and the app shows the words. The terminals work without the data.

### The import (`crates/agentsi-agency/src/import.rs`)

Each source has a row in `imports`: `done`, `absent` or `failed`. The core reads a source, writes its values, reads them back and compares them in one transaction. A `failed` one is tried again at each start, unless the owner chose the settings in the meantime. The lines about failed files show in the app and in `agentsi doctor`.

| Source | Goes to |
|---|---|
| `layout.json`, and `look`, `favorites`, `features`, `appearance`, `terminal`, `alerts`, `keys`, `pill`, `vocabulary`, `dictation`, `git` and `voice` `.toml` | `settings` |
| `voices.toml`, `lexicon.toml` | `settings` |
| `agentsi.config.json` | `settings` (`owner.*`), `products`, `product_folders` |
| `plugin/agents/*.md` | `role_files` |
| `voice/transcripts/*.md` | `voice_transcripts` |

A key that this version does not know goes in too. A password or a token in `git.toml` does not, and the app names the key.

Files that stay: `backups/`, `logs/`, `workspace/` with the audio, the voice models, the bind file of the dictation key, and `elevenlabs.key` on a system with no keyring. The key of ElevenLabs is a secret, so the setting `voice.elevenlabs` says only where it is. The marks in `voice/sessions/` belong to voice mode, which is gone, so nothing reads them.

Talk adds each turn to `voice_transcripts`. `voice.transcripts` and `agentsi transcript` give the text, because there is no file to open any more.

### The settings

- `agentsi-proto/src/settings.rs` lists each setting with its rule, its default and one line about it.
- `settings.get` gives the stored values of some sections. `settings.list` gives each setting with its value. `settings.set` checks all its changes and stores all of them or none. `null` brings the default back. A name can go into a value: `pill.models.keep`.
- The event `settings.changed` (topic `settings`) has the names. `voice.models`, `voice.settings` and `data.changed` with the kind `git` stay for the clients that follow only those.
- The window keeps a copy in memory (`crates/agentsi-app/src/shelf.rs`). A change applies at once, and a thread sends it to the core. If the core refuses it, the window goes back to the value of the core and the section shows why.
- At its start the window waits 200 ms for the settings. If the core has not answered, it opens with the copy of the last run, `$XDG_STATE_HOME/agentsi/window.json`, and with the old files at the first start of this version. The layout comes when the core answers.
- The pill reads its settings at each connection and at each change.

### The project folders

`product_folders` has the path from `$HOME` (absolute outside it), the remote `origin` with no user and no password, the first commit, and the place of the folder inside its repo. `registry.get` gives each folder with the state `found` or `not_found`. `registry.candidates` searches the home folder for repos with the same first commit or the same remote. `registry.relink` changes one folder after a check that the repo is the same one. Nothing else calls it.

### The migration

`0006_one_place.sql` adds the tables and drops `products.paths`. It uses nothing of `0005_activity.sql`, so the two could change places. The git watcher and the activity record read the registry from the database, and a change of the registry tells the watcher.

## Acceptance criteria

- [x] A folder of version 0.2.0 on schema 4, with rows in each table and a file of each kind, has every value in the new place after one start. The old folder and the old files have the same bytes and times.
- [x] A process that aborts at each step of the move leaves a state that the next start completes, with the old folder unchanged.
- [x] 6 processes at the same time move the data one time.
- [x] A write that fails in the new place, a missing, empty, unreadable or damaged old folder, and a new place with other data give an error with the next step, and no database in the new place.
- [x] An older core on the old folder, or on the same folder, stops the start. A change of the old folder after the move gives a notice.
- [x] A file that does not parse gives the defaults and a line with its name. The next start reads the corrected file.
- [x] No password and no token of `git.toml` or of a remote address is in the database.
- [x] `agentsi settings` lists, reads and changes the settings, and refuses a value that is not valid. The window and the pill take the change with no restart.
- [x] The choices and the defaults of the window are the ones of `agentsi settings`.
- [x] The window opens with the look of the last run when the core has not answered, and with the look of the old files at the first start.
- [x] A moved repo has the state `not_found`, its new folder is a candidate, one call relinks it, and nothing relinks it alone.
- [x] The daily backup and the backup before an upgrade have the settings, the registry and the role files.
- [x] The commands of `docs/guide/go-back.md` bring the data of the old version back, both when the data moved and when it did not. The data of the new version comes back too.
