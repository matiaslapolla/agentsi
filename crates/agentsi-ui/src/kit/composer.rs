use std::rc::Rc;

use gpui_kit::component::input::{Enter, Escape, IndentInline, MoveDown, MoveUp};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::button::Button;
use super::field::{Area, bare_area, frame, tab_leaves};
use super::icon::Icon;
use super::preview::{self, Preview};
use super::row::Row;
use super::scale::{self, Gap, Type, ink};
use super::status::{Status, Work};
use super::text::Text;
use super::touch::{bar, floating, stack};
use super::{Choose, Handler, handler};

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
type Paste = Rc<dyn Fn(&ClipboardItem, &mut Window, &mut App) -> bool>;

/// What the owner can choose for the word at the cursor: an agent, a file, a skill. The arrows
/// move in it, Enter and Tab choose, and Esc closes it.
pub struct Suggestions {
    rows: Vec<Row>,
    at: usize,
    on_move: Choose,
    on_choose: Choose,
    on_close: Handler,
}

impl Suggestions {
    /// `at` is the row under the cursor, and `on_move` gets the next one.
    pub fn new(
        rows: Vec<Row>,
        at: usize,
        on_move: impl Fn(usize, &mut Window, &mut App) + 'static,
        on_choose: impl Fn(usize, &mut Window, &mut App) + 'static,
        on_close: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Suggestions {
        Suggestions {
            at: at.min(rows.len().saturating_sub(1)),
            rows,
            on_move: Rc::new(on_move),
            on_choose: Rc::new(on_choose),
            on_close: handler(on_close),
        }
    }
}

/// Where the owner writes. Enter sends, Shift+Enter makes a new line, Esc stops the agent.
/// The screen clears the text after it took the message.
#[derive(IntoElement)]
pub struct Composer {
    id: ElementId,
    text: Area,
    now: Composing,
    controls: Vec<AnyElement>,
    attached: Vec<AnyElement>,
    list: Option<Suggestions>,
    on_send: Send,
    /// The agent works, also while `now` says something else.
    works: bool,
    on_stop: Option<Handler>,
    on_escape: Option<Handler>,
    on_paste: Option<Paste>,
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
            works: false,
            controls: Vec::new(),
            attached: Vec::new(),
            list: None,
            on_send: Rc::new(on_send),
            on_stop: None,
            on_escape: None,
            on_paste: None,
        }
    }
    /// The agent works, so Stop shows also beside an error.
    pub fn works(mut self, works: bool) -> Composer {
        self.works = works;
        self
    }
    pub fn on_stop(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Composer {
        self.on_stop = Some(handler(f));
        self
    }
    /// What goes with the message. With one, a message needs no text.
    pub fn attached(mut self, parts: impl IntoIterator<Item = AnyElement>) -> Composer {
        self.attached.extend(parts);
        self
    }
    pub fn suggest(mut self, list: Option<Suggestions>) -> Composer {
        self.list = list.filter(|l| !l.rows.is_empty());
        self
    }
    /// What Esc does. Without it, Esc stops the agent.
    pub fn on_escape(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Composer {
        self.on_escape = Some(handler(f));
        self
    }
    /// Takes a paste that is no text. It gives true when it took it.
    pub fn on_paste(
        mut self,
        f: impl Fn(&ClipboardItem, &mut Window, &mut App) -> bool + 'static,
    ) -> Composer {
        self.on_paste = Some(Rc::new(f));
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
        let has_parts = !self.attached.is_empty();
        let empty = self.text.read(cx).value().trim().is_empty() && !has_parts;
        let focused = preview::take() == Some(Preview::Focus)
            || self.text.focus_handle(cx).is_focused(window);
        let send: Handler = {
            let (text, on_send) = (self.text.clone(), self.on_send);
            Rc::new(move |window, cx| {
                let value = text.read(cx).value();
                if takes && (has_parts || !value.trim().is_empty()) {
                    on_send(value, window, cx);
                }
            })
        };
        let stop = self.on_stop.filter(|_| running || self.works);
        let line = match &self.now {
            Composing::Ready | Composing::Running => None,
            Composing::Sending => Some(Status::word(Work::Running).text("Sending")),
            Composing::Blocked(why) => Some(Status::word(Work::NeedsYou).text(why.clone())),
            Composing::Failed(why) => Some(Status::word(Work::Failed).text(why.clone())),
        };
        let failed = matches!(self.now, Composing::Failed(_));
        let (enter, area) = (send.clone(), self.text.clone());
        let escape = self.on_escape.or(stop.clone());
        let (list, keys) = match self.list {
            Some(l) => {
                let count = l.rows.len();
                let (at, choose) = (l.at, l.on_choose.clone());
                let rows = l.rows.into_iter().enumerate().map(move |(i, row)| {
                    let choose = choose.clone();
                    row.cursor(i == at)
                        .selected(i == at)
                        .on_open(move |window, cx| choose(i, window, cx))
                });
                let list = floating()
                    .id((id.clone(), "suggestions"))
                    .role(Role::ListBox)
                    .aria_label("Suggestions")
                    .occlude()
                    .w_full()
                    .max_h(scale::measure::LIST_MAX_HEIGHT)
                    .overflow_y_scroll()
                    .p(Gap::Tight.px())
                    .children(rows);
                let keys = (at, count, l.on_move, l.on_choose, l.on_close);
                (Some(list), Some(keys))
            }
            None => (None, None),
        };
        let listed = keys.is_some();
        let input = bare_area(&self.text, "Message".into())
            .readonly(sending)
            .text_size(Type::READING.size())
            .when_some(self.on_paste, |el, paste| {
                el.on_paste(move |item, window, cx| paste(item, window, cx))
            });
        stack(Gap::Tight)
            .id(id.clone())
            .w_full()
            .relative()
            .children(list.map(|l| {
                deferred(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom(relative(1.))
                        .pb(Gap::Tight.px())
                        .child(l),
                )
            }))
            .child(
                frame(focused, failed)
                    .when(has_parts, |el| {
                        el.child(
                            bar(Gap::Small)
                                .flex_wrap()
                                .p(Gap::Small.px())
                                .pb_0()
                                .children(self.attached),
                        )
                    })
                    .child(
                        // Only the text gives its keys to the composer, not the controls below it.
                        if listed { div() } else { tab_leaves(div()) }
                            .capture_action(move |action: &Enter, window, cx| {
                                // While an input method composes, or while a list is open,
                                // Enter belongs to them.
                                if listed || action.shift || area.read(cx).is_composing() {
                                    return;
                                }
                                enter(window, cx);
                                cx.stop_propagation();
                            })
                            .when_some(escape.filter(|_| keys.is_none()), |el, f| {
                                el.capture_action(move |_: &Escape, window, cx| {
                                    f(window, cx);
                                    cx.stop_propagation();
                                })
                            })
                            .when_some(keys, |el, (at, count, go, choose, close)| {
                                let (up, down) = (go.clone(), go);
                                let (enter, tab) = (choose.clone(), choose);
                                el.capture_action(move |_: &MoveUp, window, cx| {
                                    up((at + count - 1) % count, window, cx);
                                    cx.stop_propagation();
                                })
                                .capture_action(move |_: &MoveDown, window, cx| {
                                    down((at + 1) % count, window, cx);
                                    cx.stop_propagation();
                                })
                                .capture_action(move |_: &Enter, window, cx| {
                                    enter(at, window, cx);
                                    cx.stop_propagation();
                                })
                                .capture_action(move |_: &IndentInline, window, cx| {
                                    tab(at, window, cx);
                                    cx.stop_propagation();
                                })
                                .capture_action(
                                    move |_: &Escape, window, cx| {
                                        close(window, cx);
                                        cx.stop_propagation();
                                    },
                                )
                            })
                            .child(input),
                    )
                    .child(
                        // Send stays at the right, on a line of its own when the controls need theirs.
                        bar(Gap::Small)
                            .flex_wrap()
                            .items_end()
                            .p(Gap::Small.px())
                            .child(
                                bar(Gap::Small)
                                    .flex_wrap()
                                    .flex_1()
                                    .min_w(scale::measure::WORDS)
                                    .children(self.controls),
                            )
                            .child(
                                bar(Gap::Small)
                                    .flex_none()
                                    .ml_auto()
                                    .children(stop.map(|f| {
                                        Button::secondary((id.clone(), "stop"), "Stop")
                                            .small()
                                            .with_icon(Icon::Stop)
                                            .on_press_rc(Some(f))
                                    }))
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
