# Redesign K1: the component kit

**Status:** approved 2026-12-28 · **Source:** decisions ui-2, ui-3, ui-4 and ui-5 of `docs/research/redesign-0.3/decisions.md`, `R7.md`, `R2.md` (R2-8), ADR 0009

## Problem

Each screen builds its own cards, headers and labels, so one part has up to 25 copies. Color does not mean state, the borders of controls are too weak to see, and most controls work only with the pointer.

## Goal

- One kit of 19 components, on `gpui-base`, with every state. The units N1 and U1 to U5 build their screens on it.
- One palette file for the kit, the terminal pane and the pill.
- The look "Ledger" with the palette Tinta and the font Atkinson Hyperlegible Next.

## Non-goals

- A new design of a present screen. The units N1 and U1 to U5 do that.
- The end of the old components. Unit Z1 deletes them.
- The labels and their colors, and the top bar mode. Unit N1 removes them (nav-1, nav-2).

## Design

- `palette.json` has 17 tokens and 16 terminal colors for light and for dark. `palette.rs` reads it into the program at build time. The old tokens keep their names and read the palette, so each present screen changes color with no other edit.
- The old look has 8 label colors that the palette does not have. They come from the terminal colors, moved to the text color until they reach 4.5:1.
- `kit/scale.rs` has each number of the kit. `kit/touch.rs` has the fill of each state, the focus ring and the motion. The components use only these names.
- `gpui-base` gives the button, radio, checkbox, switch, tabs, select, popover and dialog behavior. `gpui-component` gives the text input and Markdown (ADR 0009).
- A list is one stop of the Tab key, with its own cursor. A row has no focus handle in a list.
- Appearance keeps the theme, the text size and the motion. The keys `density`, `corners` and `ui_font` of an old file have no effect and give no note. A save leaves them, so version 0.2.0 still reads its choices.
- The font of the terminals stays a setting, because prompts and tools need fonts with special icons. The terminal navigation stays in the ☰ menu until unit N1 removes it.
- The gallery and the tests share one list of specimens. `gallery --shots <dir>` draws them with no display.

## Acceptance criteria

- [x] `palette.json` is the only file that names a color of the app, the terminal pane and the pill. A test changes a value in it and finds it in the palette.
- [x] Decision ui-2 records Tinta.
- [x] The font files of Atkinson Hyperlegible Next are in the repo with their license, and `NOTICE` names them.
- [x] The kit has the 19 components of R7-6. A test compares the gallery with the list of states of each component.
- [x] An empty notice needs a sentence and a button, and an error needs what, why and a retry. The types ask for them.
- [x] Each component with a control works with the keyboard alone, and each stop shows the focus. Tests press the keys, also in lists of 30 rows and in a long output.
- [x] Each work state has its own word and its own icon.
- [x] A test finds a raw color, size or font in the kit, and in each screen of the list `MOVED`.
- [x] Appearance has the theme, the text size and the motion. An old file loads with no note.
- [x] With reduced motion, no component asks for a frame. A window at rest draws nothing.
- [x] `gallery --shots` writes each component and state, light and dark, with no display.
- [x] Text reaches 4.5:1 and controls reach 3:1, in both modes, on each ground where the kit draws them.
- [x] Text of 200 characters stays in its place at 280, 520 and 880 px, at the normal and the largest text size.
- [x] The present screens build, pass their tests and are readable in light and dark.
- [x] `crates/agentsi-ui/KIT.md` tells a screen author how to use the kit.
