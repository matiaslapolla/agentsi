//! The Features section: one toggle for each feature page, with one line on the feature. A click
//! applies the toggle with no restart and saves it in `features.toml` (see `crate::features`).
//! A tab of a page that is open when its toggle goes off stays open.

use agentsi_ui::components::Switch;
use agentsi_ui::tokens::{Status, line, size, space, text};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::SettingsScreen;
use crate::features::{self, Feature, Features};
use crate::screens::parts::section;

/// The row of one feature: its title and its line, and its switch.
fn feature_row(feature: Feature, on: bool) -> Div {
    let toggle = Switch::new(SharedString::from(format!("feature-{}", feature.key())))
        .checked(on)
        .accessibility_label(feature.title())
        .on_click(move |on, _, cx| {
            // A failed save keeps the toggle in effect, and `features::note` tells why.
            let _ = features::change(cx, feature, *on);
        });
    div()
        .debug_selector(move || format!("feature-row:{}", feature.key()))
        .flex()
        .items_center()
        .justify_between()
        .gap(space(4))
        .py(space(2))
        .border_b_1()
        .border_color(line::border())
        .child(
            div()
                .flex()
                .flex_col()
                .gap(space(1))
                .child(
                    div()
                        .text_size(size::base())
                        .text_color(text::primary())
                        .child(feature.title()),
                )
                .child(
                    div()
                        .text_size(size::sm())
                        .text_color(text::secondary())
                        .child(feature.line()),
                ),
        )
        .child(
            div()
                .debug_selector(move || format!("feature-toggle:{}", feature.key()))
                .child(toggle),
        )
}

impl SettingsScreen {
    pub(super) fn features_section(&self, cx: &mut Context<Self>) -> Div {
        let now = Features::get(cx);
        let note = features::note(cx);
        div()
            .flex()
            .flex_col()
            .gap(space(3))
            .child(section("Features", None))
            .child(
                div()
                    .text_size(size::sm())
                    .text_color(text::secondary())
                    .child("A feature page that is off shows nowhere in the layout. The palette opens each page under Pages, and a tab of a page stays open until you close it."),
            )
            .children(Feature::ALL.map(|f| feature_row(f, now.on(f))))
            .when_some(note, |el, n| {
                el.child(
                    div()
                        .debug_selector(|| "features-note".into())
                        .text_size(size::sm())
                        .text_color(Status::Warn.color())
                        .child(n),
                )
            })
    }
}
