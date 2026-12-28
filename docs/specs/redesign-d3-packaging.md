# Redesign D3: packaging

**Status:** built 2026-12-28 · **Source:** decisions datos-6, rel-6 and rel-8 (the release workflow) in `docs/research/redesign-0.3/decisions.md`, reports `R1.md` (R1-9), `R3.md` (R3-2) and `R8.md` (R8-5, R8-9)

## Problem

An install takes a tarball, a script and two plugin commands. The units and the desktop entry hold the home folder of the user. The plugin runs from the unpacked folder, so it breaks when the folder goes. A release is made by hand.

## Goal

- One command installs and updates the programs, the services and the plugin, and says first what it changes.
- No installed file holds an absolute path of a user.
- A tag makes the release.

## Non-goals

- macOS (rel-7). The launchd agent holds no path any more, and no release has a macOS package.
- An aarch64 package. The workflow builds x86_64, as R8-9 says.
- The fixed data folder (datos-1, unit S1). D3 only writes a new home file relative to the home folder. The home file of an install of 0.2.0 stays, with its absolute path.
- The "What's new" screen (rel-2).

## Design

- **The command:** `wget -nv -O- <latest release>/get-agentsi.sh | sh`. The script names one version. It downloads that package, checks its SHA-256 and runs `install.sh` of the package. The whole script is one function, so half a download runs nothing.
- **Plan, then ask:** `install.sh` computes each change before the first one, lists them, and reads the answer from the terminal. With no terminal and no `--yes`, it changes nothing.
- **Ownership:** `~/.config/agentsi/installed` holds the SHA-256 of each file that the script wrote. A file is of AgentSI when it matches that line, or is a program of AgentSI (an ELF file with its socket variable), or is a file of 0.1.0 or 0.2.0 with the folders put back as placeholders. Another program of the same name stops the install. Another unit, desktop entry or icon stays.
- **Paths:** the units start `%h/.local/bin/…`, or `%h/<folder>` with `--bin-dir`. The desktop entry runs `agentsi-app` from the `PATH`. The launchd agent starts a shell that uses `$HOME`. The home file names the data root relative to the home folder.
- **Updates:** without `--bin-dir`, an update and an uninstall use the folder of the install. Each file is recorded as soon as it is in place, so a run that stops half way can be run again. When Claude Code does not remove the plugin, the uninstall removes nothing.
- **Plugin:** the marketplace `matiaslapolla/agentsi` at the tag of the package. A build from a checkout takes the `main` branch. Claude Code takes a new source only after the old one is gone, so the script checks GitHub first, and puts the old one back when the new one fails. A disabled plugin stays disabled. A marketplace `agentsi` from another repo stays.
- **Running programs:** the script never restarts or stops the core, because its terminals would end. It says that the old version runs and what to do. The app offers the restart (rel-5). The pill restarts. With no Wayland session, the pill is only enabled, because it stops at once there.
- **Services:** enabled and started by default. With no systemd user session, the script installs the files, says so and ends with an error.
- **Uninstall:** `agentsi-uninstall` is the same script. It removes what AgentSI wrote, disables the services, stops the pill, removes the plugin and names the data folder. It does not stop the core.
- **Release:** `.github/workflows/release.yml` runs on a tag `v*`. `scripts/changelog.sh tag` checks that the tag, `Cargo.toml`, `plugin.json` and the newest entry of `CHANGELOG.md` have one version. The build job can only read the repo. The publish job can write releases and runs no code of the repo. A manual run with `dry-run` keeps the files as an artifact and publishes nothing.

The release has `agentsi-v<version>-linux-x86_64.tar.gz`, `get-agentsi.sh` and the SHA-256 of each. The notes are the changelog entry.

## Release steps

1. Set the version in `Cargo.toml` and `plugin/.claude-plugin/plugin.json`.
2. Run `scripts/changelog.sh release <version>`, and merge.
3. Run the workflow by hand with `dry-run`.
4. Push the tag `v<version>`.

## Acceptance criteria

- [x] No installed unit, desktop entry, script, manifest or home file of a fresh install holds the home folder. A test reads each of them.
- [x] Before it changes anything, the install lists the changes and asks. `--yes` skips the question, and an answer other than yes changes nothing.
- [x] A second run updates, changes no data and keeps a file that the user changed.
- [x] A file that AgentSI did not write is never replaced.
- [x] An install of 0.2.0 updates in place, says that it replaces the units and the local plugin, and neither restarts nor stops the core.
- [x] The uninstall keeps the data and says where it is.
- [x] A tag or a manual run fails when one of the four versions differs. Other tags start nothing.
- [x] The one command installs a package of `dist.sh`, and a wrong SHA-256 changes nothing.
- [ ] The release workflow passes in GitHub Actions. It runs first as a manual run with `dry-run`, after the merge.
- [ ] A clean Ubuntu 24.04 desktop: the services start with systemd, the window opens and the launcher lists AgentSI.
