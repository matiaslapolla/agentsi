//! The folders of the item rows of the Products tree, over the real shell with a fake core.

use gpui::{Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext};

use super::tests::{at, click, fixture, folder, redraw};
use super::{Ask, Persist};
use crate::layout;
use crate::model::ProductRef;
use crate::prompt::PromptEvent;
use crate::shelf::Doc;
use crate::tree::ItemKey;

const FOLDER: &str = "tree-row:product-a-folder-Build";
const STORY: &str = "tree-row:product-a-story-S1";
const MEETING: &str = "tree-row:product-a-meeting";

fn a() -> ProductRef {
    ProductRef { id: "a".into() }
}

/// Drags the row `from` and drops it on the row `to`.
fn drag_row(cx: &mut VisualTestContext, from: &str, to: &str) {
    let a = at(cx, from)
        .unwrap_or_else(|| panic!("{from} is drawn"))
        .center();
    let b = at(cx, to)
        .unwrap_or_else(|| panic!("{to} is drawn"))
        .center();
    let held = MouseButton::Left;
    cx.simulate_mouse_down(a, held, Modifiers::none());
    cx.simulate_mouse_move(
        Point::new(a.x + Pixels::from(8.), a.y),
        held,
        Modifiers::none(),
    );
    redraw(cx);
    cx.simulate_mouse_move(b, held, Modifiers::none());
    redraw(cx);
    cx.simulate_mouse_up(b, held, Modifiers::none());
    redraw(cx);
}

#[gpui::test]
fn a_folder_takes_rows_from_its_prompt_and_by_drag_collapses_and_survives_a_restart(
    cx: &mut TestAppContext,
) {
    let dir = folder("folders");
    let (layout_file, look_file) = (dir.join("layout.json"), dir.join("look.toml"));
    {
        let (f, cx) = fixture(cx, Persist::Save(Doc::file(&layout_file)), &look_file);
        f.shell.update(cx, |s, _| s.restored = true);
        assert!(at(cx, FOLDER).is_none());

        // "New folder…" on the story row asks for a name, and the folder takes the row.
        f.shell.update_in(cx, |s, window, cx| {
            s.ask(Ask::NewFolder(a(), ItemKey::Story("S1".into())), window, cx)
        });
        redraw(cx);
        cx.simulate_input("Build");
        cx.simulate_keystrokes("enter");
        redraw(cx);
        let header = at(cx, FOLDER).expect("the folder row is drawn");
        let story = at(cx, STORY).expect("an open folder shows its rows");
        assert!(
            story.top() >= header.bottom(),
            "the row sits under its folder"
        );

        // A drop on the folder row moves a row of the same product into it.
        drag_row(cx, MEETING, FOLDER);
        let held = f.shell.read_with(cx, |s, cx| {
            s.sidebar.read(cx).folder_of(&a(), &ItemKey::Meeting)
        });
        assert_eq!(held.as_deref(), Some("Build"));

        // A click on the folder row collapses it: its rows leave the tree.
        click(cx, FOLDER);
        assert!(at(cx, STORY).is_none());
        assert!(at(cx, MEETING).is_none());
        assert!(at(cx, FOLDER).is_some());
        f.shell
            .read_with(cx, |s, cx| s.save_now(&Doc::file(&layout_file), cx));
    }
    let saved = layout::read(&Doc::file(&layout_file)).unwrap().unwrap();
    let folders = &saved.panes.as_ref().expect("the panes are saved").folders["a"];
    assert_eq!(folders.len(), 1);
    assert_eq!(
        (folders[0].name.as_str(), folders[0].open),
        ("Build", false)
    );
    assert_eq!(folders[0].items, ["story-S1", "meeting"]);

    // A new window over the same files: the folder is back, closed, with its rows.
    let (f, cx) = fixture(cx, Persist::Save(Doc::file(&layout_file)), &look_file);
    f.shell.update_in(cx, |s, window, cx| s.restore(window, cx));
    redraw(cx);
    assert!(at(cx, FOLDER).is_some());
    assert!(at(cx, STORY).is_none());
    click(cx, FOLDER);
    assert!(at(cx, STORY).is_some());

    // "Move to folder…" answered with no folder takes the row out, and the last row out removes
    // the folder.
    for item in [ItemKey::Story("S1".into()), ItemKey::Meeting] {
        f.shell.update_in(cx, |s, window, cx| {
            s.ask(Ask::MoveToFolder(a(), item), window, cx);
            s.asked(PromptEvent::Answer(String::new()), window, cx);
        });
        redraw(cx);
    }
    assert!(at(cx, FOLDER).is_none());
    assert!(at(cx, STORY).is_some());
}
