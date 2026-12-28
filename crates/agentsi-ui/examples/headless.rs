//! Writes PNG images of components with no compositor and no window.
//! Commands and driver: `crates/agentsi-ui/README.md`, "Images with no display".
use std::path::PathBuf;
use std::sync::Arc;

use ::gpui::HeadlessAppContext;
use agentsi_ui::appearance::ColorTheme;
use agentsi_ui::components::{Button, status_tag};
use agentsi_ui::tokens::{Status, font, size, space, surface, text};
use gpui_kit::*;
use gpui_renderer_wgpu::CosmicTextSystem;

struct Sample;

impl Render for Sample {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_start()
            .gap(space(4))
            .p(space(6))
            .bg(surface::panel())
            .text_color(text::primary())
            .font_family(font::ui())
            .text_size(size::base())
            .child("Rendered with no display")
            .child(Button::new("approve").primary().label("Approve"))
            .child(Button::new("open").secondary().label("Open"))
            .child(status_tag("accepted", Status::Ok))
    }
}

fn main() {
    let dir = PathBuf::from(std::env::args().nth(1).expect("usage: headless <dir>"));
    std::fs::create_dir_all(&dir).expect("create the folder");
    let mut cx = HeadlessAppContext::with_platform(
        // `gpui_kit::init` looks for a font of the system, and panics with
        // `new_without_system_fonts`. The components use the bundled fonts.
        Arc::new(CosmicTextSystem::new("Inter")),
        Arc::new(gpui_kit::assets::Assets),
        gpui_platform::current_headless_renderer,
    );
    cx.update(agentsi_ui::init);
    for (name, theme) in [("dark", ColorTheme::Dark), ("light", ColorTheme::Light)] {
        cx.update(|cx| theme.apply(cx));
        let window = cx
            .open_window(gpui_kit::size(px(480.), px(280.)), |_, cx| {
                cx.new(|_| Sample)
            })
            .expect("open the window");
        cx.run_until_parked();
        let image = cx
            .capture_screenshot(window.into())
            .expect("render the window");
        let path = dir.join(format!("{name}.png"));
        image.save(&path).expect("write the image");
        println!("{} {:?}", path.display(), image.dimensions());
    }
}
