-- Someone writes the agent dev of alpha after the proposal.
insert into agents (product, id, template, version, created_at) values ('alpha', 'dev', 'dev', 1, '2026-10-20T10:00:00.000Z');
insert into agent_versions (product, agent, version, at, author, name, purpose, provider, model, access, triggers, prompt)
  values ('alpha', 'dev', 1, '2026-10-20T10:00:00.000Z', 'owner', 'Developer', '', 'claude', 'sonnet', 'work', '[]', 'Escrito a mano.');
