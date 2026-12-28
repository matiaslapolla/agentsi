# Redesign B2: the GPUI upgrade

**Status:** approved 2026-12-28 · **Source:** decision ui-1 of `docs/research/redesign-0.3/decisions.md`, `R7.md` (R7-1, R7-2, R7-10)

## Problem

The app uses `gpui-pre` 0.3.11, a snapshot of GPUI, and `gpui-kit` 0.9.0. The own kit of the redesign needs a stable base. No bench measures the conversation while a long reply streams, and that is the main risk of the stack.

## Goal

- The app, the pill, the terminal pane and the design system use the official `gpui` 0.3.0 and `gpui-kit` 1.1.
- One bench gives the frame time of a 40 KB reply that streams.
- Unit K1 can render components with no display.

## Non-goals

- A change of the look. The own kit is unit K1.
- `gallery --shots`. It is unit K1.
- A faster Markdown view.

## Design

- The pins are in the root `Cargo.toml`. ADR 0009 has the decision, the upgrade notes and the measurements.
- `--bench stream` shows the front desk of the first product. It sends the `desk.delta` events and the last `desk.item` event that the core sends, so the bench takes the path of a real reply. It stores nothing.
- The root view marks the start of its render and the end of its paint. The next task of the window thread marks the end of the present. The report has `layout_ms`, `frame_ms`, `cpu` and `gpu`.
- An example of `agentsi-ui` writes images with no display. Since unit K1 it is `gallery --shots`.

## Acceptance criteria

- [x] No crate of the repo depends on `gpui-pre`, and the workspace builds with no warning.
- [x] The tests pass.
- [x] The main window, the settings, the conversation and the gallery look the same before and after, in images from a headless compositor. ADR 0009 lists the parts of `gpui-component` that changed on other screens.
- [x] The headless renderer writes images on the new version, and the README has the commands.
- [x] `--bench stream` reports p50, p95 and max of the frame time and of the layout time, with the processor and the driver.
- [x] The idle bench draws 0 frames.
- [x] ADR 0009 replaces ADR 0004.
- [ ] The p95 of the frame time is 16 ms or less on a machine with a GPU. Not measured: the cloud machine has no GPU.
