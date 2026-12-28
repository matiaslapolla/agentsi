# Redesign U4: the settings screen

**Status:** implemented on `redesign/u4-settings` · **Source:** decisions reu-3, reu-4 (the screen part), ui-3 and ui-4 of `docs/research/redesign-0.3/decisions.md`; R2, R6-1, R6-10, R7-5, R7-6; `redesign-v1-voice.md` ("For the screens"), `redesign-s1-data.md`, `redesign-k1-kit.md`

## Problem

The settings had 15 sections in the words of the code, on the old components. Nothing could turn ElevenLabs on, and the voices, the speed, the devices and the GitHub switch had no control. Some controls worked only with the pointer.

## Goal

- Each setting has one place, in plain words, on the kit.
- A choice applies at once, and a refusal says why.
- ElevenLabs works from the screen, and its key never leaves the core again.

## Non-goals

- The shell around the screen, the feature toggles, and the navigation and label choices of the menus (unit N1).
- The Git screen of a project and its editor (unit U5).
- New images for the guide (unit Z1), and the relink of a moved folder.

## Design

### Sections

You, Appearance, Terminal, Voice, ElevenLabs, Dictate and Talk, Alerts, Keys, Git, GitHub, Health, Data, Old layout. Each one has a file in `crates/agentsi-app/src/screens/settings/`, and `Section::about` has its purpose. `Section::from_id` also takes the names that an old layout saved.

- The language is in "You" and in "Voice". It is one control and one setting.
- "Old layout" is `old_layout.rs`. N1 deletes that file, its `mod`, and `Section::OldLayout`. The toggles still hide the sections of Voice and Git.
- The guide is a row that opens the guide page. It was a section with a page inside a page.

### The screen and the shell

`SettingsScreen` is one view that fills the area that it gets. `kit::Sides` measures that area, so the list becomes a choice when the area is narrow, not when the window is. The shell gives it one thing: the feed `SettingsFeed`, with the events `models.*`, `voice.*`, `settings.changed` and the note about lost events.

### Changes

- A section reads the core when it opens. Nothing polls.
- The settings of the window (`appearance`, `terminal`, `alerts`, `features`, `keys`) go through `shelf.rs`, as before. When the core refuses one, the reason shows at the top of its section and the old value comes back.
- `SettingsScreen::write` sends the others one after the other, because the core runs two calls at once. The screen shows the new value at once. A refusal shows under the control. After the last change, the screen reads what the core has.
- A text field applies with Enter and when it loses the focus. The forms that add a thing to a list (a word, a git key, an API key) have a button that names the action. The next save of a list waits for the answer of the one before.

### ElevenLabs

| State | What shows |
|---|---|
| No key | The field and "Add key". The switch is off and cannot go on |
| Off, with a key | Test, Replace, Remove. Nothing asks ElevenLabs without a press |
| Checks, loading | One line in place of the lists |
| Works | The model, the default voice, a voice for each agent with "Play", the use of this month |
| With limits | What the key cannot do, and an error with "Try again" in each part that did not load |
| Bad key | Why, "Try again" and "Replace key" |
| Locked keyring | Why, and "Try again", which lets the system ask for the password |
| No credits | Until when, from the use of the account |
| No network, another error | Why, and "Try again" |

- The privacy sentence is `PRIVACY` of the protocol, under the switch, always in view.
- "Add key" tests the key first. A key that ElevenLabs refuses is not stored. If ElevenLabs does not answer, the key is stored and the state says so.
- The typed key is only in a field that shows no letter and gives nothing to a copy. The field goes when the core has the key, when the owner opens another section and when the tab is hidden, and its undo history goes with it. A key that still waits for its test is then not stored.
- A late answer about an old key changes nothing.
- A `voice.fallback` starts a new test, so the state at the top fits. Its reason shows until ElevenLabs speaks a play to its end. If the local voice is not downloaded, the section says that nothing speaks then.

### Voice

- A choice of a local voice writes the whole table of its language (`voice_changes`), because a stored table replaces the one of the build.
- "Play" sends `voice.play` with the agent, so it plays what the core has. A sample of a local voice has `local: true`, a new optional field: the local voice speaks also with ElevenLabs on, and no text leaves the machine.
- `models.voices` has a new field, `choices`: the voices of the model for the language.
- The list of the devices comes from the sound system in the app, off the UI thread. A stored device that is not here stays in the choice as "not connected".

### New in the kit

`Progress`, `Page` (brings the focus into view), `Sides`, `secret`, and `layout::form`, `area`, `frame` and `said`. A `Select` with a search draws at most 200 options. An inline error puts its buttons below when there is no room.

## Images

They need a Vulkan driver such as lavapipe (`mesa-vulkan-drivers`), and no display. The data in them is not real.

```sh
env -u DISPLAY -u WAYLAND_DISPLAY VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json \
  AGENTSI_SHOTS=/tmp/settings cargo test -p agentsi-app --bin agentsi-app write_the_images
```

It writes one PNG for each section and state, light and dark. `AGENTSI_SHOTS_ONLY=elevenlabs` takes only the names that contain the word. `AGENTSI_SHOTS_WIDTH=440` gives the narrow form. `AGENTSI_SHOTS_TEXT=14` adds 14 px to each text, so the text of the controls is 28 px, which is 200%. Without `AGENTSI_SHOTS` the test does nothing.

The states are in `settings/shots.rs`. No test compares an image.

## Acceptance criteria

- [x] Each file of the screen is on the kit, and `screens_on_the_kit.rs` checks it.
- [x] No setting has a Save button. A refusal of the core shows in the section, and the changes arrive in order.
- [x] With a real core and the fake ElevenLabs of the V1 tests: a bad key is refused and not stored, a good one is stored, the lists load, the choices are stored, and a replace and a remove work. The key is in its file with mode 0600 and in no other file of the core.
- [x] With the switch off, no request goes to ElevenLabs without a press of the owner.
- [x] A sample of a local voice sends no text to ElevenLabs.
- [x] Each state of ElevenLabs has its own words and an image.
- [x] The Tab key reaches the controls and brings each one into view. Enter and the arrows work in each list and choice.
- [x] At 420 px, and at 200% text at 420 and 1000 px, no text and no control leaves the area.
- [x] The words of the sections of an old layout open the section that has their settings.
- [x] The guide describes the sections. Its images are the old ones, and their captions say so.
- [ ] A real account at ElevenLabs, and the sound of the samples. No key and no speaker were at hand.
- [ ] A choice of 200% in Appearance. The setting ends at +4 px (18 px, 129%), and the other screens are not ready for more.
