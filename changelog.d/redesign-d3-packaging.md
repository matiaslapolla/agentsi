Changed

- **One command installs AgentSI**: the programs, the services, the desktop entry and the Claude Code plugin. It lists what it will change and asks. Run it again to update. The README has the command.
- An install of version 0.2.0 updates in place. Its service files and desktop entry, which held your home folder, are replaced. Its plugin from a local folder is replaced by the plugin from GitHub. The script does not restart a core that runs, so your open terminals stay.
- The install now starts the services. `--no-enable` only installs them.
- The plugin comes from GitHub, at the version of the programs, so Claude Code needs `git`. A global role that you added in your data folder is used by AgentSI, and the plugin does not list it as a subagent.
- A file that AgentSI did not write, or that you changed, stays as it is.
- `agentsi-uninstall` removes AgentSI, keeps your data and says where it is.
