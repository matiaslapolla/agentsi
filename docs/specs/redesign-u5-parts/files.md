# U5 files

## Functions before the move

- Tree of the folder of the selected product; folders read one at a time, when shown and opened.
- Loading row "Reading…", "Empty" row, error row per folder, truncated row (5000 entries).
- Git state color: changed, new, ignored.
- Ignored toggle (eye button); the setting is saved in the layout.
- Filter field: matches the read names and opens the folders of each match.
- Click selects; click on a folder opens or closes it; double click on a file opens it.
- Right click opens the menu of the entry. The shell opens it for the menu key at `menu_point`, on the selected entry.
- Arrows up and down move; Left closes a folder; Right opens it.
- Menu (shell): New file, New folder, Rename, Move to trash (asks a confirmation), Open, Open with `$EDITOR`, Open terminal here, Copy path, Reveal, Add to favorites.
- Inline name field for new and rename: Enter creates or renames, Esc cancels, a failure keeps the field with the reason.
- After a create or rename, the folders on the way open and the new entry is selected.
- `files.changed` and a lost event read the folders again, at once when in sight, else when shown.
- A folder that went away is forgotten.
- A product without a folder, or no product, says so.

## Acceptance criteria

- [x] Each function above stays.
- [x] The screen uses only the kit and is in `MOVED`.
- [x] Keyboard: Up, Down, Home, End, Page Up, Page Down, Left (close, or go to the parent), Right (open, or go to the first child), Enter (open a file, toggle a folder, try a failed folder again). Tab reaches the filter, the eye button and the tree.
- [x] The git state has a word as well as a color.
- [x] States: loading, empty folder and no match (one sentence, one button), error with "Try again", stale with "Try again" (the old list stays), 5000 entries drawn virtually.
- [x] Move to trash still asks its confirmation.

## Images

`AGENTSI_SHOTS=<dir> VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json cargo test -p agentsi-app --bin agentsi-app -- --ignored shots_of_files --test-threads 1`

## Words

"Pick a project to see its files.", "This project has no folder.", "This folder is empty.", "No file name matches.", badges "changed", "new", "ignored".

## Notes

- The Delete key of a file is not bound: trash stays behind the menu and its confirmation, as before.
- The `gpui-component` tree is gone from this screen; the rows are kit rows in a virtual list.
- The git words come from `git_tone` in `files.rs`.
- Rows indent for 8 levels at most, so a name stays in view at 280 px.
