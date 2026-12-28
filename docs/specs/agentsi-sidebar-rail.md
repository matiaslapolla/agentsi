# AgentSI: collapse a sidebar to a rail, and stronger surface contrast

**Update (0.3.0):** `redesign-n1-shell.md` replaces the shell of this spec.

**Status:** approved 2026-12-05 · **Source:** owner request of 2026-12-05 (collapse and expand the sidebars; more contrast between the backgrounds now that the borders are gone), answer of 2026-12-05 (icon rail).

## Problem

- A sidebar is open or gone. "Toggle all panes" hides every pane, and each pane entry of the app menu hides one pane, but nothing makes one sidebar small and keeps its panes one click away.
- After `agentsi-browser-chrome.md` the areas meet with a tone change, and the tones of `surface::base`, `surface::panel`, `surface::raised` and `surface::overlay` sit too close in both themes.

## Decisions

- D1. Each sidebar collapses to a **rail**: a strip of `control::RAIL_WIDTH` (40 px) with one icon button for each open pane of the sidebar, in stack order, and an expand button at the bottom. A click on a pane icon expands the sidebar with that pane in front. Opening a pane of a collapsed sidebar (app menu, key, palette) expands the sidebar too.
- D2. An expanded sidebar shows a collapse button at the end of the tab strip of its first stack. The actions "Collapse left sidebar" and "Collapse right sidebar" toggle each side, with keys `secondary-alt-b` and `secondary-alt-shift-b` (Ctrl+B alone is a program key, which the key rules refuse), and palette entries.
- D3. A collapsed sidebar has no resize edge. Its width in `layout.json` stays, and expand gives it back. `layout.json` keeps the collapsed sides (`collapsed`); an old file reads as none collapsed.
- D4. The four surfaces move apart in both palettes, so each step reads at a glance. Text keeps the WCAG contrast that the token tests ask for. Dark: base→panel 1.037→1.065, panel→raised 1.054→1.082; raised and overlay stay, because tertiary text on a pressed overlay sits at 4.5:1. Light: base→panel 1.076→1.147, panel→raised 1.060→1.091.

## Acceptance criteria

- [x] A click on the collapse button makes the sidebar a 40 px rail with one icon for each open pane; the dock gets the width. Proof: gpui test.
- [x] A click on a rail icon expands the sidebar with that pane in front; the expand button expands it as it was. Proof: gpui test.
- [x] The two actions toggle each side; the collapsed sides survive a restart, and an old layout reads as expanded. Proof: gpui test and a panes unit test.
- [x] Each surface step differs more than before in both themes, and the contrast test passes. Proof: a token test of the luminance step; `cargo test -p agentsi-ui`.
- [ ] Owner checks the rail and the tones in the installed build.
