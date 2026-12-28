# agentsi-ui

The design system of the AgentSI app. It has two parts until the redesign ends:

- `kit`: the 19 components of the 0.3 redesign. New screens use only this. See [KIT.md](KIT.md).
- `tokens` and `components`: the look of the present screens. Each one stays until its screen moves to the kit, and unit Z1 deletes the rest.

Both parts read their colors from `palette.json`. Specs: `docs/specs/redesign-k1-kit.md` and `docs/specs/agentsi-desktop-ui.md`.

## Run

```sh
export CARGO_TARGET_DIR=~/.cache/agentsi-target
cargo run -p agentsi-ui --example gallery --release            # the old components
cargo run -p agentsi-ui --example gallery --release -- --kit   # the kit
cargo run -p agentsi-ui --example gallery --release -- --bench idle --seconds 10 --json
cargo test -p agentsi-ui
```

`AGENTSI_LIFETIME=<s>` closes the gallery after that many seconds. `examples/frame_probe.rs` is the minimal window of the U2 gate. It prints the frames of each second.

## Use the old components

1. In `Application::run`, call `agentsi_ui::init(cx)`. It initializes `gpui-component`, loads the bundled fonts and sets the theme.
2. Take each color, size, space, radius and duration from `agentsi_ui::tokens`.
3. Take the components from `agentsi_ui::components`. It holds the own components and re-exports the parts of `gpui-component` that the design uses.

A screen never writes `rgb(…)`, `hsla(…)` or `px(…)`. A token color goes straight into `bg`, `text_color` and `border_color`. `style::StyleExt::pad_x` takes the place of `px`. If a screen needs a new value, add a token here.

## Tokens

`src/tokens.rs` gives the old names to the colors of `palette.json`. The test `each_text_and_fill_pair_reaches_4_5_to_1` checks each text color on each fill where the components draw it. If you add a color, add its pairs to `text_pairs`.

| Group | Values |
|---|---|
| Surfaces | `base`, `panel`, `raised`, `overlay`: the `canvas`, `surface`, `raised` and `hover` of the palette. A pressed fill is `state::pressed(fill)` |
| Text | `primary`, `secondary`, `tertiary` |
| Accent | `accent::base` for selection, focus and running work. `ink` for the main action |
| Status | `ok`, `warn`, `danger`, `info`, `off`, each with a tint |
| Type | Atkinson Hyperlegible Next for the UI, JetBrains Mono for terminals and ids. Sizes 12, 13, 14, 16, 20 and 28 px |
| Space and radius | `space(n)` is `4 × n` px. Radius 6, 8 and 12 px |
| Motion | Hover and press 120 ms, panels 180 ms, dialogs 260 ms, all ease-out |

`tokens::terminal` holds the colors of a terminal pane, with the 16 ANSI colors, and its row height, padding, cursor bar and faint text opacity.

## Components

| Component | From | Notes |
|---|---|---|
| `Button` | own | Primary, secondary, ghost and danger. Sizes `Sm` and `Md`. A button with only an icon is a ghost `Button` with `icon(…)` |
| `Card` | own | With a click handler, it takes focus and the border moves to the accent on hover. Without one, it takes no input |
| `ListRow` | own | 44 px. No focus handle: the list takes focus and sets `focused` on the row of its cursor. The trailing element is at most 160 px wide |
| `StatusDot`, `AttentionMarker` | own | Show state. No input. Long text ends with an ellipsis |
| `Tag` (`status_tag`, `neutral_tag`) | `gpui-component` | Status color on its tint, 20 px high, with an ellipsis |
| `Kbd` | `gpui-component` | Takes a `Keystroke` |
| `Switch` | `gpui-component` | The thumb moves on a spring. The switch has no hover or press style |

The own components move their colors with `gpui_kit::base::motion::transition`, 120 ms ease-out. GPUI turns Enter and Space on a focused element with a click handler into a click, so a component adds no key listener.

`Button`, `Card` and `ListRow` accept `force(Force::Hover)` and the other states, so that the gallery shows each state without input.

## Rules for an idle window

The bench measures 0 frames per second on an idle window. These rules keep it at 0:

- Do not use a repeating `with_animation`. It draws each frame at the full refresh rate (100 frames per second on the dev machine). A caret or a pulse uses a timer that toggles a value and calls `notify`.
- `gpui_kit::base::motion::transition` asks for a frame only while it moves. Use it for each transition.
- The theme sets a 530 ms caret blink that stops after 5 s with no typing.

## Rules for a smooth scroll

- Put each list that scrolls in its own view. Put the other areas of the screen in views with `Entity::cached`. Then a scroll frame renders only the list.
- Do not give each row of a list a focus handle. In the gallery, one focus handle in each row cost 3 ms of CPU in each frame of a scroll.

## Bench mode

`src/bench.rs` reads `--bench <kind> --seconds <n> --json`. `USAGE` lists the kinds. A view puts `Bench::marker()` in its root and calls `Bench::start` in its context. A bad value exits with code 2 and the usage text.

- `--unfocused`: the window must stay without focus. Use it to measure the throttle of a window without focus.
- `--bench start --runs 10`: the program starts itself 10 times as new processes and reports the p95 time from each start to its first paint.

- The marker records the time of each paint, and each pointer, wheel and key event.
- The bench also records each change of window focus. A run with input reports `"valid": false` and `"pass": null`.
- On Hyprland with `follow_mouse = 1`, a pointer that crosses the window gives it focus. Thus do not move the pointer during a bench.
- The terminal pane records each PTY-to-paint time with `Bench::record_latency`. Only the samples after the warm-up count.
- `--bench attention`: the attention marker of the app records the time from a scripted `blocked` state to its paint. The pass line needs 20 samples and a p95 of 100 ms or less.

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
