# AgentSI, a guide

*AgentSI · Guide to the desktop app*

AgentSI is a Linux app for your own projects. You chat with agents that read a project, you run terminals in it, and you approve each decision and each change.

**Contents**

- [What AgentSI is](#what-agentsi-is)
- [Install and start](#install-and-start)
- [The first project](#the-first-project)
- [The window](#the-window)
- [Chats and permissions](#chats-and-permissions)
- [Terminals](#terminals)
- [Agents and triggers](#agents-and-triggers)
- [Meetings and decisions](#meetings-and-decisions)
- [Tickets and stories](#tickets-and-stories)
- [Activity and GitHub](#activity-and-github)
- [Voice](#voice)
- [Settings](#settings)
- [Keys](#keys)
- [Data and backups](#data-and-backups)
- [Go back to 0.2.0](#go-back-to-020)
- [The CLI and the Claude Code plugin](#the-cli-and-the-claude-code-plugin)

## What AgentSI is

AgentSI has agents for each of your projects. An agent has a name, a purpose and a prompt. It reads the project and answers you.

- **The agents propose. You decide.** An agent can change files only in a copy of the project. You look at the changes, and you apply them.
- **The data stays on your machine.** Chats, meetings, tickets and memory live in one SQLite file. AgentSI makes a backup each day.
- **Your own accounts do the work.** An agent runs on your Claude Code, or on OpenAI Codex (Experimental).

The app is the window that you work in. The core is a background program that owns the data, the terminals and the meetings. The pill is a small overlay that listens and speaks.

### What costs money

An agent calls a model with your account. These actions use it:

- each message that you send in a chat,
- a meeting, a question to one agent and a reflection,
- a story: its proposal, a rewrite and each story session,
- "Draft (costs money)" and "Try (costs money)" on the screen of an agent,
- a trigger that is on. It starts by itself.

Buttons that start a paid action often say so first. A chat message and a meeting start with no question.

With ElevenLabs on, each text that it speaks uses the credits of your ElevenLabs account. See [ElevenLabs](#elevenlabs).

### Where your keys go

- Claude Code and Codex keep their own sign-in. AgentSI does not copy it.
- `gh` keeps your GitHub sign-in.
- An ElevenLabs key goes into the keyring of your system, or into a file that only you can read if there is no keyring. It never goes into the database, a backup or a log.

### What is experimental or not proven

- **OpenAI Codex is experimental.** It gives no cost in dollars, only tokens.
- Parts of 0.3.0 are tested with stand-ins and not with a real account. This is true for meetings, for the permission cards with both providers, and for images and Stop in a chat.
- ElevenLabs was not tested with a real account.
- These are not proven either: the checks and pull requests with a real `gh`, "Resume a copy" with a real Claude or Codex session, a Stop that has to end and resume a session, and the install on a clean Ubuntu desktop.
- A release is for Linux on x86_64. There is no package for macOS.

## Install and start

### What you need

| Tool | Needed for |
|---|---|
| Claude Code 2.1.257 or later, signed in | chats, meetings, reflections and stories |
| `git`, with `user.name` and `user.email` | work copies and stories, and the plugin |
| `bwrap` | story sessions, and chats in the modes Ask and Auto-edit |
| `socat` | the same, when the agent runs on Claude |
| `espeak-ng` | the local voice (optional) |
| `wl-clipboard` | dictation to the clipboard (optional) |
| `gh`, signed in | pull requests, checks and open issues (optional) |
| Codex 0.180.0 or later, signed in | agents on OpenAI Codex (optional, experimental) |

On a machine with no desktop libraries, the installer names the Vulkan, sound and keyboard libraries that are missing.

### Steps

1. Run this command on Linux x86_64. It lists what it will change and asks.

   ```sh
   wget -nv -O- https://github.com/matiaslapolla/agentsi/releases/latest/download/get-agentsi.sh | sh
   ```

2. Open AgentSI from the launcher, or run `agentsi-app`.
3. Add your first project. See [The first project](#the-first-project).
4. Run `agentsi doctor`. It checks most of the tools and names what a missing tool stops. It does not check `socat`, `wl-clipboard` or Codex.

The command installs the programs in `~/.local/bin`, the systemd user services, the desktop entry and the Claude Code plugin. It changes nothing outside your home folder, and it never replaces a file that AgentSI did not write.

- To update, run the same command again. A core that runs stays the old one until you restart it. Choose "Restart the core" in the window. Your terminals end.
- After an update, "What's new" shows one time. The palette opens it again with "What's new in this version".
- To remove AgentSI and keep your data, run `agentsi-uninstall`.

To install your own build, follow [CONTRIBUTING.md](https://github.com/matiaslapolla/agentsi/blob/main/CONTRIBUTING.md), then run `make release` and `make install`.

## The first project

A project is a folder with your work, for example the repo of an app.

1. Click "Add a project". At the first start it is in the middle of the window, and later it is in the sidebar.
2. Click a repo in the list. For any other folder, choose it with "Choose a folder", or write its path.

That is all. The project is in the sidebar, and its first chat opens. AgentSI writes nothing in the folder. The list has the repos of the usual places in your home folder, such as `code`, `src`, `projects` and `Documents`. The repo that changed last is first.

A new project starts with the agents PM, Dev and QA.

"Name, folders and brief", in the menu of a project and in "Details", has the rest. All of it is optional:

- The name, and more folders. A project can have several, for example an app and its site.
- The brief: what the project is, for whom, and one to three goals. The agents get it with each question.
- Stories, with your test command and your checks. See [Stories](#stories).

When a folder moved, "Needs you" says so. The page of the project then shows where the same repo is now. Click the right place. AgentSI changes nothing before that.

### What AgentSI reads and writes in your repo

- AgentSI indexes `README`, the files of `docs/`, `CLAUDE.md`, `CONTEXT.md`, `PRODUCT.md`, `DESIGN.md`, `I18N.md`, the journal in `.claude/JOURNAL.md`, the last 90 days of `git log` and the open GitHub issues. The text goes into the database, outside your repo. A file over 200 KiB is left out.
- An agent in the mode Read changes nothing.
- A chat in the mode Ask or Auto-edit, and a story session, work in a copy in `~/.local/state/agentsi/worktrees/`. Only the branch is in your repo: `agentsi/<name of the chat>-<id>` or `story/<id>-<name>`.
- Your files change when you apply changes, accept a story, or use the Git or Files screen yourself.

The minutes and the memory never go into your repo.

## The window

The window has a sidebar at the left, one thing in the middle, and at most one detail at the right. The middle shows a chat of a project, or the terminals of a project. The detail shows a screen of the project beside it.

![The window with the sidebar at the left and a chat of the project Lumen in the middle. The reply of the agent PM shows two numbered points, and the field below has the menus for the mode, the model and the effort.](img/window.png)

*A chat of a project. The sidebar lists the chats and the terminals of the project.*

### The sidebar

- **Search** finds your chats, terminals, meetings, stories, tickets, files and commands.
- **Needs you** lists what waits for you in all projects: what is blocked, what failed, the decisions, and the work that is ready to review. A click opens the place where you answer. An item leaves when it has its answer. You can put aside something that failed with "Dismiss" in its menu.
- **Projects** lists each project with one line about what happens in it now. Under a project are its chats, the newest first, then its terminals and its archived chats.
- **Settings** is at the bottom.

An icon shows the state of a chat or a terminal: it works, it needs you, it failed or it is done. The first nine projects show their key, for example `Ctrl+1`.

A long list shows its first items and "Show more". The arrow before a project opens or closes it. The menu of a project has "Move up" and "Move down". In a narrow window the sidebar is closed, and it opens over the rest.

The keyboard is enough: `Up` and `Down` move, `Enter` opens, `Left` and `Right` close and open a project, and `Shift+F10` opens the menu of the row.

![The sidebar with the list Needs you above the projects. It has a blocked terminal, a failed chat, a decision and a story that is ready to review.](img/needs-you.png)

*"Needs you" lists what waits for you.*

### The detail

"Details" at the top of the middle lists the screens of the project. `Ctrl+Shift+D` opens the detail at its last screen, and closes it. Drag its left edge to resize it. The buttons at its top make it wide, go back to the screen before, and close it. When the window has no room for both, the detail covers the middle.

| Screen | What it shows |
|---|---|
| Activity | What happened in the project, and its checks and pull requests |
| Files | The folders and the files of the project |
| Git | Changes, history, branches and the git config |
| Decisions | The decisions that wait, a new one, and the archive |
| Tickets | The tickets and the planned stories |
| Stories | The stories and their review |
| Meetings | The running meeting, the start row and the minutes |
| Running agents | The agents that the terminals of the project started |
| Agents | The agents of the project |
| Local sessions | The sessions of Claude Code and Codex that you ran yourself |
| Name, folders and brief | The name, the folders, the brief and the Stories settings |

### The Files screen

- A name that git sees as changed, new or ignored says so with a word and a color.
- The arrows move and open or close folders, and `Enter` opens a file.
- The menu of a folder or a file has New file, New folder, Rename, Move to trash, Copy path and Reveal in system, where they apply.
- "Move to trash" asks first, and uses the trash of your system.

### The Git screen

The "Git" screen has the tabs Changes, History, Branches and Config.

- **Changes:** see the diff of a file, stage files and commit.
- **History:** the last 50 commits and the files of each one.
- **Branches:** switch, make a branch, and see the worktrees. A tree with changes does not switch.
- The header has Fetch, Pull and Push. Pull only fast-forwards. Push shows what goes out and asks first. AgentSI never forces a push.
- **Config:** the git config that AgentSI uses, for all projects or for this one. AgentSI never changes `.git/config` or `~/.gitconfig`.

With several folders, the screen uses the first one.

### Search

1. Press `Ctrl+Shift+P`, or click Search.
2. Type some words.
3. Press `Enter` on a result.

The results are in groups: projects, chats, terminals, meetings, stories, tickets, files and commands. A chat is also found by the words in its messages, and a chat in the archive too. The files are those of the open project, without what git ignores. They show from the second letter. A long group has "Show more".

![The search box with the word "retry" typed. The results are in groups: a chat, a terminal, a meeting, a story, two tickets and a file.](img/search.png)

*One search for everything in your projects.*

### Menus

A right click on an object opens a menu with its actions. `Shift+F10` opens it from the keyboard.

| Object | Some of its actions |
|---|---|
| Project | New chat, New terminal, each screen of the detail, Start a meeting, New ticket, New story, Reflect, Archive the project, Delete data |
| Chat | Open, Rename, Archive or Restore, Delete |
| Terminal | Split right, Split down, Talk to this terminal, Copy folder, Close |
| Story | Open, Review, Accept, Reject, Open a terminal in the worktree |
| Ticket | Open, Done, Drop, Promote to story, Promote to decision |

### Alerts

When an agent needs you or fails, AgentSI plays a tone. It shows a notice with "Open" if the place is not in view, and a system notification if the window is not in front. The section "Alerts" of the Settings sets the tones and the quiet hours.

### The connection

The window opens also when the core does not run, and connects again by itself. Until then a line at the top says since when there is no connection, and what you see can be old. "Try again" tries at once, and starts the core if it does not run.

When the core stops, the terminals stop with it. The window says how many.

At a start, the window shows the project, the chat, the terminals and the detail that were open the last time.

## Chats and permissions

A project has as many chats as you want. "New chat" is the plus of the project and an entry of its menu. The menu of a chat has Rename, Archive and Delete. An archived chat stays under "Archived chats", where its menu has Restore. Delete removes the messages for good, and asks first.

### Write in a chat

Write to the agent of the chat, and press `Enter`. `Shift+Enter` makes a new line. A draft stays in its chat until you send it, also after a restart.

- `@` lists the agents, the files and the tickets of the project. `@all` starts a meeting.
- `/` lists the skills.
- Paste an image, or add images and files with the plus. A file must be in the project folder. An image can be PNG, JPEG, GIF or WebP, up to 5 MB, and a message takes up to 10 images.
- In a list, `Up` and `Down` move, `Enter` or `Tab` takes the entry, and `Escape` closes it.

You can write while the agent works. The message waits above the field, where you can edit it, remove it or send it now. "Stop" or `Escape` ends the work. The chat keeps the text so far, and the next message goes on in the same session.

The menus under the field choose the model and the effort of this chat. A pick applies to the next message.

### Modes

The menu "Mode" of a chat says what its agent may do:

- **Read**: it reads files and changes nothing.
- **Ask**: it asks you before a change or a command. A command that only reads, such as `ls` or `grep`, runs without a question.
- **Auto-edit**: it edits files by itself. It asks before a command, a delete, a move, and a change to a file that programs on your computer obey.

Ask and Auto-edit need a git repo and an agent with the permission Work. If a mode is not there, the chat says why. In those modes the agent works in its own copy of the project, so your files do not change while it works. The copy does not have your uncommitted changes.

### Permission cards

When an agent asks, a card shows the exact command or the change, the warnings of AgentSI, and the words of the agent as a quote.

- "Allow" says yes once.
- "Allow in this chat" says yes to the same thing each time. It shows only where that is safe.
- "Deny" says no.

A command that you allow outside the sandbox has your own rights.

![A permission card for the command cargo test. It shows a warning, the words of the agent Dev, and the buttons Allow, Allow in this chat and Deny.](img/permission.png)

*A permission card in a chat in the mode Ask.*

### Apply the changes

When the agent changed files, a line above the message field says how many files changed in the work copy.

1. Click "Look and apply". The palette has "Show the changes of the chat" for the same screen.
2. Read the diff of each file.
3. Click "Apply" to merge the changes into the branch of your project, or "Discard" to delete the copy. Both ask first.

Nothing is pushed. The same screen lists what you allowed in this chat. "Ask again" takes one back.

![The Changes screen of a chat with two files, the diff of one of them, the buttons Discard and Apply, and the list Allowed in this chat.](img/changes.png)

*The changes of a chat, before you apply them.*

### What an agent shows

The steps of an agent fold into one line, for example "40 steps, 3 min, 2 files". Click it to see each step. While the agent works, the last 3 steps show. Errors stay in view. After 5 failed steps, the block says how many more failed.

An agent can show a question, a plan, a table, a chart, a change, a set of checks and more. The app draws them: nothing in them runs code or loads from the internet. Code has a button to copy it.

## Terminals

- `Ctrl+Shift+N` opens a terminal in the folder of the project. `Ctrl+Shift+T` opens Claude Code there.
- A project shows up to four of its terminals side by side. "Split right" and "Split down" in the menu of a terminal make room for one more.
- Drag the line between two terminals to resize them, and drag the header of one to move it.
- The other terminals of the project are in the sidebar, and a click shows one.
- When you close a terminal, its program stops, so the window asks first. "Reopen the last closed terminal" in the palette opens a new one in its place.
- When you close the window, the terminals keep running.

![Four terminals of the project Lumen side by side. They run Claude, a development server, a log and a shell.](img/terminals.png)

*Up to four terminals of one project.*

Copy with `Ctrl+Shift+C` and paste with `Ctrl+Shift+V`. A double click selects a word, a triple click a line, and a middle click pastes the selection. `Shift+PageUp` and `Shift+PageDown` scroll. `Ctrl+click` on a web address opens the browser, and on a file opens your editor.

The window takes no key that a terminal program commonly needs, so `Ctrl+K` and `Ctrl+T` reach the terminal.

The section "Terminal" of the Settings sets the text size, the line height, the colors, the cursor, the links, "Copy what you select", the history and the program of new terminals. It changes open terminals at once. The history and the program apply to new terminals. If the program does not exist, a new terminal uses `$SHELL`, else `/bin/sh`.

### Local sessions

"Local sessions" in "Details" lists the sessions of Claude Code and Codex (Experimental) that ran in the folders of the project, with their time and their branch.

- "Resume a copy" opens a copy in a terminal, and the session stays as it is.
- "Go on in the same session" continues the session itself. Close it in its own terminal first.

A session that cannot be resumed says why.

## Agents and triggers

An agent has a name, a purpose, a prompt, a model, a memory, permissions and a voice. It works for one project or for all of them. PM, Dev, QA, Scout and Social are templates that you can start from.

"Agents" in "Details" lists the agents of the project and the agents for all projects.

1. Click "New agent".
2. Start from a template, or write one sentence and press "Draft (costs money)". AgentSI writes a name, a prompt and triggers that you edit.
3. Press "Try (costs money)" to ask it one question.
4. Press Save. Nothing is saved before this.

The permission is Read or Work. Read: the agent reads the files of the project and changes nothing. Work: it can also write code, in a separate copy of the project, in a chat or in a story that you approved.

"Versions" shows each save, how it differs from the present one, and "Bring back version". The menu of an agent has Duplicate, Turn off and Delete. A deleted agent can come back with "Show the deleted agents".

### Triggers

"Triggers" on the screen of an agent sets when it starts by itself: at a time, on a commit, on a check or on a new ticket.

- Each trigger is off until you turn it on.
- An automatic run only reads. It can propose, never change.
- If you set no limit, an agent starts at most 6 times a day. One run stops at 0.50 USD or after 10 minutes.
- "All triggers" turns each trigger of all agents off.
- Triggers do not run while the computer is off.

The screen also has "Try (costs money)" and the last runs with their state, cost and answer. An answer that waits for you is in "Needs you".

![The tab Triggers of an agent. It has the switch All triggers, a trigger on Monday and Tuesday at 09:00, and a trigger for a check that fails.](img/triggers.png)

*The triggers of one agent.*

### OpenAI Codex (Experimental)

An agent runs on Claude, or on OpenAI Codex if you choose it. You need Codex 0.180.0 or later, and you must be signed in to it. Codex gives no cost in dollars, so AgentSI shows tokens. An answer stops at 400,000 tokens if you set no limit, and a story session at 4,000,000. Codex sends what it reads of the project to OpenAI.

If a provider is missing, not signed in or too old, the agent says so and does not run. AgentSI never changes to the other provider by itself.

### Learning

Open an agent and choose "Learning". It shows what the agent learned in this project: each item with its date and the meeting or the decision that it comes from. "Edit" changes one item and "Delete" removes it.

The switch "Learning in this project" turns it off for one agent. Then the agent writes nothing new, and it does not get its stored notes. Nothing is deleted. A chat that started before can still hold them at the provider.

"Your verdicts" says how many of its decisions you approved. With fewer than 5, it says that they are too few to tell.

### Reflect

"Reflect" in the menu of a project reads the log of the meetings and your verdicts. It adds and retires memory items of each agent, and it costs money. "Cancel the reflection" stops it.

If an agent fails often, the reflection can propose a new prompt. A replay tests the prompt on old meetings. The prompt passes only if no measure gets worse and at least one gets better. Then it waits for your decision.

## Meetings and decisions

In a meeting, each agent that attends gets your question and answers once, with sources. The PM then writes the result.

### Start a meeting

Write `@all` and your question in a chat, then press `Enter`. The chat shows the state of each agent, the answers one by one, and then a card. You can also start one with the start row of the "Meetings" screen, or with `agentsi meet`.

Before the first meeting of a project, the chat asks for a short brief. "Skip" starts the meeting without it.

The card has a summary, up to 3 decisions, what the agents do not agree on, and the agents that did not answer. When the meeting has more decisions than the card shows, it says so, and "See all of them" shows the rest. A meeting reads your project folder. It does not read changes that a chat has not applied.

![The card of a meeting in a chat. It has the answers, the result, one approved decision, a button for the other decisions and a disagreement.](img/meeting.png)

*The result of a meeting in a chat.*

### The minutes

The "Meetings" screen lists the minutes, newest first. One minutes has the views Priorities, Disagreements, Decisions, Agents and Usage. The header shows the result of the source check and the cost.

"Ask one agent" on the screen of a meeting sends one question to one agent. It asks you to confirm, because it costs money.

### Decide

A decision waits for you on its card, in its minutes and on the "Decisions" screen.

1. Read the decision and its reason.
2. Press Approve or Reject once.
3. To take it back, press Undo within 5 seconds.

If you close the app in those seconds, the decision applies.

"New decision" on the "Decisions" screen writes one of your own. An approved decision of a meeting can carry an action. Its minutes then have "Run in Claude", which opens Claude Code in the project with that action. Nothing runs before you click it.

Archive hides a minutes, a decision or a story from the lists. It deletes nothing. "Show the archive" and the Restore buttons bring items back.

## Tickets and stories

### Tickets

The "Tickets" screen has the tickets of one project.

1. Write a title in the field.
2. Choose the kind: note, todo or question.
3. Press `Enter` or "Add".

The tickets come in the groups Open, Waiting and Done. "Planning" lists the stories that are not implemented. A click or `Enter` on a row opens it. A ticket that Claude Code adds in a terminal shows at once. The screen shows the first 200 tickets.

![The window with the Tickets screen at the right of a chat. It has a field for a new ticket, the kinds note, todo and question, and the open and waiting tickets.](img/tickets.png)

*Tickets beside a chat.*

### Stories

A story is one unit of work with 2 to 5 criteria. After you approve it, a story session builds it in a separate branch. Stories are off until you turn them on.

1. Open "Name, folders and brief" of the project.
2. In the section "Stories", click "Turn stories on".
3. Write the test command. It must hold `{files}`, for example `node --test {files}`.
4. Write the checks, one command on each line.
5. Set the most cost of a story session. The default is USD 5.
6. Press Save.

The sessions run these commands through the shell. Write only commands that you trust. Read [SECURITY.md](https://github.com/matiaslapolla/agentsi/blob/main/SECURITY.md) first.

The agent that owns a story, often Dev, needs the permission Work. A story of type Story also needs a QA agent.

1. Propose: use "New story" or "Suggest" on the "Stories" screen. The PM writes the criteria.
2. Read the criteria, then press Approve or Reject. To change the story, press "Request changes" before the run.
3. Run: click "Run the story session" on the story. QA writes the tests first, and each test must fail. Then the owner of the story writes the code. A story of type Task has no new tests.
4. Review: the story shows the diff, the checks and the log. "Reload" reads them again.
5. Press "Accept and merge" or "Reject the session".

The checks run in a sandbox with no network. A story can start more than one session, so it can cost more than one limit. "Accept and merge" merges into the main branch of your project, on your machine. It refuses if that checkout is on another branch or has open changes.

![A story with a ready session. It has the buttons Accept and merge, Reject the session, Record a merge and Archive, then its criteria, its branch and its commits.](img/story.png)

*A story that is ready to review.*

## Activity and GitHub

"Activity" in "Details" is the record of a project: commits, branches, agents, tickets, stories, meetings, decisions, checks and pull requests, the newest first. Choose a type or an agent to see only those. An entry opens what it names. A project keeps its newest 2,000 entries.

![The Activity screen. It has the choices Record and GitHub, filters for type and agent, and entries for commits, checks, a pull request, a ticket, a story and a meeting.](img/activity.png)

*The record of one project.*

"GitHub" shows the open pull requests and the checks. AgentSI reads them with the program `gh` and your account: when a project opens, after a push, and each minute while a check runs. The switch in the section "GitHub" of the Settings is on by default. With it off, AgentSI does not start `gh` for this. When `gh` cannot read them, the screen says why.

## Voice

You can dictate into a terminal, talk to a Claude session with no hands, and hear the messages. The pill does the listening and the speaking.

### Download the models

1. Open the Settings, section "Voice".
2. In "Downloads", press Download on a model.

Each model shows its size, its license and its state. The download comes from Hugging Face. A file with a wrong hash is deleted.

| Model | Size | Use |
|---|---|---|
| Kokoro | about 350 MB | the local voice. It also needs `espeak-ng` |
| Parakeet TDT v3 | about 670 MB | dictation and Talk |
| Parakeet TDT v2 | about 660 MB | English only. Dictation does not use it |
| Silero VAD | small | Talk, and "Press to start, press to stop" |

The pill loads a model at its first use. "Keep the models in memory" says how long it stays after its last use. The first use after that starts a few seconds later.

### Listen

Each message of an agent, each card and each minutes has a play button. Each agent speaks with its own voice. On a meeting, "Play the meeting" plays the answers one after the other, and then the summary.

A bar over the message field has "Next sentence", "Next agent", the speed from 0.75x to 2x, and "Stop". `Escape` also stops. The speed stays for the next time. If the local voice is not there, the chat offers the download.

The local voice speaks English or Spanish. For another language, it speaks English. It reads no code, tables or paths. It says that they are on the screen. Choose the voice of each agent in the section "Voice". [VOICES.md](https://github.com/matiaslapolla/agentsi/blob/main/VOICES.md#change-a-voice) says how to change the sound of a word.

### Dictation

Hold the dictation key and speak. When you release it, AgentSI types the text into the terminal that had the focus last, also when you work in another app. If no terminal had the focus, the text goes to the clipboard. A recording stops after 120 seconds.

With "Press to start, press to stop", one press starts and the next one stops. The text arrives after each pause. The pill stops by itself after 10 minutes with no speech.

Set the keys in [The dictation key](#the-dictation-key).

### Talk

Talk lets you speak with one Claude session in a terminal. Each spoken turn goes to the terminal. The pill speaks the reply, and then listens again.

- Start it with "Talk to this terminal" in the palette or in the menu of a terminal, or with the key of Talk.
- The target is the terminal that has the focus at the start.
- A turn ends after 1.2 seconds of silence.
- Say "stop" or "para" alone to end it. A click on the pill, the key of Talk, a closed terminal and 10 minutes of silence also end it.

The pill speaks only the short text above the line "On screen only". `agentsi transcript` lists the sessions of Talk, and `agentsi transcript <session>` prints one. Talk needs the plugin, which reports the replies.

### ElevenLabs

ElevenLabs is a second voice, from a service on the internet. It is off until you turn it on. **With ElevenLabs on, the text of each message that you play, and of each reply in Talk, leaves this machine and goes to elevenlabs.io.**

1. Open the Settings, section "ElevenLabs", and paste your API key. The key needs access to Text to Speech, Voices, Models and User.
2. Press "Add key". AgentSI tests the key and stores it. It never shows the key again.
3. Turn on "Speak with ElevenLabs". The section then shows the model, the voices and the use of this month.

Each sample costs a few credits. The use that shows is the one of your whole account. The app asks for the next sentences early, so a text that you stop can still count.

If ElevenLabs does not work, the local voice speaks the same text, and the section says why. "Test", "Replace key" and "Remove" are in the same section.

![The section ElevenLabs of the Settings, on and working. It has the switch, the notice that text leaves the machine, the key buttons, the voices and the use of this month.](img/elevenlabs.png)

*ElevenLabs in the Settings.*

### The words that dictation corrects

A speech model does not know the names of your projects. In the section "Dictate and Talk", under "Words that dictation corrects", write a word and its wrong forms, then press "Add word". AgentSI replaces a wrong form with your word.

## Settings

Open the Settings with `Ctrl+,` or with the row at the bottom of the sidebar. The sections are at the left. The palette has one entry for each section, for example "Settings: Terminal".

Most choices apply at once. A text field applies when you press `Enter` or leave it. A form that adds something has its own button. If AgentSI cannot use a choice, the reason shows under it.

| Section | What it has |
|---|---|
| You | Your name and your language. The language is the one of the prompts and the minutes |
| Appearance | The theme, the text size, the motion, and the font of the terminals and the code |
| Terminal | See [Terminals](#terminals) |
| Voice | The language, the speed, the speaker, the local voice of each agent, the downloads and the memory |
| ElevenLabs | See [ElevenLabs](#elevenlabs) |
| Dictate and Talk | The microphone, the two keys and the words that dictation corrects |
| Alerts | The tones, the quiet hours and the system notifications |
| Keys | The keys of the window. See [Keys](#keys) |
| Git | The git config for all projects |
| GitHub | The switch of the checks and the pull requests |
| Health | The programs that AgentSI needs |
| Data | The data folder, the backups and the delete |

"Health" shows first what is missing or does not work, and what that stops. "Check again" runs the checks again.

You can also read and change a setting with a command:

```sh
agentsi settings list
agentsi settings get terminal.font_size
agentsi settings set terminal.font_size 15
agentsi settings set terminal.font_size --default
```

A star in the list marks a setting that you stored. The window layout and the two voice keys change only in the window.

## Keys

The window has 17 keys. On macOS, `Cmd` takes the place of `Ctrl`, except in `Ctrl+Tab`.

| Key | Action |
|---|---|
| `Ctrl+Shift+P` | Search |
| `Ctrl+Shift+N` | New terminal |
| `Ctrl+Shift+T` | New Claude session |
| `Ctrl+Shift+B` | Open or close the sidebar |
| `Ctrl+Shift+D` | Open or close the detail |
| `Ctrl+,` | Settings |
| `Shift+F10` | Menu of the row or of the terminal |
| `Ctrl+Tab` | Next project, and with Shift the previous one |
| `Ctrl+1` to `Ctrl+9` | Go to a project |

A key that you changed in an earlier version stays, if its action still exists.

To change a key:

1. Open the Settings, section "Keys".
2. Press Change beside the action.
3. Press the new key, or `Escape` to cancel.

"Use default" brings the default back. AgentSI refuses a key and says why: a key with no `Ctrl`, `Alt` or `Super` (a function key is fine), a key of the terminal, `Ctrl` with one letter, or a key that another action has.

![The section Keys of the Settings. A field to find a key, and each action with its key and a Change button.](img/keys.png)

*The section "Keys".*

### The dictation key

A Wayland app cannot read a global key. Your desktop runs one command when you press the key, and another when you release it.

On Hyprland:

1. Open the Settings, section "Dictate and Talk".
2. Press Change, then press the key. If another program holds it, AgentSI names it.
3. Press Copy on the line under "One line for Hyprland", and add it to your Hyprland config. You do this one time.

AgentSI never edits your Hyprland config. It writes a file of its own, which that line reads. On another desktop, the section shows the commands to bind in the keyboard settings of the desktop.

The second key, "Talk", starts and stops Talk. [CONTRIBUTING.md](https://github.com/matiaslapolla/agentsi/blob/main/CONTRIBUTING.md#dictation-key-hyprland) has the lines to write by hand.

## Data and backups

The data root is the folder that holds your data: `~/.local/share/agentsi/data`, or `$XDG_DATA_HOME/agentsi/data` if you set that variable. The section "Data" of the Settings shows it.

| In the data root | What it holds |
|---|---|
| `agentsi.db` | Settings, projects, agents, chats, meetings, decisions, tickets, stories, memory, the activity record and the index |
| `logs/` | The log files |
| `backups/` | The backups |
| `workspace/` | Audio of calls that an older version made. Nothing plays it |

Only the core opens the database. AgentSI never makes a git commit in the data root. Do not put it in a shared or synced folder.

The voice models are in `~/.local/share/agentsi/models`. The folder `~/.config/agentsi` holds what the system reads, such as the file of the dictation key, and the ElevenLabs key when there is no keyring.

### Data from version 0.2.0

Version 0.2.0 could keep its data in any folder, and its settings in files. The first start of this version copies the data to the data root and checks the copy. It reads each settings file once. It never changes or deletes the old folder and files.

- The section "Data" names the old folder. Delete it when you are sure that you do not go back.
- If an old settings file cannot be read, the app names the file and uses the default. Correct the file, and the next start reads it.
- A secret does not go into the database. If an old git config holds a password or a token, AgentSI leaves it out and says so. Give it to git itself, for example with a credential helper.

### Backups

The core makes a backup each day, `backups/agentsi-<date>.db`, and keeps the last 14. It holds all that the database holds. It does not hold the work copies, the voice models or the ElevenLabs key. To make one now, press "Back up now" or run `agentsi backup`.

To go back to a daily backup of the same version:

1. Close the AgentSI window, and each Claude Code session that uses the plugin. They can start the core again.
2. Stop the pill and the core. Your terminals end.

   ```sh
   systemctl --user stop agentsi-pill agentsi-core
   ```

3. Copy the backup file over `agentsi.db` in the data root.
4. Delete `agentsi.db-wal` and `agentsi.db-shm` if they exist.
5. Start the core and the pill.

   ```sh
   systemctl --user start agentsi-core agentsi-pill
   ```

An update can change the form of your data. Before that, the core writes one more backup, `backups/agentsi-schema-<number>-<date>.db`, and checks it. Without this backup, the core does not change your data, and the app says why. AgentSI never deletes these backups.

### Clear data

The section "Data" deletes what you select. A backup runs first. If the backup fails, nothing is deleted.

| Item | What goes |
|---|---|
| Project | One project with all that AgentSI has of it |
| Meetings | The minutes with their priorities and decisions, all or older than a date |
| Stories | The stories that are done or rejected, with their logs |
| What the agents learned | Memory, briefs and reflections |
| Audio of calls | Audio that an older version made |
| Transcripts of Talk, Logs | The items of each kind |
| Backups | Each daily backup but the newest |
| Everything | All of the above |

1. Check the items. Choose a project or a date where the item allows it.
2. Press "Show what goes". The screen shows the counts and the size.
3. Press Delete, and Delete again in the question.

A project with a running terminal, meeting or story session is refused. AgentSI never deletes a repo, a branch, a worktree or a model.

The CLI does the same: `agentsi clear <item> [--product <id>] [--before <date>] [--yes]`. Without `--yes` it prints the plan and deletes nothing. The items are `product`, `meetings`, `stories`, `role-learning`, `call-audio`, `voice-transcripts`, `logs`, `backups` and `everything`.

## Go back to 0.2.0

An update can change the form of your data, and version 0.2.0 cannot read the new form. The backup from before the update lets you go back. You lose the work since the update.

Read [Go back to the previous version](go-back.md) before you start.

## The CLI and the Claude Code plugin

### The CLI

`agentsi help` lists the commands. Each command talks to the core. A few of them print Spanish for now: `reflect`, `reset` and `audit`. In the commands, a project has the name `product`.

| Command | What it does |
|---|---|
| `agentsi doctor` | Checks the tools that AgentSI needs |
| `agentsi whoami` | Finds the project of a folder. `--list` lists them all |
| `agentsi status` | Prints the state, the waiting decisions and the last minutes |
| `agentsi activity` | Prints what happened in a project |
| `agentsi meet --question "…"` | Runs a meeting |
| `agentsi ask` | Asks one agent one question |
| `agentsi decision pending`, `agentsi decide <id> approve` | List the decisions that wait, and decide |
| `agentsi story` | Proposes, approves, runs and reviews stories |
| `agentsi reflect` | Curates the memory and may propose a prompt |
| `agentsi agents` | Lists, makes, changes and tries agents, and brings back a version |
| `agentsi triggers` | Turns triggers on and off, and shows the last runs |
| `agentsi reset` | Returns agents to the ones for all projects |
| `agentsi audit` | Checks the health of a project, with no model call |
| `agentsi archive`, `agentsi restore` | Hide an item from the lists, and bring it back |
| `agentsi settings` | Lists, reads and changes the settings |
| `agentsi backup`, `agentsi clear` | Back up and delete data |
| `agentsi web` | Opens the desktop app |
| `agentsi mcp` | Runs the MCP server on stdio |

### The Claude Code plugin

The install command adds the plugin from GitHub, at the version of the programs. It runs the `agentsi` command, so `agentsi` must be on the `PATH` of Claude Code.

Run `/agentsi` in the folder of a project. The PM greets you with the state, the waiting decisions and the last minutes. From there you can ask, start a meeting, decide and manage stories. `/agentsi setup` writes the brief and the agents by interview.

The plugin also gives Claude Code the template agents as subagents, and an MCP server. The server reads the minutes, the memory and the index, and it reads and writes tickets.

Its hooks tell the core what your Claude Code sessions do, for the state of each terminal, the replies of Talk and "Running agents". One hook asks before each `git push` and `gh pr create`. It is a prompt, not a security boundary. To turn the plugin off, run `claude plugin disable agentsi@agentsi`.

---

Next: the [README](https://github.com/matiaslapolla/agentsi/blob/main/README.md) for the project, [CONTRIBUTING.md](https://github.com/matiaslapolla/agentsi/blob/main/CONTRIBUTING.md) to build and test, and [CONTEXT.md](https://github.com/matiaslapolla/agentsi/blob/main/CONTEXT.md) for the terms.
