Added

- `@all` in a conversation is a meeting. Each agent of the project answers there, as soon as it is ready, with its provider, its model and its cost. Then one card has a summary, up to 3 decisions, and who disagrees with whom. You can stop it, and what came stays.
- A claim or a decision with no valid source has a mark. When an agent fails, the others go on, and the card says who is missing and why.
- The next message after a card goes to the agent in charge, which knows the answers and the card.
- The first meeting of a project with no brief asks three questions about the project. You can skip them.
- A verdict on a decision can have a reason, and you can take it back: `agentsi decide <id> approve|reject --reason "<why>"` and `agentsi decide <id> undo`. `agentsi decision pending` lists what waits.
- Each decision names the agent that proposed it. `agentsi audit` shows the share of the decisions of each agent that you approved.
- You can see what an agent learned in a project, with the date and the meeting or the decision that it comes from. You can edit or delete one item, and it does not come back. You can turn the learning of an agent off: then it writes no memory, and no prompt has its memory. The screens for this and for the meeting come in a later part of 0.3.0.
- The activity record has the decisions.
- Two meetings with the same question in the same minute keep their own minutes and decisions. Before, the second one replaced the first one.
