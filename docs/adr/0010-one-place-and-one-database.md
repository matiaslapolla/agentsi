# All the data lives in one folder, and all the configuration in the database

**Status:** accepted 2026-12-28 · Changes ADR 0003 and ADR 0006 · **Source:** decisions datos-1, datos-2 and datos-3

## Context

ADR 0006 put the rows in `agentsi.db` and left the registry as a file. The settings were 12 more files in the config folder, and the voices, the lexicon, the role files and the transcripts were files in the data folder. The data folder was where a file named `home` said, on many machines inside a checkout of the code.

So an owner had data in two or three places. The daily backup held the database and the registry only. The role files that the owner changed had the git commits of the data folder as their only history, and those commits are gone (decision datos-4). Each program read the files by itself, so a change in one did not reach the others. The absolute paths of the registry broke with a new home folder or a moved repo.

## Decision

- The data is in `$XDG_DATA_HOME/agentsi/data`, by default `~/.local/share/agentsi/data`. The program computes the path and no file names it. `AGENTSI_HOME` replaces it for a test.
- `agentsi.db` holds all the configuration: the settings, the voices, the lexicon, the registry, the role files and the transcripts of Talk.
- Files that stay: the backups, the logs, the voice models, the audio of the calls, what another program reads, such as the bind file of Hyprland, and the ElevenLabs key of a system with no keyring.
- Only the core reads and writes the settings. The app, the pill and `agentsi settings` use `settings.get`, `settings.set` and `settings.list`, and hear of a change by the event `settings.changed`.
- A setting is one row: the key `<section>.<name>` and a JSON value. One list in `agentsi-proto` has each key, its rule and its default, and each program uses it.
- A folder of a product is a path from the home folder, with the git remote and the first commit of its repo. A folder outside the home folder stays absolute.
- A secret does not go into the database: no password and no token of a git setting or of a remote address.
- The old folder and the old files are read once. The program never changes or deletes them.

## What this changes in the earlier records

- **ADR 0003:** "The registry, audio and backups stay as files" now holds only for the audio and the backups. The data folder is not in the code repo.
- **ADR 0006:** the registry is no longer a file, and the data root is no longer a choice. The rest stands: one SQLite file, and only the core opens it.

## Consequences

- One backup file holds all that the owner typed or chose. The audio of the calls is not in it.
- A change by one program shows in the others with no restart.
- An owner cannot edit a setting in a text editor. `agentsi settings` takes that place and checks each value. Comments in an old file stay in that file only.
- The window opens before the core has the settings. It takes a copy of the last run from `$XDG_STATE_HOME/agentsi/window.json`. The copy can be deleted, and nothing else reads it.
- A program of version 0.2.0 on the old folder writes data that this version does not take. The core stops while such a program runs, and it says later that the old folder changed.
- An owner who wants the data on another disk stops the core, moves the folder and then sets `XDG_DATA_HOME`, or makes the folder a link. The file `$XDG_STATE_HOME/agentsi/data-folder` has the folder of the last start. A start in another folder with no data stops, so a new value of the variable never hides the data.
- Rejected: one file per section with a watcher, which keeps two writers for one value. A move of the old folder, because a crash or a bug in it would touch the only copy. A `home` file with the new path, because one more place could be wrong.
