//! The design system of the AgentSI app, on `gpui-component`.
//!
//! - `init`: initializes `gpui-component`, loads the bundled fonts and sets the theme.
//! - `palette`: the colors, from `palette.json`.
//! - `kit`: the components. A screen uses only this module.
//! - `appearance`: the text size, the color theme and the motion that the owner picks.
//! - `tokens`: the values of the terminal pane and of the pill, which draw without the kit.
//! - `layer`: the fixed order of the overlays.
//! - `bench`: the bench mode, for the gallery and `agentsi-app`.
//!
//! Screens use this crate and never set a color or a size by hand.
pub mod appearance;
pub mod bench;
pub mod kit;
pub mod layer;
pub mod palette;
mod theme;
pub mod tokens;

/// Initializes `gpui-component`, the fonts and the theme. Call it first in `Application::run`.
pub fn init(cx: &mut gpui_kit::App) {
    gpui_kit::init(cx);
    theme::init(cx);
}
