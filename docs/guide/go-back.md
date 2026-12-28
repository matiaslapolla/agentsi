# Go back to the previous version

An update can change the form of your data. Before that, AgentSI writes a complete backup and checks it. With that backup, you can go back to the version that you had.

[Back to the guide](README.md)

## What you lose

Read this first. The old version sees your data as it was at the moment of the update.

- **You lose all the work since the update:** chats, meetings, decisions, tickets, stories, the memory of the agents, each project that you added and each setting that you changed.
- **Your open terminals end**, because the core stops.
- **You keep** your repos, branches, worktrees and voice models. AgentSI did not put them in the database.

The steps delete nothing, and the data of the newer version stays. So you can change your mind.

You do not need this page to repair one mistake. A daily backup of the same version is enough: see [Backups](README.md#backups).

## Steps

You need the tarball of the previous version. If you do not have the one of version 0.2.0, build it from its tag: in a clone of the repo, run `git switch --detach v0.2.0`, then `make dist-portable`. This needs Docker, and the tarball is then in `dist/`. Unpack it.

Do all the steps in one terminal that is not a terminal of AgentSI.

1. Close the AgentSI window, and each Claude Code session that uses the AgentSI plugin. A session can start the core again.
2. Stop the pill and the core:

   ```sh
   systemctl --user stop agentsi-pill agentsi-core
   pkill -x agentsi-pill
   pkill -x agentsi-core
   ```

   A message that a program or a service does not exist is not a problem.
3. Install the previous version now, before you change the data. Go into the folder of its tarball, and run:

   ```sh
   ./install.sh
   ```

   Then put back the plugin of that version, in the same folder:

   ```sh
   claude plugin marketplace remove agentsi
   claude plugin marketplace add ./
   claude plugin install agentsi@agentsi
   ```
4. Make sure that no core runs. This command must print nothing. If it prints a number, wait 10 seconds and run it again. If the number stays, do step 2 again.

   ```sh
   pgrep -x agentsi-core
   ```
5. Find where the data of each version is:

   ```sh
   (cd && cd "$(head -n 1 "${XDG_CONFIG_HOME:-$HOME/.config}/agentsi/home")" && pwd -P)
   cd "${XDG_DATA_HOME:-$HOME/.local/share}/agentsi/data" && pwd -P
   ```

   If the file `~/.config/agentsi/home` starts with `~`, the first command prints an error. Then write your home folder in place of `~`, and run `cd <that folder> && pwd -P`.

   The first line is the folder of version 0.2.0 and older. The second line is the folder of version 0.3.0 and newer.

   - **You go back to 0.2.0 or older, and the two lines are different.** The update copied your data to the second folder and did not change the first one. So the old version finds its data as it was. Go to step 9.
   - **In each other case**, the two versions use the second folder. Do the steps 6 to 9. If there is no file `~/.config/agentsi/home`, this is your case too.
6. List the backups from before an update:

   ```sh
   ls backups/agentsi-schema-*
   ```

   The name gives the old form of the data and the date of the update, in UTC: `agentsi-schema-4-2026-12-28.db`. Version 0.2.0 needs the form 4. Use the one with the date of the update that you undo. If one date has more than one file, the highest number at the end is the newest. If AgentSI named a backup in a message, use that one.
7. Write the name without `agentsi-` and `.db` into a variable, and check it. This is an example:

   ```sh
   old=schema-4-2026-12-28
   ls "backups/agentsi-$old.db"
   ```

   The last command must print the name. If it prints an error, correct the name before you go on.
8. Move the new data away, and put the backup in its place:

   ```sh
   mkdir newer-data
   mv agentsi.db* newer-data/
   cp "backups/agentsi-$old.db" agentsi.db
   ```

   If `mkdir` says that the folder exists, use another name in the first two lines. Leave the file `agentsi.config.json` where it is: version 0.2.0 reads it, and the newer version did not change it.
9. Start the core and the pill, then open AgentSI. Your projects and your meetings from before the update are there.

   ```sh
   systemctl --user start agentsi-core agentsi-pill
   ```

Version 0.2.0 also reads its old settings files in `~/.config/agentsi`. The newer version did not change them, so they hold the settings from before the update.

## If the database is damaged

When AgentSI says that the database file is damaged, it names the newest good backup. This can be a daily backup, such as `agentsi-2026-12-27.db`. You lose the work since the date of that backup.

Do the steps 1, 2, 4 and 5, then the steps 7 to 9. The version stays. In step 7, a daily backup has only a date: `old=2026-12-27`.

## If you change your mind

Do the steps 1, 2, 4 and 5 again. Then do what fits your case in step 5.

**The two folders are different:** install the newer version again. It goes on with its own data. It does not take the work that you did with the old version, and it says so. To take that work and leave the data of the newer version, rename the second folder first. Then the newer version copies the first folder again.

**Both versions use the second folder:** put the new data back, then install the newer version again.

```sh
mkdir older-data
mv agentsi.db* older-data/
mv newer-data/* .
```

If you only install the newer version again and move nothing, AgentSI updates the old data one more time. It makes a new backup first, and the first backup stays.

When you are sure, you can delete `newer-data`, the backups from before the update, and the old folder. AgentSI never deletes them.
