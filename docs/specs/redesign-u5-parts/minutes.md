# U5, minutes

## Functions before the move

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

- [ ] Every function above stays. The decision command is replaced by Approve and Reject.
- [ ] Approve and Reject take one press, wait 5 s with Undo, and apply if the app closes in that time.
- [ ] An approved decision with an action has "Run in Claude".
- [ ] Loading, empty (one sentence, one button), error (what, why, try again), stale and long content.
- [ ] The files are in `MOVED`; `screens/marks.rs` holds the marks and is the file that unit M1 deletes.
- [ ] No text says "product" or gives a command. "Roles" on these screens reads "Agents".
- [ ] 280, 520 and 880 px, 200% text, keyboard alone.
