## Git screen

### Functions before the move (all stay)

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

### Acceptance criteria

- [ ] Every function above works.
- [ ] git.rs, git/*.rs and git_config.rs are in `MOVED`.
- [ ] Each tab has loading, empty (one sentence and one button), error (what, why, try again) and stale states.
- [ ] Under 640 px the file list is above the diff, and the history list is above the commit. Wide, they are side by side with the column that the owner drags.
- [ ] Every action works with the keyboard alone.
- [ ] A patch and a hook output have a copy button. Long content draws only the lines in view.
- [ ] Images at 280, 520 and 880 px, light, dark and 200% text, were looked at.
