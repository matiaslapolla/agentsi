use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::button::Button;
use super::scale::{Gap, Type, ink, measure};
use super::status::{Status, Work};
use super::text::Text;
use super::touch::{bar, stack};

enum Fact {
    Text(SharedString),
    Path(SharedString),
    Status(Work, SharedString),
}

/// A part of a page: a heading, how many things are in it, facts with their names, and content.
#[derive(IntoElement)]
pub struct Section {
    title: SharedString,
    count: Option<usize>,
    action: Option<Button>,
    facts: Vec<(SharedString, Fact)>,
    children: Vec<AnyElement>,
}

impl Section {
    pub fn new(title: impl Into<SharedString>) -> Section {
        Section {
            title: title.into(),
            count: None,
            action: None,
            facts: Vec::new(),
            children: Vec::new(),
        }
    }
    pub fn count(mut self, count: usize) -> Section {
        self.count = Some(count);
        self
    }
    pub fn action(mut self, button: Button) -> Section {
        self.action = Some(button);
        self
    }
    /// A name and its value: "Model", "Opus".
    pub fn fact(mut self, name: impl Into<SharedString>, value: impl Into<SharedString>) -> Self {
        self.facts.push((name.into(), Fact::Text(value.into())));
        self
    }
    /// A folder, a file or an id. A long one keeps its end.
    pub fn path(mut self, name: impl Into<SharedString>, value: impl Into<SharedString>) -> Self {
        self.facts.push((name.into(), Fact::Path(value.into())));
        self
    }
    /// A check and its result: "Database", done, "Open, 12 MB".
    pub fn status(
        mut self,
        name: impl Into<SharedString>,
        work: Work,
        text: impl Into<SharedString>,
    ) -> Self {
        self.facts
            .push((name.into(), Fact::Status(work, text.into())));
        self
    }
}

impl ParentElement for Section {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for Section {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let c = ink();
        stack(Gap::Medium)
            .w_full()
            .child(
                bar(Gap::Small)
                    .min_h(measure::HEADER)
                    .border_b(measure::LINE)
                    .border_color(c.line)
                    .child(
                        div()
                            .id("heading")
                            .role(Role::Heading)
                            .aria_label(self.title.clone())
                            .min_w_0()
                            .child(Text::heading(self.title).one_line()),
                    )
                    .when_some(self.count, |el, n| el.child(Text::meta(n.to_string())))
                    .child(div().flex_1())
                    .children(self.action.map(|a| div().flex_none().child(a))),
            )
            .when(!self.facts.is_empty(), |el| {
                el.child(
                    stack(Gap::Small).children(self.facts.into_iter().map(|(name, fact)| {
                        div()
                            .flex()
                            .items_start()
                            .gap(Gap::Medium.px())
                            .min_w_0()
                            .child(
                                div()
                                    .w(measure::LABEL)
                                    .max_w(relative(0.4))
                                    .flex_none()
                                    .child(Text::ui(name).quiet()),
                            )
                            .child(bar(Gap::Tight).flex_1().min_h(Type::UI.line()).child(
                                match fact {
                                    Fact::Text(t) => Text::ui(t).into_any_element(),
                                    Fact::Path(p) => Text::mono(p).path().into_any_element(),
                                    Fact::Status(w, t) => {
                                        Status::word(w).text(t).into_any_element()
                                    }
                                },
                            ))
                    })),
                )
            })
            .children(self.children)
    }
}
