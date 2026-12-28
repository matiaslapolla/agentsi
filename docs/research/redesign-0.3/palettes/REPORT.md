# B6: six palettes for AgentSI

**Recommendation: Dos voces.** Warm grey is the owner's side, and cyan marks agent work and focus. All six palettes pass `check.py`. The owner picks in `index.html`. All sources were opened on 2026-12-28.

## 1. Colors of similar apps

| App | Light: background, text, accent | Dark: background, text, accent | Source |
|---|---|---|---|
| Zed (One) | `#fafafa` `#242529` `#5c78e2` | `#282c33` `#dce0e5` `#74ade8` | [1] |
| GitHub | `#ffffff` `#1f2328` `#0969da` | `#0d1117` `#f0f6fc` `#4493f8` | [2] |
| VS Code 2026 | `#ffffff` `#202020` `#0069cc` | `#121314` `#bfbfbf` `#297aa0` | [3] |
| T3 Code | `oklch(.992 0 0)`, zinc-900, `oklch(.488 .217 264)` | `#000`, neutral-100, `oklch(.571 .21 264)` | [4] |
| Orca | `#ffffff` `#0a0a0a` `#171717` | `#0a0a0a` `#f0f0f0` `#e5e5e5` | [5] |
| Herdr | `#eff1f5` `#4c4f69` `#1e66f5` | `#181825` `#cdd6f4` `#89b4fa` | [6] |
| Linear* | `#ffffff`, –, `#7170ff` | `#08090a` `#f7f8f8` `#7170ff` | [7] |
| Cursor* | `#f7f7f4` `#26251e` `#f54e00` | `#14120b` `#edecec`, – | [8] |
| Conductor* | `#ffffff` `#2c2826` `#413030` | `#141110` `#eae8e6` `#f3f2f1` | [9] |
| Things* | `#ffffff` `#303336` `#2576eb` | `#212224` `#f0f1f2` `#5c9cf5` | [10] |
| Raycast* | – | `#101111`, –, `#ff6363` | [11] |

\* Values from the public website, so the app can differ. Codex publishes rules, not values: default text, green for success, red for errors, and no blue or yellow [12].

**What this shows:** most neutrals are grey or almost grey. Seven of the eleven accents are blue or blue-violet. Orca and Conductor use ink. A new blue accent alone would not be recognizable. Decorative borders are weak: 1.43:1 (GitHub light) and 1.26:1 (Orca light), by my calculation.

## 2. Color and efficiency

**Evidence**

- **Polarity.** Dark text on light was read with 38.6 % less display time in a glance test with 48 people. The room was dim, which can increase the effect [13]. A review by NN/g also favors light for normal vision, and dark for some people with cataracts. It advises to offer both [14].
- **Fatigue.** After one hour on a tablet, 30 people had similar visual fatigue in light and dark (p = 0.305) [15]. So we should not promise that dark "rests the eyes".
- **Number of hues.** In an air traffic task, six color categories were better than three. Nine caused more omissions than six [16]. AgentSI has four state colors plus grey.
- **Saturation.** Saturated and bright colors caused higher arousal and stronger skin responses, with 62 people [17]. The colors filled a display for 30 s, so this only suggests small saturated areas.

**Standards**

- WCAG asks for 4.5:1 for text and 3:1 for the parts that identify a control [18]. Color must not be the only signal [19].

**Expert opinion, not proof**

- Control room design: alarm colors are used for nothing else, and shape and text repeat the message [20].
- Superhuman: avoid pure black and pure white in dark themes, and tune contrast by eye [21].

No study that I opened tests a full palette in a coding tool for a full day. Efficiency claims here are inferences.

## 3. Brand directions

| Example | What it does | Why it works |
|---|---|---|
| Linear | Three inputs: base, accent, contrast [22]. A later version dims the sidebar and uses warmer, less saturated grey [23] | The content wins. Calm becomes the brand |
| iA Writer | Your words are black and white, AI words are in color [24] | One color has one meaning, and the meaning is the product |
| GitHub | Fixed roles for color [2]; the colorblind theme makes success blue and danger orange [25] | A state survives a change of theme |
| Flexoki | Inks on paper, for prose and code [26] | One physical idea explains every value |
| Superhuman | Five greys in the dark theme; nearer is lighter [21] | Depth needs no extra hue |

The "why" column is my reading. **Direction for AgentSI:** neutral ground, ink buttons, and color with one job.

## 4. The six palettes, ranked

1. **Dos voces.** Temperature says who acts. *For a person who delegates a lot.* It answers "is the agent working?" with one color. It is distinct from the grey and blue group.
2. **Grafito.** Normal work has no color, so a color is always a state. *For a person who watches many agents.* It follows [20] most closely. It looks the most like Orca.
3. **Faro.** Ok is blue and danger is vermilion. *For a team with color vision deficiency.* Ok against danger is at least 39 in every simulation; the other five have 9.0 to 12.5 at their lowest. The cost is a habit to learn.
4. **Tinta.** The color is in the letters: blue ink on plain white. *For long reading.* Clear, but blue is common.
5. **Penumbra.** Light and dark meet in the middle. *For changing or low light.* Text contrast is lower: 12.1 and 10.5.
6. **Marco.** A green frame around neutral content. *For a person who moves between projects.* It has the strongest face, but green competes with "ok", and the terminal gets a green ground.

## 5. Checks

`python3 check.py` uses only the standard library. Lowest values, light / dark:

| Palette | Text | Border | Protan | Deutan | Tritan | Against idle | Terminal |
|---|---|---|---|---|---|---|---|
| Limit | 4.5 | 3 | 8 | 8 | 8 | 6 | 4.5 |
| Dos voces | 4.62 / 4.63 | 3.13 / 3.15 | 8.2 / 11.1 | 10.5 / 10.2 | 8.5 / 13.4 | 8.6 / 7.3 | 4.65 / 4.70 |
| Grafito | 4.63 / 4.60 | 3.15 / 3.13 | 11.7 / 9.9 | 9.3 / 9.8 | 17.2 / 9.5 | 10.9 / 12.3 | 4.62 / 4.73 |
| Faro | 4.60 / 4.62 | 3.15 / 3.13 | 13.9 / 22.2 | 8.4 / 14.1 | 14.0 / 14.1 | 15.9 / 18.2 | 4.61 / 4.70 |
| Tinta | 4.66 / 4.60 | 3.14 / 3.15 | 11.4 / 19.3 | 9.7 / 10.0 | 12.6 / 9.6 | 7.5 / 9.0 | 4.63 / 4.71 |
| Penumbra | 4.57 / 4.56 | 3.15 / 3.12 | 10.4 / 10.3 | 9.6 / 9.6 | 9.3 / 9.5 | 7.3 / 8.0 | 4.61 / 4.74 |
| Marco | 4.56 / 4.61 | 3.12 / 3.14 | 10.8 / 10.2 | 9.0 / 12.4 | 18.0 / 14.1 | 7.2 / 8.6 | 4.64 / 4.70 |
| Ledger | 4.64 / 4.82 | **2.71 / 2.72** | **7.1 / 6.9** | **2.8 / 4.5** | **4.8 / 3.7** | 9.6 / 11.5 | 4.61 / 4.70 |

- **Text and border:** on all five surfaces. Ledger's border fails only on selected, and on hover in light. R7 did not check those two.
- **Color vision:** CIEDE2000 between each pair of accent, ok, warn and danger, after a Brettel 1997 simulation of full dichromacy [27]. Idle (`text-3`) has a lower limit, 6. The limits are my choice, not a standard, and another simulation model can give lower values. I first tried 11, but it made the light colors almost black. Normal vision needs 20.
- **Terminal:** on the canvas. One slot in each mode needs only 3:1, because programs also paint it as a background: `black` in dark, `bright-white` in light. In light, the six "bright" hues are darker, so they stay stronger.

## 6. For the kit

- `palettes.json` has 17 tokens and 16 terminal colors for each mode. Terminal background is `canvas`, text is `text`, cursor is `accent`.
- States still need a word or an icon. The simulation is not a test with people.
- In Dos voces, `selected` is warm on purpose. Cyan is only the accent. ui-2 gives the accent to selection too; the owner should know this difference.
- In Grafito and Faro the accent is ink, so a link needs its underline.
- If Ledger stays, correct its state colors and control border first.

## Sources

1. raw.githubusercontent.com/zed-industries/zed/main/assets/themes/one/one.json
2. unpkg.com/@primer/primitives/dist/css/functional/themes/light.css and dark.css; primer.style/product/getting-started/foundations/color-usage
3. github.com/microsoft/vscode, extensions/theme-defaults/themes/2026-light.json and 2026-dark.json
4. github.com/pingdotgg/t3code, apps/web/src/index.css
5. github.com/stablyai/orca, src/renderer/src/assets/main.css
6. github.com/ogulcancelik/herdr, src/app/state.rs
7. linear.app
8. cursor.com
9. conductor.build
10. culturedcode.com/things
11. raycast.com
12. github.com/openai/codex, codex-rs/tui/styles.md
13. pmc.ncbi.nlm.nih.gov/articles/PMC5213401
14. nngroup.com/articles/dark-mode
15. pmc.ncbi.nlm.nih.gov/articles/PMC12027292
16. faa.gov/data_research/research/med_humanfacs/oamtechreports/2000s/2007/200724 (abstract)
17. doi.org/10.1007/s00426-017-0880-8 (abstract)
18. w3.org/WAI/WCAG22/Understanding/contrast-minimum and non-text-contrast
19. w3.org/WAI/WCAG22/Understanding/use-of-color
20. automation.com/article/the-high-performance-hmi
21. blog.superhuman.com/how-to-design-delightful-dark-themes
22. linear.app/now/how-we-redesigned-the-linear-ui
23. linear.app/now/behind-the-latest-design-refresh
24. ia.net/writer
25. unpkg.com/@primer/primitives/dist/css/functional/themes/light-colorblind.css
26. stephango.com/flexoki
27. github.com/DaltonLens/libDaltonLens
