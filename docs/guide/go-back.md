# Go back to the previous version

An update can change the form of your data. Before that, AgentSI writes a complete backup and checks it. With that backup, you can go back to the version that you had.

[Back to the guide](README.md)

## What you lose

Read this first. The backup is your data at the moment of the update.

- **You lose all the work since the update:** meetings, decisions, tickets, stories, conversations, role memory and each product that you added.
- **Your open terminals end**, because the core stops.
- **You keep** your repos, branches and worktrees, the audio of the calls and the voice models. AgentSI did not put them in the database.

The steps move the new data to a folder of its own and delete nothing. So you can change your mind.

You do not need this page to repair one mistake. A daily backup of the same version is enough: see [Backups](README.md#backups).

## Steps

You need the tarball of the previous version. Do the steps in one terminal that is not a terminal of AgentSI.

1. Close the AgentSI window.
2. Stop the pill and the core:

   ```sh
   systemctl --user stop agentsi-pill agentsi-core
   pkill -x agentsi-pill
   pkill -x agentsi-core
   ```

   A message that a program or a service does not exist is not a problem.
3. Make sure that no core runs. This command must print nothing. If it prints a number, wait 10 seconds and run it again.

   ```sh
   pgrep -x agentsi-core
   ```
4. Go into the folder of your data:

   ```sh
   cd "$(head -n 1 ~/.config/agentsi/home)"
   ```

   If you set `AGENTSI_HOME`, go into that folder.
5. List the backups from before an update:

   ```sh
   ls backups/agentsi-schema-*
   ```

   The name gives the old form of the data and the date of the update: `agentsi-schema-4-2026-12-28.db`. Use the one with the date of the update that you undo. If one date has more than one file, the highest number at the end is the newest.
6. Write the name without `agentsi-schema-` and `.db` into a variable. This is an example:

   ```sh
   old=4-2026-12-28
   ```
7. Move the new data away, and put the backup in its place:

   ```sh
   mkdir newer-data
   mv agentsi.db* agentsi.config.json newer-data/
   cp "backups/agentsi-schema-$old.db" agentsi.db
   cp "backups/agentsi.config-schema-$old.json" agentsi.config.json
   ```

   If `mkdir` says that the folder exists, use another name in the first two lines.
8. Install the previous version: go into the folder of its tarball, and run `./install.sh --enable`.
9. Open AgentSI. Your products and your meetings from before the update are there.

## If you change your mind

1. Do the steps 1 to 4 again.
2. Put the new data back:

   ```sh
   mkdir older-data
   mv agentsi.db* agentsi.config.json older-data/
   mv newer-data/* .
   ```
3. Install the newer version again.

If you only install the newer version again and move nothing, AgentSI updates the old data one more time. It makes a new backup first, and the first backup stays.

When you are sure, you can delete `newer-data` and the backups from before the update. AgentSI never deletes them.
