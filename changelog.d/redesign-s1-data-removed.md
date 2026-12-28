Removed

- **The file `~/.config/agentsi/home` and the option `--data-root` of `install.sh`.** The data has one place now. AgentSI reads the file once to find your old data, and leaves it there. For another disk, stop AgentSI, move the folder and set `XDG_DATA_HOME`. Version 0.2.0 still uses the file if you go back.
- **The edit of the settings files and of `agentsi.config.json` by hand.** The Settings screen, the Setup screen and `agentsi settings` replace it. Your values are in the database, and the old files stay. Version 0.2.0 still reads them if you go back.
- The copy of the registry in the backups folder. The registry is in the backup of the database. The copies that you have stay until the daily backups of their date go.
