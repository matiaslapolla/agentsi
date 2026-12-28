# Security

AgentSI runs on one machine for one person. It starts agents that read your projects, and some of them write code. Read this file before you give an agent the permission to work, before you turn a trigger on, and before you turn on Stories mode.

## Report a vulnerability

Open a private security advisory on the GitHub repo: the "Security" tab, then "Report a vulnerability". Do not open a public issue for a vulnerability. This is a personal project, so there is no promised response time.

## Threat model

- You are trusted, and so is each program that you start by yourself. A program that runs with your user can do all that you can do, also with AgentSI.
- Not trusted: each text that a model reads. A file of a repo, a commit, an issue, a pull request, the result of a check, a web page or an answer of a model can hold a prompt injection: words that make a model do something that you did not ask for.
- So the protection never depends on a model that obeys. The tools, the sandbox and your yes set the limits.
- Another user of the same machine is out of the core: the socket is in a folder that only you can open, and the core refuses a connection of another user.

The models run at Anthropic (Claude Code) or at OpenAI (Codex, Experimental). What an agent reads goes to that company.

## Chats

A chat has the mode Read, Ask or Auto-edit. A new chat and a new agent only read. You give an agent the permission to work.

What protects you:

- **Read** changes nothing. Claude has no tool that writes or runs a command. Codex can run commands, in a sandbox that cannot write and has no network.
- **Ask** and **Auto-edit** write only in a work copy, on a branch of its own. Your folder changes only when you press Apply and say yes to the changes that you saw. If the files changed after that, Apply refuses.
- Each command asks, except a short list of commands that only read files of the work copy. In Ask, each file asks too. In Auto-edit, a delete, a move and a change of a file that other programs obey ask, such as `.claude/`, `.vscode/` or `.envrc`.
- The card shows the command or the diff that AgentSI received. Characters that a screen does not show appear as their code. A card with more lines than its area says so. The words of the agent are a quote.
- "Allow in this chat" covers the exact command in the same folder, or the exact file. It is only for commands inside the sandbox. A delete, a merge, a push and each command with `git` ask each time.
- A command in the sandbox writes only in the work copy and in temporary folders. It has no network and no way to the socket of AgentSI. It cannot read the usual places of logins, and it does not get variables whose name says that they hold a key or a token.
- AgentSI runs no hook and no program that the work copy names when it looks at the changes.

What does not protect you:

- A yes to a command that **can leave the sandbox** gives it all your rights. Read such a card with care.
- The Claude sandbox can read most of your disk, also your other projects. The masks cover known places of logins, not each secret file. What a command prints goes to the model.
- A chat can read a file such as `.env` in the project when it is not in a mask. Keep no secret in a project folder that you give to an agent.
- After Apply, the code is yours. A test, a build script or a package file that an agent changed runs with your rights when you run it. Read the changes first.
- The tools of `agentsi mcp` in a chat only read, but they read the minutes, the tickets and the memory of each project.

## Agents that start by themselves

A trigger starts an agent on a schedule, a commit, a check or a ticket. Each trigger is off until you turn it on for a project.

What protects you:

- Such a run only reads, also when the agent has the permission to work. It has no web search, no network tool and no server of tools.
- An agent has 6 starts a day by default, one run at a time in a project, 10 minutes, and a limit of cost (Claude) or of tokens (Codex).
- The text of a commit, a ticket or a check cannot turn a trigger on, change an agent or change the limits.
- "All triggers" off stops what waits and what runs. A try that you started goes on.

What does not protect you:

- The text can still change what the agent says. Check a proposal before you act on it.
- Do not use a commit trigger as a security check. The author of a commit can write the commit so that an agent does not look at it.

## Agents, memory and meetings

- A model can draft an agent. The draft can only read, and its triggers are off. Nothing is saved until you save it.
- A model can propose a change of a prompt. It takes effect only after your yes, and it cannot change the permission, the tools or the triggers.
- In a meeting, agents only read. A decision is a record: approving it starts nothing.
- A meeting can write to the memory of an agent with no question. A prompt injection can reach later answers in this way. You can see and delete each item, and turn the learning of an agent off.

## Story sessions

A story session writes code with no question for each step, so it is the largest risk. Risk for a user: medium.

What protects you:

- The session writes into a git worktree on a `story/*` branch. Only your Accept merges, after you review the diff.
- The file tools refuse each path outside the worktree. Commands run in a sandbox with no network. A session does not start without the sandbox.
- With Claude, a deny list blocks git, `gh`, network tools, deploy and publish commands, `WebFetch` and `WebSearch`.
- The tests and the gates run in bubblewrap: a read-only root, a writable worktree only, a private `/tmp`, no network, and no variables whose name says that they hold a key.
- The run fails when a session or a test changes the `.git` file, leaves files in `.claude/` or `.worktrees/`, or makes another git repository in the worktree that git does not ignore.
- With Claude, each session has a limit of cost, USD 5 by default. With Codex it is a limit of tokens.

What does not protect you:

- The sandbox hides the usual places of logins, such as `~/.ssh`, `~/.config` and `~/.claude`. It can read other files, such as `~/.npmrc` and your other projects. It cannot send them out, but a session can copy what it reads into the diff. Read every diff before you accept.
- The install of the dependencies runs outside any sandbox, with network, before the first session. It runs the install scripts of the project from the base commit. This is the same trust as an install that you do by hand.
- The test and gate commands run through `sh -c`. You write them.

## What the app shows

- No text of an agent runs code. Images in it do not load. Only web and mail links open, and only after a press.
- A file of an agent shows only from inside the project.
- A link of a repo to a file outside it is not read into the search or into a meeting.
- A diff shows hidden characters as their code. A long diff is cut, and the app says so.
- A path in a terminal opens in your `$EDITOR` after a press. Your editor can have settings that a file changes.

## Secrets and data

- All data is in `~/.local/share/agentsi/data`, which only you can open. It is not encrypted. The backups have the same data.
- A chat is stored with what its commands printed. If a command prints a secret, it is in the database and in the backups.
- **ElevenLabs** is off by default. When it is on, the text that AgentSI speaks leaves the machine. The key is in the keyring of the system, or in a file with mode 0600 when there is no keyring. It is not in the database, a backup, a log or an error.
- **GitHub**: AgentSI runs your `gh` to read pull requests and checks. It never sees the token, and it writes nothing there. A switch in Settings turns it off.
- AgentSI removes the user and the password from the address of a remote before it stores it. A token in the path of the address stays.
- Settings can name programs: your shell, and git settings such as a credential helper.

## The core and the command line

- The core trusts each program of your user that reaches its socket. This is not a border between your own programs.
- An agent that you start in a terminal, such as `claude`, has the rights that you give it there. It can run `agentsi`, and so decide for you.
- While the plugin is on, a hook asks before `git push`, `gh pr create`, and the `agentsi` commands that decide, run a story, change a setting or give a right. It asks also when you allowed all of `agentsi`. If `agentsi` is not on the `PATH` of Claude Code, the hook does nothing.
- The hook is a question, not a border: a script file passes it.

## Install and update

- The install command checks the SHA-256 of the package. The sum comes from the same release, so it finds a broken download, and not a release that an attacker replaced.
- The installer says what it changes and asks first. It replaces no file that it did not write.
- A release is built on GitHub from a tag. The job that builds cannot publish.
