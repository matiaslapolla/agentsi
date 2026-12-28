Removed

- **The way back from each item of this list is version 0.2.0**, with the steps of the guide page "Go back to the previous version". Nothing here deletes your data.
- **The front desk.** Chats replace it, and "Decisions" and "Needs you" have what waits. Its conversations stay.
- **The panes, the second sidebar, the top bar, zones for pages, pinned terminals, favorites, folders, groups, labels and colors.** The one sidebar shows each terminal, and "Move up" and "Move down" set the order of the projects. What you saved stays in the database, and nothing reads it.
- **The screens Setup, Roles, Memory and Alerts.** "Add a project", "Agents" and "Needs you" replace them. Your briefs, agents and stories stay.
- **The switches of Settings, Features, and the choice of where the terminals show.** Each page is always there: in "Details", in the menu of the project and in the search. Your choices stay in the database, and nothing reads them.
- **SSH hosts.** Use the AgentSI of the other machine there. The data of a host stays on that host, and `hosts.toml` stays on the disk. `agentsi-core connect` is gone too.
- **The import from Postgres.** Nothing replaces it. If you still have data in Postgres, import it before this update, with `agentsi-core import-postgres <url>` of version 0.2.0 (tag `v0.2.0`). AgentSI changes nothing in Postgres.
- **The marks of priorities** (Accept, Change, Reject and New) and `agentsi mark`. Approve or reject the decisions: agents learn from that now. The old marks stay in the database.
- **The audio call of a meeting**, with `agentsi render` and `agentsi meet --audio`. Play takes its place. The files of your old calls stay, and "Audio of calls" in Settings, Data deletes them when you want the space.
- **Voice mode**, with its key, `agentsi voice` and `/agentsi:voice`. Talk replaces it in the terminals of the app. Nothing replaces it for a Claude Code session outside the app. Your transcripts stay.
- **The edit of the settings files, of `agentsi.config.json` and of `~/.config/agentsi/home` by hand, and the option `--data-root` of `install.sh`.** Settings and `agentsi settings` replace the files. For another disk, stop AgentSI, move the data folder and set `XDG_DATA_HOME`. The files stay.
- **The settings Density and Corners, and the font of the app.** The new design has one of each. Your choices stay in the old file.
- **The pages that an agent wrote as HTML.** An agent now shows tables, charts, plans and other parts of the app. An old page shows its source as text.
- **The git commits in the data folder.** The daily backup replaces them. The history of your folder stays, and you can still commit by hand.
- **The old web app and command line program in TypeScript.** The desktop app and `agentsi` replace them and read the same data.
- **The timer `agentsi-backup.timer`.** The core makes the daily backup. A timer that you installed still works. To remove it, run `systemctl --user disable --now agentsi-backup.timer`.
- **The variable `AGENTSI_PLUGIN_DIR`.** `agentsi agents edit <agent> --for-all --prompt <file>` replaces it. Your files stay.
