use std::rc::Rc;

use gpui_kit::component::input::{Enter, Escape};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::button::Button;
use super::field::{Area, bare_area, frame};
use super::icon::Icon;
use super::preview::{self, Preview};
use super::scale::{Gap, Type, ink};
use super::status::{Status, Work};
use super::text::Text;
use super::touch::{bar, stack};
use super::{Handler, handler};

/// What the conversation can take now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Composing {
    Ready,
    /// The message goes out. A second Enter does nothing.
    Sending,
    /// The agent works. The owner can stop it, or send a message that waits.
    Running,
    /// Why no message can go: "Claude Code is not signed in".
    Blocked(SharedString),
    /// Why the last message did not go. The text stays.
    Failed(SharedString),
}

type Send = Rc<dyn Fn(SharedString, &mut Window, &mut App)>;

/// Where the owner writes. Enter sends, Shift+Enter makes a new line, Esc stops the agent.
/// The screen clears the text after it took the message.
#[derive(IntoElement)]
pub struct Composer {
    id: ElementId,
    text: Area,
    now: Composing,
    controls: Vec<AnyElement>,
    on_send: Send,
    on_stop: Option<Handler>,
}

impl Composer {
    pub fn new(
        id: impl Into<ElementId>,
        text: &Area,
        now: Composing,
        on_send: impl Fn(SharedString, &mut Window, &mut App) + 'static,
    ) -> Composer {
        Composer {
            id: id.into(),
            text: text.clone(),
            now,
            controls: Vec::new(),
            on_send: Rc::new(on_send),
            on_stop: None,
        }
    }
    pub fn on_stop(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Composer {
        self.on_stop = Some(handler(f));
        self
    }
}

/// The children are the controls beside Send: the model, the effort, the mode.
impl ParentElement for Composer {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.controls.extend(elements);
    }
}

impl RenderOnce for Composer {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = ink();
        let id = self.id;
        let running = self.now == Composing::Running;
        let sending = self.now == Composing::Sending;
        let takes = !sending && !matches!(self.now, Composing::Blocked(_));
        let empty = self.text.read(cx).value().trim().is_empty();
        let focused = preview::take() == Some(Preview::Focus)
            || self.text.focus_handle(cx).is_focused(window);
        let send: Handler = {
            let (text, on_send) = (self.text.clone(), self.on_send);
            Rc::new(move |window, cx| {
                let value = text.read(cx).value();
                if takes && !value.trim().is_empty() {
                    on_send(value, window, cx);
                }
            })
        };
        let stop = self.on_stop.filter(|_| running);
        let line = match &self.now {
            Composing::Ready | Composing::Running => None,
            Composing::Sending => Some(Status::word(Work::Running).text("Sending")),
            Composing::Blocked(why) => Some(Status::word(Work::NeedsYou).text(why.clone())),
            Composing::Failed(why) => {
                Some(Status::word(Work::Failed).text(format!("Not sent: {why}")))
            }
        };
        let failed = matches!(self.now, Composing::Failed(_));
        let (enter, area) = (send.clone(), self.text.clone());
        stack(Gap::Tight)
            .id(id.clone())
            .w_full()
            .child(
                frame(focused, failed)
                    .child(
                        // Only the text gives its keys to the composer, not the controls below it.
                        div()
                            .capture_action(move |action: &Enter, window, cx| {
                                // While an input method composes, Enter belongs to it.
                                if action.shift || area.read(cx).is_composing() {
                                    return;
                                }
                                enter(window, cx);
                                cx.stop_propagation();
                            })
                            .when_some(stop.clone(), |el, f| {
                                el.capture_action(move |_: &Escape, window, cx| {
                                    f(window, cx);
                                    cx.stop_propagation();
                                })
                            })
                            .child(
                                bare_area(&self.text, "Message".into())
                                    .readonly(sending)
                                    .text_size(Type::READING.size()),
                            ),
                    )
                    .child(
                        bar(Gap::Small)
                            .flex_wrap()
                            .p(Gap::Small.px())
                            .children(self.controls)
                            .child(div().flex_1())
                            .when_some(stop, |el, f| {
                                el.child(
                                    Button::secondary((id.clone(), "stop"), "Stop")
                                        .small()
                                        .with_icon(Icon::Stop)
                                        .on_press_rc(Some(f)),
                                )
                            })
                            .child(
                                Button::primary(
                                    (id, "send"),
                                    if running { "Send next" } else { "Send" },
                                )
                                .small()
                                .with_icon(Icon::Send)
                                .loading(sending)
                                .disabled(empty || !takes && !sending)
                                .on_press_rc(Some(send)),
                            ),
                    ),
            )
            .child(bar(Gap::Small).map(|el| {
                match line {
                    Some(line) => el.child(line),
                    None if running => el.child(
                        Text::meta(
                            "The agent works. A new message waits until it ends. Esc stops it.",
                        )
                        .color(c.text_3),
                    ),
                    None => el.child(Text::meta("Enter sends. Shift+Enter makes a new line.")),
                }
            }))
    }
}
