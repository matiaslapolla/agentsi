use std::rc::Rc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::button::Button;
use super::icon::Icon;
use super::scale::{Gap, ink, measure, motion};
use super::text::Text;
use super::touch::{appear, bar, floating, probe, stack};
use super::{Handler, handler};

/// A line about something that is not in view. If the thing is in view, change it there.
pub struct Toast {
    text: SharedString,
    why: Option<SharedString>,
    action: Option<(SharedString, Handler)>,
}

impl Toast {
    /// It leaves after 6 seconds. With an action, it stays.
    pub fn info(text: impl Into<SharedString>) -> Toast {
        Toast {
            text: text.into(),
            why: None,
            action: None,
        }
    }
    /// What failed and why. It stays until the owner closes it, or until 3 newer ones that
    /// stay need its place.
    pub fn error(what: impl Into<SharedString>, why: impl Into<SharedString>) -> Toast {
        Toast {
            text: what.into(),
            why: Some(why.into()),
            action: None,
        }
    }
    /// One thing to do about it: "Open", "Try again".
    pub fn action(
        mut self,
        label: impl Into<SharedString>,
        f: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Toast {
        self.action = Some((label.into(), handler(f)));
        self
    }
    fn stays(&self) -> bool {
        self.why.is_some() || self.action.is_some()
    }
}

/// The toasts of a window, at its lower right corner. The root view keeps one and draws it last.
#[derive(Default)]
pub struct Toasts {
    shown: Vec<(usize, Rc<Toast>)>,
    next: usize,
}

impl Toasts {
    /// The most at once. A new one pushes out the oldest that leaves by itself, or else the
    /// oldest.
    pub const MAX: usize = 3;

    pub fn show(&mut self, toast: Toast, cx: &mut Context<Self>) {
        let id = self.next;
        self.next += 1;
        if !toast.stays() {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(motion::TOAST).await;
                let _ = this.update(cx, |this, cx| this.close(id, cx));
            })
            .detach();
        }
        self.shown.push((id, Rc::new(toast)));
        if self.shown.len() > Self::MAX {
            // News makes room first. An error leaves alone only when each toast stays.
            let oldest = self.shown.iter().position(|(_, t)| !t.stays());
            self.shown.remove(oldest.unwrap_or(0));
        }
        cx.notify();
    }

    pub fn len(&self) -> usize {
        self.shown.len()
    }

    pub fn is_empty(&self) -> bool {
        self.shown.is_empty()
    }

    fn close(&mut self, id: usize, cx: &mut Context<Self>) {
        self.shown.retain(|(i, _)| *i != id);
        cx.notify();
    }
}

impl Render for Toasts {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = ink();
        let toasts = self.shown.iter().map(|(id, toast)| {
            let id = *id;
            let error = toast.why.is_some();
            let (icon, color) = if error {
                (Icon::Failed, c.danger)
            } else {
                (Icon::Info, c.text_3)
            };
            let close = cx.listener(move |this, _: &(), _, cx| this.close(id, cx));
            let close: Handler = Rc::new(move |window, cx| close(&(), window, cx));
            let name = match &toast.why {
                Some(why) => SharedString::from(format!("{}. {why}", toast.text)),
                None => toast.text.clone(),
            };
            let area = floating()
                .occlude()
                .w(measure::TOAST)
                .max_w_full()
                .p(Gap::Medium.px())
                .debug_selector(probe("toast"))
                .id("toast")
                .role(if error { Role::Alert } else { Role::Status })
                .aria_label(name)
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap(Gap::Small.px())
                        .child(
                            bar(Gap::Tight)
                                .flex_none()
                                .min_h(measure::CONTROL_SMALL)
                                .child(icon.draw(false, Some(color.into()))),
                        )
                        .child(
                            stack(Gap::Small)
                                .flex_1()
                                .child(
                                    stack(Gap::Tight)
                                        .pt(Gap::Tight.px())
                                        .child(Text::ui(toast.text.clone()))
                                        .children(toast.why.clone().map(|w| Text::meta(w).quiet())),
                                )
                                .when_some(toast.action.clone(), |el, (label, f)| {
                                    let close = close.clone();
                                    el.child(
                                        div().flex().child(
                                            Button::secondary(("toast-action", id), label)
                                                .small()
                                                .on_press(move |window, cx| {
                                                    close(window, cx);
                                                    f(window, cx);
                                                }),
                                        ),
                                    )
                                }),
                        )
                        .child(
                            Button::icon(("toast-close", id), Icon::Close, "Close")
                                .small()
                                .on_press_rc(Some(close)),
                        ),
                );
            appear(("toast", id), div().max_w_full().child(area))
        });
        div()
            .absolute()
            .right_0()
            .bottom_0()
            .max_w_full()
            .flex()
            .flex_col()
            .items_end()
            .gap(Gap::Small.px())
            .when(!self.shown.is_empty(), |el| el.p(Gap::Large.px()))
            .children(toasts)
    }
}
