# Redesign U5: the detail screens

**Status:** approved 2026-12-28 · **Source:** decisions nav-2, nav-7, info-3, ui-2 and ui-3 of `docs/research/redesign-0.3/decisions.md`, `R2.md`, `R5.md` (R5-7), `R6.md` (R6-2), `R7.md` (R7-6)

## Problem

The git, files, ticket, story and minutes screens use the old components, assume a wide window, and ask a Confirm for a verdict. The decisions of a minutes need a command in a terminal.

## Goal

The five screens use the kit, work from 280 px to the full center, and take a verdict with one press. Unit N1 puts them in the Detail panel.

## Non-goals

- The Detail panel and the new shell (unit N1).
- The chat, the meeting, the call, the desk, the roles, setup and settings screens. The desk still draws the old ticket rows, so `ticket_rows.rs` stays off the kit until the desk moves.
- The marks. `screens/marks.rs` holds them as they were, and unit M1 deletes it.

## Design

- A screen is a view that does not know where the shell shows it. `screens/detail.rs` has what they share: `Fetch` (loading, ready, stale, failed), the frame, the body that scrolls, the Markdown with copy buttons, and `Room`, which measures the panel.
- `delayed.rs` holds each verdict for 5 s, outside the views. So a view that closes loses nothing, and at quit each waiting verdict goes to the core at once. The chat can use `delayed::block` as it is. A process that a signal kills sends nothing. A restart of the core sends each waiting verdict first. A verdict that failed offers "Try again" and the other verdict.
- Approve and Reject take one press: the decisions of a minutes, and a story proposal (Reject is the former Discard). "Accept and merge", "Reject the session" (it deletes a worktree and a branch), a cost, a push and a move to trash keep their confirmation.
- The kit has no syntax highlighting, because `gpui-component` is built with no `tree-sitter` grammar. Code is text of the palette; a patch has the added and removed colors.
- A diff, a patch, a hook output and the file lists draw only the rows in view.
- 200% text means UI text of 28 px in place of 14. The largest choice of Appearance is smaller than this.

## Functions before the move

Every function here stays.

### Git

Header:
- The branch name, or "detached at <head>". The upstream. The count of worktrees when there is more than one.
- Fetch. Pull with the behind count, off with no upstream. Push with the ahead count, off on a detached head. All three are off while a call or a write runs.
- The tabs Changes, History, Branches, Config. Refresh.

Under the header:
- The last progress line of a running fetch, pull or push.
- The confirm of a push: loading, failed, or the target (and "set it as the upstream"), the count, the commits, "and N more", "No commit goes out", Push and Cancel.
- The line of the last fetch, pull, push or branch action, a result or an error. A diverged pull says to use a terminal.

Changes:
- The lists "Staged" and "Changes", each with its count and "Unstage all" or "Stage all". A file in both states is in both lists. A renamed file says "from <old path>". The state letter (M A D R C T U ?) with a color.
- Keys in the list: arrows, Home, End move; Space stages or unstages. A click selects. The cursor stays on its file after a reload.
- The diff of the selected file, with "staged" or "not staged" and "Stage this file" or "Unstage this file". Loading, no text change, failed, a patch the viewer refuses (its first lines), and the line "The diff is cut at 512 KiB".
- The width of the list is dragged, and a double click gives the first width.
- The commit message and Commit (Enter commits). Off with no staged file, an empty message or a running write. A refused commit keeps the message and shows the hook output. The line with the commit id or an error.

History:
- The last 50 commits: subject, id, author, date. A click shows the files of the commit and the diff of one file, the first one at once. The cut line. The width of the left column is dragged.

Branches:
- Local branches (current first), remote branches, worktrees, each part with its count. A branch row: head, upstream, ahead and behind, subject.
- For the selected branch: Switch (off on the current one), New branch from here, Copy name.
- The form of a new branch: name, Create (Enter), Cancel. A refused name keeps the form.
- A switch with a changed tree shows "dirty", the reason and the files.

Config (also the section "Git" of Settings, with the shared table only):
- The shared table, the table of the product, the result with the source of each key. A key that starts a program has a tag. Edit puts a row into the form; Remove saves the table without it.
- The form: key, value, target (shared or this product), Save key (Enter). A key that starts a program asks Confirm or Cancel. The note of a failed save, the note on an empty override, the file path and the note on running panes.

The screen reads again when it comes into view, after each action, on `data.changed`, and on `git.changed` while in view.

The git screen has no control for a merge, and none that deletes. Push keeps its confirmation.

### Files

- Tree of the folder of the selected product; folders read one at a time, when shown and opened.
- Loading row "Reading…", "Empty" row, error row per folder, truncated row (5000 entries).
- Git state color: changed, new, ignored.
- Ignored toggle (eye button); the setting is saved in the layout.
- Filter field: matches the read names and opens the folders of each match.
- Click selects; click on a folder opens or closes it; double click on a file opens it.
- Right click opens the menu of the entry. The shell opens it for the menu key at `menu_point`, on the selected entry.
- Arrows up and down move; Left closes a folder; Right opens it.
- Menu (shell): New file, New folder, Rename, Move to trash (asks a confirmation), Open, Open with `$EDITOR`, Open terminal here, Copy path, Reveal, Add to favorites.
- Inline name field for new and rename: Enter creates or renames, Esc cancels, a failure keeps the field with the reason.
- After a create or rename, the folders on the way open and the new entry is selected.
- `files.changed` and a lost event read the folders again, at once when in sight, else when shown.
- A folder that went away is forgotten.
- A product without a folder, or no product, says so.

### Tickets and stories

#### Tickets list (`screens/tickets.rs`)

- Header "Tickets" with the count of open tickets.
- Add field (Enter adds), kind choice (note, todo, question), button "Add". An empty title is refused, a second add waits. A line says what the add did.
- Filters, each a button that steps through its values: kind, state (active, open, waiting, done, dropped), assignee (anyone, owner, claude), author (anyone, owner, agent, session). A filter change puts the cursor at the top.
- Groups Open, Waiting, Done (last 14 days), Dropped (only with its filter), each with a count. Then "Planning" with the stories that are not implemented and not archived, or a line: reading, the error, "No open stories.".
- One stop of the Tab key: arrows, Home, End move a cursor over tickets and stories, Enter opens. A click opens. A right click opens the ticket menu.
- The cursor gives the ticket to the palette (`ticket_in_view`).
- States: reading, error, empty.

#### Ticket (`screens/ticket.rs`)

- Title, id, kind, state (with the wait target).
- Done, Wait, Drop, Reopen, Promote to story, Promote to decision, by the move table. Edit.
- Wait asks "Waiting on" (Enter or button). Promote to story asks a Confirm (it costs money).
- Line of the last write, also a refusal.
- Facts: assignee, author, last write, scope, objective, created, updated, closed.
- Links: story, minutes, priority, ticket and decision open their screen, a URL opens the browser, commit, path and issue are copied.
- Edit: title, text, kind, assignee, Save, Cancel. An empty title is refused. Only changed fields are sent.
- Text as Markdown that can be selected, or "No text".
- Right click opens the ticket menu. Palette and menu use `run`, `allowed`, `owner`.
- States: reading, error.

#### Stories list (`screens/stories.rs`)

- Header with the counts. "New story", "Suggest" (a second click confirms, it costs money).
- "New story" form: text (Enter writes, Esc cancels), type (PM picks, story, task), Confirm before the model call. Menu and palette open it (`stories_new`), and run Suggest (`stories_suggest`).
- Line of what the model call gave.
- List with archived stories: title, id, type, owner, archive mark, state. One stop of the Tab key with a cursor, Enter and click open.
- States: reading, error (with the hint that stories can be off), empty.

#### Story (`screens/story.rs`)

- Title, id, owner role, status, approval, proposer, minutes, kind, state, archive mark.
- Actions from the core: approve (at once), changes (form: note, "The PM rewrites the story", then Confirm), discard (Confirm), run (Confirm with branch and budget), accept (Confirm, merge), reject the session (Confirm, deletes worktree and branch).
- Record a merge (form: commit, result), Archive, Restore (at once), Reload.
- Line of the last write. Right click opens the story menu. Menu and palette call `story_act` with accept, reject, merge, archive, restore.
- Want text and change note, criteria, session facts and failure, diff (stat and first 400 lines), results, last 80 lines of the log.
- States: reading, error.

### Minutes

**Meetings page** (`screens/minutes.rs`)
- Toolbar "Meetings" with the count of the minutes.
- Live row while a meeting of the project runs: question, stage, "running". A click opens the Meeting screen.
- Start row: question field, Enter or "Start" calls `meeting.start`; off while a meeting runs or starts; a line for an empty question or a failed start.
- `reload` reads the list again.


**Minutes list** (`minutes_list.rs`)
- Virtual list, newest rows from `minutes.list`: question, id, date, marked count, "heard", status tag.
- One focus stop. Up, Down, Page Up, Page Down, Home, End move the cursor; Enter opens the minutes. A click opens it.
- A row with a call has a play mark that opens the Call screen. `call.get` is asked once for each row in view and each read.
- States: loading, error, empty. Scroll bench hook.


**One minutes** (`screens/minute.rs`)
- Header: id, status, date, scope, "heard", "archived", "check passed" (also "repaired once"), question.
- "Listen" when there is a call; "Make the call" (`call.render`) with its progress, read with `call.get` each second.
- "Archive these minutes" / "Restore these minutes".
- Failed check block with its failures.
- Figures: priorities marked, decisions decided, disagreements, cost.
- Views with counts: Priorities, Disagreements (only if any), Decisions, Roles (only if any), Usage.
- Priority: number, title, mark tag, owner role, objective, "new", why, sources; Accept, Change, Reject, New buttons.
- Keys on Priorities: arrows, Page Up/Down, Home, End; A, C, R mark; N flips "new" (needs a mark).
- Decision: text, status, why, action, and the command `agentsi decide <id>` while pending.
- Role: name, model, answer, concerns, memory notes. Usage: tokens and cost by role, with a total.
- Palette actions: accept, change, reject and new priority; make the call; archive; restore.
- A line says what the last write did.

## Acceptance criteria

- [x] Every function of the lists above works. The one change is the decision command, which Approve and Reject replace.
- [x] The screens are in `MOVED` and pass the raw-value test.
- [x] Each screen has loading, empty (one sentence and one button), error (what, why, try again), stale and long-content states.
- [x] Approve and Reject take one press, wait 5 s with Undo, and apply if the app closes in that time. Tests cover the delay, Undo, the quit and a refusal.
- [x] A merge, a delete and a cost keep their confirmation.
- [x] The words on these screens are Project, Chat, Terminal, Agent and Approve.
- [x] Code and diffs have colors of the palette and a copy button.
- [x] The screens work at 280, 520 and 880 px and at 200% text. Images of each screen and state, light and dark, were looked at.
- [x] Each control is reached with the keyboard: the kit controls are stops of the Tab key and each list has its keys. No test drives a whole screen with the keyboard alone.

## Images

```sh
sudo apt-get install mesa-vulkan-drivers fonts-dejavu-core
AGENTSI_SHOTS=<dir> VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json \
  cargo test -p agentsi-app --bin agentsi-app -- --ignored shots --test-threads 1
```

Each state gives `<state>-<width>-<light|dark>.png`, or `…-light-200.png`. No test compares them.

## Notes

### Git

- Keys: the file list keeps its arrows, Home, End and Space. The commit, file and branch lists are each one stop of the Tab key. The diff viewer scrolls with its own keys. Esc closes the form of a new branch.
- A diff stays fast: the viewer and the patch as text draw only the lines in view, and the file list draws only the rows in view. The list of the files of one commit draws all of its rows.
- A patch that the viewer refuses now shows all of its lines, not the first 400. A hook output shows all of its lines, not the first 40.
- Words: "product" is now "project", "pane" is now "terminal".

### Files

- The Delete key of a file is not bound: trash stays behind the menu and its confirmation, as before.
- The `gpui-component` tree is gone from this screen; the rows are kit rows in a virtual list.
- The git words come from `git_tone` in `files.rs`.
- Rows indent for 8 levels at most, so a name stays in view at 280 px.

### Tickets and stories

- Words for the guide: "Reject" is the former "Discard" of a proposal, and a rejected story shows "rejected". "Story session" stays. "Suggest" and "New story" ask a dialog before the model call.
- The filters stay buttons that step through their values.
- The story diff keeps its first 400 lines; a copy button takes the whole diff.
- At 280 px with 200% text, a long button label ends with "…" (the kit's one line button).
- The stories list has no scrollbar thumb.

### Minutes

- "Accept, Change, Reject, New" of a priority are marks. They keep their words and the old controls in `screens/marks.rs` until unit M1. The same file draws the frame of a priority with the cursor line.
- A decision that the store does not have says "not recorded". One in another state (for example `stale`) shows that state and no buttons.
- "Archive these minutes" and "Restore these minutes" read "Archive" and "Restore", so that they fit at 280 px with 200% text.
- The Meetings page shows the count of the meetings below "Start", not in the header.
- The minutes list has no scroll bar now: the kit has none. The wheel and the keys scroll it.
- The keys of the priorities move the cursor line and do not scroll the page to it, as before.

### Known limits

- At 280 px with 200% text, list rows and long button labels end with "…".
- The minutes and stories lists have no scroll bar, because the kit has none. The wheel and the keys scroll them.
- The list of the files of one commit draws all of its rows.
