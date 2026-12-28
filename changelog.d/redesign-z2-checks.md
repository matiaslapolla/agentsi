Security

- A story run fails when a session or a test makes another git repository in the worktree that git does not ignore. Before, git could read the settings of that repository outside the sandbox. Update if you use Stories mode.
- The tests of a story do not get variables of your session that hold a key or a token. They also cannot read the logins of git, Docker, Kubernetes and other tools in your home folder.
- A link in a repo to a file outside the repo is not read into the search and the meetings any more.
- Hidden characters in the diff of a story and in the git screen show as their code.
- A press on a path in a terminal cannot give a command to vim any more. A `file://` link in a terminal does not open.
- The plugin asks before an `agentsi` command that decides for you or runs a story, also when you allowed all `agentsi` commands.
- A story whose changes do not load shows the reason and cannot be accepted.
