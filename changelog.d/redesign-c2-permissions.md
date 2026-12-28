Added

- An agent can change files from a conversation. Each conversation has a mode: Read, Ask or Auto-edit. Read is the default. In Ask and Auto-edit the agent works in a copy of the project, and your folder changes only when you apply the changes. The screens for this come in a later part of 0.3.0.
- An agent asks before a command, a delete or another action that needs you. You see the exact command or the diff, and answer Allow, Allow in this chat or Deny. A question stays when you close the window. A merge, a push and a delete always ask.
- You can see what a conversation changed, apply it to your branch or discard it. A conflict changes nothing in your folder and names the files.
- AgentSI says when a project has a manifest and no lockfile, with the missing file and the command that creates it, because the tests of a story can fail without it.
- AgentSI lists the sessions of Claude Code and Codex that you started in a terminal, for each project, and continues a copy of one in a terminal.
