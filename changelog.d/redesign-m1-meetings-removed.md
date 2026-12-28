Removed

- The marks of priorities (Accept, Change, Reject and New) and `agentsi mark`. Approve or reject the decisions in their place: agents learn from these verdicts now. The old marks stay in the database and in each backup, and nothing reads them. The way back is version 0.2.0 with the backup from before the update.
- The call script of a new meeting, and `agentsi meet --audio`. A later part of 0.3.0 reads the answers and the card aloud. Old meetings keep their script and their audio, and `agentsi render` still works for them.
