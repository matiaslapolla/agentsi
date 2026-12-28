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
| `espeak-ng` | the voice and calls (optional) |
| `gh` | open issues in the knowledge base (optional) |

### Steps

1. Run this command on Linux x86_64. It lists what it will change and asks.

   ```sh
   wget -nv -O- https://github.com/matiaslapolla/agentsi/releases/latest/download/get-agentsi.sh | sh
   ```

2. Open AgentSI from the launcher, or run `agentsi-app`.
3. Add your first product on the Setup screen. See [Products](#products).
4. Run `agentsi doctor`. It checks each tool and names the feature that a missing tool blocks.

The command installs the programs in `~/.local/bin`, the systemd user services, the desktop entry and the Claude Code plugin. It changes nothing outside your home folder, and it never replaces a file that AgentSI did not write.

- To update, run the same command again.
- To remove AgentSI and keep your data, run `agentsi-uninstall`.

To install your own build, follow [CONTRIBUTING.md](../../CONTRIBUTING.md), then run `make release` and `make install`. The app starts the core by itself when no core runs.

### The Claude Code plugin

The plugin gives Claude Code the `/agentsi` front desk. The install command adds it from GitHub, at the version of the programs. It needs Claude Code and `git`. The plugin runs the `agentsi` command, so `agentsi` must be on the `PATH` of Claude Code.

## The window

The window has the top row at the top, a sidebar at each side, and the main area in the middle. The main area shows open things: terminals and pages. A page is a screen of a product, such as Agents, Meetings or Tickets. The main area splits into four zones at most.

### The sidebar tree

The sidebar lists your products. The header "This device" shows the link to the core.

Each product opens like a folder. Under it you see what runs or stays open:

- the pinned terminals first, then each open terminal and page of the product,
- each terminal pane of the product, with its status dot,
- each running meeting, with its phase,
- each story session that is not done, with its state,
- a running reflection.

A closed page has no row. A click on a row shows the open thing, or opens it. A closed product shows a count of its running items. The tree stays open or closed after a restart.

You give a label and a color to a product, a pane or a tab. You put products into named groups. AgentSI keeps them in its database.

![The app window. The sidebar lists the products Harbor, Lumen and Orchard. Lumen and Orchard sit in the group Clinics with labels and colors. Under Lumen, three terminals, a running meeting and a story session show. The tab bar has a colored tab group for Lumen and a collapsed group for Orchard.](img/window-tree.png)

*The sidebar tree. A product shows its terminals, its meeting and its story sessions.*

This tree is the Products pane. The app has three panes: Products, Files and Alerts. The ☰ button at the right end of the top row opens the app menu. Its first three entries open or hide the panes, and a check marks each open pane. The ☰ button shows the count of the alerts of every product that you did not see. The app menu also holds New terminal, Settings, the Guide, the terminal navigation and Quit.

The focused product is the product of the space on screen. Files and Alerts follow it, whether you show the space from the main area, the Products pane, the top bar, the palette or a pinned terminal.

- A pane entry of the app menu opens or hides its pane. The keys are `Ctrl+Shift+O` for Products, `Ctrl+Shift+J` for Files and `Ctrl+Shift+N` for Alerts. `Ctrl+Shift+H` hides each open pane, and the next press shows the same panes again.
- Files shows the folders and files of the focused product. `Ctrl+Shift+E` opens Files and puts the focus in the tree. On Home, Files keeps the last product.
- Alerts shows the alerts of the focused product. Turn on "All products" to see the alerts of every product. On Home, Alerts shows every alert.
- The window has two sidebars for panes: left and right.
- The button at the end of the tab strip collapses a sidebar to a rail: one icon for each open pane. A click on an icon expands the sidebar with that pane in front. `Ctrl+Alt+B` collapses or expands the left sidebar, and `Ctrl+Alt+Shift+B` the right one. The app keeps the collapsed sidebars after a restart.
- Drag the inner edge of a sidebar to resize it. A sidebar is 180 px wide at least, and half the window at most. A double click on the edge sets it back to 248 px.
- A sidebar holds pane stacks. A stack holds one pane, or more panes as tabs. A click on a tab brings its pane to the front. Two stacks in one sidebar share its height. Drag the edge between them to resize them.
- Each stack shows a tab for each of its panes, also a stack of one pane. Drag the tab of a pane to move it. Drop it on a stack to add it as a tab. A line shows each other place where it can go: between the stacks of a sidebar, and at the edge of an empty sidebar. Escape ends the drag and changes nothing.
- The side columns inside a screen resize the same way: the section list of Settings, the list and the commit list of Git, and the desk conversation. A double click on the edge sets the first width again.
- The app keeps the panes, their stacks, their places and their sizes for the next start. A pane of the old bottom column opens on the right. An older `layout.json` goes to `layout.v3.json.bak`, and the app starts with the default panes.

"Terminal navigation" in the menu ☰ of the top row chooses where the terminals show. The change applies at once.

- Products pane (the default): the tree lists the terminals of each product.
- Top bar: the top row has the product select, the pinned terminals, one tab for each open terminal and page of the focused product, and a + button for a new terminal. The tree lists no terminal.
- With one zone, the main area shows no header. With two zones or more, each zone shows a thin header with the title of what it shows. Drag the header to move it, use its button to close it, and right-click it for its menu.

To pin a terminal, use "Pin tab" in the menu of its row or its tab. A pinned terminal shows from every product. Only a terminal pins, not a screen.

- Products pane: the section "Pinned" comes first in the tree, and lists the pinned terminals of every product in pin order.
- Top bar: the pinned terminals come right after the product select. They stay when you select another product.
- A click on a pinned terminal of another product shows the space of that product and focuses the terminal. The terminal does not move.
- A pinned terminal has no close button. A close from its menu asks one Confirm, and the pin goes with it.
- `layout.json` keeps the pinned terminals. At start, a pinned terminal that the core does not know goes.

You can put the rows of a product into folders. A folder row shows an arrow, a name and the count of its rows. A click on it opens or closes it.

- "New folder…" in the menu of a row makes a folder with that row.
- "Move to folder…" moves the row to a folder that exists, or makes a new one. "No folder" takes it out. A folder with no rows goes away.
- Drag a row onto a folder row of the same product to move it there.
- `layout.json` keeps the folders.

### The Tickets page

The Tickets page shows the tickets and the stories of one product. `Ctrl+Shift+I` opens it for the active product. When it is open for that product already, the key shows it and opens no second one. The palette entry "Open the tickets of the active product" does the same.

- Write a title in the field and press `Enter` or "Add". The page adds a note with you as the author.
- The tickets come first: Open, Waiting, and Done of the last 14 days. Dropped tickets show with their filter.
- The section "Planning" lists the stories and tasks that are not implemented and not archived.
- A click or `Enter` on a row opens the Ticket screen or the Story screen. The arrow keys move the cursor over the tickets and the stories. A right click on a ticket row opens the ticket menu.
- A ticket that a Claude pane adds shows at once.
- In a narrow zone, a row drops its meta line first, then its tags. The title stays on one line.

The Agents page lists the agent trees of the terminals of one product, the focused terminal first. A click on a row shows its terminal. The palette entry "Open the agents of the active product" opens it.

In the Files pane:

- A folder reads its entries when you open it. A file that a terminal makes shows within a second.
- A name that git sees as changed, new or ignored says so with a word and a color. The eye button shows or hides the ignored entries.
- Keys: the arrows move and open or close folders, `Home` and `End` go to the ends, and `Enter` opens a file.
- The field at the top filters the names that the tree read.
- The menu of a folder has New file, New folder, Rename, Move to trash, Open terminal here, Copy path, Reveal in system and Add to favorites. The menu of a file has Open, Open with `$EDITOR` in a terminal, Rename, Move to trash, Copy path and Reveal in system.
- New file, New folder and Rename show a name field in the tree. `Enter` makes the change. `Escape` cancels. A name such as `docs/tmp` makes each folder on the way.
- Move to trash asks one Confirm and moves to the system trash. Nothing deletes for good.

### Zones

- A zone shows one open thing. It has no tab bar, and a thin header when the main area has two zones or more. Choose what it shows from the Products pane, the top bar or the palette.
- "Split right" and "Split down" in the menu of a terminal open a new terminal beside it. In the menu of a page they move the page to a new zone beside its zone.
- Drag the header of a zone to the edge of another zone to make a zone there.
- The main area holds four zones at most. A fifth split does not happen, and a notice says why.
- When you close a terminal, it stops. When you close the window, the core and its terminals keep running.

### Context menus

A right-click on an object opens a menu with its actions. Each action also has a palette entry.

| Object | Some of its actions |
|---|---|
| Product | New terminal, Open desk, Start meeting, New story, Reflect, Label and color, Move to group, Archive |
| Pane or tab | Rename, Color, Add to tab group, Talk to this pane, Split right, Split down, Close others |
| Page | Add to favorites, Add to tab group, Split right, Split down, Close |
| Story session | Open, Review, Accept, Reject, Open a terminal in the worktree |
| Meeting | Open, Cancel |

### The command palette

Press `Ctrl+K`. The palette lists every action of the app. Type a few letters and press `Enter`. The palette shows the key of each action.

![The command palette with the letters "meet" typed. It lists the actions that open the minutes, open or start a meeting and cancel it, each with its key.](img/palette.png)

*The command palette. It finds each action by its name or its key words.*

### The screens

| Screen | Key | What it shows |
|---|---|---|
| Front desk | `Ctrl+Shift+D` | State of the product, pending items, last minutes |
| Meetings | `Ctrl+Shift+G` or `Ctrl+Shift+L` | The running meeting, the start row and the list of minutes |
| Minutes | Click a row of the Meetings page | One minutes |
| Meeting | Palette: "Open the meeting of the active product" | A live meeting, one role card for each role |
| Call | `Ctrl+Shift+P` | The player of a meeting call |
| Stories | `Ctrl+Shift+S` | The stories of the product and their review |
| Tickets | `Ctrl+Shift+I` | Each ticket of the product, with filters by kind, state, assignee and author, and the Planning section |
| Agents | Palette: "Open the agents of the active product" | The agent trees of the terminals of the product |
| Memory | `Ctrl+Shift+Y` | What each agent learned, and the reflections |
| Roles | `Ctrl+Shift+R` | The agents of the product, and what is special to each |
| Git | `Ctrl+Shift+B` | Branch, changed files and diff. You stage files, commit, see the diff of a commit, switch branches, fetch, pull and push here |
| Setup | Palette: "Set up a new product" | Register a product or update its brief |
| Settings | `Ctrl+,` | Your name, look, voice, keys, health of the tools, backup and data |

Other keys: `Ctrl+T` opens a terminal in the active product. `Ctrl+Shift+T` opens `claude`. `Ctrl+1` to `Ctrl+9` select a product. On macOS, `Cmd` takes the place of `Ctrl`.

The app binds no key that a terminal program needs, such as `Ctrl+C` or `Ctrl+W`. The exceptions are `Ctrl+K` and `Ctrl+T`.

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
| Old layout | One switch for each feature page |

The section "Terminal" changes each open terminal at once. The history and the program apply to new terminals. If the program does not exist, a new terminal uses `$SHELL`, else `/bin/sh`, and the section says so.

With the switch in the section "GitHub" on, AgentSI starts the program `gh` with your account: when a project opens, after a push, and each minute while a check runs. With the switch off, it does not start `gh` for this.

The section "Health" shows first what is missing or does not work, and what that stops. "Check again" runs the checks of `agentsi doctor` again. In the section "Data", "Back up now" copies the database into the backups folder and shows the path of the copy.

The section "Old layout" has one switch for each feature page: Desk, Git, Voice, Setup, Roles, Memory and Guide. Each switch is off at the first start.

- When a feature page is off, its rows go from the Products tree, its entries go from the menus, and its sections go from Settings. Voice has the sections Voice, ElevenLabs, and Dictate and Talk.
- A tab of the page that is open stays open until you close it.
- The palette opens each page always. Type "Page:" and the name, for example "Page: Git".

AgentSI keeps each setting in its database. You can also change one with a command, and the window shows the change at once:

```sh
agentsi settings list
agentsi settings get terminal.font_size
agentsi settings set terminal.font_size 15
agentsi settings set terminal.font_size --default
```

`agentsi settings list` prints each name and its value. A star marks a value that differs from the default. `set` refuses a value that the setting cannot have, and says which values it takes. The labels, the colors, the groups, the favorites, the layout and the dictation key change only in the window.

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

1. Click "New product" at the end of the product list. The Setup screen opens.
2. Type the absolute path of the repo, or click "Browse…". Click "Read the folder".
3. Optional: click "Draft with Claude". The button shows the cap of 0.50 USD. Click it again to confirm. Claude reads up to 15 files and fills the forms.
4. Check the five forms: Product, Objectives, Roster, Models and Stories mode. A field with the mark "no data" is empty because the files do not answer it.
5. Click "Review". The screen shows the plan. Nothing is written yet.
6. Click "Confirm". The app registers the product, writes the brief and the roster, and opens the front desk.

The Setup screen writes nothing into your repo. In the Claude Code plugin, `/agentsi setup` does the same by interview.

To change a product later, open the product menu and click "Update the brief". You can also edit the owner name and language in the section "You" of the Settings.

You can also add the product in Claude Code: open a session in the repo and run `/agentsi setup`. The PM interviews you and writes the brief and the roster. Then run `agentsi whoami` in the repo to check the match.

![The front desk of the product Lumen. It shows the pending decisions, the number of minutes, the index and the cost, with Approve and Reject buttons.](img/front-desk.png)

*The front desk of a product. It shows the state, the pending decisions and the last minutes.*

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

Use any of these three ways:

- In the app, write the question in the start row of the Meetings page (`Ctrl+Shift+G`) and press "Start". Or open the Meeting screen from the palette, write the question and press "Start the meeting".
- In a terminal, run `agentsi meet --question "What should we focus on this week?"` in the product repo.
- In Claude Code, run `/agentsi` and ask for a meeting.

Before you start, the Meeting screen has one check box for each agent of the roster. The PM stays on, because it writes the synthesis. "Ask one role" sends one question to one role. It asks one Confirm, because it costs money, and shows the answer in a panel. "Show the context" shows the Markdown that the next meeting reads.

The Meeting screen shows one role card for each role and one for the synthesis. A role card shows the state, the seconds, the cost and the text of the run. A row holds 3 role cards, or 2 or 1 on a narrow screen, and the rows that do not fit scroll. You can cancel a meeting while it runs.

![The Meeting screen with a meeting in progress. The role cards of the roles pm, dev and qa show their tool lines and answers, and each role card is marked running.](img/meeting.png)

*A meeting in progress. Each role answers in its own role card.*

The steps of a meeting:

1. You ask a question, for example with `agentsi meet`.
2. AgentSI makes a snapshot: the index and the context.
3. Dev, QA, Social and Scout answer in parallel.
4. The PM writes the synthesis.
5. A check in code validates the minutes. If the check fails, the PM repairs the minutes once.
6. AgentSI stores the minutes.

After step 6, you mark the priorities and decide. With `--audio`, AgentSI also renders the call.

*The steps of a meeting. If the check fails, the PM repairs the minutes once.*

### The Meetings page

The Meetings page shows the meetings of one product. `Ctrl+Shift+G` opens it for the active product, or shows it when it is open.

From the top, the page shows:

1. The live row, while a meeting of the product runs. It shows the question and the phase. Click it to open the Meeting screen.
2. The start row: a question field and the button "Start". "Start" runs a meeting with the roster of the product. It costs money. While a meeting of the product runs, "Start" is disabled.
3. The minutes of the product, newest first. Click a row to open its minutes. Click its play mark to open its call.

### Read the minutes

Open the Meetings page with `Ctrl+Shift+L` or `Ctrl+Shift+G`. Each row of the minutes shows the question, the id, the date, the marks and the status. Press `Enter` or click to open one minutes.

One minutes has five views: Priorities, Disagreements, Decisions, Agents and Usage. The header shows the check result and the cost.

On the view Decisions, a decision that waits has Approve and Reject. One press decides: the app waits 5 seconds, and Undo takes the decision back in that time. If you close the app in those seconds, the decision applies. An approved decision with an action has "Run in Claude".

![One minutes with its question, the buttons Listen and Archive, the figures, and the views Priorities, Disagreements, Decisions, Agents and Usage.](img/minute.png)

*One minutes. The buttons "Listen" and "Archive" sit with the question.*

### Listen to the call

A call is the audio of a meeting. Each role speaks its part with its own voice. The Call screen plays it and lights the role that speaks.

You reach the call in three places:

- On the Meetings page, a play mark shows on each row that has a call. Click the mark to open the Call screen.
- On one minutes, the button "Listen" opens the Call screen. A minutes with no call shows "Make the call" in its place.
- On the Meeting screen, "Listen" shows after the minutes of the meeting have a call.

![The Minutes screen of Lumen. Three meetings are listed, and a play mark shows on the row that has a call.](img/minutes-list.png)

*The Minutes screen. A play mark shows on each row that has a call.*

"Make the call" renders the call with the voices of the core. It takes minutes. The button shows the progress, segment by segment. You need the Kokoro model (see [Voice](#voice)) and `espeak-ng`.

You can also run `agentsi render <minutes-id>`, or add `--audio` to `agentsi meet`.

On the Call screen, `Space` plays or pauses. `Left` and `Right` move between segments. `L` marks the call as listened. A call that plays to its end gets the mark. A click on a segment plays from its start. `Ctrl+Shift+P` opens the call of the open minutes.

![The Call screen. The circle P of the role PM is lit while the call plays, with the controls Pause, Previous, Next and Speed above the transcript.](img/call.png)

*The Call screen. The circle of the speaking role is lit.*

## Decisions and priorities

The minutes hold two kinds of items that wait for you. A priority waits for your mark. A decision waits for your approval.

### The desk

The front desk lists the pending items of the product: the priorities with no mark and the decisions that wait. A decision shows its text, its reason and its action. Use the buttons Approve, Reject and Archive. On the keyboard, `A` approves, `R` rejects and `X` archives the decision under the cursor. A priority has the buttons Accept, Change, Reject and New, and the keys `A`, `C`, `R` and `N`. `Enter` opens the minutes of the item.

The desk has three more buttons. "Update the index" reads the repos of the product again. "New decision" opens a form with the text, the reason and an optional action. "Show archived" lists the archived decisions, each with Restore.

After you approve a decision that has an action, the button "Run in Claude" opens a Claude pane in the folder of the product with that action. Nothing runs before you click it.

The conversation at the right of the desk has two selects, "Model" and "Effort". Each lists "Role default", then Fable, Opus, Sonnet and Haiku, or low, medium, high, xhigh and max. "Role default" uses the model or the effort of the `pm` role. The desk model and the desk effort are for this conversation, and they stay after a restart. "New conversation" takes them along, and keeps the old conversation in the product. "Stop" ends the reply and keeps its text. A pick applies to the next message. A pick while a reply runs does not end the reply: the reply finishes with its model, a note says which model the next message uses, and the next message uses the new model. The palette entries "Desk: Choose model…" and "Desk: Choose effort…" make the same pick. The pick changes the desk conversation only, and meetings keep the model of their roles.

An approved decision can carry an action. The action says what an agent does after your approval. A decision that AgentSI could not apply shows the reason.

### Mark the priorities

On the view Priorities of one minutes, each priority has the buttons Accept, Change and Reject. A button "New" flags a priority that you did not have in mind.

- Keys: `A` accepts, `C` changes, `R` rejects and `N` flips the "new" flag.
- You can change a mark later.
- The marks feed the reflection. See [Roles learn](#roles-learn).

![The Priorities tab of a minutes. The first priority is marked as changed, and the button Change is filled.](img/priorities.png)

*The Priorities tab. The button of the current mark is filled.*

### From the terminal

```sh
agentsi mark --pending              # list what waits for you
agentsi mark                        # walk through it, one item at a time
agentsi mark <minutes-id> 1 accepted
agentsi decide <decision-id> approve
```

### Archive

Archive hides a minutes, a decision, a story or a product from the lists and counts. It deletes nothing. Bring an item back with Restore: on the desk for a decision, on the story screen for a story, and in the sidebar for a product ("Show archived products"). In a terminal, run `agentsi restore`. To delete data, see [Data](#data).

## Stories

A story is one unit of work with 2 to 5 criteria. After you approve it, a story session builds it in a separate branch. Stories mode is off until a product has a `stories` block in the registry.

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

The Stories screen opens with `Ctrl+Shift+S`. A merge, a delete and an action that costs money show what they will do first, and run after you press Confirm.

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

Each meeting leaves a log: which checks failed, which sources a role invented, and what it cost. Your marks say which priorities helped.

### Reflect

`agentsi reflect` reads the log and the marks. The Memory screen has the same action: the button "Reflect" asks one Confirm, the box "Memory only" skips the prompt proposal, and "Cancel the reflection" stops a run. It adds and retires memory items of each agent. The next meeting uses them. It calls a model, so it costs money.

If a role fails often, the reflection proposes a new prompt. A replay tests the prompt on old meetings. The prompt passes only if no metric gets worse, and it waits for your decision.

The steps of the learning:

1. A meeting records its minutes and its log. You mark the priorities.
2. `agentsi reflect` reads the log and the marks.
3. The reflection curates the memory, which holds items for each agent. The next meeting uses the memory.
4. If a role fails often, the reflection proposes a new prompt. It becomes a new version of the agent, and the old version stays.
5. A replay tests the prompt on old meetings.
6. If the replay passes, the prompt waits for your decision. You approve it with `agentsi decide`.

*How the roles learn.*

### Memory

The Memory screen (`Ctrl+Shift+Y`) shows the items of each agent, newest first. Each item shows how often it helped or hurt.

- Retire an item with `X`. The screen shows the item first and writes after you press Confirm.
- Revert a reflection that changed memory. The screen shows what it undoes first.
- Approve or reject a pending prompt proposal.

![The Memory screen of Lumen. Memory items are grouped by role, PM, Dev and QA, each with a Retire button.](img/memory.png)

*The Memory screen. Items, reflections and proposals.*

### Agents

An agent has a name, a purpose, a prompt, a model, a memory, permissions and a voice. It works for one product or for all of them. `pm`, `dev`, `qa`, `scout` and `social` are templates that you can start from.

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
- The Roles screen shows the agents of the product. "Update the brief" opens the Setup screen. Validate checks them. "Definition" on a row shows the resolved definition of that agent. The reset plan has a box "Also delete the memory".
- `agentsi agents` prints the agents. `agentsi reset <agent>` archives the agent of the product, so the agent for all products works there again.
- [Agents](#agents) says how to make and change one.
- `agentsi audit` checks the config, the meetings, the marks and the memory. It makes no model call.

![The Roles screen of Lumen. The roster lists the roles PM, Dev and QA with their model and effort, and each role has a reset button.](img/roles.png)

*The Roles screen.*

## Voice

You can dictate into a terminal pane, talk to a Claude session with no hands, and hear the replies. The pill does the listening and the speaking. It runs as its own program, `agentsi-pill`.

### Download the models

Open Settings, section "Voice". The part "Downloads" lists each model with its size, its license and its state. Press Download, and a bar shows the progress. Each file has a pinned SHA-256 hash, and a wrong file is deleted.

- Speech in: Parakeet TDT v3. It turns your voice into text on your machine.
- Speech out: Kokoro. It speaks the replies and renders the calls. It needs `espeak-ng`.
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

The section "Keys" of the Settings screen lists each action with its key. Press Change, then press the new key. Press Escape to cancel. Press "Use default" to go back to the default.

The editor refuses a key and says why in these cases:

- the key has no `Ctrl`, `Alt` or `Super` (a function key is fine),
- the key belongs to the pane (`Ctrl+Shift+C` and `Ctrl+Shift+V`),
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
| `agentsi.db` | The SQLite file: settings, registry, roles, minutes, marks, decisions, stories, memory, transcripts of Talk and the index |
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
| Meetings | The minutes of one product, all or older than a date, with their marks, decisions and calls |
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
| `agentsi meet` | Runs a meeting. `--audio` renders the call |
| `agentsi ask` | Asks one role one question |
| `agentsi mark`, `agentsi decide` | Mark priorities, approve or reject decisions |
| `agentsi story` | Propose, approve, run and review stories |
| `agentsi reflect` | Curates memory and may propose a prompt change |
| `agentsi agents` | Show, make, edit, copy, archive and try agents, and bring back a version. `agentsi roles` is the old name |
| `agentsi reset` | Return agents to the ones for all products |
| `agentsi audit` | Checks the health of a product, with no model call |
| `agentsi render` | Renders the call of a meeting |
| `agentsi archive`, `agentsi restore` | Hide an item from the lists, bring it back |
| `agentsi settings` | Lists, reads and changes the settings |
| `agentsi backup`, `agentsi clear` | Back up the data, delete data |
| `agentsi web` | Opens the desktop app |
| `agentsi mcp` | Runs the MCP server on stdio |

### The Claude Code plugin

Run `/agentsi` in a product repo. The PM greets you with the state of the product, the pending decisions and the last minutes. From there you can ask, convene a meeting, consult one role, mark, decide and manage stories.

- `/agentsi setup` writes the brief and the roster.
- `/agentsi audit`, `/agentsi agents`, `/agentsi reset` and `/agentsi reflect` run the matching commands.

The plugin also gives Claude Code the roles as subagents and the `agentsi` MCP server. The server has the tools `search`, `get_doc`, `list_minutes`, `pending_decisions` and `role_memory`.

A hook asks before each `git push` and `gh pr create` while the plugin is on. It is a prompt, not a security boundary. To turn it off, run `claude plugin disable agentsi@agentsi`.

A global role that you change or add stays in your data folder, and the app and `agentsi` use it. The subagents of the plugin are the roles of the release.

---

Next: the [README](../../README.md) for the project, [CONTRIBUTING.md](../../CONTRIBUTING.md) to build and test, and [CONTEXT.md](../../CONTEXT.md) for the terms.
