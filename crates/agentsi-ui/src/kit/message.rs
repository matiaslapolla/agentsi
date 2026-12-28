use std::sync::Arc;

use gpui_kit::component::text::{RangeHighlight, TextView, TextViewState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::button::Button;
use super::icon::Icon;
use super::scale::{Gap, Type, ink, measure, motion, radius};
use super::status::{Status, Work};
use super::text::Text;
use super::touch::{bar, probe, stack};
use super::{Handler, handler};
use crate::tokens::font;

/// How far a reply is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    /// The agent writes. The text grows.
    Streaming,
    Complete,
    /// The owner stopped it. What came stays.
    Stopped,
    /// Why the rest did not come.
    Failed(SharedString),
}

/// The Markdown of a message: a whole text, or a state that a stream adds to.
pub enum Body {
    Text(SharedString),
    Live(Entity<TextViewState>),
}

impl From<&'static str> for Body {
    fn from(text: &'static str) -> Self {
        Body::Text(text.into())
    }
}
impl From<String> for Body {
    fn from(text: String) -> Self {
        Body::Text(text.into())
    }
}
impl From<SharedString> for Body {
    fn from(text: SharedString) -> Self {
        Body::Text(text)
    }
}
impl From<Entity<TextViewState>> for Body {
    fn from(state: Entity<TextViewState>) -> Self {
        Body::Live(state)
    }
}

/// One message of a conversation. The children show under the text: tool lines, decisions,
/// objects.
#[derive(IntoElement)]
pub struct Message {
    id: ElementId,
    from: Option<SharedString>,
    body: Body,
    reply: Reply,
    time: Option<SharedString>,
    copy: Option<SharedString>,
    retry: Option<Handler>,
    play: Option<(bool, Handler)>,
    children: Vec<AnyElement>,
}

impl Message {
    /// What the owner wrote.
    pub fn owner(id: impl Into<ElementId>, body: impl Into<Body>) -> Message {
        Message::of(id, None, body.into(), Reply::Complete)
    }
    /// What the agent `from` answers.
    pub fn reply(
        id: impl Into<ElementId>,
        from: impl Into<SharedString>,
        body: impl Into<Body>,
        reply: Reply,
    ) -> Message {
        Message::of(id, Some(from.into()), body.into(), reply)
    }
    fn of(
        id: impl Into<ElementId>,
        from: Option<SharedString>,
        body: Body,
        reply: Reply,
    ) -> Message {
        let copy = match &body {
            Body::Text(t) => Some(t.clone()),
            Body::Live(_) => None,
        };
        Message {
            id: id.into(),
            from,
            body,
            reply,
            time: None,
            copy,
            retry: None,
            play: None,
            children: Vec::new(),
        }
    }
    pub fn time(mut self, time: impl Into<SharedString>) -> Message {
        self.time = Some(time.into());
        self
    }
    /// The text of the Copy button, for a body that is a live state.
    pub fn copy_text(mut self, text: impl Into<SharedString>) -> Message {
        self.copy = Some(text.into());
        self
    }
    /// A button that speaks the message. `playing`: the voice speaks it now, and the button stops
    /// it.
    pub fn on_play(
        mut self,
        playing: bool,
        f: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Message {
        self.play = Some((playing, handler(f)));
        self
    }
    /// "Try again", on a reply that failed or stopped.
    pub fn on_retry(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Message {
        self.retry = Some(handler(f));
        self
    }
}

impl ParentElement for Message {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for Message {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = ink();
        let id = self.id;
        let owner = self.from.is_none();
        let name = self.from.clone().unwrap_or_else(|| "You".into());
        let text = agent_text(match self.body {
            Body::Text(t) => TextView::markdown((id.clone(), "body"), t),
            Body::Live(s) => TextView::new(&s),
        });
        let body = div()
            .debug_selector(probe("body"))
            .w_full()
            .min_w_0()
            .font_family(font::ui())
            .text_size(Type::READING.size())
            .line_height(Type::READING.line())
            .text_color(c.text)
            .child(text);
        let end = match &self.reply {
            Reply::Complete => None,
            Reply::Streaming => Some(Status::word(Work::Running).text("Writing")),
            Reply::Stopped => Some(Status::word(Work::Idle).text("You stopped this reply")),
            Reply::Failed(why) => {
                Some(Status::word(Work::Failed).text(format!("The reply stopped: {why}")))
            }
        };
        let copy = self
            .copy
            .filter(|t| !t.is_empty() && self.reply != Reply::Streaming)
            .map(|t| copy_button(&id, t, window, cx));
        let playing = matches!(self.play, Some((true, _)));
        let play = self
            .play
            .filter(|_| self.reply != Reply::Streaming)
            .map(|(on, f)| {
                let (icon, what) = if on {
                    (Icon::Stop, "Stop the voice")
                } else {
                    (Icon::Play, "Play")
                };
                Button::icon((id.clone(), "play"), icon, what)
                    .small()
                    .on_press_rc(Some(f))
            });
        let retry = self
            .retry
            .filter(|_| matches!(self.reply, Reply::Failed(_) | Reply::Stopped))
            .map(|f| {
                Button::secondary((id.clone(), "retry"), "Try again")
                    .small()
                    .with_icon(Icon::TryAgain)
                    .on_press_rc(Some(f))
            });
        stack(Gap::Small)
            .id(id)
            .role(Role::Article)
            .aria_label(name.clone())
            .w_full()
            .when(owner, |el| {
                el.p(Gap::Medium.px()).rounded(radius::SURFACE).bg(c.canvas)
            })
            .child(
                bar(Gap::Small)
                    .min_h(measure::CONTROL_SMALL)
                    .child(Text::ui(name).strong().one_line())
                    .children(self.time.map(|t| div().flex_none().child(Text::meta(t))))
                    .children(playing.then(|| Status::word(Work::Running).text("Speaking")))
                    .child(div().flex_1())
                    .children(play)
                    .children(copy),
            )
            .child(body)
            .children(self.children)
            .when(end.is_some() || retry.is_some(), |el| {
                el.child(
                    bar(Gap::Medium)
                        .flex_wrap()
                        .children(end.map(|e| div().flex_shrink(1.).min_w_0().child(e)))
                        .children(retry),
                )
            })
    }
}

/// Markdown that an agent wrote: the owner can select it, and each block of code has a copy button.
/// It loads no image, because its address can carry data to another computer, and a press opens
/// only a link of the web or a mail address.
pub fn agent_text(text: TextView) -> TextView {
    text.selectable(true)
        .image_source(|_| ImageSource::Custom(Arc::new(|_, _| None)))
        .on_link_click(|url, _, _, cx| {
            if ["https://", "http://", "mailto:"]
                .iter()
                .any(|s| url.to_lowercase().starts_with(s))
            {
                cx.open_url(url);
            }
        })
        .code_block_actions(|block, _, _| {
            let code = block.code();
            CopyButton::new(SharedString::from(format!("code:{code}")), code)
        })
}

/// A button that copies `text`, and says so for 2 seconds.
pub(super) fn copy_button(
    id: &ElementId,
    text: SharedString,
    window: &mut Window,
    cx: &mut App,
) -> Button {
    let copied = window.use_keyed_state((id.clone(), "copied"), cx, |_, _| 0usize);
    let done = *copied.read(cx) > 0;
    let (icon, name) = if done {
        (Icon::Check, "Copied")
    } else {
        (Icon::Copy, "Copy")
    };
    Button::icon((id.clone(), "copy"), icon, name)
        .small()
        .on_press(move |_, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
            copied.update(cx, |n, cx| {
                *n += 1;
                cx.notify();
            });
            let weak = copied.downgrade();
            cx.spawn(async move |cx| {
                cx.background_executor().timer(motion::COPIED).await;
                let _ = weak.update(cx, |n, cx| {
                    *n = n.saturating_sub(1);
                    cx.notify();
                });
            })
            .detach();
        })
}

/// A button that copies `text`, for code, a diff or an id.
#[derive(IntoElement)]
pub struct CopyButton {
    id: ElementId,
    text: SharedString,
}

impl CopyButton {
    pub fn new(id: impl Into<ElementId>, text: impl Into<SharedString>) -> CopyButton {
        CopyButton {
            id: id.into(),
            text: text.into(),
        }
    }
}

impl RenderOnce for CopyButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        div()
            .flex_none()
            .child(copy_button(&self.id, self.text, window, cx))
    }
}

/// Marks the sentence that the voice speaks in the text of a message. The voice says some things
/// in other words, such as a path, so a sentence with one has no mark, and the message has its
/// state "Speaking" anyway.
pub fn mark_sentence(text: &mut TextViewState, sentence: &str, cx: &mut Context<TextViewState>) {
    let shown = text.rendered_text();
    match find_sentence(shown.as_str(), sentence) {
        Some(range) => {
            let mark = RangeHighlight::new(range, ink().selected);
            let _ = text.set_range_highlights([mark], cx);
        }
        None => text.clear_range_highlights(cx),
    }
}

/// Where `sentence` is in `text`. A line that wraps, and more than one space, do not count.
fn find_sentence(text: &str, sentence: &str) -> Option<std::ops::Range<usize>> {
    let mut words = sentence.split_whitespace();
    let first = words.next()?;
    let rest: Vec<&str> = words.collect();
    text.match_indices(first).find_map(|(start, _)| {
        let mut at = start + first.len();
        for word in &rest {
            let left = &text[at..];
            let gap = left.len() - left.trim_start().len();
            if gap == 0 || !left[gap..].starts_with(word) {
                return None;
            }
            at += gap + word.len();
        }
        Some(start..at)
    })
}

#[cfg(test)]
mod tests {
    use super::find_sentence;

    #[test]
    fn a_sentence_is_found_over_a_line_end_and_not_when_the_voice_says_other_words() {
        let text = "Two things block it.\nThe queue drops\na job after one failure.";
        let at = |s: &str| find_sentence(text, s).map(|r| &text[r]);
        assert_eq!(
            at("The queue drops a job after one failure."),
            Some("The queue drops\na job after one failure.")
        );
        assert_eq!(at("Two things block it."), Some("Two things block it."));
        assert_eq!(at("The queue drops a file."), None);
        assert_eq!(at(""), None);
    }
}
