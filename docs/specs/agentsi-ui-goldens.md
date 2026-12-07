# AgentSI UI: one layer order, golden screenshots and a working appearance

**Status:** dropped 2026-12-07 by the owner ("we will not do screenshot tests"): the golden screenshot tests and their harness are removed; the layer order and the appearance work that landed stay · approved 2026-12-04 · **Source:** grilling of 2026-12-04, brief `docs/ideas/agentsi-terminal-first.md` (spec 4)

## Problem

Elements overlap or cut on some screens, and no test sees it, because the GPUI test platform has no real font. Each overlay picks its own layer: `deferred` with `POPUP_PRIORITY` for the menu (`shell/menu_actions.rs:187`), plain children for the palette and the prompt (`shell.rs:2002-2004`). No acceptance criterion of `agentsi-desktop-appearance.md` is checked.

## Goal

- Every overlay draws in one fixed layer order.
- A golden test renders every screen with real fonts and GPU drawing, at 3 window sizes and 2 themes. It fails on overlap, cut text or a changed image.
- Density, corners, text offset, theme and motion apply at once on every screen and survive a restart.
- The look meets the visual rules below, and the owner accepts each screen.

## Non-goals

- New screens or layout. Spec 2 (`agentsi-layout-v4.md`) owns them; this spec tests them.
- Goldens of terminal cells (spec 1 benches the terminal), macOS goldens, a new palette.
- Goldens in CI. They run locally until the owner changes the build flow (owner, 2026-12-04).

## Terms

- **Layer**: one fixed level where an overlay draws, above the window content.
- **Golden**: a stored PNG of one screen at one size and theme, that the golden test compares with a new render.

## Design

### Layer order

`crates/agentsi-ui/src/layer.rs` owns an enum `Layer` and `layer(Layer, element)`, which wraps the element in `deferred(...).with_priority(n)`. Bottom to top:

1. `Content`: panes, dock, bars. No wrapper.
2. `Popover`: popovers, tooltips, the subagent detail of spec 3.
3. `Menu`: context menus and selects.
4. `Palette`.
5. `Prompt`: the prompt and every Confirm.
6. `Toast`: one corner, token width, below the pane bar. It never covers the prompt.

Every overlay of `crates/agentsi-app` goes through `layer`. The `.occlude()` of the tab bar (`tab_bar.rs:610`) stays: it blocks the mouse, not the draw order.

### Golden harness

GPUI 0.3.11 has `HeadlessAppContext::with_platform` with `capture_screenshot`. `gpui-pre-wgpu` gives `CosmicTextSystem::new_without_system_fonts` and `WgpuHeadlessRenderer`. The harness:

- loads only the bundled fonts (Inter, JetBrains Mono), so no render depends on the machine;
- builds the shell from the e2e fixture data root, with a fixed clock and no live core;
- renders each screen at 1280×800, 1600×1000 and 2560×1440, dark and light, at the default appearance;
- compares with `crates/agentsi-app/goldens/<screen>-<size>-<theme>.png`. A pixel diff above 0.1 % fails and writes the new image and a diff image;
- rewrites the goldens with `AGENTSI_GOLDEN_UPDATE=1`.

Screens: each Settings section, the dock with 1, 2 and 4 splits, each pane of spec 2 (alone, stacked, bottom column), terminal navigation as sidebar and as top bar, Pinned, the Agents pane, Tickets, a ticket, Meetings, a minute, each feature page, the palette, a menu, the prompt, a toast. Specs 2 and 3 add their screens.

### Overlap and cut checks

The image diff finds a change, not a fault. So, behind a `test-support` hook in `agentsi-ui`, each render records the bounds of text runs and controls. The check fails when two text runs of one layer intersect, a text run passes its parent with no ellipsis, a control is smaller than its `control::*` minimum, or an overlay leaves the window.

### Appearance repair

`Appearance::all()` gives 63 combinations (3 densities, 3 corners, 7 text offsets). For each one × 2 themes, at 1280×800, the overlap and cut checks run on Settings, the dock with a pane in each column, and the palette. This replaces the old 27-combination criterion.

- Density, corners and text offset: a test measures that each one changes a sidebar row, a button and a tag.
- Theme `System`: a test simulates a change of the window appearance.
- Motion `Reduced`: each animation of `agentsi-ui/src/style.rs` draws its last frame at once.
- `px(700.)` and `px(1500.)` in `screens/settings.rs:1507` move to `control` tokens.

### Visual rules

The bar is Rex, Orca, Linear and Vercel: quiet surfaces, one accent, exact alignment.

- **Spacing:** only `space(n)` and `grid(n)`. `space(2)` between sibling controls, `space(4)` between groups, `space(6)` page padding.
- **Type:** only `size::xs` to `size::xl`, 3 sizes at most per screen, weights `REGULAR`, `MEDIUM`, `SEMIBOLD`.
- **Alignment:** icons and text of one column start at one x. Table numbers align right with tabular figures.
- **Focus:** a 2 px `line::focus` ring, offset 1 px, on keyboard focus only.
- **Motion:** `motion::*` durations only, 200 ms at most, ease-out. Nothing moves when idle.
- **Color:** text reaches 4.5:1. State colors come only from `WorkState` and `Status`.
- **Truncation:** an ellipsis, and the full text in a tooltip.

### Owner check

The plan holds one row per screen. The owner opens each one in both themes and marks it accepted or writes the fault.

## Acceptance criteria

- [ ] `rg -n 'deferred\(|with_priority\(' crates/agentsi-app/src` finds nothing. Proof: the command and a unit test of the `Layer` order.
- [ ] With a menu, the palette, the prompt and a toast open, the prompt is on top and the toast covers none of them. Proof: a golden of that state.
- [ ] Every screen of the list passes at 3 sizes × 2 themes. Proof: `cargo test -p agentsi-app --test goldens`.
- [ ] A one-pixel token change fails the golden test and writes a diff image. Proof: a test that changes `space(2)`.
- [ ] Overlapping labels, and a label cut with no ellipsis, fail the check. Proof: two fixture screens built to fail.
- [ ] 63 combinations × 2 themes pass the overlap and cut checks. Proof: `cargo test -p agentsi-app appearance_combinations`.
- [ ] Each appearance choice changes the screen at once and survives a restart. Proof: one test per choice.
- [ ] Motion `Reduced` draws no frame between the start and the end of an animation. Proof: a frame count test.
- [ ] `rg -n 'rgb\(|hsla\(|px\(' crates/agentsi-app/src` finds nothing, and the idle app draws 0 frames. Proof: the command and the idle bench.
- [ ] The owner accepts every screen in both themes. Proof: the filled table in the plan.
