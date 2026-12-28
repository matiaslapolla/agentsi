# The app keeps GPUI, and builds its own kit on `gpui-base`

**Status:** accepted 2026-12-28 · Supersedes ADR 0004

## Context

ADR 0004 took the base components from `gpui-component` 0.9.0, on the `gpui-pre` snapshots of GPUI. The 0.3 redesign needs control of each pixel, and the screens already build most of their own parts (`docs/research/redesign-0.3/R7.md`). On 2026-12-14, `gpui-kit` 1.0 moved to the official GPUI 0.3.0 and promised a stable API of its own for 1.x.

## Decision

- The app, the pill and the terminal pane draw with the official `gpui` `=0.3.0` and `gpui_platform` `=0.3.0`, on wgpu, with the features `wayland`, `x11` and `font-kit`.
- `agentsi-ui` builds its own components on `gpui-base`, which gives behavior with no style. `gpui-kit` `=1.1.0` brings `gpui-base` and `gpui-component`.
- `gpui-component` stays only for dock, diff, chart, Markdown, menu, command and text input. New code takes no other part from it. The parts that the app still takes go when the own kit replaces them.
- The terminal pane and the pill stay own code on plain GPUI.
- The pins move together, in one commit, after the tests, the gallery and the benches pass.

## The upgrade from 0.9.0 to 1.1.0

- Rust 1.101.0 is the minimum. The release notes of the kit say 1.100, but the macro crates use `trim_prefix`, which Rust 1.100.1 does not have as a stable feature.
- `open_window` is asynchronous. The app and the pill wire the window when the task ends. A pill window that is still opening is never cancelled, because a drop between the open and the reply would leave a window that nothing closes.
- A built `Path` cannot move. The terminal pane builds the strokes of `╭ ╱ ╳` for each cell in each paint. It caches only their points.
- Images of the front desk, the conversation, the first page of the settings, the tickets, the palette and the gallery are the same before and after. The diagonal box characters of a terminal are a little sharper.
- The kit changed the look of some of its parts, and the app accepts that until the own kit replaces them:
  - The border of an unticked checkbox is brighter (`text::secondary` in place of `line::strong`), and the content below a row of checkboxes moves up 1 px. Seen in the roles, the memory and the setup screens.
  - From the source of the kit, not seen in an image: a menu separator has a 1 px line in place of 2 px, a toast places its icon and its text in another way, and a tag keeps its full opacity on hover.

## Measurements

`agentsi-app --bench stream --seconds 10`: a 40 KB reply in 640 parts, release build, 1600 × 1000, two runs of 0.9.0 and four of 1.1.0. The machine is a cloud VM: Intel Xeon at 2.10 GHz, 4 threads, no GPU, llvmpipe of Mesa 25.2.8.

| | p50 | p95 | max |
|---|---|---|---|
| Frame, 0.9.0 | 39 to 40 ms | 54 to 56 ms | 77 to 102 ms |
| Frame, 1.1.0 | 17 to 18 ms | 27 to 29 ms | 35 to 56 ms |
| Layout alone, 0.9.0 | 13 to 14 ms | 27 ms | 29 to 32 ms |
| Layout alone, 1.1.0 | 8 ms | 15 to 17 ms | 18 to 21 ms |

- "Layout alone" is the wall time of the render, the layout and the paint on the window thread. "Frame" adds the present, which a software driver does on the same 4 threads.
- The layout time grows with the length of the reply, in both versions: with 1.1.0, from 3 ms in the first second to 16 ms at 40 KB. The Markdown view lays out the whole reply in each frame.
- The idle bench draws 0 frames in 10 s on the front desk, on a terminal and on the gallery.

## Consequences

- The target, a p95 of 16 ms or less for the frame, is not proven. It needs one run on the owner's machine. If that run fails, or for replies much longer than 40 KB, split a reply that streams into one Markdown view for each finished block, so that a frame lays out only the last one.
- The headless renderer works on 0.3.0. `crates/agentsi-ui/README.md` has the crates and the commands.
- GPUI is still before 1.0. A minor release of `gpui-kit` can move it, so read the "GPUI upgrade" part of the notes before each upgrade.
- `Cargo.lock` lists `gpui-fast` and the backends of other systems. They are optional or for other targets, and the build does not compile them.
- Rejected: `gpui-component` for the whole look, because its style is not ours. No `gpui-component` at all, because dock, diff and chart alone are about 19,500 lines. Tauri, because it needs a rewrite of the app and of the terminal pane.
