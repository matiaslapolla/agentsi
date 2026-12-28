Removed

- SSH hosts. AgentSI now shows the products of this device only. The other hosts and their products leave the sidebar, Settings has no Hosts section, and `agentsi-core connect` is gone. In their place, work on another machine in the AgentSI of that machine.
- Your data and settings stay. Each host keeps its own data on that host. `hosts.toml` stays on disk and is not read. A saved layout, look file or favorites file that names a host still opens: the app skips the host entries and keeps your local ones. The first save of the layout drops the host panes from `layout.json`. The host entries in `look.toml` and `favorites.toml` stay in the files.
- To go back, install version 0.2.0 (tag `v0.2.0`). It reads `hosts.toml` again.
