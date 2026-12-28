//! The choices that the new layout does not have: one switch for each feature page. Unit N1
//! deletes this file with them.

use agentsi_ui::kit::{self, Gap, Work, layout};
use gpui_kit::*;

use super::{SettingsScreen, named, said};
use crate::features::{self, Feature, Features};

impl SettingsScreen {
    pub(super) fn old_layout_section(&mut self, cx: &mut Context<Self>) -> Div {
        let now = Features::get(cx);
        layout::form()
            .children(
                features::note(cx).map(|n| named("features-note", said(Work::NeedsYou, n))),
            )
            .child(
                kit::Text::ui("A page that is off shows nowhere in the window. The palette opens each page, and an open page stays until you close it.").quiet(),
            )
            .child(layout::column(Gap::Medium).children(Feature::ALL.map(|f| {
                named(
                    format!("feature-toggle:{}", f.key()),
                    kit::Choice::switch(f.key(), f.title(), now.on(f), move |on, _, cx| {
                        // A failed save keeps the page as it was, and the note above says why.
                        let _ = features::change(cx, f, on);
                    })
                    .hint(f.line()),
                )
            })))
    }
}
