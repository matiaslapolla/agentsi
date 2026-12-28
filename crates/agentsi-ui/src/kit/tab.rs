use std::rc::Rc;

use gpui_kit::base;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::button::Button;
use super::icon::Icon;
use super::preview::{self, Preview};
use super::scale::{self, Gap, ink, measure, radius};
use super::status::{Status, Work};
use super::text::Text;
use super::touch::{bar, probe};
use super::{Choose, Handler, handler};

/// One open thing in [`Tabs`].
pub struct Tab {
    id: ElementId,
    label: SharedString,
    needs_you: bool,
    disabled: bool,
    on_close: Option<Handler>,
}

impl Tab {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Tab {
        Tab {
            id: id.into(),
            label: label.into(),
            needs_you: false,
            disabled: false,
            on_close: None,
        }
    }
    /// The thing waits for the owner.
    pub fn needs_you(mut self, needs_you: bool) -> Tab {
        self.needs_you = needs_you;
        self
    }
    pub fn disabled(mut self, disabled: bool) -> Tab {
        self.disabled = disabled;
        self
    }
    /// The tab can close: with its button, or with Ctrl+W while it has the focus.
    pub fn on_close(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Tab {
        self.on_close = Some(handler(f));
        self
    }
}

/// The open things of one place. Left and Right move the focus, Enter chooses, and Ctrl+Tab
/// chooses the next one.
#[derive(IntoElement)]
pub struct Tabs {
    id: ElementId,
    name: SharedString,
    tabs: Vec<Tab>,
    chosen: usize,
    wrap: bool,
    on_choose: Choose,
}

impl Tabs {
    pub fn new(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        chosen: usize,
        on_choose: impl Fn(usize, &mut Window, &mut App) + 'static,
    ) -> Tabs {
        Tabs {
            id: id.into(),
            name: name.into(),
            tabs: Vec::new(),
            chosen,
            wrap: false,
            on_choose: Rc::new(on_choose),
        }
    }
    /// The tabs keep their words, and go to a second line when there is no room. Use it for a
    /// few views of one thing in a narrow panel.
    pub fn wrap(mut self) -> Tabs {
        self.wrap = true;
        self
    }
    pub fn tab(mut self, tab: Tab) -> Tabs {
        self.tabs.push(tab);
        self
    }
}

impl RenderOnce for Tabs {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let c = ink();
        let preview = preview::take();
        let enabled: Vec<bool> = self.tabs.iter().map(|t| !t.disabled).collect();
        let (count, chosen, on_choose) = (self.tabs.len(), self.chosen, self.on_choose);
        let next = on_choose.clone();
        let wrap = self.wrap;
        base::Tabs::new(self.id)
            .aria_label(self.name)
            .flex()
            .w_full()
            .min_w_0()
            .when(wrap, |el| el.flex_wrap())
            .min_h(measure::HEADER)
            .items_end()
            .border_b(measure::LINE)
            .border_color(c.line)
            .on_key_down(move |event, window, cx| {
                let key = &event.keystroke;
                if key.key == "tab" && key.modifiers.control {
                    let movement = if key.modifiers.shift {
                        super::cursor::Move::Previous
                    } else {
                        super::cursor::Move::Next
                    };
                    next(super::cursor::step(chosen, movement, &enabled), window, cx);
                    cx.stop_propagation();
                }
            })
            .children(self.tabs.into_iter().enumerate().map(|(i, tab)| {
                let on = i == chosen;
                let on_choose = on_choose.clone();
                let close = tab.on_close.clone();
                let close_id = (tab.id.clone(), "close");
                let name = if tab.needs_you {
                    SharedString::from(format!("{}, needs you", tab.label))
                } else {
                    tab.label.clone()
                };
                let shown = preview.filter(|_| i == 0);
                base::Tab::new(tab.id)
                    .debug_selector(probe("control"))
                    .selected(on)
                    .disabled(tab.disabled)
                    .accessibility_label(name)
                    .set_position(i + 1, count)
                    .on_click(move |_, window, cx| on_choose(i, window, cx))
                    .relative()
                    .flex()
                    .items_center()
                    .gap(Gap::Tight.px())
                    .map(|el| {
                        if wrap {
                            el.flex_none()
                        } else {
                            el.flex_shrink(1.).min_w_0()
                        }
                    })
                    .max_w(measure::TAB_MAX)
                    .min_h(measure::CONTROL)
                    .pl(Gap::Medium.px())
                    .pr(if tab.on_close.is_some() {
                        Gap::Tight.px()
                    } else {
                        Gap::Medium.px()
                    })
                    // The ring is the border, because the list cuts what is outside it.
                    .border(measure::RING)
                    .rounded_t(radius::CONTROL)
                    .border_color(c.line.alpha(0.))
                    .focus_visible(|s| s.border_color(c.accent))
                    .when(shown == Some(Preview::Focus), |el| {
                        el.border_color(c.accent)
                    })
                    .map(|el| match shown {
                        Some(Preview::Hover) => el.bg(c.hover),
                        Some(Preview::Press) => el.bg(c.text.over(c.hover, scale::PRESS)),
                        _ => el,
                    })
                    .when(tab.disabled, |el| el.opacity(scale::DISABLED))
                    .when(!tab.disabled, |el| {
                        el.cursor_pointer().hover(|s| s.bg(c.hover))
                    })
                    .when_some(close.clone(), |el, f| {
                        el.on_key_down(move |event, window, cx| {
                            let key = &event.keystroke;
                            if key.key == "w" && key.modifiers.control {
                                f(window, cx);
                                cx.stop_propagation();
                            }
                        })
                    })
                    .when(tab.needs_you, |el| el.child(Status::mark(Work::NeedsYou)))
                    .child(
                        Text::ui(tab.label).one_line().map(
                            |t| {
                                if on { t.strong() } else { t.quiet() }
                            },
                        ),
                    )
                    .when_some(close, |el, f| {
                        el.child(
                            // A press on the close button does not choose the tab.
                            bar(Gap::Tight)
                                .id("close")
                                .flex_none()
                                .on_click(|_, _, cx| cx.stop_propagation())
                                .child(
                                    Button::icon(close_id, Icon::Close, "Close")
                                        .small()
                                        .on_press(move |window, cx| {
                                            f(window, cx);
                                            cx.stop_propagation();
                                        }),
                                ),
                        )
                    })
                    .when(on, |el| {
                        el.child(
                            div()
                                .absolute()
                                .left_0()
                                .right_0()
                                .bottom(-measure::RING)
                                .h(measure::SIDE_LINE)
                                .bg(c.accent),
                        )
                    })
            }))
    }
}
