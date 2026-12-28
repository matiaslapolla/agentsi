# Redesign Z2: the last security review of 0.3.0

**Status:** done on `redesign/z2-checks`, 2026-12-28 · **Source:** `SECURITY.md`, `docs/research/redesign-0.3/decisions.md` · **Reviewed:** the difference between `v0.2.0` and main at `77f53542`

## Problem

Each unit of the redesign had its own review. Nobody had looked at how the units work together, and `SECURITY.md` described 0.2.0.

## How

- Threat model: one owner who is trusted, and a prompt injection in each text that a model reads.
- Four reviewers with no shared opinion read one area each: triggers and text of models, what the app shows, secrets and dependencies, install and release. The main session read the permissions, the work copies, the stories, the socket and the providers.
- Each finding was checked a second time in the code, and with an experiment where one was possible. A finding that the experiment did not confirm is in "Not confirmed".
- Another reviewer then read the fixes with no opinion of the others, and found two ways around them. Both are closed: a folder that cannot be read counts as a repo, and bubblewrap itself starts without the variables.
- The real Claude Code 2.1.358 and Codex 0.180.0 ran against a local model server that plays a hostile model. No login and no real model took part.

## Findings that are fixed

| # | Severity | Also in 0.2.0 | What | Proof |
|---|---|---|---|---|
| 1 | Serious | Yes | A story could make git on the host read settings that the story wrote. Now the run stops before git looks at the files, and Accept refuses too | `a_repo_that_a_story_makes_in_its_worktree_…`, `accept_refuses_a_repo_in_the_worktree_…` (`story_run.rs`) |
| 2 | Serious | No | With a commit trigger on, the text of a commit could become an option of git and write a file. The fields now end with a NUL, which no commit can have, and git gets `--end-of-options` | `the_text_of_a_commit_is_never_another_commit_…` (`triggers/tests.rs`) |
| 3 | Medium | Stories only | A command in a sandbox could read keys in the variables of the core, and `~/.claude.json`. A plain read outside the work copy had no card | `only_plain_reads_run_without_a_question` (`permit.rs`), `a_command_finds_no_key_of_the_core_…` (`sandbox_escape.rs`), `provider/claude/real.rs` |
| 4 | Medium | Yes | A link in a repo could bring a file of the owner into the search, the prompts of a meeting and the backups | `a_link_of_a_repo_does_not_lead_…` (`secret.rs`), `a_doc_takes_its_title_…` (`collect.rs`) |
| 5 | Medium | Yes | A name of a file in a terminal could be a command for vim after a press | `the_editor_runs_with_the_line_and_the_path_as_words` (`pane.rs`) |
| 6 | Medium | In part | The diffs of a chat, a story and the git screen did not mark hidden characters. "Run in Claude" sent them | `visible.rs` |
| 7 | Medium | No | A long command on a card had its end out of view with no sign. Now a line below it says that there is more | `a_permission_card_says_when_…` (`chat/tests.rs`), and an image |
| 8 | Medium | In part | With an allow rule for all of `agentsi`, a model in a terminal could decide for the owner. The hook of the plugin asks now | `a_verdict_of_the_owner_asks_…` (`hook.rs`) |
| 9 | Medium | Not checked | `serde_json` 1.0.154 can overflow the stack on a hostile file (RUSTSEC-2026-0650). Updated to 1.0.157. `url` and `zbus` 5 are updated too | `cargo deny check` |
| 10 | Medium | Yes | The workflow that builds libghostty-vt ran code of others with a token that can write releases. The build can only read now | By reading. It did not run |
| 11 | Low | No | "All triggers" off did not stop a run that runs, and one could start at the same moment | `all_triggers_off_also_ends_the_run_that_runs` (`triggers.rs`) |
| 12 | Low | No | "Changes" said that a file has no text when git quotes its name | `a_name_that_git_quotes_has_its_diff` (`changes.rs`) |
| 13 | Low | Yes | A story whose changes did not load showed nothing, and Accept was there | By reading |
| 14 | Low | No | The card of an edit was empty when the old text was not exactly in the file. An edit of a pipe or a device could hold up the core | `a_question_says_exactly_what_the_tool_does` (`claude.rs`) |
| 15 | Low | Yes | `file://` links in a terminal opened | `links.rs` |
| 16 | Low | Yes | The installer wrote through a link at the name of its temporary file | `a_link_at_the_name_of_the_new_file_…` (`install.rs`) |
| 17 | Low | No | The installer took a marketplace at another address for its own. A token in the query of a remote was stored. The package had no NOTICE. The rules of a triggered run did not say that memory is data | `a_remote_keeps_no_password_and_no_token` (`relink.rs`) for the remote. The others by reading |

## Not confirmed

- **A shell that the model names (Codex).** The card shows only the command, so a program of the copy with the name of a shell could be out of sight. Codex 0.180.0 does not take the shell of the model, also after a yes to leave the sandbox (`a_shell_of_the_copy_never_runs_…`). The card now shows a shell that is not one of the system, for a version that does.
- **Claude Code and a repo in the copy.** At its start it runs no git command that looks into such a repo.
- **`CLAUDE_CODE_SUBPROCESS_ENV_SCRUB`** looked like the fix for finding 3. With it, Claude Code 2.1.358 drops the rules for the files, and a command wrote in the project. AgentSI uses `sandbox.credentials` and must not set that variable.

## Low, and not fixed

- GitHub settings: published releases can change, and no rule protects the tags `v*` or main. The owner can turn on immutable releases and a rule for the tags before the tag of 0.3.0.
- The author of a commit can write it so that an agent with a commit trigger does not look at it.
- An option of a question can be longer than its row, and one press sends all of it. It can start a meeting or a chat that only reads.
- "Changes" does not mark a guarded file that a command wrote. The file is in the list with its diff.
- A token in the path of a remote is stored.
- `libsqlite3-sys` 0.38.2 (RUSTSEC-2026-0459) needs a hostile database in the data folder. `zbus` 6 (RUSTSEC-2026-0724) lets a local program cut the connection to D-Bus. Both need a larger update.
- CI does not check the advisories, and the actions of the workflows for pull requests have no pinned commit. Those have a token that can only read.
- A story can read `~/.npmrc`, because Yarn 1 runs nothing when that file is hidden. In a chat it is hidden, so a command with Yarn 1 fails there when the owner has that file.
- A command of Codex with quotes of both kinds has no proof that it stays in the sandbox, so it asks each time.
- The package has no list of the licenses of the Rust crates.

## Checked, with no finding

- **Permissions:** Read changes nothing. "Allow in this chat" is the exact text, folder and sandbox. An answer counts one time, and an end is never a yes. The agent of a chat cannot change. Another mode counts at once when it is stricter.
- **Work copies:** links, `.git` files, hooks, submodules, a file monitor and Apply with an old version.
- **Triggers:** the tools of both programs, the limits with a restart and with starts at the same time, and the block of the events. The real programs changed nothing with each of their tools.
- **Texts of models:** a draft has only `read`, a proposal changes only the prompt, the model and the effort, and a decision starts nothing. `agentsi mcp` has no tool that decides.
- **The app:** Markdown, HTML, images, components, links, files, titles and the clipboard of a terminal.
- **Secrets:** the ElevenLabs key, old git settings, modes of files, logs, `agentsi doctor`, and attachments.
- **The socket:** mode, user, sizes. A command in the sandbox of Claude, of Codex and of bubblewrap does not reach it.
- **Install and release:** checksum, half a download, links, uninstall, and the permissions of the release.
- **Dependencies:** bans, licenses and sources pass. The advisories do not, for the two above.

## Not checked

- macOS, a real model, a real login, a real desktop with systemd, and the images of the changed screens on a real GPU.

## Acceptance criteria

- [x] The nine areas of the review have a result with its proof.
- [x] Each serious and each medium finding is fixed. The ones that code can test have a test that fails without the fix.
- [x] Each low finding is fixed or listed.
- [x] `SECURITY.md` describes 0.3.0.
- [x] A command of the real Claude Code in the sandbox writes nothing outside the copy, reads no masked file and no key in a variable, and reaches no socket (`provider/claude/real.rs`, `ignored` in CI).
- [x] A command of the real Codex reaches no socket (`provider/codex/tests/real.rs`, `ignored` in CI).
- [ ] The workflow for libghostty-vt passes on GitHub. It runs after the merge, because the merge changes its file.
