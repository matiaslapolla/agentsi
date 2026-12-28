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

You need the tarball of the previous version. Do all the steps in one terminal that is not a terminal of AgentSI.

1. Close the AgentSI window, and each Claude Code session that uses the AgentSI plugin. A session can start the core again.
2. Stop the pill and the core:

   ```sh
   systemctl --user stop agentsi-pill agentsi-core
   pkill -x agentsi-pill
   pkill -x agentsi-core
   ```

   A message that a program or a service does not exist is not a problem.
3. Install the previous version now, before you move the data. Go into the folder of its tarball, and run:

   ```sh
   ./install.sh
   ```

   Then put back the plugin of that version, in the same folder:

   ```sh
   claude plugin marketplace remove agentsi
   claude plugin marketplace add ./
   claude plugin install agentsi@agentsi
   ```
4. Go into the folder of your data:

   ```sh
   cd && cd "$(head -n 1 "${XDG_CONFIG_HOME:-$HOME/.config}/agentsi/home")"
   ls agentsi.db
   ```

   The last command must print `agentsi.db`. If you set `AGENTSI_HOME`, go into that folder.
5. List the backups from before an update:

   ```sh
   ls backups/agentsi-schema-*
   ```

   The name gives the old form of the data and the date of the update, in UTC: `agentsi-schema-4-2026-12-28.db`. Use the one with the date of the update that you undo. If one date has more than one file, the highest number at the end is the newest. If AgentSI named a backup in a message, use that one.
6. Write the name without `agentsi-` and `.db` into a variable, and check it. This is an example:

   ```sh
   old=schema-4-2026-12-28
   ls "backups/agentsi-$old.db" "backups/agentsi.config-$old.json"
   ```

   The last command must print both names. If it prints an error, correct the name before you go on.
7. Make sure that no core runs. This command must print nothing. If it prints a number, wait 10 seconds and run it again. If the number stays, do step 2 again.

   ```sh
   pgrep -x agentsi-core
   ```
8. Move the new data away, and put the backup in its place:

   ```sh
   mkdir newer-data
   mv agentsi.db* agentsi.config.json newer-data/
   cp "backups/agentsi-$old.db" agentsi.db
   cp "backups/agentsi.config-$old.json" agentsi.config.json
   ```

   If `mkdir` says that the folder exists, use another name in the first two lines.
9. Start the core and the pill, then open AgentSI. Your products and your meetings from before the update are there.

   ```sh
   systemctl --user start agentsi-core agentsi-pill
   ```

## If the database is damaged

When AgentSI says that the database file is damaged, it names the newest good backup. This can be a daily backup, such as `agentsi-2026-12-27.db`. You lose the work since the date of that backup.

Do the steps above without step 3, because the version stays. In step 6, a daily backup has only a date: `old=2026-12-27`.

## If you change your mind

1. Do the steps 1, 2, 4 and 7 again.
2. Put the new data back:

   ```sh
   mkdir older-data
   mv agentsi.db* agentsi.config.json older-data/
   mv newer-data/* .
   ```
3. Install the newer version again.

If you only install the newer version again and move nothing, AgentSI updates the old data one more time. It makes a new backup first, and the first backup stays.

When you are sure, you can delete `newer-data` and the backups from before the update. AgentSI never deletes them.
