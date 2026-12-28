use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::button::Button;
use super::overlay::Menu;
use super::scale::{Gap, ink, measure};
use super::status::{Status, Work};
use super::text::Text;
use super::touch::bar;

/// The top line of an area: its title, one fact about it, and its actions.
#[derive(IntoElement)]
pub struct Header {
    title: SharedString,
    meta: Option<SharedString>,
    status: Option<Work>,
    lead: Vec<AnyElement>,
    actions: Vec<AnyElement>,
}

impl Header {
    pub fn new(title: impl Into<SharedString>) -> Header {
        Header {
            title: title.into(),
            meta: None,
            status: None,
            lead: Vec::new(),
            actions: Vec::new(),
        }
    }
    pub fn meta(mut self, meta: impl Into<SharedString>) -> Header {
        self.meta = Some(meta.into());
        self
    }
    pub fn status(mut self, work: Work) -> Header {
        self.status = Some(work);
        self
    }
    /// Put the main action last. An area has one primary button.
    pub fn action(mut self, button: Button) -> Header {
        self.actions.push(button.into_any_element());
        self
    }
    /// More actions, behind "…" or a word.
    pub fn menu(mut self, menu: Menu) -> Header {
        self.actions.push(menu.into_any_element());
        self
    }
    /// A button before the title: the way back, or to the sidebar.
    pub fn lead(mut self, button: Button) -> Header {
        self.lead.push(button.into_any_element());
        self
    }
}

impl RenderOnce for Header {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        bar(Gap::Medium)
            .flex_wrap()
            .flex_none()
            .w_full()
            .flex_none()
            .min_h(measure::HEADER)
            .pl(Gap::Large.px())
            .pr(Gap::Large.px())
            .pt(Gap::Tight.px())
            .pb(Gap::Tight.px())
            .border_b(measure::LINE)
            .border_color(ink().line)
            .when(!self.lead.is_empty(), |el| {
                el.pl(Gap::Small.px())
                    .child(bar(Gap::Tight).flex_none().children(self.lead))
            })
            .child(
                bar(Gap::Small)
                    .flex_wrap()
                    .flex_1()
                    // In a narrow panel the actions go below the title.
                    .min_w(measure::LABEL)
                    .child(
                        div()
                            .id("title")
                            .role(Role::Heading)
                            .aria_label(self.title.clone())
                            .min_w_0()
                            .child(Text::heading(self.title).one_line()),
                    )
                    .children(
                        self.status
                            .map(|work| div().flex_none().child(Status::word(work))),
                    )
                    .when_some(self.meta, |el, m| el.child(Text::meta(m).one_line())),
            )
            .when(!self.actions.is_empty(), |el| {
                el.child(
                    bar(Gap::Small)
                        .flex_wrap()
                        .max_w_full()
                        .children(self.actions),
                )
            })
    }
}
