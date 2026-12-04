//! The order of the floating layers over the real shell, with a fake core.
//!
//! Each layer takes the pointer, so a click where two layers overlap reaches only the upper one.
//! The scrim of the palette closes the palette, and the scrim of the prompt cancels the prompt.

use gpui::{Modifiers, Pixels, Point, TestAppContext, VisualTestContext};

use super::tests::{Fixture, at, fixture, folder, redraw};
use super::{Ask, Persist};
use crate::menus::{MenuRequest, Target};
use crate::model::ProductRef;

fn product_a() -> ProductRef {
    ProductRef {
        host: None,
        id: "a".into(),
    }
}

/// Over the Products pane, and outside the box of the palette and of the prompt.
fn menu_point() -> Point<Pixels> {
    Point::new(Pixels::from(40.), Pixels::from(400.))
}

fn open_menu(f: &Fixture, cx: &mut VisualTestContext) {
    let request = MenuRequest {
        target: Target::Product(product_a()),
        position: menu_point(),
    };
    f.shell
        .update_in(cx, |s, window, cx| s.open_menu(request, window, cx));
    redraw(cx);
}

fn open_palette(f: &Fixture, cx: &mut VisualTestContext) {
    f.shell
        .update_in(cx, |s, window, cx| s.open_palette("", window, cx));
    redraw(cx);
}

fn open_prompt(f: &Fixture, cx: &mut VisualTestContext) {
    f.shell.update_in(cx, |s, window, cx| {
        s.ask(Ask::ProductColor(product_a()), window, cx)
    });
    redraw(cx);
}

/// The menu, the palette and the prompt that are open now.
fn open(f: &Fixture, cx: &mut VisualTestContext) -> (bool, bool, bool) {
    f.shell.read_with(cx, |s, _| {
        (s.menu.is_some(), s.palette.is_some(), s.asking.is_some())
    })
}

fn click_at(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_click(at, Modifiers::none());
    redraw(cx);
}

#[gpui::test]
fn the_layers_draw_the_menu_then_the_palette_then_the_prompt_over_a_pane(cx: &mut TestAppContext) {
    let dir = folder("layers");
    let (f, cx) = fixture(cx, Persist::None, &dir.join("look.toml"));
    let pane = at(cx, "pane:products").expect("the Products pane is drawn");
    assert!(pane.contains(&menu_point()), "the layers open over a pane");
    let inside_menu = menu_point() + Point::new(Pixels::from(20.), Pixels::from(10.));

    // The palette over the menu: its scrim takes the click inside the menu.
    open_menu(&f, cx);
    open_palette(&f, cx);
    assert_eq!(open(&f, cx), (true, true, false));
    click_at(cx, inside_menu);
    assert_eq!(
        open(&f, cx),
        (true, false, false),
        "the palette is above the menu"
    );

    // The prompt over the menu.
    open_prompt(&f, cx);
    assert_eq!(open(&f, cx), (true, false, true));
    click_at(cx, inside_menu);
    assert_eq!(
        open(&f, cx),
        (true, false, false),
        "the prompt is above the menu"
    );

    // The prompt over the palette: a click on both scrims reaches the prompt only.
    open_palette(&f, cx);
    open_prompt(&f, cx);
    let (_, palette, prompt) = open(&f, cx);
    assert!(palette && prompt);
    let corner = Point::new(
        agentsi_ui::tokens::control::WINDOW_WIDTH - Pixels::from(10.),
        agentsi_ui::tokens::control::WINDOW_HEIGHT - Pixels::from(10.),
    );
    click_at(cx, corner);
    let (_, palette, prompt) = open(&f, cx);
    assert!(palette && !prompt, "the prompt is above the palette");
}

/// Each overlay of the app goes through `agentsi_ui::layer`, so no file of the app picks its
/// own draw order.
#[test]
fn no_file_of_the_app_defers_an_element_by_hand() {
    fn files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("the source folder reads") {
            let path = entry.expect("the entry reads").path();
            if path.is_dir() {
                files(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }
    // Built from parts, so this file does not match itself.
    let needles = [["deferred", "("].concat(), ["with_priority", "("].concat()];
    let mut found = Vec::new();
    let mut sources = Vec::new();
    files(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut sources,
    );
    for path in sources {
        let text = std::fs::read_to_string(&path).expect("the source reads");
        for (n, line) in text.lines().enumerate() {
            if needles.iter().any(|needle| line.contains(needle.as_str())) {
                found.push(format!("{}:{}", path.display(), n + 1));
            }
        }
    }
    assert!(found.is_empty(), "draw order set by hand: {found:?}");
}
