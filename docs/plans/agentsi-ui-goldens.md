# Plan: AgentSI UI goldens

**Status:** dropped 2026-12-07 by the owner, with the golden screenshots of its spec.

Spec: `docs/specs/agentsi-ui-goldens.md`. It starts after specs 2 and 3 are merged, because the goldens cover their screens.

## U1 — Layer order
- **Files:** `crates/agentsi-ui/src/layer.rs`, `crates/agentsi-ui/src/lib.rs`, `crates/agentsi-app/src/shell.rs`, `crates/agentsi-app/src/shell/menu_actions.rs`, `crates/agentsi-app/src/shell/alert_actions.rs`
- **Steps:**
  1. Add `Layer` with the six levels and `layer(Layer, element)` over `deferred().with_priority()`.
  2. Route the menu, palette, prompt, popovers and toasts through `layer`.
  3. Add a test that `deferred(` and `with_priority(` appear only in `layer.rs`.
- **Check:** `rg -n 'deferred\(|with_priority\(' crates/agentsi-app/src` is empty, and the unit test passes.

## U2 — Golden harness
- **Files:** `crates/agentsi-app/Cargo.toml`, `crates/agentsi-app/tests/goldens.rs`, `crates/agentsi-app/tests/goldens/harness.rs`, `crates/agentsi-app/goldens/`
- **Steps:**
  1. Add `gpui-pre-wgpu` as a dev-dependency, at the version of `gpui-pre`.
  2. Build `HeadlessAppContext` with `CosmicTextSystem::new_without_system_fonts` and the bundled fonts.
  3. Pass `WgpuHeadlessRenderer::new` as the renderer factory, and capture with `capture_screenshot`.
  4. Load the e2e fixture data root, and fix the clock.
  5. Compare against the stored PNG with a 0.1 % pixel threshold. On failure, write the new image and a diff image.
  6. Support `AGENTSI_GOLDEN_UPDATE=1`.
- **Check:** a first golden of Settings passes twice in a row, and a changed `space(2)` makes it fail.

## U3 — Overlap and cut checks
- **Files:** `crates/agentsi-ui/src/fit.rs`, `crates/agentsi-ui/src/lib.rs`, `crates/agentsi-app/tests/goldens/harness.rs`
- **Steps:**
  1. Record the bounds of text runs and controls behind a `test-support` feature.
  2. Fail on intersecting text, a cut with no ellipsis, an undersized control, or an overlay outside the window.
  3. Add two fixture screens that must fail.
- **Check:** the two failing fixtures fail, and the Settings golden passes.

## U4 — Screen list
- **Files:** `crates/agentsi-app/tests/goldens.rs`, `crates/agentsi-app/goldens/`
- **Steps:**
  1. Add every screen of the spec list at 3 sizes × 2 themes.
  2. Fix each overlap or cut that the checks find, one commit per screen.
  3. Store the goldens.
- **Check:** `cargo test -p agentsi-app --test goldens` passes.

## U5 — Appearance repair
- **Files:** `crates/agentsi-app/src/appearance.rs`, `crates/agentsi-app/src/screens/settings/appearance.rs`, `crates/agentsi-app/src/screens/settings.rs`, `crates/agentsi-ui/src/style.rs`, `crates/agentsi-ui/src/tokens.rs`
- **Steps:**
  1. Run the overlap and cut checks for 63 combinations × 2 themes.
  2. Add one test per choice: density, corners, text offset, theme, motion.
  3. Make reduced motion draw the last frame at once.
  4. Move `px(700.)` and `px(1500.)` to `control` tokens.
- **Check:** `cargo test -p agentsi-app appearance` passes, and `rg -n 'rgb\(|hsla\(|px\(' crates/agentsi-app/src` is empty.

## U6 — Visual rules
- **Files:** `crates/agentsi-ui/src/components/`, `crates/agentsi-app/src/screens/`, `crates/agentsi-ui/src/tokens.rs`
- **Steps:**
  1. Apply the spacing, type, alignment, focus ring, motion and truncation rules screen by screen.
  2. Add the tooltip for each ellipsis.
  3. Update the goldens.
- **Check:** the goldens pass, and the idle bench draws 0 frames.

## U7 — Owner check
- **Files:** this plan
- **Steps:**
  1. The owner opens each screen in both themes and fills the table.
  2. Each fault becomes a fix with its golden.
- **Check:** every row is accepted.

| Screen | Dark | Light | Fault |
|---|---|---|---|
| Each Settings section | | | |
| Dock, 1, 2 and 4 splits | | | |
| Panes: alone, stacked, bottom | | | |
| Terminal navigation: sidebar, top bar, Pinned | | | |
| Agents pane | | | |
| Tickets and a ticket | | | |
| Meetings and a minute | | | |
| Each feature page | | | |
| Palette, menu, prompt, toast | | | |
