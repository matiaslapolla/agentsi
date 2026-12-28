Added

- A project has many conversations, each with its own agent, title, model, draft and queue. You can rename, archive, restore, search and delete them. The screens for this come in a later part of 0.3.0. The present front desk shows the newest conversation of the project.
- Several conversations run at the same time, also in one project. At most 6 programs run, and the next conversation waits for a free place. A conversation at rest closes its program after 10 minutes and goes on with the next message.
- A message can name another agent with `@`. It opens a conversation with that agent, with a link in both.
- A message can carry files, tickets, skills and images. AgentSI refuses a file outside the project, a file that holds secrets by its name, and an image of more than 5 MB.
- A message that you send during an answer waits in a queue. You can change it, move it or take it back.
- The search finds words in the titles and the messages of all projects, also in the archive.
