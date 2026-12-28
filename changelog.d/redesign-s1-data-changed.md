Changed

- **All the data is now in one folder:** `~/.local/share/agentsi/data`, or `$XDG_DATA_HOME/agentsi/data`. If your data is in another folder, the first start copies it, checks the copy, and only then uses it. AgentSI never changes or deletes the old folder, and the section "Data" of the Settings says where it is. Close AgentSI and each Claude Code session that uses it before the update. If an older AgentSI still runs, the new one says so and waits.
- **The settings are in the database, not in files.** The first start reads each old file once: the files in `~/.config/agentsi`, and `agentsi.config.json`, `voices.toml`, `lexicon.toml`, the role files and the transcripts in the data folder. The files stay as they are, and a later edit of them has no effect. If a file cannot be read, the app names it and uses the default.
- A folder of a product is saved from your home folder, with the git remote and the first commit of its repo. So AgentSI can find a repo again after you move it.
- To go back to version 0.2.0, read "Go back to the previous version" in the guide. The old version finds its data and its files as they were before the update.
