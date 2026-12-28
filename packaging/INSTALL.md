# Install AgentSI from the tarball (Linux)

This tarball holds the built programs. You need no Rust, no Zig and no build. `VERSION` gives the commit and the lowest glibc that the programs need. The name of the tarball ends with the CPU it was built for: `x86_64` or `aarch64`. Run `uname -m` to see which one your machine needs.

## 1. Check the machine

1. Run `ldd --version | head -1`. The glibc version must be the one in `VERSION` or newer. If it is older, ask for a tarball of `make dist-portable`.
2. Install the runtime packages.
   - Arch: `sudo pacman -S --needed alsa-lib libxkbcommon-x11 fontconfig freetype2 vulkan-icd-loader espeak-ng wl-clipboard`. Add the Vulkan driver of your GPU: `vulkan-intel`, `vulkan-radeon` or `nvidia-utils`.
   - Ubuntu 24.04: `sudo apt-get install -y libasound2t64 libxkbcommon0 libxkbcommon-x11-0 libxcb1 libfontconfig1 libfreetype6 libvulkan1 mesa-vulkan-drivers espeak-ng wl-clipboard`.
3. Install Claude Code and log in. Meetings, stories and reflections need it.

## 2. Install

Run this command. It downloads the package of the newest release and checks its SHA-256.

```sh
wget -nv -O- https://github.com/matiaslapolla/agentsi/releases/latest/download/get-agentsi.sh | sh
```

If you unpacked the package yourself, go into its folder and run `./install.sh`. The result is the same.

The script lists what it will change and asks before it changes anything. `--yes` skips the question, and `--dry-run` only lists.

- It copies the 4 programs and `agentsi-uninstall` to `~/.local/bin`.
- On a first install, it makes the data root `~/.local/share/agentsi/data` with an empty registry, and names it in `~/.config/agentsi/home`. Add `--data-root <dir>` to use another folder.
- It installs, enables and starts the core and the pill as systemd user services. `--no-enable` only installs them.
- It adds a desktop entry and an app icon, so the launcher lists AgentSI.
- It adds the Claude Code plugin from GitHub, at the version of the programs. `--no-plugin` skips it.
- It changes nothing outside your home folder, and it never replaces a file that AgentSI did not write.

After the install:

1. If the script says that `~/.local/bin` is not on your PATH, log out and in again, or add the folder to your shell profile.
2. Run `systemctl --user status agentsi-core agentsi-pill`. Both must be active.

## 3. Update

Run the same command again. An install of version 0.2.0 updates in place: the script replaces its service files and its plugin from a local folder.

The script never restarts the core, because that ends your open terminals. When the core or the app runs the old version, the script says what to do.

In Claude Code, open the repo of a product and run `/agentsi`. The setup registers the product in the registry.

## 4. The app

1. Open AgentSI from the launcher, or run `agentsi-app`.
2. Open Settings with `Ctrl+,`. In "Voice models", download the speech-in model, the voice and the voice detector.
3. On Hyprland: in the section "Dictation key", pick a key, then add the include line that the section shows to the end of `~/.config/hypr/hyprland.lua`. On another compositor, the section shows the two commands to bind by hand.
4. Read the guide: use the palette entry "Open the guide". The app holds the guide.

## When something fails

- **The core does not start:** run `journalctl --user -u agentsi-core -n 50`.
- **The pill exits and restarts:** the compositor did not import `WAYLAND_DISPLAY` into the systemd user environment. Run `systemctl --user import-environment WAYLAND_DISPLAY XDG_RUNTIME_DIR`, then `systemctl --user restart agentsi-pill`.
- **A program stops at once with a `GLIBC_` error:** the machine has an older glibc than `VERSION` names. Use a tarball of `make dist-portable`.
- **The window does not open:** check the Vulkan driver of your GPU with `vulkaninfo --summary`.
- **The core cannot find the data root:** check `~/.config/agentsi/home`. It must hold the path of a folder with `agentsi.config.json`. A path that does not start with `/` starts at your home folder.

## Go back to the previous version

Read "Go back to the previous version" in the guide of the app, or `docs/guide/go-back.md` in the repo, before you start. You lose the work since the update.

## Uninstall

Run `agentsi-uninstall`. It lists what it removes and asks.

- It removes the programs, the services, the desktop entry, the icon and the Claude Code plugin.
- It keeps your data, your settings in `~/.config/agentsi/` and the voice models, and it says where they are.
- It keeps each file that you changed.
- A core that runs keeps your terminals open until you log out.
