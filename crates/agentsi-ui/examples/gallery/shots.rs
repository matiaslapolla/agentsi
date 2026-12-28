//! `gallery --shots <dir>`: writes one PNG file for each component, light and dark, with no
//! display. The images are for people and agents to look at. No test compares them.
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use ::gpui::HeadlessAppContext;
use agentsi_ui::appearance::{Appearance, ColorTheme, Motion};
use agentsi_ui::kit::layout::{column, line, separator, surface};
use agentsi_ui::kit::{Assets, Gap, Text};
use agentsi_ui::tokens::font;
use gpui_kit::component::Root;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use gpui_renderer_wgpu::CosmicTextSystem;

use crate::specimens::{self, Specimen};

const WIDTH: f32 = 880.;
const LABEL: f32 = 96.;
const SCENE_HEIGHT: f32 = 420.;

/// What the command line asks for.
pub struct Shots {
    pub dir: PathBuf,
    /// Only the components whose name contains it.
    pub only: Option<String>,
    /// Each text has 200 characters.
    pub long: bool,
    /// The px added to each text size.
    pub text_offset: i8,
}

/// The states of one component, one under the other.
pub struct Sheet {
    pub specimens: Vec<Specimen>,
    pub height: Rc<Cell<f32>>,
}

impl Render for Sheet {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let height = self.height.clone();
        let rows = self.specimens.iter().enumerate().map(|(i, s)| {
            let build = s.build.clone();
            div()
                .flex()
                .gap(px(16.))
                .child(div().w(px(LABEL)).flex_none().child(Text::meta(s.state)))
                .child(
                    div()
                        .id(i)
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .when(s.room > 0. && s.component == "toast", |el| el.h(px(s.room)))
                        .when(s.component != "toast", |el| el.pb(px(s.room)))
                        .child(Built(build)),
                )
        });
        surface().size_full().child(
            column(Gap::Wide)
                .w_full()
                .p(px(24.))
                .children(rows)
                .on_children_prepainted(move |bounds, _, _| {
                    let bottom = bounds
                        .iter()
                        .map(|b| f32::from(b.bottom()))
                        .fold(0., f32::max);
                    height.set(bottom + 24.);
                }),
        )
    }
}

/// A specimen in its own view of the element tree, so its ids do not meet the ids of another.
#[derive(IntoElement)]
pub struct Built(pub specimens::Build);

impl RenderOnce for Built {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        (self.0)(window, cx)
    }
}

/// Every component in one page that scrolls, for the gallery with a window.
pub struct Book;

impl Render for Book {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let all = specimens::all().into_iter().filter(|s| !s.scene);
        surface().size_full().child(
            div().id("book").size_full().overflow_y_scroll().child(
                column(Gap::Wide)
                    .p(px(24.))
                    .children(all.enumerate().map(|(i, s)| {
                        column(Gap::Small)
                            .child(Text::meta(format!("{}, {}", s.component, s.state)))
                            .child(
                                div()
                                    .id(i)
                                    .relative()
                                    .max_w(px(WIDTH))
                                    .when(s.component == "toast", |el| el.h(px(s.room)))
                                    .child(Built(s.build)),
                            )
                    })),
            ),
        )
    }
}

/// A component that covers the window, over a page.
struct Scene(Specimen);

impl Render for Scene {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        surface()
            .size_full()
            .child(
                column(Gap::Medium)
                    .p(px(24.))
                    .child(Text::title("Lumen"))
                    .child(separator())
                    .children((0..6).map(|i| {
                        line(Gap::Small)
                            .child(Text::reading(format!("Line {i} of the page behind.")))
                    })),
            )
            .child((self.0.build)(window, cx))
    }
}

pub fn write(shots: Shots) {
    std::fs::create_dir_all(&shots.dir).expect("create the folder");
    let mut cx = HeadlessAppContext::with_platform(
        // `gpui_kit::init` looks for a font of the system, and panics with
        // `new_without_system_fonts`. The components use the bundled fonts.
        Arc::new(CosmicTextSystem::new(font::UI)),
        Arc::new(Assets),
        gpui_platform::current_headless_renderer,
    );
    cx.update(|cx| {
        agentsi_ui::init(cx);
        // Nothing moves, so each image shows the end of a transition.
        Motion::Reduced.apply(cx);
        let text_offset = shots.text_offset;
        Appearance { text_offset }.apply(cx);
    });
    specimens::use_long_text(shots.long);
    let all: Vec<Specimen> = specimens::all()
        .into_iter()
        .filter(|s| {
            shots
                .only
                .as_ref()
                .is_none_or(|o| s.component.contains(o.as_str()))
        })
        .collect();
    let mut count = 0;
    for (theme_name, theme) in [("light", ColorTheme::Light), ("dark", ColorTheme::Dark)] {
        cx.update(|cx| theme.apply(cx));
        let file = |name: &str| {
            let name = name.replace(' ', "-");
            shots.dir.join(format!("{name}-{theme_name}.png"))
        };
        for (component, _) in specimens::STATES {
            let (scenes, sheet): (Vec<_>, Vec<_>) = all
                .iter()
                .filter(|s| s.component == component)
                .cloned()
                .partition(|s| s.scene);
            if !sheet.is_empty() {
                let height = Rc::new(Cell::new(0.));
                // The first draw measures the sheet.
                let draw = |h: f32, path: Option<&Path>, cx: &mut HeadlessAppContext| {
                    let (specimens, height) = (sheet.clone(), height.clone());
                    shoot(cx, h, path, move |_, cx| {
                        cx.new(|_| Sheet { specimens, height }).into()
                    });
                };
                draw(2000., None, &mut cx);
                draw(height.get(), Some(&file(component)), &mut cx);
                count += 1;
            }
            for scene in scenes {
                let path = file(&format!("{component}-{}", scene.state));
                shoot(&mut cx, SCENE_HEIGHT, Some(&path), move |_, cx| {
                    cx.new(|_| Scene(scene)).into()
                });
                count += 1;
            }
        }
    }
    println!("{count} images in {}", shots.dir.display());
}

fn shoot(
    cx: &mut HeadlessAppContext,
    height: f32,
    path: Option<&Path>,
    view: impl FnOnce(&mut Window, &mut App) -> AnyView,
) {
    let window = cx
        .open_window(gpui_kit::size(px(WIDTH), px(height)), |window, cx| {
            let view = view(window, cx);
            cx.new(|cx| Root::new(view, window, cx))
        })
        .expect("open the window");
    cx.run_until_parked();
    // A loading notice shows after a delay.
    cx.advance_clock(Duration::from_millis(400));
    // A popup measures its button in one frame, and shows in the next.
    for _ in 0..3 {
        let _ = cx.update_window(window.into(), |_, window, cx| {
            window.simulate_next_frame(cx);
            window.refresh();
        });
        cx.run_until_parked();
    }
    if let Some(path) = path {
        let image = cx
            .capture_screenshot(window.into())
            .expect("render the window");
        image.save(path).expect("write the image");
    }
    let _ = cx.update_window(window.into(), |_, window, _| window.remove_window());
    cx.run_until_parked();
}
