# Changelog fragments

Each branch adds one file, `changelog.d/<branch-slug>.md` (a `/` of the branch name becomes `-`), and does not edit `CHANGELOG.md`. The first line is the section: `Added`, `Changed`, `Fixed`, `Removed` or `Security`. The entry follows, in plain words for a user:

```markdown
Fixed

- A voice program that stops early now reports its own error.
```

A `Removed` entry says three things: what replaces the thing, what happens to its data and settings, and the way back.

A pull request that changes `crates/`, `plugin/` or `packaging/` needs a fragment. If a user sees no difference, give it the label `no-changelog`.

At a release, `scripts/changelog.sh release <version>` folds the files into `CHANGELOG.md` and deletes them.
