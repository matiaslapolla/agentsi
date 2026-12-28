Changed

- A story session works in `~/.local/state/agentsi/worktrees/`, and not in `.worktrees/` of your repo. Only the branch stays in the repo, and `.worktrees/` in `.gitignore` is not necessary any more. A worktree that you have now stays where it is and still works.
