use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::button::Button;
use super::icon::Icon;
use super::scale::{Gap, Type, ink, measure, motion, radius};
use super::text::Text;
use super::touch::{bar, first_line, stack};
use super::{Handler, handler};

enum Kind {
    Empty(Button),
    Loading,
    Failed {
        why: SharedString,
        retry: Handler,
        more: Option<Button>,
    },
}

/// What an area shows in place of its content: nothing yet, a load, or an error.
#[derive(IntoElement)]
pub struct Notice {
    id: ElementId,
    text: SharedString,
    kind: Kind,
    inline: bool,
}

impl Notice {
    /// Nothing is here yet: one sentence, and the one action that puts something here.
    pub fn empty(
        id: impl Into<ElementId>,
        sentence: impl Into<SharedString>,
        action: Button,
    ) -> Notice {
        Notice {
            id: id.into(),
            text: sentence.into(),
            kind: Kind::Empty(action),
            inline: false,
        }
    }
    /// The content loads: "Loading the tickets". It shows after 300 ms, so a fast load does not
    /// blink. Keep the old content when there is some.
    pub fn loading(id: impl Into<ElementId>, what: impl Into<SharedString>) -> Notice {
        Notice {
            id: id.into(),
            text: what.into(),
            kind: Kind::Loading,
            inline: false,
        }
    }
    /// What failed ("The tickets did not load"), why, and a way to try again.
    pub fn error(
        id: impl Into<ElementId>,
        what: impl Into<SharedString>,
        why: impl Into<SharedString>,
        retry: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Notice {
        Notice {
            id: id.into(),
            text: what.into(),
            kind: Kind::Failed {
                why: why.into(),
                retry: handler(retry),
                more: None,
            },
            inline: false,
        }
    }
    /// A second way out of an error, for example "Open the settings".
    pub fn or(mut self, button: Button) -> Notice {
        if let Kind::Failed { more, .. } = &mut self.kind {
            *more = Some(button);
        }
        self
    }
    /// One line in a list or a form, in place of a block that fills the area.
    pub fn inline(mut self) -> Notice {
        self.inline = true;
        self
    }
}

impl RenderOnce for Notice {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = self.id;
        let inline = self.inline;
        let area = |role, name: SharedString| {
            stack(Gap::Medium)
                .id(id.clone())
                .role(role)
                .aria_label(name)
                .w_full()
                .when(!inline, |el| {
                    el.items_center()
                        .justify_center()
                        .text_center()
                        .p(Gap::Page.px())
                })
                .when(inline, |el| {
                    el.flex_row()
                        .flex_wrap()
                        .items_center()
                        .pt(Gap::Small.px())
                        .pb(Gap::Small.px())
                })
        };
        match self.kind {
            Kind::Empty(action) => area(Role::Status, self.text.clone())
                .child(Text::ui(self.text).quiet())
                .child(action)
                .into_any_element(),
            Kind::Loading => {
                if !after_delay(&id, window, cx) {
                    return div().into_any_element();
                }
                area(Role::Status, self.text.clone())
                    .aria_label(self.text.clone())
                    .child(Text::meta(self.text))
                    .when(!inline, |el| {
                        el.child(stack(Gap::Small).w_full().max_w(measure::DIALOG).children(
                            [1.0, 0.85, 0.6].map(|part| {
                                div()
                                    .h(measure::SKELETON)
                                    .w(relative(part))
                                    .rounded(radius::CONTROL)
                                    .bg(ink().hover)
                            }),
                        ))
                    })
                    .into_any_element()
            }
            Kind::Failed { why, retry, more } => {
                let name = SharedString::from(format!("{}. {why}", self.text));
                area(Role::Alert, name)
                    .child(
                        stack(Gap::Tight)
                            .when(!inline, |el| el.w_full())
                            // With less room than this for the words, the buttons go below them.
                            .when(inline, |el| {
                                let least = measure::WORDS * (Type::UI.size() / Type::UI_SIZE);
                                el.flex_1().min_w(least).max_w_full()
                            })
                            .child(
                                bar(Gap::Small)
                                    .items_start()
                                    .when(!inline, |el| el.justify_center())
                                    .child(first_line(Icon::Failed, false, Type::UI, ink().danger))
                                    .child(Text::ui(self.text).strong()),
                            )
                            .child(Text::meta(why).quiet()),
                    )
                    .child(
                        bar(Gap::Small)
                            .flex_wrap()
                            .justify_center()
                            .max_w_full()
                            .child(
                                Button::secondary((id.clone(), "retry"), "Try again")
                                    .with_icon(Icon::TryAgain)
                                    .on_press_rc(Some(retry)),
                            )
                            .children(more),
                    )
                    .into_any_element()
            }
        }
    }
}

/// Whether the notice `id` is on the screen for the loading delay. One timer asks one frame.
fn after_delay(id: &ElementId, window: &mut Window, cx: &mut App) -> bool {
    struct Waited(bool, Option<Task<()>>);
    let state = window.use_keyed_state((id.clone(), "delay"), cx, |_, _| Waited(false, None));
    if !state.read(cx).0 && state.read(cx).1.is_none() {
        let weak = state.downgrade();
        let task = cx.spawn(async move |cx| {
            cx.background_executor().timer(motion::LOADING_DELAY).await;
            let _ = weak.update(cx, |s, cx| {
                s.0 = true;
                cx.notify();
            });
        });
        state.update(cx, |s, _| s.1 = Some(task));
    }
    state.read(cx).0
}
