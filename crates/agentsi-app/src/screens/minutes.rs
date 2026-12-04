//! The Minutes screen: a toolbar with the count of the minutes, over the minutes list of
//! `minutes_list.rs`.

use agentsi_ui::style::StyleExt as _;
use agentsi_ui::tokens::{control, line, size, space, surface, text, weight};
use gpui_kit::*;

use crate::minutes_list::MinutesList;
pub use crate::minutes_list::cursor_after;
use crate::model::CoreState;

pub struct MinutesScreen {
    list: Entity<MinutesList>,
    _list: Subscription,
}

impl MinutesScreen {
    pub fn new(product: String, core: Entity<CoreState>, cx: &mut Context<Self>) -> Self {
        let list = cx.new(|cx| MinutesList::new(product, core, cx));
        let observe = cx.observe(&list, |_, _, cx| cx.notify());
        MinutesScreen {
            list,
            _list: observe,
        }
    }

    pub fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.list.read(cx).focus_handle()
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.list.update(cx, |l, cx| l.reload(cx));
    }
}

impl Render for MinutesScreen {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.list.read(cx).count();
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(surface::panel())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(space(3))
                    .h(control::TOOLBAR_HEIGHT)
                    .flex_none()
                    .pad_x(space(4))
                    .border_b_1()
                    .border_color(line::border())
                    .child(
                        div()
                            .text_size(size::md())
                            .font_weight(weight::SEMIBOLD)
                            .text_color(text::primary())
                            .child("Minutes"),
                    )
                    .child(
                        div()
                            .text_size(size::sm())
                            .text_color(text::tertiary())
                            .child(format!("{count} meetings")),
                    ),
            )
            .child(self.list.clone())
    }
}
