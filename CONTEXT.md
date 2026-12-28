# AgentSI

AgentSI is an agency of role agents that the owner opens inside any of their products from Claude Code. The roles read the product, meet, and give the owner priorities and decisions to approve. Nothing acts without the owner's approval.

## Language

### The agency

**Owner**:
The person who runs the products, approves the work of the agency, and gets the minutes and the call. The settings `owner.*` give their name and the language of the prompts.
_Avoid_: User, admin

**Product**:
One front that the owner runs and that AgentSI knows by its paths in the registry. Examples: a web app, a mobile app, a landing page, AgentSI itself.
_Avoid_: Project, client, repo

**Registry**:
The list of products and the paths that belong to each one, plus the owner block.
_Avoid_: Config, catalogue

**Instance**:
The agency bound to one product for one Claude Code session.
_Avoid_: Agency session, run

**Front desk**:
The conversation that `/agentsi` opens, held by the PM, from which the owner asks, convenes a meeting or consults one role.
_Avoid_: Lobby, chat, home

**Conversation**:
A thread of messages between the owner and one agent in charge, in one product. A product has many. The code calls it `thread`. It has a title, a state, a draft and a queue, and it can go to the archive. The front desk screen shows the newest one.
_Avoid_: Desk conversation, desk session (in new text)

**Queue**:
The owner messages of a conversation that wait for the end of a run.
_Avoid_: Backlog, pending messages

**Owner message**:
One text that the owner sends in a conversation, with its attachments. It is not a turn of Talk.
_Avoid_: Prompt, turn

**Reply**:
What the agent writes for one owner message, up to the end of its run. It streams as Markdown.
_Avoid_: Answer, response

**View**:
One native component in a conversation. The closed `enum View` in `agentsi-proto` is the catalog. Claude shows a view with a `show_<kind>` tool of the MCP server.
_Avoid_: Widget, card (when you mean the catalog entry), generated UI

**Object view**:
A view that names stored objects by id and reads them from the core. It shows no text that Claude copied. The decisions view is one.
_Avoid_: Rich message

**Desk note**:
One line about a write of product data, which the core adds to the next owner message. An example is "The owner approved decision 14." The pane `/agentsi` and the app both cause desk notes.
_Avoid_: Sync message, system message

**Desk model**:
The model that the owner picked for one conversation. With none stored, the conversation uses the role default.
_Avoid_: Choice, pick, desk choice

**Desk effort**:
The effort that the owner picked for one conversation. With none stored, the conversation uses the role default.
_Avoid_: Choice, pick, desk choice

**Role default**:
The model or the effort of the agent in charge. With no desk model or desk effort, the conversation uses it.

**Auth state**:
The result of the login check of `claude` (`claude auth status --json`): `ready`, `signed_out`, `missing`, `not_read` or `unknown`. The desk conversation shows the message of a state that is not `ready` in place of the input, with a "Check again" button.
_Avoid_: Login status, session expired

**Agent**:
A worker that the owner makes and changes: a name, a purpose, a provider, a model, a prompt, a memory, permissions and a voice. It works for one product or for all of them. It answers in meetings, owns stories, and has its own credit for what it proposed.
_Avoid_: Bot, worker, role (in new text)

**Template**:
The content that a new agent can start from: `pm`, `dev`, `qa`, `scout` and `social`. An agent does not follow its template after it is made.
_Avoid_: Built-in role, base role

**Agent version**:
The content of an agent at one save, with its time and its author. No version is deleted, and an old one comes back as a new one.
_Avoid_: Revision, backup

**Provider**:
The program that runs an agent: Claude, or OpenAI Codex (Experimental). Each agent names one, and AgentSI never changes it.
_Avoid_: Backend, engine, vendor

**Role**:
The old word for an agent. It stays in the screens until unit U2, and in the names `roles.*` of the protocol. The role of an agent with an id such as `dev.backend` is `dev`.
_Avoid_: Bot, teammate, persona

**Specialist**:
An agent with a focus inside its role, such as the backend dev and the mobile dev of the same product. Each specialist speaks with its own voice.
_Avoid_: Sub-role, clone

**Roster**:
The agents that are on in one product, in order. They attend its meetings.
_Avoid_: Team, active roles

**Persona**:
The style and criteria in the prompt of an agent.
_Avoid_: Identity, character

**Overlay**:
The part `## This product` of the prompt of an agent of one product. Setup, reflection and the present screens still show and write this part alone. It is not stored alone since version 0.3.0.
_Avoid_: Fork, custom prompt

**General role**:
The word of the present screens for an agent for all products that is not one of the five templates. "Make general" moves an agent of one product to all products.
_Avoid_: Shared role

**Brief**:
The product as the owner defined it in setup: what it is, for whom, its stage, its objectives, its north-star docs and what is out of scope.
_Avoid_: Profile, product config

**North star**:
A doc of a product that the `north_stars` field of its brief names. The PM ranks the priorities against it. For AgentSI it is `docs/product.md`.
_Avoid_: Vision doc, mission

**Setup screen**:
The screen of the app that registers a product or updates its brief in four steps: Folder, Forms, Review and Done. It writes only after the owner's Confirm, through `roles.apply`, `registry.update`, `decision.add` and `setup.outcome`, and never into the product repo.
_Avoid_: Wizard, onboarding

**Setup draft**:
The field values that one Claude call proposes from the files of a product folder (`setup.draft`, model `sonnet`, no tools, a cap of 0.50 USD). The owner confirms the cost, edits each field, and a field that the files do not answer shows "no data".
_Avoid_: Autofill, suggestion

**Inline stage**:
The stage files of `roles.apply` sent as text in the request (`stage`), in place of a folder path (`stage_dir`). The setup screen sends it.
_Avoid_: Virtual stage

**Objective**:
One goal of a brief, with the signal that shows it and a date. Every priority points to one.
_Avoid_: OKR, KPI, target

### Meetings

**Meeting**:
One round in which the PM asks every agent of the roster one question, each agent answers once, and the PM writes the minutes.
_Avoid_: Call, standup, sync

A meeting in a conversation starts with `@all`. Then each answer comes into the conversation, and the card ends it.

**Card**:
The result of a meeting in its conversation: a summary, up to 3 decisions, who disagrees with whom, and who is missing. It shows the present state of each decision.
_Avoid_: Minutes (the stored record), report

**Minutes**:
The written result of a meeting: a summary, ranked priorities with their sources, disagreements between roles, and decisions to confirm.
_Avoid_: Report, summary, acta

**Priority**:
One item of the minutes that names what to work on, why, and the source that supports it.
_Avoid_: Task, recommendation

**Decision**:
A point of the minutes that waits for the owner's approval before anything changes. It can carry an **action**: one sentence that says what an agent does after the approval.
A decision names the agent that proposed it. The owner approves or rejects it, with an optional reason, and can take the verdict back.
_Avoid_: Action item, approval

**Pending item**:
A decision with status `pending`, in a product. `agentsi decision pending` lists them.
_Avoid_: Todo, open item

**Form**:
A group of text fields and choices inside a screen, with one button that writes and one Cancel button. `Enter` in the last field writes and `Escape` cancels.
_Avoid_: Dialog, wizard

**Health section**:
The section of the settings screen that shows the result of `core.doctor`: the checks that need the owner first, with what they stop, and then the others.
_Avoid_: Doctor screen

**Settings section**:
One page of the settings screen, with an id (`appearance`, `terminal`…) and a title. The list at the left of the screen names each section.
_Avoid_: Tab, pane, page (when you mean the section)

**Terminal settings**:
The values of the settings section "Terminal": font size, line height, cursor, scrollback, shell, colors and two switches. They are the settings `terminal.*`.
_Avoid_: Terminal config, pane settings

**Synthesis**:
The last step of a meeting, in which the PM reads the answers of the roles and writes the minutes.
_Avoid_: Summary, wrap-up

**Frozen snapshot**:
The stored product state of an earlier meeting. A meeting that reads it runs no index and no code graph, so a replay sees the same state.
_Avoid_: Cache, fixture

**Call script**:
Only old minutes have one. The meeting told as a conversation, one segment per role, from which the audio is rendered. It uses Simplified Technical English (STE) style in the owner's language.
_Avoid_: Transcript, podcast script

**Call**:
The audio of a call script, played with the speaking role shown.
_Avoid_: Recording, podcast, meeting

**Meetings page**:
The page of kind `Minutes` for one product, titled "Meetings". It shows the running meeting, a start row for a new meeting and the minutes. A row opens its Meeting, Minute or Call screen in the dock. `Ctrl+Shift+G` opens it for the active product, or focuses it when it is open.
_Avoid_: Meetings pane, meetings sidebar, minutes pane

**Role card**:
One box of the meeting screen with the live lines of one role. A row of the screen holds 3, 2 or 1 role cards, as many as fit at 280 px each.
_Avoid_: Pane, meeting pane, Meetings page

### Stories

**Stories mode**:
A way to work on one product in which an approved story goes straight to a story session. It lives beside the spec circuit and each product turns it on.
_Avoid_: Run mode, lite mode

**Story**:
One unit of work that says who wants what and why, with 2 to 5 criteria. It is not implemented, implemented or discarded.
_Avoid_: Issue, task (when you mean a story)

**Task**:
A story with no user, for work such as debt, infra or a refactor.
_Avoid_: Chore, tech story

**Ticket**:
One note, to-do or question of a product that the owner or Claude writes and the owner closes. It gates nothing and runs nothing. A ticket that becomes work turns into a story.
_Avoid_: Card, issue, item, entry, task (when you mean a ticket)

**Open ticket**:
A ticket in the state `open` or `waiting`.
_Avoid_: Active ticket, live ticket

**Tickets page**:
The page of kind `Tickets` for one product. It lists the tickets, then the Planning section with the stories that are not implemented. `Ctrl+Shift+I` and the palette entry "Open the tickets of the active product" open it, or focus it when it is open.
_Avoid_: Tickets pane, ticket list, board

**Ticket screen**:
The screen of kind `Ticket` that shows one ticket. Its id is the argument of the panel.
_Avoid_: Ticket detail, ticket card

**Ticket line**:
The one-line text of a ticket: `<id> [<kind>[, waiting on <waiting_on>]] <title>[ (for <assignee>)]`.
_Avoid_: Ticket summary

**Criterion**:
One "given, when, then" line of a story, with the user-facing test that QA writes for it before the work starts.
_Avoid_: Requirement, acceptance check

**Story session**:
The one background session in which the owner role of a story does its work, apart from the main branch.
_Avoid_: Run, job, worker

**Result**:
The owner's verdict on the diff of a story: merged unchanged, merged with the owner's changes, or discarded.
_Avoid_: Outcome, mark

### Knowledge

**Knowledge base**:
The searchable index of each product's documents, journal, history, issues and minutes.
_Avoid_: Corpus, RAG, memory

**Memory**:
What one agent learned about one product, kept as separate items that the owner can audit, each with how often it helped or hurt.
_Avoid_: Knowledge base, context, notes

**Workspace**:
The `workspace/` folder of the data root. It holds only the audio of each meeting. The minutes, the memory and the stories are in the SQLite file `agentsi.db`.
_Avoid_: Data dir, storage

**Setting**:
One value that the owner chose, with the name `<section>.<name>`, for example `terminal.font_size`. The core keeps it in the database and checks each change. The app, the pill and `agentsi settings` read it from the core. A setting with no row has its default.
_Avoid_: Config key, preference

**Project folder**:
A folder of a product: a path from the home folder, the git remote and the first commit of its repo. Its state is "found" or "folder not found". After a move of the repo, the owner relinks it: AgentSI gives the candidates and never changes the folder by itself.
_Avoid_: Repo path

**Data root**:
The folder that holds the database, the audio of the calls, the logs and the backups: `$XDG_DATA_HOME/agentsi/data`, by default `~/.local/share/agentsi/data` (ADR 0010). `AGENTSI_HOME` replaces it in a test. AgentSI never makes a commit in it.
_Avoid_: Data dir, data repo

**Data folder**:
`~/.local/share/agentsi/data`, the data root that the install script makes.
_Avoid_: Data repo

**Store**:
The module that reads and writes one kind of data in the SQLite file, such as the story store or the memory store.
_Avoid_: Repository, DAO

**Code checkout**:
The AgentSI repo: the crates, the plugin and the global roles in `plugin/agents/`.
_Avoid_: Repo root, install dir

**Code graph**:
The index of one product's code that links each file to its symbols, its callers and the docs that describe it. Agents search it in place of reading files one by one.
_Avoid_: Knowledge base, repo map, deep scan

### Improvement

**Meeting log**:
The record of how each meeting went: which checks failed before repair, which sources each agent got wrong, what it cost.
_Avoid_: Run log, telemetry

**Lesson**:
A memory item an agent learned from a failure or from the owner's verdicts, not from reading the product.
_Avoid_: Insight, tip

**Reflection**:
One pass that reads the meeting log and the verdicts since the last pass, curates memory, and may propose a change to an agent's prompt for the owner to approve.
_Avoid_: Retro, self-improvement run, training

**Signal**:
One grounded fact that a reflection learns from: a check failure, an unresolved source, an error, or a verdict of the owner, with the minutes it came from. Not the signal of an objective.
_Avoid_: Feedback, event, metric

**Delta**:
One change to memory that a curation call returns: add an item with evidence, retire an item by id, or mark an item helpful or harmful. Plain code validates and applies it.
_Avoid_: Patch, edit, rewrite

**Proposal**:
One change to an agent's prompt that a reflection makes after the agent crossed a threshold. Replay judges it, and only the owner's approval applies it.
_Avoid_: Suggestion, prompt patch

**Held-out**:
The half of the replay cases that the proposal call never sees and replay judges it on. The hash of the minutes id picks the half, so a case stays in its half.
_Avoid_: Test set, validation set

**Replay**:
Re-running one agent and the minutes on past meetings, with their inputs frozen, to compare a proposed prompt against the current one.
_Avoid_: Eval run, backtest

### The desktop app

**Saved keys**:
The settings `keys.*`. They hold only the keys of the app that differ from the defaults, the dictation key, the dictation mode and the conversation key.
_Avoid_: Keymap, shortcuts file

**Bind file**:
The file that AgentSI writes in `<config>/agentsi/` for the compositor. It runs `agentsi-core dictate start` on press and `dictate stop` on release, or only `dictate toggle` on press in the toggle form. It also holds the conversation key, which runs `agentsi-core converse toggle` on press. The owner includes it one time. After a save, AgentSI applies the Lua form with `hyprctl eval` and no reload, and the conf form with `hyprctl reload`.
_Avoid_: Hotkey config, Hyprland config

**Toggle dictation**:
Dictation that starts on one press of the dictation key and stops on the next press. The setting `keys.dictation` holds it, and the bind file runs `agentsi-core dictate toggle`. The default is hold dictation.
_Avoid_: Continuous dictation, open mic

**Voice detector**:
The model that marks each 32 ms of audio as speech or no speech. It is Silero VAD v5, the catalog entry `silero-vad-v5`.
_Avoid_: VAD (in text for the owner), silence detector

**Voice models**:
The speech model (Parakeet, for dictation), the voice detector and the voice model (Kokoro, for speech out), as the pill holds them in memory.
_Avoid_: Engines, voices (when you mean the models)

**Keep time**:
How long a voice model stays in memory after its last use: 1 minute, 5 minutes (the default), 15 minutes, 1 hour, Always, or "Load at start". The setting `pill.models.keep` holds it.
_Avoid_: Timeout, TTL, idle time

**Load on use**:
A voice model loads at its first use, not at the start of the pill. A dictation opens the microphone at once and records while the speech model loads.
_Avoid_: Lazy load, warm up

**Piece**:
The speech of toggle dictation between two pauses of 0.6 s. The pill transcribes each piece at once and sends its text with `voice.transcript`. A piece is never longer than 30 s.
_Avoid_: Chunk, segment

**Talk**:
One of the two controls of the pill. The other one is dictation. In Talk, the pill listens, sends each turn to one pane, and speaks the reply. The code calls it conversation mode. `voice.converse` starts and stops it. The target is the pane that has the focus at the start. The mode ends on the word "stop" or "para" alone, on a click on the pill, on the conversation key, when the pane closes, when the core stops, and after 10 min with no turn.
_Avoid_: Hands-free mode, voice chat, voice mode

**Play**:
One run of the voice over a message, a card or an `@all` thread: its parts, each with the voice of its agent, one sentence at a time. Only one play runs at a time, and none runs during a dictation or Talk. `voice.play` starts it, and `voice.state` follows it.
_Avoid_: Call, playback, reading

**Local voice**:
Kokoro on this machine. It is the default, and it speaks each sentence that ElevenLabs does not.
_Avoid_: Offline voice, fallback voice

**ElevenLabs**:
The second voice engine, off by default. With it on, the text of a play leaves the machine. Its key lives in the keyring of the system, or in a file with mode 0600 when there is none.
_Avoid_: Cloud voice, premium voice

**Turn**:
The speech between the start of the speech and a silence of 1.2 s in Talk. The pill transcribes it, and the core submits the text to the target pane with a Return. A turn with no text sends nothing.
_Avoid_: Utterance, message

**Waiting**:
The state of the pill after a turn went to the pane. The microphone is closed, and the pill draws no frame. The reply of the pane ends it: the pill speaks the reply and then listens again, or it listens again at once when the reply has nothing to speak.
_Avoid_: Thinking, busy

**Conversation key**:
The second key of the section "Dictate and Talk" in the settings. One press starts Talk and the next press stops it. The setting `keys.conversation` holds it, and the bind file runs `agentsi-core converse toggle`.
_Avoid_: Talk key, push to talk

**Mode mark**:
The small mark of the pill that tells the owner the microphone is open with no key held. Toggle dictation draws a ring around the red dot. Talk draws a small speech bubble before the state.
_Avoid_: Badge, indicator

**Include line**:
The one line in the compositor config that loads the bind file. AgentSI shows it and never writes it.
_Avoid_: Source line, snippet

**Git screen**:
The screen of kind `Git` for one product and one repo. It shows the branch, the changed files and their diff. The owner stages files and commits from it. It shows the diff of each commit, lists and switches branches, and fetches, pulls with `--ff-only` and pushes after a confirm. It never forces a push.
_Avoid_: Git panel, source control

**Git summary**:
The branch, the upstream, ahead, behind and the count of changed files of one folder. `git.summary` gives it, and the core sends `git.changed` when it changes.
_Avoid_: git status line, repo state

**Guide screen**:
The screen of kind `Guide`. It belongs to no product. It draws `docs/guide/README.md` as Markdown, with its images. The program embeds the page and the PNG files, so an installed app with no checkout shows the guide. GitHub renders the same file. The palette and the row "Guide" in the list of the settings open it.
_Avoid_: Help page, manual, user guide page in the browser

**Git config of AgentSI**:
The settings `git.shared` and `git.product`: the git config of every product, and the overrides of each one. No password and no token goes into them. AgentSI gives the result to git through the `GIT_CONFIG_COUNT` variables. AgentSI never writes a `.git/config` or the global git config of the owner.
_Avoid_: Git settings, gitconfig

**Appearance**:
The choices of the settings section "Appearance": theme, text size, motion, and the font of the terminals. They are the settings `appearance.*`.
_Avoid_: Skin, look settings

**Palette file**:
`crates/agentsi-ui/palette.json`. The one place that names a color: light and dark, each with 17 tokens and 16 terminal colors. The kit, the terminal pane and the pill read it.
_Avoid_: Theme file, color constants

**Kit**:
The 19 components of `agentsi_ui::kit`. A screen says what a thing is, and the kit decides how it looks.
_Avoid_: Design system, component library

**Text size**:
The appearance choice for the size of the text and of the icons of controls: from −2 px to +4 px. A terminal pane keeps its own font size.
_Avoid_: Zoom, font scale

**Item row**:
A sidebar row under a product for one running or open thing: an open terminal or page of its space, a terminal pane, a meeting, a story session or a reflection. The pinned terminals come first, then the other open things in the order of the zones. A closed page has no row. Its meta shows the state or the phase. A closed product shows the count of running items in a chip.
_Avoid_: Child row, sub-item

**Product group**:
A named, ordered set of products in the sidebar. A product with no group stays above the groups. A group collapses. Removing a group keeps its products.
_Avoid_: Folder, workspace

**Look**:
The settings `look.*`. They hold the labels, the colors and the product groups. They keep product data by product id and pane data by terminal id. The open and closed state of the tree is not in them: that state is in the saved layout.
_Avoid_: Theme file, style file

**Label**:
Free text of 40 characters or less that the owner gives to a product or a pane. A product label shows next to its name. A pane label replaces the program title in the tab and in the item row, and the title stays in the tooltip.
_Avoid_: Alias, nickname, tag

**Label color**:
One of the 8 colors of `tokens::label` (`Hue`) that the owner gives to a product, a pane or a product group. It shows as a 3 px bar at the left of a product row, an item row and a tab. Each color reaches 4.5:1 on every surface.
_Avoid_: Tint, theme color

**Prompt**:
The small question over the window that takes one line of text or one choice. The palette entries "Label the active product", "Color the active product", "Move the active product to a group", "Rename the active pane" and "Color the active pane" open it. The context menus open the same prompt, and a Confirm is a prompt with two choices.
_Avoid_: Dialog, modal

**Palette source**:
One kind of result in the command palette: actions, tabs, settings, pages, files, favorites or recent targets (`palette.rs`). The pages source lists each feature page, whatever its feature toggle. A recent target is one of the last 20 screens, files, folders or commands that the owner opened, saved in the saved layout.
_Avoid_: Provider, category

**Prefix**:
The first character of a palette query that limits the palette to one palette source: `>` actions, `@` tabs, `#` settings, `/` files. The files source asks the core with `files.find` only after this prefix.
_Avoid_: Sigil, mode

**Palette step**:
The second step of a palette entry: the prompt of the entry, over the query of the palette. Escape in the prompt opens the palette again at that query. "Git: Switch branch…" and "Move the active tab to a product" use it.
_Avoid_: Sub-palette, wizard

**Mode**:
What the agent of a conversation may do: `read`, `ask` or `auto_edit`. The screens say Read, Ask and Auto-edit. The permission of the agent also counts, and the stricter one wins.
_Avoid_: Access level, permission mode

**Permission request**:
A question of an agent to the owner about one action, with the exact command or the diff. The answers are Allow, Allow in this chat and Deny. It ends with the program that asks, and an end is never a yes.
_Avoid_: Approval, prompt, confirmation

**Work copy**:
The git worktree of one conversation or one story, outside the project, on a branch of its own. The owner applies its changes or discards them.
_Avoid_: Sandbox, clone, checkout

**Local session**:
A session of Claude Code or Codex that the owner started outside AgentSI. AgentSI reads it and never writes it.
_Avoid_: External session, imported session

**Clear plan**:
The list of rows and files that a delete of the "Data" section removes, with counts and bytes. `data.clear_plan` makes it and writes nothing. `data.clear` deletes only a plan of the last 5 minutes whose counts still match.
_Avoid_: Preview, dry run

**Clear data**:
The delete of the "Data" section of the settings screen and of `agentsi clear`. It runs a backup first. It never deletes a repo, a branch, a worktree or a model.
_Avoid_: Purge, wipe, reset (`roles.reset` is the reset of role files)

**Tab group**:
A named, colored set of tabs in one zone. The palette and the context menus make, rename, color, ungroup and close it. No row draws it since zones lost their tab bars. A tab is in one group at most, and a tab that leaves the zone of its group leaves the group. The saved layout keeps the groups (`tab_groups`, from layout version 2) and the dock keeps the order of the tabs.
_Avoid_: Tab folder, tab stack, workspace

**Space**:
The dock of one product: its open things, its tab groups, its zones and its focus. One more space, "Home", holds the tabs of no product, such as the settings and the guide. The window draws the dock of one space. Selecting a product shows its space as the owner left it, and the terminals of the other spaces keep running. The saved layout keeps each space (`spaces`, from layout version 3).
_Avoid_: Workspace, tab set, window

**Pinned terminal**:
A terminal that the owner pinned. It shows in the Pinned section from every space, and the saved layout keeps the pinned terminal ids in pin order. A screen tab cannot pin.
_Avoid_: Pinned tab, sticky tab, favorite

**Pinned section**:
The first section of the terminal navigation, which lists the pinned terminals of every product in pin order.
_Avoid_: Pins, favorites

**Favorite**:
A saved target with a label: a screen of a product, a folder, or a terminal command with its folder. The setting `favorites.favorite` keeps the list in the order of the section "Favorites" of the sidebar. A click opens the target in the space of its product.
_Avoid_: Bookmark, shortcut

**Pane**:
One tool in a sidebar: Products (the tree of the products and their open things), Files (the file tree of the focused product) or Alerts (the alerts of the focused product, or of every product with the switch "All products"; the count of the app menu button counts every product). A pane is open or hidden. A hidden pane takes no place. The panes are global: each space shows the same panes. A pane sits in a pane stack of a sidebar. The saved layout keeps the stacks of each sidebar, their shares, the widths of the sidebars and the open state of each pane (`panes`). A stack of the old bottom column opens on the right, and an old Agents, Meetings or Tickets pane is dropped. With a layout of version 3 or older the app starts with the default panes. Not a terminal pane, which is an open thing in the dock.
_Avoid_: Sidebar mode, panel, tool window

**Sidebar**:
The left or the right side of the window. A sidebar holds pane stacks, and the owner resizes it and each stack in it. A sidebar with no open pane takes no room.
_Avoid_: Column, dock (the dock is the middle)

**Page**:
A screen that fills a zone of the main area, like a route of a website: Agents, Meetings, Tickets and the other screens of a product. Opening a page that is open for the same product focuses it.
_Avoid_: Pane, module, panel

**Zone**:
One part of a split main area. The main area splits into four zones at most. A zone shows one open thing under a thin header with its title, and has no tab bar. "Split right" and "Split down" in the menu of an open thing, and a drop on a zone edge, make a zone.
_Avoid_: Split, tab group (a tab group is a different thing)

**Focused product**:
The product of the shown space. Home has none. Files, Alerts and the top bar follow it, and the shell emits one event when it changes, from any source.
_Avoid_: Active product (when you mean the shown space), selected product

**Screen column**:
A side column inside a screen whose width the owner drags: the section list of Settings, the list of the Git screen, the commit list of the Git history view and the desk conversation. It has the limits and the double click of a sidebar. The saved layout keeps one width for each screen column (`columns`).
_Avoid_: Sidebar, side panel

**Top row**:
The one row at the top of the window (`top_row.rs`). It shows the app icon, then the app name in sidebar mode or the top bar in top bar mode, then the palette hint and the ☰ button of the app menu. The ☰ button shows the count of the unseen alerts.
_Avoid_: Pane bar, title bar, toolbar, icon rail

**App menu**:
The menu of the ☰ button of the top row. It lists Products, Files and Alerts with their keys and a check on each open pane, New terminal, Settings, Guide, the two kinds of terminal navigation and Quit.
_Avoid_: Hamburger menu, main menu, context menu (a different menu)

**File tree**:
The folders and files of the focused product, as the core reads them one folder at a time (`files.list`). A row shows the name, an icon of its kind and the color of its git state: changed, new or ignored. New file, New folder and Rename show an inline name field. Move to trash moves to the system trash, and nothing deletes for good. The core refuses a path that leaves the folder of the product.
_Avoid_: File explorer (in the code), project panel, file browser

**Context menu**:
The menu that opens with a right click, or with Shift+F10 or the Menu key, on a product row, an item row, a product group header, a tab of the top bar, the header of a zone, the story screen, the meeting screen, a ticket row or the Ticket screen. It lists the actions of its object (`menus.rs`). Each entry has a palette entry that acts on the active product, the focused pane, the story screen in view or the group of the active tab. A command that stops a program, spends money or hides a product asks one Confirm first. Accept and Reject of a story keep the Confirm of the story screen.
_Avoid_: Right-click menu, popup, dropdown

**Menu key**:
Shift+F10 (the action "Context menu") and the Menu key (fixed). In the sidebar they open the menu of the row under the cursor. Elsewhere they open the menu of the focused pane. A terminal program does not get these two keys.

**Launcher**:
The program of the desktop that lists the installed apps and starts them, for example Walker on Omarchy. It is not part of AgentSI.
_Avoid_: App launcher, start menu

**Desktop entry**:
The file `agentsi.desktop` that `install.sh` puts in `${XDG_DATA_HOME:-~/.local/share}/applications/`. It makes the launcher list the app.
_Avoid_: Launcher entry, shortcut, .desktop file

**App icon**:
The file `agentsi.svg` that `install.sh` writes to the `hicolor` icon theme of the owner. The launcher and the top row show it.
_Avoid_: Logo, icon (alone)

**Rail**:
A collapsed sidebar: a strip of 40 px with one icon for each open pane, in stack order, and the expand button. A click on an icon expands the sidebar with that pane in front. The saved layout keeps the collapsed sides (`collapsed`) and the width of each sidebar for the expand.
_Avoid_: Mini sidebar, icon bar, activity bar

**Pane stack**:
One place in a sidebar that holds one or more panes as tabs, with one pane in front. A stack of one pane shows its one tab. The tab in front joins the pane body.
_Avoid_: Pane group, tab stack, panel

**Folder**:
A named set of items in one pane that collapses to one row. An item is in one folder at most.
_Avoid_: Group (a product group is a different thing), section

**Terminal navigation**:
The list of the products and their terminals. The setting "Terminal navigation" shows it in the Products pane (sidebar mode) or in the top bar, never in both.
_Avoid_: Nav, session list, tab list

**Top bar**:
The navigation of top bar mode, inside the top row. It holds the product select, the pinned terminals, one tab for each open thing of the focused product, then the new terminal button. In sidebar mode the top bar is gone. A zone shows a thin header with the title of what it shows only when the main area has two zones or more.
_Avoid_: Top row (the whole row), toolbar

**Feature page**:
A screen of one feature that is not a priority of the product: Desk, Git, Voice, Setup, Roles, Memory or Guide. The palette opens it always.
_Avoid_: Module, extra, plugin

**Feature toggle**:
The setting `features.<page>` that shows or hides the entry points of one feature page: its rows in the Products tree, its menu entries and its Settings sections. Each toggle is off by default, and the Settings section "Old layout" changes it with no restart. A tab of the page that is open when the toggle goes off stays open.
_Avoid_: Feature flag

**Agent record**:
One node of the agent tree of a terminal: an id, a parent, the program, a task, a state, a start time and, after the stop, its tokens.
_Avoid_: Subagent row, task

**Agent tree**:
The agent records of one terminal. The root is the program itself.
_Avoid_: Subagent list, activity

**Agents page**:
The page of kind `Agents` for one product. It lists the agent trees of the terminals of the product, the focused terminal first, and a row focuses its terminal. The palette entry "Open the agents of the active product" opens it.
_Avoid_: Agents pane, activity panel

**Role card**:
One box of the meeting screen with the live lines of one role.
_Avoid_: Pane (a pane is a tool in a sidebar)

**Layer**:
One fixed level where an overlay draws above the window content: toasts, menus, palette, prompt, from below.
_Avoid_: Z-index, overlay level

**Terminal bench**:
One run of the app with `--bench <kind>` that opens its own panes, measures, prints one JSON report and quits.
_Avoid_: Benchmark, perf test

**TUI replay**:
A recorded byte stream of a full-screen program that a terminal bench plays into a pane at its recorded pace.
_Avoid_: Recording, fixture
