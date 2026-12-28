# U5 part: tickets and stories

## Functions before the move

### Tickets list (`screens/tickets.rs`)

- Header "Tickets" with the count of open tickets.
- Add field (Enter adds), kind choice (note, todo, question), button "Add". An empty title is refused, a second add waits. A line says what the add did.
- Filters, each a button that steps through its values: kind, state (active, open, waiting, done, dropped), assignee (anyone, owner, claude), author (anyone, owner, agent, session). A filter change puts the cursor at the top.
- Groups Open, Waiting, Done (last 14 days), Dropped (only with its filter), each with a count. Then "Planning" with the stories that are not implemented and not archived, or a line: reading, the error, "No open stories.".
- One stop of the Tab key: arrows, Home, End move a cursor over tickets and stories, Enter opens. A click opens. A right click opens the ticket menu.
- The cursor gives the ticket to the palette (`ticket_in_view`).
- States: reading, error, empty.

### Ticket (`screens/ticket.rs`)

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

### Stories list (`screens/stories.rs`)

- Header with the counts. "New story", "Suggest" (a second click confirms, it costs money).
- "New story" form: text (Enter writes, Esc cancels), type (PM picks, story, task), Confirm before the model call. Menu and palette open it (`stories_new`), and run Suggest (`stories_suggest`).
- Line of what the model call gave.
- List with archived stories: title, id, type, owner, archive mark, state. One stop of the Tab key with a cursor, Enter and click open.
- States: reading, error (with the hint that stories can be off), empty.

### Story (`screens/story.rs`)

- Title, id, owner role, status, approval, proposer, minutes, kind, state, archive mark.
- Actions from the core: approve (at once), changes (form: note, "The PM rewrites the story", then Confirm), discard (Confirm), run (Confirm with branch and budget), accept (Confirm, merge), reject the session (Confirm, deletes worktree and branch).
- Record a merge (form: commit, result), Archive, Restore (at once), Reload.
- Line of the last write. Right click opens the story menu. Menu and palette call `story_act` with accept, reject, merge, archive, restore.
- Want text and change note, criteria, session facts and failure, diff (stat and first 400 lines), results, last 80 lines of the log.
- States: reading, error.

## Acceptance criteria

- [x] Each function above stays.
- [x] The five screens are on the kit. All but `ticket_rows.rs` are in `MOVED`; that file keeps the old rows that the front desk draws, until the desk moves.
- [x] Approve and Reject of a story proposal take one press, wait 5 s with Undo, and apply when the app closes. Reject is the former Discard.
- [x] Merge, delete of worktree and branch, and each cost keep a confirmation.
- [x] Loading, empty, error, stale and long content each have their state.
- [x] All of it works with the keyboard, at 280, 520 and 880 px and at 200% text.

## Notes

- Words for the guide: "Reject" is the former "Discard" of a proposal, and a rejected story shows "rejected". "Story session" stays. "Suggest" and "New story" ask a dialog before the model call.
- The filters stay buttons that step through their values.
- The story diff keeps its first 400 lines; a copy button takes the whole diff.
- At 280 px with 200% text, a long button label ends with "…" (the kit's one line button).
- The stories list has no scrollbar thumb.
- Images: `AGENTSI_SHOTS=<dir> cargo test -p agentsi-app --bin agentsi-app -- --ignored shots_of_work --test-threads 1`.
