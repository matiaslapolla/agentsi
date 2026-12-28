# agentsi-ui

The design system of AgentSI. Spec: `docs/specs/redesign-k1-kit.md`.

- `kit`: the components. A screen uses only this. See [KIT.md](KIT.md).
- `palette.json`: the one place that names a color.
- `appearance`: the theme, the text size and the motion that the owner picks, and the settings of the terminals.
- `tokens`: the values of the terminal pane and of the pill, which draw without the kit, and the fonts.
- `layer`: the order of what floats. `bench`: the bench mode of the gallery and of the app.

## Run

```sh
export CARGO_TARGET_DIR=~/.cache/agentsi-target
cargo run -p agentsi-ui --example gallery --release
cargo run -p agentsi-ui --example gallery --release -- --bench idle --seconds 10 --json
cargo test -p agentsi-ui
```

`AGENTSI_LIFETIME=<s>` closes the gallery after that many seconds. `examples/frame_probe.rs` is a minimal window that prints the frames of each second.

## Rules for an idle window

The bench measures 0 frames per second on an idle window. These rules keep it at 0:

- Do not use a repeating `with_animation`. It draws each frame at the full refresh rate (100 frames per second on the dev machine). A caret or a pulse uses a timer that toggles a value and calls `notify`.
- `gpui_kit::base::motion::transition` asks for a frame only while it moves. Use it for each transition.
- The theme sets a 530 ms caret blink that stops after 5 s with no typing.

## Rules for a smooth scroll

- Put each list that scrolls in its own view. Put the other areas of the screen in views with `Entity::cached`. Then a scroll frame renders only the list.
- Do not give each row of a list a focus handle. One focus handle in each row cost 3 ms of CPU in each frame of a scroll.

## Bench mode

`src/bench.rs` reads `--bench <kind> --seconds <n> --json`. `USAGE` lists the kinds. A view puts `Bench::marker()` in its root and calls `Bench::start` in its context. A bad value exits with code 2 and the usage text.

- `--unfocused`: the window must stay without focus. Use it to measure the throttle of a window without focus.
- `--bench start --runs 10`: the program starts itself 10 times as new processes and reports the p95 time from each start to its first paint.

- The marker records the time of each paint, and each pointer, wheel and key event.
- The bench also records each change of window focus. A run with input reports `"valid": false` and `"pass": null`.
- On Hyprland with `follow_mouse = 1`, a pointer that crosses the window gives it focus. Thus do not move the pointer during a bench.
- The terminal pane records each PTY-to-paint time with `Bench::record_latency`. Only the samples after the warm-up count.
- `--bench attention` (in `agentsi-app`): the attention marker of the app records the time from a scripted `blocked` state to its paint. The pass line needs 20 samples and a p95 of 100 ms or less.

- `--bench stream` (in `agentsi-app`): `Bench::frame_start` and `Bench::frame_end` in the root view time each frame. `layout_ms` is the time of the render, the layout and the paint on the window thread. It is wall time, so other work on the same cores makes it longer. `frame_ms` adds the present, so it depends on the GPU driver. It is an upper bound: a task that waits in the queue counts too. The report names the processor and the driver. The pass line is a p95 of `frame_ms` of 16 ms or less, on a machine with a real GPU. There is no verdict when the reply did not end in the measured time.

## Images with no display

`gallery --shots` writes one PNG file for each component of the kit, light and dark, with no compositor and no window:

```sh
sudo apt-get install mesa-vulkan-drivers fonts-dejavu-core
cargo build -p agentsi-ui --example gallery
env -u DISPLAY -u WAYLAND_DISPLAY VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json \
  $CARGO_TARGET_DIR/debug/examples/gallery --shots <dir>
```

- `--only <name>` takes only the components with this name. `--long` gives each text 200 characters. `--text 4` uses the largest text size.
- All 40 images take about 50 s in a debug build. Runs with a different `--only` can go at the same time.
- Look at the images after each change of the kit. No test compares them.
- `gpui` 0.3.0 with `test-support` gives `HeadlessAppContext`. `gpui_platform` 0.3.0 with `test-support` gives `current_headless_renderer`. `gpui_renderer_wgpu` 0.3.0 gives `CosmicTextSystem`. The three are dev-dependencies.
- The images have 2 pixels for each `px`.
- Use `CosmicTextSystem::new`, not `new_without_system_fonts`: `gpui_kit::init` looks for a font of the system and panics when there is none. The components still draw with the bundled fonts.

To see the real app or the gallery, use a headless compositor:

```sh
sudo apt-get install sway grim wtype mesa-vulkan-drivers
WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1 sway -c <config> &
WAYLAND_DISPLAY=wayland-1 wtype -s 100000 &
WAYLAND_DISPLAY=wayland-1 agentsi-app &
WAYLAND_DISPLAY=wayland-1 grim app.png
```

The first `wtype` keeps a virtual keyboard on the seat. Without a keyboard no window has the focus, so a shortcut does nothing and a bench reports `"valid": false`. A window that starts after other `wtype` calls can crash in GPUI, because a modifier event comes before the keymap. So start the program first, and send keys later.

## Fonts

`fonts/` holds Atkinson Hyperlegible Next 2.001 (Regular, Medium, SemiBold) and JetBrains Mono 2.304 (Regular, Bold). Both use the SIL Open Font License 1.1. The license texts are `fonts/OFL-AtkinsonHyperlegibleNext.txt` and `fonts/OFL-JetBrainsMono.txt`.
