# An agency of roles for each of your products

*AgentSI · Guide to the desktop app*

A PM, a dev, a QA, a scout and a social role read your product. They meet and give you ranked priorities and decisions. You approve each change.

**Contents**

- [What AgentSI is](#what-agentsi-is)
- [Install and start](#install-and-start)
- [The window](#the-window)
- [Products](#products)
- [Meetings](#meetings)
- [Decisions and priorities](#decisions-and-priorities)
- [Stories](#stories)
- [Roles learn](#roles-learn)
- [Voice](#voice)
- [Keys](#keys)
- [Data](#data)
- [The CLI and the Claude Code plugin](#the-cli-and-the-claude-code-plugin)

## What AgentSI is

AgentSI is an agency of role agents. You open it inside your own products, from the desktop app or from Claude Code.

The roles read the product and meet. Their minutes hold priorities with sources, the points where the roles disagree, and decisions that wait for you.

- **The roles advise. You decide.** A role proposes priorities and decisions. Nothing changes in a product without your approval.
- **AgentSI reads your repo.** The index and the roles only read. A story session writes in its own branch. The branch reaches main when you accept it.
- **The data stays on your machine.** The minutes, the memory and the stories live in one SQLite file in the data root. AgentSI makes a backup each day.

### The pieces

The app is the window you work in. The core is a background program that owns the data, the terminals and the meetings.

The pill is a small overlay that listens and speaks. The Claude Code plugin gives Claude Code the front desk, the roles and the `agentsi` command.

Each part connects like this:

- You work in the app (`agentsi-app`) or in Claude Code with the plugin (`/agentsi`, the MCP server and the hooks).
- The app and the `agentsi` command call the core (`agentsi-core`) with JSON-RPC. The plugin runs the `agentsi` command.
- The pill (`agentsi-pill`) calls the core for voice.
- The core reads and writes the SQLite store (`agentsi.db`).
- The core runs each role with `claude -p`. The roles read your repo and never write in it.

*The pieces. You use the app or Claude Code. Both talk to the core. The core keeps the data in the SQLite store and runs each role with `claude -p`.*

> **Costs.** AgentSI runs your own Claude Code with your own account. These actions call a model and cost money: a meeting, `ask`, `reflect` and a story. The app says so before it starts one.
>
> A meeting calls `claude -p` once for each agent, and one or two times for the synthesis. Each story session has a cap of USD 5.

## Install and start

Linux is the only tested platform. Story sessions need Linux, because they use bubblewrap.

### What you need

| Tool | Needed for |
|---|---|
| Claude Code, logged in | meetings, `ask`, `reflect` and stories |
| git, with `user.name` and `user.email` | stories and the knowledge base |
| `bwrap` | story sessions, and conversations in the modes Ask and Auto-edit |
| `socat` | the same, when the agent runs on Claude |
| `espeak-ng` | the voice (optional) |
| `gh` | open issues in the knowledge base (optional) |

### Steps

1. Run this command on Linux x86_64. It lists what it will change and asks.

   ```sh
   wget -nv -O- https://github.com/matiaslapolla/agentsi/releases/latest/download/get-agentsi.sh | sh
   ```

2. Open AgentSI from the launcher, or run `agentsi-app`.
3. Add your first project: one click on its folder. See [Products](#products).
4. Run `agentsi doctor`. It checks each tool and names the feature that a missing tool blocks.

The command installs the programs in `~/.local/bin`, the systemd user services, the desktop entry and the Claude Code plugin. It changes nothing outside your home folder, and it never replaces a file that AgentSI did not write.

- To update, run the same command again.
- To remove AgentSI and keep your data, run `agentsi-uninstall`.

To install your own build, follow [CONTRIBUTING.md](../../CONTRIBUTING.md), then run `make release` and `make install`. The app starts the core by itself when no core runs.

### The Claude Code plugin

The plugin gives Claude Code the `/agentsi` front desk. The install command adds it from GitHub, at the version of the programs. It needs Claude Code and `git`. The plugin runs the `agentsi` command, so `agentsi` must be on the `PATH` of Claude Code.

## The window

The window has a sidebar at the left, one thing in the middle, and at most one detail at the right. The middle shows a chat of a project, or the terminals of a project. The detail shows a screen of the project beside it: its files, its git state, a ticket, a story or the minutes of a meeting.

### The sidebar

- **Search** finds your chats, meetings, stories, tickets, files and commands.
- **Needs you** lists what waits for you in all projects: first what is blocked, then what failed, then the decisions, then the work that is ready to review. A click opens the place where you answer. An item leaves when it has its answer, also when you answer it in a terminal. With nothing that waits, the list is not there. You can put aside something that failed, with "Dismiss" in its menu.
- **Projects** lists each project with one line about what happens in it now. Under a project are its chats, the newest first, then its terminals and its archived chats.
- **Settings** is at the bottom.

A mark shows the state of a chat or a terminal: it works, it needs you, it failed or it is done. A number at the end of a project is its key.

A click on a project shows it as you left it. The arrow before its name opens or closes it. The menu of a project has "Move up" and "Move down". `Ctrl+Shift+B` opens and closes the sidebar. In a narrow window the sidebar is closed, and it opens over the rest.

The keyboard is enough: `Up` and `Down` move, `Enter` opens, `Left` and `Right` close and open a project, and `Shift+F10` opens the menu of the row.

### Chats

A project has as many chats as you want. "New chat" is the plus of the project and an entry of its menu. The menu of a chat has Rename, Archive and Delete. An archived chat leaves the list and stays under "Archived chats", where its menu has Restore. Delete removes the messages for good, and asks first.

### Write in a chat

Write to the agent of the chat, and press `Enter`. `Shift+Enter` makes a new line. A draft stays in its chat until you send it, also after a restart.

- `@` lists the agents, the files and the tickets of the project. `@all` starts a meeting: each agent answers.
- `/` lists the skills.
- Paste an image, or add images and files with the plus.
- `Up` and `Down` move in a list, `Enter` or `Tab` takes the entry, and `Escape` closes the list.

You can write while the agent works. The message waits in a list above the field, where you can edit it, remove it or send it now. "Stop" ends the work. It keeps the text so far, and the next message goes on in the same session.

The menus under the field choose the model and the effort of this chat. A pick applies to the next message.

### What an agent may do

The menu "Mode" of a chat says what its agent may do:

- **Read**: it reads files and changes nothing.
- **Ask**: it asks you before each change and each command.
- **Auto-edit**: it edits files by itself, and asks before a command.

When a mode is not there, the chat says why. In a git repo, an agent works in its own copy of the project, so your files do not change while it works.

When an agent asks, a card shows the exact command or the change, the warnings of AgentSI, and the words of the agent as a quote. "Allow" says yes once. "Allow in this chat" says yes to the same thing each time, and shows only where that is safe. "Changes" lists what you allowed, and takes it back. "Deny" says no.

"Changes" in the head of the chat shows the diff of its copy. "Apply" merges it into the branch of your project, and "Discard" deletes it. Both ask first. Nothing is pushed.

### What an agent shows

The steps of an agent fold into one line, for example "40 steps, 3 min, 2 files". Click it to see each step. While the agent works, the last 3 steps show. An error always shows.

An agent can show a question, a plan, a table, a chart, a change, a set of checks and more. They are drawn by the app: nothing in them runs code or loads from the internet. Code has a button to copy it.

### Terminals

- `Ctrl+Shift+N` opens a terminal in the folder of the project. `Ctrl+Shift+T` opens Claude Code there.
- A project shows up to four of its terminals side by side. "Split right" and "Split down" in the menu of a terminal open a new one beside it. Drag the line between two terminals to resize them, and drag the header of one to move it.
- The other terminals of the project are in the sidebar, and a click shows one.
- When you close a terminal, its program stops, so the window asks first. When you close the window, the terminals keep running.

### The detail

"Details" at the top of the middle lists the screens of the project. `Ctrl+Shift+D` opens the detail at its last screen, and closes it. Drag its left edge to resize it. The two arrows at its top give it the place of the middle, and the arrow at its left goes back to the screen before. When the window has no room for both, the detail covers the middle, and it leaves when you choose a chat.

### The connection

The programs behind the window run in the core of AgentSI. The window opens also when the core does not run, and connects again by itself. Until then a line at the top says since when there is no connection, and what you see can be old. "Try again" tries at once, and starts the core when it does not run.

When the core stops, the terminals stop with it. The window says how many.

At a start, the window shows the project, the chat, the terminals and the detail that were open the last time.

### The Tickets page

The Tickets page shows the tickets and the stories of one project. Open it with "Details", or with "Open the tickets of the project" in the palette.

- Write a title in the field and press `Enter` or "Add". The page adds a note with you as the author.
- The tickets come first: Open, Waiting, and Done of the last 14 days. Dropped tickets show with their filter.
- The section "Planning" lists the stories and tasks that are not implemented and not archived.
- A click or `Enter` on a row opens the Ticket screen or the Story screen. The arrow keys move the cursor over the tickets and the stories. A right click on a ticket row opens the ticket menu.
- A ticket that Claude Code adds in a terminal shows at once.
- In a narrow detail, a row drops its meta line first, then its tags. The title stays on one line.

The page "Running agents" lists the agents that the terminals of one project started. A click on a row shows its terminal.

In the files of a project:

- A folder reads its entries when you open it. A file that a terminal makes shows within a second.
- A name that git sees as changed, new or ignored says so with a word and a color. The eye button shows or hides the ignored entries.
- Keys: the arrows move and open or close folders, `Home` and `End` go to the ends, and `Enter` opens a file.
- The field at the top filters the names that the tree read.
- The menu of a folder has New file, New folder, Rename, Move to trash, Open terminal here, Copy path and Reveal in system. The menu of a file has Open, Open with `$EDITOR` in a terminal, Rename, Move to trash, Copy path and Reveal in system.
- New file, New folder and Rename show a name field in the tree. `Enter` makes the change. `Escape` cancels. A name such as `docs/tmp` makes each folder on the way.
- Move to trash asks one Confirm and moves to the system trash. Nothing deletes for good.

### Context menus

A right click on an object opens a menu with its actions. Each action also has an entry in the palette.

| Object | Some of its actions |
|---|---|
| Project | New chat, New terminal, each screen of the detail, Start a meeting, New ticket, New story, Reflect, Archive |
| Chat | Open, Rename, Archive or Restore, Delete |
| Terminal | Talk to this terminal, Split right, Split down, Close |
| Story session | Open, Review, Accept, Reject, Open a terminal in the worktree |
| Meeting | Open, Cancel |

### The command palette

Press `Ctrl+Shift+P`, or click Search. Type some words, and press `Enter` on the result. The groups are always in this order: projects, chats, terminals, meetings, stories, tickets, files and commands. A chat is also found by the words in its messages, and a chat in the archive too. The files are the ones of the open project, without what git ignores. A group shows five results, and "Show more" shows the others.

![The command palette with the letters "meet" typed. It lists the actions that open the minutes, open or start a meeting and cancel it, each with its key.](img/palette.png)

*The command palette. It finds each action by its name or its key words. This shot is from an older version.*

### The screens

| Screen | Where it opens | What it shows |
|---|---|---|
| Files | Detail | The folders and the files of the project |
| Git | Detail | Branch, changed files and diff. You stage files, commit, see the diff of a commit, switch branches, fetch, pull and push here |
| Tickets | Detail | Each ticket of the project, with filters, and the Planning section |
| Stories | Detail | The stories of the project and their review |
| Meetings | Detail | The running meeting, the start row and the list of minutes |
| Minutes, Meeting | Detail | One minutes, and a live meeting |
| Decisions | Detail | The decisions that wait, a new one, and the archive |
| Changes | Detail | What a chat changed in its copy of the project, with Apply and Discard |
| Running agents | Detail | The agents that the terminals of the project started |
| Memory | Detail | What each agent learned, and the reflections |
| Agents | Detail | The agents of the project, and what is special to each |
| Activity | Detail | What happened in the project, and its checks and pull requests |
| Local sessions | Detail | The sessions of Claude Code and Codex that you started in a terminal |
| Name, folders and brief | Detail | The name, the folders, the brief and the stories of the project |
| Add a project | The centre | The repos of this computer |
| Settings | `Ctrl+,` | Your name, look, voice, keys, health of the tools, backup and data |

### The activity

"Activity" in "Details" is the record of a project: commits, branches, agents, tickets, stories, meetings, decisions, checks and pull requests, the newest first. Choose a type or an agent to see only those. An entry opens what it names. New entries come in above, and what you read stays in its place.

"GitHub" shows the open pull requests and the checks. AgentSI reads them with the program `gh` and your account. When it cannot, the page says why. The switch is in the section "GitHub" of the Settings.

### Local sessions

"Local sessions" in "Details" lists the sessions of Claude Code and Codex (Experimental) that ran in the folders of the project, with their time and their branch. "Resume a copy" opens a copy in a terminal of the app, and the session stays as it is. "Go on in the same session" continues the session itself: close it in its own terminal first. A session that cannot be resumed says why.

### Settings and the look

The Settings screen lists its sections at the left. In a narrow window, a choice above the page takes the place of the list. The Tab key goes through the list and the page. In the list, `Up` and `Down` move and `Enter` opens a section. The palette has one entry for each section, for example "Settings: Terminal". The app opens the section that you opened last.

A choice applies at once, and there is no Save button. A text field applies when you press `Enter` or leave it. If AgentSI cannot use a choice, the reason shows under it.

| Section | What it has |
|---|---|
| You | Your name and your language |
| Appearance | The theme, the text size, the motion, and the font of the terminals and the code |
| Terminal | The text size, the line height, the colors, the cursor and the links, with a live sample. Also the history and the program of new terminals |
| Voice | The language, the speed, the speaker, the local voice of each agent, the downloads and the memory. See [Voice](#voice) |
| ElevenLabs | A second voice from the internet. See [ElevenLabs](#elevenlabs) |
| Dictate and Talk | The microphone, the two keys and the words that dictation corrects |
| Alerts | The tones, the quiet hours and the notifications of the system |
| Keys | The keys of the window. See [Keys](#keys) |
| Git | The git config for all products |
| GitHub | The switch of the checks and the pull requests |
| Health | The programs that AgentSI needs |
| Data | The data folder, the backups and the delete. See [Data](#data) |

The section "Terminal" changes each open terminal at once. The history and the program apply to new terminals. If the program does not exist, a new terminal uses `$SHELL`, else `/bin/sh`, and the section says so.

With the switch in the section "GitHub" on, AgentSI starts the program `gh` with your account: when a project opens, after a push, and each minute while a check runs. With the switch off, it does not start `gh` for this.

The section "Health" shows first what is missing or does not work, and what that stops. "Check again" runs the checks of `agentsi doctor` again. In the section "Data", "Back up now" copies the database into the backups folder and shows the path of the copy.

AgentSI keeps each setting in its database. You can also change one with a command, and the window shows the change at once:

```sh
agentsi settings list
agentsi settings get terminal.font_size
agentsi settings set terminal.font_size 15
agentsi settings set terminal.font_size --default
```

`agentsi settings list` prints each name and its value. A star marks a value that differs from the default. `set` refuses a value that the setting cannot have, and says which values it takes. The layout and the dictation key change only in the window.

![The Settings screen. The section Owner shows the name and the language, and the section Appearance shows Density, Corners and Text size below it.](img/settings.png)

*The Settings screen. This shot is from an older version.*

### The Git screen

The Git screen shows the branch and the changed files of one project. You select a file to see its diff. You stage files and commit.

- History lists the last 50 commits. Click a commit to see its files at the left and the diff of the selected file at the right.
- Branches lists the local branches with the current one first, the remote branches and the worktrees. Select a branch for Switch, New branch from here and Copy name. If the tree has changes, the switch does not run, and the screen shows `dirty` and the files.
- The header has Fetch, Pull and Push, with the count of commits behind and ahead. Pull only fast-forwards. If the branch and its upstream both have new commits, the screen tells you to merge or rebase in a terminal. Push shows the branch, the remote and the commits that go out, and pushes after you press Push. A branch with no upstream goes to `origin` and gets it as the upstream. The app never forces a push.
- The palette has "Git: Fetch", "Git: Pull", "Git: Push", "Git: Switch branch…" and "Git: New branch…".
- The screen reads again when a file, the branch or a ref of the project changes.

The section "Git" of the Settings screen sets the git config for all products. A project overrides a key on its own Git screen. AgentSI never changes `.git/config` or `~/.gitconfig`.

![The Git screen of Lumen. The branch main, the changed files README.md and docs/notes.md, and the diff of README.md show, with a field for the commit message.](img/git.png)

*The Git screen of a product.*

## Products

A product is one front that you run: a web app, a mobile app, a landing page or AgentSI itself. AgentSI knows a product by its folders in the registry.

### The registry

The registry is the list of your products in the database. For each product it holds:

- its name, its status and the roles that attend each meeting,
- its folders. A product can have several, for example an app and its site,
- the Stories mode of the product, if you turn it on. See [Stories](#stories).

AgentSI saves a folder inside your home as a path from your home. So the registry still fits when your home has another name. It also saves the address of the git remote and the first commit of the repo, with no user name and no password. They let AgentSI know a repo again after you move it. AgentSI never changes a folder of a product by itself.

Your name and your language are settings. The language is the one of the prompts and the minutes. The default is English.

Do not put the data root in a shared or synced folder.

### Find the product of a folder

Run `agentsi whoami` in any folder. It prints the product that owns the folder. Run `agentsi whoami --list` to list all products.

### Add a product

In the app:

1. Click "Add a project" in the sidebar.
2. Click a repo in the list, or "Choose a folder" for any other folder.

That is all: the project is in the sidebar, and its first chat opens. AgentSI writes nothing in the folder. The list has the repos of the usual places in your home folder, such as `code`, `src`, `projects` and `Documents`, and the folders beside your present projects. The repo that changed last is first.

"Name, folders and brief", in the menu of a project and in "Details", has the rest, and all of it is optional:

- The name, and more folders.
- The brief: what the project is, for whom, and one to three goals. The agents get it with each question.
- Stories, with your test command and your checks. See [Stories](#stories).

When a folder moved, "Needs you" says so. The page of the project then shows where the same repo is now. Click the right place. AgentSI changes nothing before that.

In the Claude Code plugin, `/agentsi setup` writes the brief and the agents of a project by interview. Run `agentsi whoami` in the repo to check the match.

### What AgentSI touches in your repo

The index reads the docs, the journal, the git log of 90 days and the open issues. It stores their text in the SQLite file, outside your repo.

With Stories mode, a story session works in a copy outside your repo, in the branch `story/<id>`. A sandbox with no network isolates it. The branch reaches main when you run `agentsi story accept`.

The minutes and the memory never enter your repo.

What AgentSI reads and writes in your repo:

- The index reads the docs (`README` and `docs/**/*.md`), the journal (`.claude/JOURNAL.md`), the history (`git log`, 90 days) and the open GitHub issues (`gh`). It stores their text in the knowledge base, a SQLite file outside your repo.
- The roles read the repo with the tools Read, Grep and Glob.
- A story session runs in `bwrap` with no network. It works in a copy in `~/.local/state/agentsi/worktrees/`, and only its branch `story/<id>` is in your repo. A copy that an older version made in `.worktrees/` stays there and still works.
- A conversation only reads, until you choose the mode Ask or Auto-edit. Then its agent works in a copy at the same place, on a branch `agentsi/<title>`. Your files change only when you apply the changes.
- The branch reaches `main` when you accept it.

*What AgentSI reads and writes in your repo.*

## Meetings

In a meeting, the PM asks each agent of the roster one question. Each agent answers once, with sources. The PM writes the minutes.

### Start a meeting

Use any of these four ways:

- In a chat, write `@all` and the question. The chat shows the state of each agent and the answers one by one, and then a card.
- In the app, write the question in the start row of the Meetings page and press "Start". Or open the Meeting screen from the palette, write the question and press "Start the meeting".
- In a terminal, run `agentsi meet --question "What should we focus on this week?"` in the product repo.
- In Claude Code, run `/agentsi` and ask for a meeting.

Before you start, the Meeting screen has one check box for each agent of the roster. The PM stays on, because it writes the synthesis. "Ask one role" sends one question to one role. It asks one Confirm, because it costs money, and shows the answer in a panel. "Show the context" shows the Markdown that the next meeting reads.

The Meeting screen shows one role card for each role and one for the synthesis. A role card shows the state, the seconds, the cost and the text of the run. A row holds 3 role cards, or 2 or 1 on a narrow screen, and the rows that do not fit scroll. You can cancel a meeting while it runs.

![The Meeting screen with a meeting in progress. The role cards of the roles pm, dev and qa show their tool lines and answers, and each role card is marked running.](img/meeting.png)

*A meeting in progress. Each role answers in its own role card.*

The card of a meeting in a chat has the summary, up to 3 decisions with Approve and Reject, what the agents do not agree on, and the agents that did not answer. When there are more than 3 decisions, the card says so, and "See all of them" shows the rest.

Before the first meeting of a project, the chat asks for a short brief, with one field for each question. "Skip" starts the meeting without it.

The steps of a meeting:

1. You ask a question, for example with `agentsi meet`.
2. AgentSI makes a snapshot: the index and the context.
3. Dev, QA, Social and Scout answer in parallel.
4. The PM writes the synthesis.
5. A check in code validates the minutes. If the check fails, the PM repairs the minutes once.
6. AgentSI stores the minutes.

After step 6, you decide.

*The steps of a meeting. If the check fails, the PM repairs the minutes once.*

### The Meetings page

The Meetings page shows the meetings of one product. "Details", "Meetings" opens it.

From the top, the page shows:

1. The live row, while a meeting of the product runs. It shows the question and the phase. Click it to open the Meeting screen.
2. The start row: a question field and the button "Start". "Start" runs a meeting with the roster of the product. It costs money. While a meeting of the product runs, "Start" is disabled.
3. The minutes of the product, newest first. Click a row to open its minutes.

### Read the minutes

Open the Meetings page. Each row of the minutes shows the question, the id, the date, the counts of its decisions and the status. Press `Enter` or click to open one minutes.

One minutes has five views: Priorities, Disagreements, Decisions, Agents and Usage. The header shows the check result and the cost.

On the view Decisions, a decision that waits has Approve and Reject. One press decides: the app waits 5 seconds, and Undo takes the decision back in that time. If you close the app in those seconds, the decision applies. An approved decision with an action has "Run in Claude".

![One minutes with its question, two buttons, the figures, and the views Priorities, Disagreements, Decisions, Agents and Usage.](img/minute.png)

*One minutes. This shot is from an older version: "Play" is where "Listen" was.*

### Listen

Each message of an agent, each card and each minutes has a play button. Each agent speaks with its own voice. On a meeting, the button plays the answers one after the other, and then the summary.

The sentence that plays has a mark. A bar over the message field has Stop, Skip and the speed, from 0.75x to 2x. The speed stays for the next time. `Escape` stops.

You need the local voice, Kokoro, and `espeak-ng`. When it is not there, the chat offers the download. See [Voice](#voice). A meeting of an earlier version plays the same way, from its text.

## Decisions and priorities

The minutes hold priorities and decisions. A priority says what matters and why. A decision waits for your approval.

### Decide

A decision of a meeting shows on its card in the chat, in its minutes and on the screen "Decisions". Press Approve or Reject once. The app waits 5 seconds, and Undo takes the decision back in that time. If you close the app in those seconds, the decision applies.

The screen "Decisions" lists each decision of the project that waits, with its reason and its next step. "New decision" opens a form. "Show the archive" lists the archived decisions, each with Restore. "Needs you" in the sidebar opens this screen.

An approved decision can carry an action. The action says what an agent does after your approval. After you approve it, "Run in Claude" opens Claude Code in the folder of the project with that action. Nothing runs before you click it. A decision that AgentSI could not apply shows the reason.

### Read the priorities

The view Priorities of one minutes shows each priority with its reason, its agent and its sources. Your verdicts on the decisions feed the reflection, not the priorities. See [Roles learn](#roles-learn).

### From the terminal

```sh
agentsi decision pending                          # list what waits for you
agentsi decide <decision-id> approve
agentsi decide <decision-id> reject --reason "Too early"
agentsi decide <decision-id> undo                 # it waits again
```

### Archive

Archive hides a minutes, a decision, a story or a product from the lists and counts. It deletes nothing. Bring an item back with Restore: on the screen "Decisions" for a decision, on the story screen for a story, and in the sidebar for a product ("Show archived products"). In a terminal, run `agentsi restore`. To delete data, see [Data](#data).

## Stories

A story is one unit of work with 2 to 5 criteria. After you approve it, a story session builds it in a separate branch. Stories are off until you turn them on in "Name, folders and brief" of the project.

```json
"stories": { "test": "node --test {files}", "gate": ["pnpm typecheck", "pnpm lint"] }
```

The story sessions run the `test` and `gate` commands through `sh -c`. Write only commands you trust. Read [SECURITY.md](../../SECURITY.md) before you turn Stories mode on.

### The steps

1. Propose. In the app, use "New story" (a text and a type: Story, Task or "The PM picks") or "Suggest" on the Stories screen. Each asks one Confirm, because the PM calls the model. In a terminal, run `agentsi story new "<text>"`, or `agentsi story suggest`. The PM writes the criteria.
2. Approve with the Approve button, or `agentsi story approve <id>`. Reject drops the proposal. Each takes one press, and you have 5 seconds to Undo. If you close the app in those seconds, it applies.
3. Run with `agentsi story run <id>`. QA writes the tests first, and each test must fail. Then the owner role writes the code.
4. Review. The Stories screen shows the diff, the checks and the session log.
5. Accept or reject. "Accept and merge" merges the branch into the main branch of the project, locally. "Reject the session" removes its worktree and its branch.

"Details", "Stories" opens the Stories screen. A merge, a delete and an action that costs money show what they will do first, and run after you press Confirm.

The story screen has more buttons. "Request changes" opens a form with a note and the box "The PM rewrites the story". "Record a merge" takes the commit hash and the choice "merged unchanged" or "merged with changes", for a merge that happened outside the app. "Archive" hides the story, and "Restore" brings it back. Archive is off while a session runs.

![The Stories screen of Lumen. Three stories are listed with their states: session ready, pending and implemented.](img/stories.png)

*The Stories screen.*

![One story, "Send a reminder the day before", with the buttons Accept and merge, Reject the session and Reload, and its criteria below.](img/story.png)

*One story with its criteria, its session and its review actions.*

The steps of a story:

1. The PM proposes a story with `story new` or `story suggest`.
2. You approve it with `story approve`.
3. `story run` makes a worktree and the branch `story/<id>`.
4. QA writes the tests and commits them. Each test must fail.
5. The owner role writes the code, with the tools Edit and Write.
6. The checks run in `bwrap`: the tests and the gate. If a check fails, the owner role gets one more try.
7. When the checks pass, the story is ready. `story review` shows the diff.
8. You accept or reject the result. You can also ask for changes.

*A story, from the idea to the merge. If a check fails, the owner role gets one more try.*

## Roles learn

Each meeting leaves a log: which checks failed, which sources a role invented, and what it cost. Your verdicts say which decisions helped.

### Reflect

`agentsi reflect` reads the log and your verdicts. In the app, the menu of a project has "Reflect", and "Cancel the reflection" stops a run. It adds and retires memory items of each agent. The next meeting uses them. It calls a model, so it costs money.

If a role fails often, the reflection proposes a new prompt. A replay tests the prompt on old meetings. The prompt passes only if no metric gets worse, and it waits for your decision.

The steps of the learning:

1. A meeting records its minutes and its log. You approve or reject the decisions.
2. `agentsi reflect` reads the log and your verdicts.
3. The reflection curates the memory, which holds items for each agent. The next meeting uses the memory.
4. If a role fails often, the reflection proposes a new prompt. It becomes a new version of the agent, and the old version stays.
5. A replay tests the prompt on old meetings.
6. If the replay passes, the prompt waits for your decision. You approve it with `agentsi decide`.

*How the roles learn.*

### Learning

Open an agent and choose "Learning". It shows what the agent learned in this project: each item with its date and the meeting or the decision that it comes from, with a button that opens it. "Edit" changes one item and "Delete" removes it. "Your changes" keeps the old texts. An item that you took away does not come back.

The switch "Learning in this project" turns it off for one agent. Off: the agent writes nothing new, and no meeting, chat, question or trigger gets its stored notes. Nothing is deleted, and On uses them again.

"Your verdicts" says how many of its decisions you approved, with the counts. Under 5 verdicts it says that they are too few to tell.

A prompt proposal of a reflection waits with your other decisions. Approve or reject it there.

### Agents

An agent has a name, a purpose, a prompt, a model, a memory, permissions and a voice. It works for one product or for all of them. `pm`, `dev`, `qa`, `scout` and `social` are templates that you can start from.

#### On the screen

"Agents" in the menu of a project lists the agents of the project and the agents for all projects, with provider, model, permission, triggers and last run. "New agent" starts one. The "…" button of an agent has Duplicate, Turn off and Delete. A deleted agent can come back: "Show the deleted agents".

A new agent can start from a template, or from one sentence: "Draft (costs money)" writes a name, a prompt and triggers that you edit. "Try (costs money)" asks it one question. Nothing is saved before Save. Changes that you did not save stay until you save or discard them.

The permission is Read or Work. Read: the agent reads the files of the project and changes nothing. Work: it can also write the code of a story that you approved, in a separate copy of the project.

"Versions" shows each save, how it differs from the present one, and "Bring back version".

"Triggers" sets when the agent starts by itself: at a time, on a commit, on a check or on a new ticket. Each trigger is off until you turn it on. An automatic run only reads. The screen has the limits (6 starts a day if you set none), "Try (costs money)" and the last runs with their state, cost and answer. An answer that waits for you is in "Needs you". The switch "All triggers" turns each trigger of all agents off.

#### From the terminal

| To do this | Run |
|---|---|
| See the agents of the product | `agentsi agents` |
| See one with its prompt | `agentsi agents show qa` |
| Start from a template | `agentsi agents new --name "Release QA" --template qa` |
| Let AgentSI write a draft, with nothing saved | `agentsi agents draft "Watch the size of the build"` |
| Try the draft, then save it | `agentsi agents draft "…" --json > draft.json`, `agentsi agents try --draft draft.json "…"`, `agentsi agents new --draft draft.json` |
| Ask one question, read only, and see the cost | `agentsi agents try qa "What is not tested?"` |
| Change the prompt | `agentsi agents edit qa --prompt qa.md` |
| See each version, and bring one back | `agentsi agents versions qa`, `agentsi agents back qa 2` |
| Turn one on or off in the product | `agentsi agents on scout`, `agentsi agents off scout` |
| Put one away, and bring it back | `agentsi agents archive scout`, `agentsi agents restore scout` |

- Add `--for-all` to work on the agent of all products.
- Each save is a new version. No version is deleted.
- An agent of a product has its own whole prompt. A later change of the agent for all products does not change it.
- A draft and a try each make a paid call.

**OpenAI Codex (Experimental).** An agent runs on Claude, or on OpenAI Codex if you choose it: `agentsi agents edit qa --provider codex`. You need Codex 0.180.0 or newer, and you must be signed in to it. Codex gives no cost in dollars, so AgentSI shows tokens and stops an answer at a limit of tokens (400,000 if you set none). It reads only the project. `agentsi agents providers` shows the state of both. If a provider is missing, not signed in or too old, the agent says so and does not run. AgentSI never changes to the other provider by itself.

### Brief, roster and audit

- `/agentsi setup` in Claude Code interviews you and writes the brief and the roster of a product.
- "Name, folders and brief" in the menu of a project opens its page. There you edit the brief.
- `agentsi agents` prints the agents. `agentsi reset <agent>` archives the agent of the product, so the agent for all products works there again.
- [Agents](#agents) says how to make and change one.
- `agentsi audit` checks the config, the meetings, the decisions and the memory. It makes no model call.

## Voice

You can dictate into a terminal pane, talk to a Claude session with no hands, and hear the replies. The pill does the listening and the speaking. It runs as its own program, `agentsi-pill`.

### Download the models

Open Settings, section "Voice". The part "Downloads" lists each model with its size, its license and its state. Press Download, and a bar shows the progress. Each file has a pinned SHA-256 hash, and a wrong file is deleted.

- Speech in: Parakeet TDT v3. It turns your voice into text on your machine.
- Speech out: Kokoro. It speaks the messages. It needs `espeak-ng`.
- Voice detector: Silero VAD. It finds the end of a turn.

![The Settings screen scrolled to the voice models, with a Download button on each model, and to the vocabulary list.](img/settings-voice.png)

*The voice models in Settings.*

### Memory of the voice models

The pill loads each voice model at its first use. A model that you do not use stays out of memory. The speech model takes about 1.1 GB when loaded, and the voice about 0.45 GB.

Choose how long a model stays after its last use in Settings, section "Voice", "Keep the models in memory":

- "1 minute", "5 minutes" (the default), "15 minutes" or "1 hour": the pill frees the model after this time with no use.
- "Always, after the first use": a model stays once it loaded.
- "Always, from the start": the models load when the pill starts, and stay. Choose it if the first word must have no wait.

The choice applies at once, with no restart of the pill. The line under the choice shows the memory of the pill now.

After a drop, the first dictation opens the microphone at once, and the model loads while you speak. No audio is lost. The text can come about 2 seconds later than usual. The first reply after a drop starts about 1 second later.

The setting is `pill.models.keep`.

### Dictation

Hold the dictation key and speak. When you release the key, the text goes to the focused pane. With no focused pane, it goes to the clipboard. A recording stops after 120 seconds.

**Toggle dictation** starts on one press of the key and stops on the next press. You speak freely in between, with no time limit. The text arrives in pieces, after each pause of 0.6 seconds. The pill stops by itself after 10 minutes with no speech.

Choose the form in Settings, section "Dictate and Talk". The default is "Hold it while you speak". The other is "Press to start, press to stop".

### Talk

Talk lets you speak with one Claude pane with no hands. Each spoken turn goes to the pane. The pill speaks the reply, and then listens again.

- Start it with the palette entry "Talk to this pane", with the menu of a pane, or with the key of Talk.
- The target is the pane that has the focus at the start.
- A turn ends after 1.2 seconds of silence.
- Say "stop" or "para" alone to end the mode. A click on the pill, the key of Talk and a closed pane also end it. So does a silence of 10 minutes.

The pill shows a small mark when the microphone is open with no key held.

The pill speaks only the short text above the line "On screen only". Each turn is also saved as text. `agentsi transcript` lists the sessions, and `agentsi transcript <session>` prints one.

### The language and the voices

The voice speaks the language in Settings, section "Voice": English or Spanish. For another language, it speaks English. Each agent has its own voice. Spanish has three voices, so some agents share one.

The voice reads no code, tables or paths. It says that they are on the screen, or it says "a file" or "a path".

Choose the voice of each agent in the section "Voice". Press the play button beside a voice to hear it. The speed goes from 0.75x to 2x, and the voice keeps its pitch. [VOICES.md](../../VOICES.md#change-a-voice) says how to change the sound of a word.

### ElevenLabs

ElevenLabs is a second voice, from a service on the internet. It is off until you turn it on. **With ElevenLabs on, the text of each message that you play, and of each reply in Talk, leaves this machine and goes to elevenlabs.io.**

1. Open Settings, section "ElevenLabs", and paste your API key. The key needs access to Text to Speech, Voices, Models and User.
2. Press "Add key". AgentSI tests the key and stores it in the keyring of your system, or in a file that only you can read if there is no keyring. It never shows the key again.
3. Turn on "Speak with ElevenLabs". The section then shows the model, the voices and the use of this month.

Choose a default voice, and a voice for each agent that needs its own. A sample costs a few credits. The use is the one of your whole account.

If ElevenLabs does not work, the local voice speaks the same text. The section says why: a key that does not work, a locked keyring, no credits or no network. "Replace key" and "Remove" are in the same section.

### The vocabulary

No speech model knows the names of your products. The vocabulary fixes them. It is a list of terms, each with the forms that the model hears. The core replaces a heard form with its term in each transcript.

Edit it in Settings, section "Dictate and Talk", "Words that dictation corrects". The core seeds it once from your product names.

## Keys

The window has 17 keys. On macOS, `Cmd` takes the place of `Ctrl`.

| Key | Action |
|---|---|
| `Ctrl+Shift+P` | Search: the command palette |
| `Ctrl+Shift+N` | New terminal |
| `Ctrl+Shift+T` | New Claude session |
| `Ctrl+Shift+B` | Open or close the sidebar |
| `Ctrl+Shift+D` | Open or close the detail |
| `Ctrl+,` | Settings |
| `Shift+F10` | Menu of the row or of the terminal |
| `Ctrl+Tab` | Next project, and with `Shift` the previous one |
| `Ctrl+1` to `Ctrl+9` | Go to a project |

The window takes no key that a terminal program needs, so `Ctrl+K` and `Ctrl+T` reach the terminal. A key that you changed in an earlier version stays, if its action still exists.

The section "Keys" of the Settings screen lists each action with its key. Press Change, then press the new key. Press Escape to cancel. Press "Use default" to go back to the default.

The editor refuses a key and says why in these cases:

- the key has no `Ctrl`, `Alt` or `Super` (a function key is fine),
- the key belongs to the terminal (`Ctrl+Shift+C` and `Ctrl+Shift+V`),
- the key is `Ctrl` with one letter, which terminal programs read,
- another action has the key. The message names that action.

A new key works at once. AgentSI saves only the keys that differ from the defaults.

![The Settings screen scrolled to the section Keys. A filter field and a list of actions show, each with its key and a Change button.](img/settings-keys.png)

*The section "Keys".*

### The dictation key

A Wayland app cannot read a global key. So the compositor runs one command when you press the key and another when you release it. On Linux, AgentSI supports Hyprland.

AgentSI never edits your Hyprland config. It writes a bind file in its own config folder. You add the include line to your config one time.

1. Open Settings and find the section "Dictate and Talk".
2. Press Change, then press the key.
3. If another bind holds the key, AgentSI refuses it and names that bind.
4. Press Copy on the include line, and add the line to your Hyprland config.
5. When Hyprland holds the bind, the section shows "It works."

After that, a new key needs no hand edit. AgentSI writes the bind file and applies it at once. The section also says when the line is missing in your config, when the desktop has an older key, and when something else has the key. The Remove button writes an empty bind file, so the include line stays valid.

The second key, "Talk", starts and stops Talk. It uses the same bind file. [CONTRIBUTING.md](../../CONTRIBUTING.md#dictation-key-hyprland) has the lines to write by hand for each form of the Hyprland config.

![The Settings screen scrolled to the section Dictation key. It shows the two commands to bind and the Mode choice, Hold to dictate or Press to start, press to stop.](img/settings-dictation.png)

*The dictation key in an older version.*

## Data

The data root is the folder that holds your data: `~/.local/share/agentsi/data`, or `$XDG_DATA_HOME/agentsi/data` if you set that variable. The section "Data" of the Settings screen shows it. To use another disk, stop AgentSI, move the folder, and then set the variable.

| In the data root | What it holds |
|---|---|
| `agentsi.db` | The SQLite file: settings, registry, roles, minutes, decisions, stories, memory, transcripts of Talk and the index |
| `workspace/` | The audio of the calls |
| `logs/` | The log files |
| `backups/` | The backups |

AgentSI never makes a git commit in the data root. If you keep the folder in a git repo, that repo and its history stay as they are, and you make the commits. Only the core opens the SQLite file.

The config folder (`~/.config/agentsi`) holds only what the system reads, for example the bind file of the dictation key.

### Data from version 0.2.0

Version 0.2.0 could keep its data in any folder, and its settings in files. The first start of this version copies the data to the data root and checks the copy. It reads each settings file once. It never changes or deletes the old folder and the old files.

- The section "Data" of the Settings screen names the old folder. You can delete it when you are sure that you do not go back.
- If an old settings file cannot be read, the app names the file and uses the default. Correct the file, and the next start reads it.
- A change in an old file has no effect after the first start.
- A file `voices.toml`, `lexicon.toml` or a role file that you changed in the old folder is in the database too.
- A secret does not go into the database. If the old `git.toml` holds a password or a token, the app says so and leaves that key out. Give it to git itself, for example with a credential helper.

### Backups

The core makes a backup each day. It writes `backups/agentsi-<date>.db`, and it keeps the last 14. The backup holds all that the database holds: also your settings, your registry and the roles that you changed. The audio of the calls is not in it. Run `agentsi backup` to make one now.

To go back to a daily backup of the same version, stop the core. Copy the backup file over `agentsi.db`, and delete `agentsi.db-wal` and `agentsi.db-shm` if they exist. Then start the core.

An update can change the form of your data. Before that, the core writes one more backup, `backups/agentsi-schema-<number>-<date>.db`, and checks it. Without this backup, the core does not change your data, and the app says why. AgentSI never deletes these backups. To undo an update, read [Go back to the previous version](go-back.md).

### Old data in Postgres

Early versions of AgentSI kept the data in Postgres. **Version 0.2.0 is the last version that imports it.** This version does not read Postgres, and it changes nothing there. If you still have data in it, import it with 0.2.0 before you start a newer version. A newer version can change `agentsi.db`, and 0.2.0 cannot open the file after that.

1. Get the code of 0.2.0 in a new folder: `git clone --branch v0.2.0 https://github.com/matiaslapolla/agentsi agentsi-0.2.0`. Build it there with `cargo build --release`. The next step also needs Docker, Node 24 and pnpm.
2. In that folder, run `pnpm install`, then `node packages/cli/bin/agentsi.mjs up`. It starts the database and brings its tables to the last form.
3. Close the app and stop the core: `systemctl --user stop agentsi-core`.
4. Run `target/release/agentsi-core import-postgres postgres://agentsi:agentsi@127.0.0.1:5561/agentsi`. It adds the rows that `agentsi.db` does not have. It replaces no row.
5. Read the result. Each table must say `ok`. Then start this version.

### Clear data

The section "Data" of the Settings screen deletes what you select. A backup runs first. If the backup fails, nothing is deleted.

| Item | What goes |
|---|---|
| Project | Each row and file of one product, and its registry entry |
| Meetings | The minutes of one product, all or older than a date, with their decisions and calls |
| Stories | The stories of one product that are done or rejected. Worktrees and branches stay |
| What the agents learned | Memory, briefs and reflections of one product |
| Audio of calls | The `audio/` folders. The minutes stay |
| Transcripts of Talk, Logs, Backups | The files of each kind. Backups keeps the newest, and each backup from before an update |

1. Check the items to delete. Choose a product or a date where the item allows it.
2. Press "Show what goes". The screen shows the counts of rows and files, and the bytes.
3. Press Delete, and Delete again in the question. The screen shows the backup path and any file that could not go.

A product with a running pane, meeting or story session is refused. AgentSI never deletes a repo, a branch, a worktree or a model.

The CLI does the same: `agentsi clear <item> [--product <id>] [--before <date>] [--yes]`. Without `--yes` it prints the plan and deletes nothing.

![The Settings screen scrolled to the section Data. The data kinds each have a check box and a product button, and the button Review comes before the button Delete.](img/settings-data.png)

*The section "Data" in an older version.*

## The CLI and the Claude Code plugin

### The CLI

`agentsi help` lists the commands. Each command is a client of the core. These are the ones you use most:

| Command | What it does |
|---|---|
| `agentsi doctor` | Checks the tools that AgentSI needs |
| `agentsi whoami` | Finds the product of a folder |
| `agentsi desk` | Prints the front desk of a product as JSON |
| `agentsi status` | Prints the state, the pending decisions and the last minutes |
| `agentsi meet` | Runs a meeting |
| `agentsi ask` | Asks one role one question |
| `agentsi decision pending`, `agentsi decide` | List the decisions that wait, approve or reject one, or take a verdict back |
| `agentsi story` | Propose, approve, run and review stories |
| `agentsi reflect` | Curates memory and may propose a prompt change |
| `agentsi agents` | Show, make, edit, copy, archive and try agents, and bring back a version. `agentsi roles` is the old name |
| `agentsi reset` | Return agents to the ones for all products |
| `agentsi audit` | Checks the health of a product, with no model call |
| `agentsi archive`, `agentsi restore` | Hide an item from the lists, bring it back |
| `agentsi settings` | Lists, reads and changes the settings |
| `agentsi backup`, `agentsi clear` | Back up the data, delete data |
| `agentsi web` | Opens the desktop app |
| `agentsi mcp` | Runs the MCP server on stdio |

### The Claude Code plugin

Run `/agentsi` in a product repo. The PM greets you with the state of the product, the pending decisions and the last minutes. From there you can ask, convene a meeting, consult one role, decide and manage stories.

- `/agentsi setup` writes the brief and the roster.
- `/agentsi audit`, `/agentsi agents`, `/agentsi reset` and `/agentsi reflect` run the matching commands.

The plugin also gives Claude Code the roles as subagents and the `agentsi` MCP server. The server has the tools `search`, `get_doc`, `list_minutes`, `pending_decisions` and `role_memory`.

A hook asks before each `git push` and `gh pr create` while the plugin is on. It is a prompt, not a security boundary. To turn it off, run `claude plugin disable agentsi@agentsi`.

A global role that you change or add stays in your data folder, and the app and `agentsi` use it. The subagents of the plugin are the roles of the release.

---

Next: the [README](../../README.md) for the project, [CONTRIBUTING.md](../../CONTRIBUTING.md) to build and test, and [CONTEXT.md](../../CONTEXT.md) for the terms.
