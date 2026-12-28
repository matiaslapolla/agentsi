# AgentSI subcommands and desktop app

Read from the front desk when the owner types `/agentsi <subcommand>` or wants the desktop app.

## Desktop app and call

`agentsi web` starts the desktop app, `agentsi-app`, and prints one line that says so. If it cannot find `agentsi-app`, it says where to put it. Use it when the owner wants to see the minutes, listen to the call, or audit the memory.

The app has a screen for the front desk, the minutes, the call, the stories, the roles, the memory and the meeting. The owner opens a screen from the sidebar or from the command palette (`Ctrl+K`). `Ctrl+Shift+L` opens the minutes, `Ctrl+Shift+P` the call, `Ctrl+Shift+S` the stories, `Ctrl+Shift+R` the roles and `Ctrl+Shift+Y` the memory. A screen of the app can also write. Approve and Reject of a decision and Approve of a story write at once. Retire and Revert of the memory, and Changes, Discard, Run, Accept and Reject of a story first show what they will do, and write after a click on Confirm (ADR 0002). A click that writes is the owner's word, as `approve <id>` in the front desk is.

`agentsi render <minutes-id>` makes the call audio for an old meeting that has a call script. A new meeting has no script.

## Subcommands

When the owner types `/agentsi <subcommand>`, skip the greeting of section 1 of SKILL.md (still resolve the product with `agentsi whoami`) and do this:

- `/agentsi setup`: read `setup.md` and follow it. It configures the roster and the brief of the product.
- `/agentsi audit`: run `agentsi audit --product <id>`. Explain it in plain words: config problems, meeting quality, the share of approved decisions of each agent, memory. If "Listo para reflexionar" lists agents, offer `/agentsi reflect`. If it says "no hay evidencia suficiente", say so and stop.
- `/agentsi story`: follow section 6 of SKILL.md. Without more words, run `agentsi story list --product <id>` and show it.
- `/agentsi decide`: follow step 4 of section 3 of SKILL.md for the decisions of the product that wait. If the list is empty, say so and stop.
- `/agentsi agents` (or the old name `/agentsi roles`): run `agentsi agents --product <id>` and show the agents. With an agent id, run `agentsi agents show <agent>` and show its prompt. With `validate`, run `agentsi agents validate` and list the failures.
- `/agentsi reset <agent>`: say what the reset removes (the agent of this product, which is archived with its versions, and its memory only with `--memory`). Wait for the owner's yes. Then run `agentsi reset <agent> --yes` (add `--memory` only if the owner asked for it). `/agentsi reset --all` also needs the owner's yes: it drops the brief and archives each agent of this product.
- `/agentsi reflect`: read `reflect.md` and follow it.
