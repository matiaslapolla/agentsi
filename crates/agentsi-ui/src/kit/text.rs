use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::scale::{Type, ink};
use super::touch::probe;
use crate::palette::Color;
use crate::tokens::font;

/// What a short text says about a thing, when a word is not enough to show it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone {
    #[default]
    Plain,
    /// Less important than the text beside it.
    Quiet,
    /// The least important: an ignored file, an old fact.
    Faint,
    /// New, added, passed.
    Ok,
    /// Changed, or it waits for the owner.
    Warn,
    /// Removed or failed.
    Danger,
}

impl Tone {
    pub(super) fn color(self) -> Color {
        let c = ink();
        match self {
            Tone::Plain => c.text,
            Tone::Quiet => c.text_2,
            Tone::Faint => c.text_3,
            Tone::Ok => c.ok,
            Tone::Warn => c.warn,
            Tone::Danger => c.danger,
        }
    }

    pub(super) fn tint(self) -> Color {
        let c = ink();
        match self {
            Tone::Plain | Tone::Quiet | Tone::Faint => c.hover,
            Tone::Ok => c.ok_tint,
            Tone::Warn => c.warn_tint,
            Tone::Danger => c.danger_tint,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Cut {
    /// The text takes the lines that it needs.
    Never,
    End,
    Start,
}

/// A piece of text. Its name says its part in the page, and that gives the size.
#[derive(IntoElement)]
pub struct Text {
    content: SharedString,
    step: Type,
    mono: bool,
    strong: bool,
    color: Option<Color>,
    inherit: bool,
    cut: Cut,
}

impl Text {
    fn of(step: Type, content: impl Into<SharedString>) -> Text {
        Text {
            content: content.into(),
            step,
            mono: false,
            strong: false,
            color: None,
            inherit: false,
            cut: Cut::Never,
        }
    }
    /// The name of a page. One for each page.
    pub fn title(content: impl Into<SharedString>) -> Text {
        Text::of(Type::TITLE, content)
    }
    /// The name of a part of a page.
    pub fn heading(content: impl Into<SharedString>) -> Text {
        Text::of(Type::HEADING, content)
    }
    /// Long text: an answer, a description.
    pub fn reading(content: impl Into<SharedString>) -> Text {
        Text::of(Type::READING, content)
    }
    /// The text of controls, rows and forms.
    pub fn ui(content: impl Into<SharedString>) -> Text {
        Text::of(Type::UI, content)
    }
    /// A date, a count, a hint.
    pub fn meta(content: impl Into<SharedString>) -> Text {
        Text::of(Type::META, content).faint()
    }
    /// An id, a command, a path.
    pub fn mono(content: impl Into<SharedString>) -> Text {
        let mut text = Text::of(Type::META, content);
        text.mono = true;
        text
    }

    /// Less important than the text beside it.
    pub fn quiet(self) -> Text {
        self.color(ink().text_2)
    }
    /// The least important text of its area.
    pub fn faint(self) -> Text {
        self.color(ink().text_3)
    }
    pub fn tone(self, tone: Tone) -> Text {
        self.color(tone.color())
    }
    pub fn strong(mut self) -> Text {
        self.strong = true;
        self
    }
    /// One line. A long text ends with "…".
    pub fn one_line(mut self) -> Text {
        self.cut = Cut::End;
        self
    }
    /// One line. A long text starts with "…", so the end of a path stays.
    pub fn path(mut self) -> Text {
        self.cut = Cut::Start;
        self
    }

    pub(super) fn color(mut self, color: Color) -> Text {
        self.color = Some(color);
        self
    }
    /// The color of the control around it.
    pub(super) fn inherit(mut self) -> Text {
        self.inherit = true;
        self
    }
}

impl RenderOnce for Text {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        div()
            .debug_selector(probe("text"))
            .min_w_0()
            .text_size(self.step.size())
            .line_height(self.step.line())
            .font_weight(if self.strong {
                Type::STRONG
            } else {
                self.step.weight
            })
            .font_family(if self.mono { font::mono() } else { font::ui() })
            .when(!self.inherit, |el| {
                el.text_color(self.color.unwrap_or(ink().text))
            })
            .map(|el| match self.cut {
                Cut::Never => el.whitespace_normal(),
                Cut::End => el.truncate(),
                Cut::Start => el
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis_start(),
            })
            .child(self.content)
    }
}
