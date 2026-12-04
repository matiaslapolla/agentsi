//! The golden harness: it renders a view with the bundled fonts and the GPU, at one window size
//! and one theme, and compares the image with the stored golden in `goldens/`.
//!
//! `AGENTSI_GOLDEN_UPDATE=1` writes each render as the new golden. A failed compare writes the
//! new image and a diff image to `goldens/failed/`.

use std::path::PathBuf;
use std::sync::Arc;

use agentsi_ui::appearance::ColorTheme;
use gpui::{
    AnyWindowHandle, App, AppContext as _, Entity, HeadlessAppContext, Pixels,
    PlatformHeadlessRenderer, Render, Window,
};
use gpui_wgpu::{CosmicTextSystem, WgpuHeadlessRenderer};
use image::RgbaImage;
use image::imageops::FilterType;

/// The family that the text system falls back to. Only the bundled fonts are loaded.
const FALLBACK_FONT: &str = "Inter";
/// The clock of each render: 2026-12-04 12:00 UTC.
const CLOCK: i64 = 1_796_385_600;
/// A render fails when more than this part of its pixels differ from the golden.
const MAX_CHANGED: f64 = 0.001;
const UPDATE: &str = "AGENTSI_GOLDEN_UPDATE";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowSize {
    Laptop,
    Desktop,
    Wide,
}

impl WindowSize {
    pub const ALL: [WindowSize; 3] = [WindowSize::Laptop, WindowSize::Desktop, WindowSize::Wide];

    pub const fn pixels(self) -> (u32, u32) {
        match self {
            WindowSize::Laptop => (1280, 800),
            WindowSize::Desktop => (1600, 1000),
            WindowSize::Wide => (2560, 1440),
        }
    }

    pub fn name(self) -> String {
        let (w, h) = self.pixels();
        format!("{w}x{h}")
    }

    fn size(self) -> gpui::Size<Pixels> {
        let (w, h) = self.pixels();
        gpui::size(Pixels::from(w as f32), Pixels::from(h as f32))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    Dark,
    Light,
}

impl Theme {
    pub const ALL: [Theme; 2] = [Theme::Dark, Theme::Light];

    pub const fn name(self) -> &'static str {
        match self {
            Theme::Dark => "dark",
            Theme::Light => "light",
        }
    }

    pub const fn color(self) -> ColorTheme {
        match self {
            Theme::Dark => ColorTheme::Dark,
            Theme::Light => ColorTheme::Light,
        }
    }
}

/// The file name of a golden, with no extension.
pub fn golden_name(screen: &str, size: WindowSize, theme: Theme) -> String {
    format!("{screen}-{}-{}", size.name(), theme.name())
}

/// An app with the real text system and an offscreen GPU renderer, on this thread.
pub struct Headless {
    pub cx: HeadlessAppContext,
}

impl Headless {
    pub fn new(theme: Theme) -> Self {
        let text = Arc::new(CosmicTextSystem::new_without_system_fonts(FALLBACK_FONT));
        let mut cx =
            HeadlessAppContext::with_platform(text, Arc::new(gpui_kit::assets::Assets), || {
                let renderer = WgpuHeadlessRenderer::new()?;
                Ok(Some(Box::new(renderer) as Box<dyn PlatformHeadlessRenderer>))
            });
        crate::format::fix_clock(CLOCK);
        cx.update(agentsi_ui::init);
        cx.update(|cx| theme.color().apply(cx));
        Self { cx }
    }

    /// Opens a window of `size` with the view of `build` under a window root, as the app does.
    pub fn open<V: Render + 'static>(
        &mut self,
        size: WindowSize,
        build: impl FnOnce(&mut Window, &mut App) -> Entity<V>,
    ) -> AnyWindowHandle {
        let handle = self
            .cx
            .open_window(size.size(), |window, cx| {
                let view = build(window, cx);
                cx.new(|cx| gpui_kit::base::Root::new(view, window, cx))
            })
            .expect("the headless window opens");
        handle.into()
    }

    pub fn update<R>(
        &mut self,
        window: AnyWindowHandle,
        f: impl FnOnce(&mut Window, &mut App) -> R,
    ) -> R {
        self.cx
            .update_window(window, |_, window, cx| f(window, cx))
            .expect("the window is open")
    }

    /// Runs the pending work and draws one frame.
    pub fn draw(&mut self, window: AnyWindowHandle) {
        self.cx.run_until_parked();
        self.update(window, |window, cx| window.draw(cx).clear(cx));
        self.cx.run_until_parked();
    }

    /// Draws a frame and renders it at the logical size of the window.
    pub fn capture(&mut self, window: AnyWindowHandle, size: WindowSize) -> RgbaImage {
        self.draw(window);
        let image = self
            .cx
            .capture_screenshot(window)
            .expect("the frame renders");
        let (w, h) = size.pixels();
        // The test window draws at scale 2. The goldens keep the logical size.
        if image.dimensions() == (w, h) {
            image
        } else {
            image::imageops::resize(&image, w, h, FilterType::Triangle)
        }
    }
}

fn golden_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("goldens")
}

pub fn updating() -> bool {
    std::env::var(UPDATE).is_ok_and(|v| v == "1")
}

/// Compares `image` with the golden `name`. With `AGENTSI_GOLDEN_UPDATE=1` it writes the golden.
pub fn assert_golden(name: &str, image: &RgbaImage) {
    if updating() {
        let dir = golden_dir();
        std::fs::create_dir_all(&dir).expect("the goldens folder is created");
        image
            .save(dir.join(format!("{name}.png")))
            .expect("the golden is written");
        return;
    }
    if let Err(e) = compare(name, image, name) {
        panic!("{e}");
    }
}

/// Compares `image` with the golden `golden`. On a difference, writes `<failed>.new.png` and
/// `<failed>.diff.png` to `goldens/failed/`.
pub fn compare(golden: &str, image: &RgbaImage, failed: &str) -> Result<(), String> {
    let path = golden_dir().join(format!("{golden}.png"));
    let stored = image::open(&path).map(|i| i.to_rgba8()).ok();
    let changed = stored.as_ref().map_or(1., |s| changed_part(s, image));
    if changed <= MAX_CHANGED {
        return Ok(());
    }
    let out = failed_dir();
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    image
        .save(out.join(format!("{failed}.new.png")))
        .map_err(|e| e.to_string())?;
    let Some(stored) = stored else {
        return Err(format!(
            "no golden at {}: run with {UPDATE}=1 to write it",
            path.display()
        ));
    };
    diff_image(&stored, image)
        .save(out.join(format!("{failed}.diff.png")))
        .map_err(|e| e.to_string())?;
    Err(format!(
        "{golden}: {:.3} % of the pixels changed, see {}",
        changed * 100.,
        out.display()
    ))
}

pub fn failed_dir() -> PathBuf {
    golden_dir().join("failed")
}

/// The part of the pixels that differ, from 0 to 1. Images of two sizes differ in full.
fn changed_part(a: &RgbaImage, b: &RgbaImage) -> f64 {
    if a.dimensions() != b.dimensions() {
        return 1.;
    }
    let changed = a.pixels().zip(b.pixels()).filter(|(p, q)| p != q).count();
    changed as f64 / (a.width() as f64 * a.height() as f64)
}

/// The golden in grey, with each changed pixel in red.
fn diff_image(stored: &RgbaImage, new: &RgbaImage) -> RgbaImage {
    let (w, h) = new.dimensions();
    RgbaImage::from_fn(w, h, |x, y| {
        let n = new.get_pixel(x, y);
        match stored.get_pixel_checked(x, y) {
            Some(s) if s == n => {
                let grey = ((u16::from(s[0]) + u16::from(s[1]) + u16::from(s[2])) / 6) as u8;
                image::Rgba([grey, grey, grey, 255])
            }
            _ => image::Rgba([255, 0, 0, 255]),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_changed_pixel_in_two_thousand_passes_and_three_fail() {
        let base = RgbaImage::from_pixel(100, 20, image::Rgba([0, 0, 0, 255]));
        let mut one = base.clone();
        one.put_pixel(0, 0, image::Rgba([255, 0, 0, 255]));
        let mut three = one.clone();
        three.put_pixel(1, 0, image::Rgba([255, 0, 0, 255]));
        three.put_pixel(2, 0, image::Rgba([255, 0, 0, 255]));
        assert!(changed_part(&base, &one) <= MAX_CHANGED);
        assert!(changed_part(&base, &three) > MAX_CHANGED);
        assert_eq!(
            changed_part(&base, &RgbaImage::new(10, 10)),
            1.,
            "another size"
        );
        let diff = diff_image(&base, &one);
        assert_eq!(diff.get_pixel(0, 0), &image::Rgba([255, 0, 0, 255]));
        assert_ne!(diff.get_pixel(5, 5), &image::Rgba([255, 0, 0, 255]));
    }
}
