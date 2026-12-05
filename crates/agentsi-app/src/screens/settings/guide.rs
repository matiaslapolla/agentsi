//! The Guide section: the guide page in place, with the renderer of the Guide screen. The page
//! scrolls by itself, so the section fills the settings page and does not scroll with it.

use agentsi_ui::tokens::space;
use gpui_kit::*;

use super::SettingsScreen;
use crate::screens::guide::GuideScreen;
use crate::screens::parts::{column, section};

impl SettingsScreen {
    pub(super) fn guide_section(&mut self, cx: &mut Context<Self>) -> Div {
        let guide = self
            .guide
            .get_or_insert_with(|| cx.new(GuideScreen::new))
            .clone();
        div()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .child(column().pb(space(2)).child(section("Guide", None)))
            .child(div().flex_1().min_h_0().child(guide))
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use crate::screens::settings::tests::support::setup;

    #[gpui::test]
    fn the_guide_section_draws_the_guide_page_in_place_with_no_open_button(
        cx: &mut TestAppContext,
    ) {
        let (t, cx) = setup(cx, None);
        t.open(cx, crate::screens::settings::Section::Guide);
        for _ in 0..2 {
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }
        assert!(cx.debug_bounds("guide-root").is_some(), "the guide page");
        assert!(cx.debug_bounds("button:settings-guide").is_none());
        let page = cx.debug_bounds("settings-page:guide").expect("the page");
        let guide = cx.debug_bounds("guide-root").unwrap();
        assert!(page.contains(&guide.center()));
        assert!(guide.bottom() <= page.bottom(), "the guide fits the page");
        let text = t.screen.read_with(cx, |s, cx| {
            s.guide.as_ref().expect("the guide").read(cx).text(cx)
        });
        assert!(text.contains("What AgentSI is"), "a guide heading");
    }
}
