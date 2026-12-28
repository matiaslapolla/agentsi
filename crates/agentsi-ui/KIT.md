# The kit

The components of `agentsi_ui::kit`, for a person who writes a screen. To see each component in each state, run the gallery (`README.md`, "Images with no display").

A screen says what a thing is. The kit decides how it looks. So a screen has no color, no size and no font.

```rust
use agentsi_ui::kit::{self, Gap, layout};

layout::surface()
    .child(kit::Header::new("Tickets").meta("12 open").action(
        kit::Button::primary("new", "New ticket").on_press(|window, cx| { /* … */ }),
    ))
    .child(match &self.tickets {
        Load::Failed(why) => kit::Notice::error("load", "The tickets did not load", why, retry)
            .into_any_element(),
        Load::Ready(t) if t.is_empty() => {
            kit::Notice::empty("none", "No ticket is open.", new_button).into_any_element()
        }
        Load::Ready(t) => kit::Rows::new("tickets", "Tickets")
            .rows(t.iter().map(|t| kit::Row::new(t.id.clone(), t.title.clone()).status(t.work)))
            .into_any_element(),
    })
```

Write `kit::Text`, not `use kit::*`: GPUI has names such as `Text` and `Menu` too.

## Start

1. Call `agentsi_ui::init(cx)`, and give `kit::Assets` to `with_assets`. It has the icons.
2. Open the window with `gpui_component::Root` as its root view. It gives the Tab key.
3. Draw one `Toasts` view last in the root view.

## Components

| Component | Use it for | Remember |
|---|---|---|
| `Text` | Each text: `title`, `heading`, `reading`, `ui`, `meta`, `mono` | `one_line` cuts the end. `path` cuts the start, so the file name stays |
| `Button` | An action: `primary`, `secondary`, `quiet`, `danger`, `icon` | One `primary` in each area. `loading` while the action runs |
| `Field` | Text that the owner writes: `line`, `area` | `kit::line` and `kit::area` make the text, and the screen keeps it |
| `Frame` | The window: a sidebar, a centre and one detail | It decides what has room. `is_narrow` says that the sidebar covers the centre, `has_room` that a detail fits beside it |
| `Row`, `Rows` | A list, also as a tree | `Rows` is one stop of the Tab key. The arrows, Home, End and Enter work in it. A long list needs `scrolls`, which keeps the cursor in view. `Row::heading` names a part. `depth` and `branch` make a tree, and Left and Right close and open it. `on_menu` gives a menu to the right button, to "…" and to the key of `menu_action` |
| `Status` | The state of a thing: `mark`, `word`, `tag` | Five states, `Work`. `text` says more than the word |
| `Header` | The top line of an area | The main action goes last. `lead` is the way back, and `menu` holds more actions |
| `Notice` | In place of content: `empty`, `loading`, `error` | An empty area has one sentence and one button. An error says what, why, and has "Try again". `inline` is for a list or a form |
| `Menu`, `Popover`, `Dialog` | What floats | The content of a popover gets a handler that closes it. A dialog is only for a merge, a delete or a cost. Keep it in the tree with `open` false |
| `Choice` | `one_of` 2 to 5 words, `check`, `switch` | A `switch` applies at once |
| `Select` | One of many | `searchable` for more than 10 |
| `Section` | A part of a page, with facts: `fact`, `path`, `status` | |
| `Progress` | How much of a known whole is there: a download, the use of a limit | `limit` when the end is a problem |
| `Page` | A page that scrolls | The focus of the Tab key comes into view. A new id starts at the top |
| `Sides` | A list of places beside the open one | Give it a `Select` of the same places for a narrow area |
| `Tab`, `Tabs` | Open things of one place | Ctrl+Tab and Ctrl+W work while the tabs have the focus. The app binds them for the window |
| `Palette` | Search for things and commands | The screen searches. Focus the query when it opens |
| `Toast`, `Toasts` | News about a thing that is not in view | An error stays until the owner closes it. At most 3 show |
| `Transcript`, `Place` | A conversation of any length | The screen keeps the `Place` and says which rows change. It follows the end until the owner scrolls up |
| `Message` | One message | A reply that streams gives a `Prose` as its body. `agent_text` draws the text of an agent: no image loads, and only a web or mail link opens. |
| `Prose` | The text of a message, also while it grows | It lives in the list of a `Place`. `push_str` adds what came, and only the blocks in view are drawn. `mark_sentence` marks what plays |
| `Composer` | Where the owner writes to an agent | Clear the text after you take the message. `message_area` makes its text. `Suggestions` lists what `@` and `/` find |
| `Chip` | A thing that goes with a message: a file, an image, a ticket | |
| `PermissionBlock` | A step that waits for a yes | It shows the exact command or diff. "Allow in this chat" shows only with `in_chat` |
| `ToolLine` | One step of an agent | The error of a failed step is always in view. `toggles` makes it open and close a group of steps |
| `Code` | Code, a patch or the output of a program | It has a copy button. `diff` colors the lines. `fill` draws only the lines in view |
| `CopyButton` | Copy for a text that another part draws | |
| `Badge` | A kind, a git letter | A `Tone` says new, changed or removed. A state of work uses `Status` |
| `Scroller` | The body of a panel | It scrolls with the arrows when its content is higher |
| `DecisionBlock` | A decision or a priority | `Saving` shows Undo. The screen keeps the 5 s |
| `ObjectBlock` | A table, diff, ticket, story or chart in a conversation | `on_open` opens it in Detail. `copies` gives its text to the clipboard |

`layout` has the areas (`canvas`, `surface`, `area`, `page`, `form`, `conversation`, `frame`), `column`, `line`, `separator`, `side_part` (a part of the sidebar), `band` (a line about all of an area), `notices` (lines above the composer, which scroll when they are many), `over` and `question` (a small question over the window), `side_column` (a list whose width the owner drags), and `said`: a sentence with the mark of a state. `kit::glow`, `kit::tint_fade` and `kit::listening` lie over a part that calls the owner. `kit::secret` makes the text of a field for a password or a key. `Gap` has the six spaces. `w_full`, `flex_1` and the other methods with no number are fine in a screen.

## When you write a screen

1. Use only `kit` in the file. Import each part of `gpui_kit::component` on its own line. The test `crates/agentsi-app/tests/screens_on_the_kit.rs` reads each file of the app and finds each raw value.
2. If the kit misses something, add it to the kit, with its states in `examples/gallery/specimens.rs`. The tests measure each specimen with long text, at 3 widths and 2 text sizes, and with the keyboard.

## Rules inside the kit

- Colors come from `palette.json`, and numbers from `scale.rs`. No other file of the kit has a raw value, and a test checks it.
- The accent is for selection, focus and running work. The main action is ink.
- A state has a word or its own icon, not only a color.
- The behavior comes from `gpui-base`. `Touch` gives each control its hover, press, focus and disabled look.
- Nothing loops. A transition uses `Touch`, `glide` or `appear`, which stop with reduced motion.

## Change the palette

Replace the values in `palette.json`. It has the shape of one entry of `docs/research/redesign-0.3/palettes/palettes.json`. Run `cargo test -p agentsi-ui`: the tests name each pair with too little contrast. One test also names Tinta, the choice of the owner, so change it when the owner chooses again.
