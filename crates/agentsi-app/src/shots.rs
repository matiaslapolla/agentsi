//! Images of the screens with no display, for a person or an agent to look at. No test compares
//! them. A screen has an ignored test that calls [`take`]:
//!
//! ```sh
//! AGENTSI_SHOTS=/tmp/shots VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json \
//!   cargo test -p agentsi-app --bin agentsi-app -- --ignored shots --test-threads 1
//! ```

use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use ::gpui::HeadlessAppContext;
use agentsi_ui::appearance::{Appearance, ColorTheme, Motion};
use agentsi_ui::kit::Assets;
use agentsi_ui::tokens::font;
use gpui_kit::component::Root;
use gpui_kit::*;
use gpui_renderer_wgpu::CosmicTextSystem;

use crate::link::Link;
use crate::model::CoreState;

/// The widths of the panel: the narrow one, the middle one and the full center.
pub const WIDTHS: [f32; 3] = [280., 520., 880.];
const HEIGHT: f32 = 760.;
/// UI text of 28 px in place of 14: text at 200%.
const DOUBLE: i8 = 14;

/// One image: its theme, its width and the text size.
#[derive(Clone, Copy)]
pub struct Shot {
    pub width: f32,
    theme: ColorTheme,
    offset: i8,
}

/// Each theme at each width, and the narrow and the full width with text at 200%.
fn all(widths: &[f32]) -> Vec<(Shot, String)> {
    let mut shots = Vec::new();
    for (name, theme) in [("light", ColorTheme::Light), ("dark", ColorTheme::Dark)] {
        for width in widths.iter().copied() {
            let shot = Shot {
                width,
                theme,
                offset: 0,
            };
            shots.push((shot, format!("{width}-{name}")));
        }
    }
    let ends = [widths.first(), widths.last()];
    for width in ends.into_iter().flatten().copied() {
        let shot = Shot {
            width,
            theme: ColorTheme::Light,
            offset: DOUBLE,
        };
        shots.push((shot, format!("{width}-light-200")));
    }
    shots
}

/// A core that no program answers: the test gives the screen its data.
pub fn core(cx: &mut App) -> (Entity<CoreState>, UnixStream) {
    let (end, other) = UnixStream::pair().expect("a socket pair");
    let core = cx.new(|_| CoreState::new(Arc::new(Link::for_tests(end))));
    (core, other)
}

/// Writes `<state>-<width>-<theme>.png` in the folder `AGENTSI_SHOTS`, one for each shot.
/// `build` makes the view, puts its data in it and gives it back. The second value keeps the
/// other end of the socket open until the image is done.
pub fn take<K: 'static>(state: &str, build: impl Fn(&mut Window, &mut App) -> (AnyView, K)) {
    take_with(state, &WIDTHS, build, |_, _, _| 0);
}

/// [`take`] at `widths`. `answer` runs until it gives 0: a fake core answers what the view asks, and
/// the owner acts. It gets the number of the round.
pub fn take_with<K: 'static>(
    state: &str,
    widths: &[f32],
    build: impl Fn(&mut Window, &mut App) -> (AnyView, K),
    answer: impl Fn(&mut K, &mut HeadlessAppContext, AnyWindowHandle) -> usize,
) {
    let dir =
        PathBuf::from(std::env::var_os("AGENTSI_SHOTS").expect("AGENTSI_SHOTS names a folder"));
    std::fs::create_dir_all(&dir).expect("create the folder");
    let mut cx = HeadlessAppContext::with_platform(
        Arc::new(CosmicTextSystem::new(font::UI)),
        Arc::new(Assets),
        gpui_platform::current_headless_renderer,
    );
    cx.update(|cx| {
        agentsi_ui::init(cx);
        Motion::Reduced.apply(cx);
    });
    let only = std::env::var("AGENTSI_SHOTS_ONLY").unwrap_or_default();
    for (shot, name) in all(widths) {
        if !format!("{state}-{name}").contains(&only) {
            continue;
        }
        cx.update(|cx| {
            shot.theme.apply(cx);
            Appearance {
                text_offset: shot.offset,
            }
            .apply(cx);
        });
        let mut keep = None;
        let window = cx
            .open_window(gpui_kit::size(px(shot.width), px(HEIGHT)), |window, cx| {
                let (view, kept) = build(window, cx);
                keep = Some(kept);
                cx.new(|cx| Root::new(view, window, cx))
            })
            .expect("open the window");
        cx.run_until_parked();
        if let Some(kept) = &mut keep {
            while answer(kept, &mut cx, window.into()) > 0 {
                cx.run_until_parked();
            }
        }
        // A loading notice shows after a delay.
        cx.advance_clock(Duration::from_millis(400));
        // A screen measures its width in one frame, and lays out in the next.
        for _ in 0..5 {
            let _ = cx.update_window(window.into(), |_, window, cx| {
                window.simulate_next_frame(cx);
                window.refresh();
            });
            cx.run_until_parked();
            if let Some(kept) = &mut keep {
                while answer(kept, &mut cx, window.into()) > 0 {
                    cx.run_until_parked();
                }
            }
        }
        cx.capture_screenshot(window.into())
            .expect("render the window")
            .save(dir.join(format!("{state}-{name}.png")))
            .expect("write the image");
        let _ = cx.update_window(window.into(), |_, window, _| window.remove_window());
        cx.run_until_parked();
    }
}

/// The harness itself: a notice draws.
#[::core::prelude::v1::test]
#[ignore = "writes images"]
fn shots_of_the_harness() {
    take("harness", |_, cx| {
        struct Empty;
        impl Render for Empty {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                crate::screens::detail::frame().child(crate::screens::detail::empty(
                    "Nothing is here yet.",
                    agentsi_ui::kit::Button::primary("add", "Add one"),
                ))
            }
        }
        (cx.new(|_| Empty).into(), ())
    });
}
