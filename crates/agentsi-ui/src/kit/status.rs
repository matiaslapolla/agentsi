use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::icon::Icon;
use super::scale::{Gap, ink, radius};
use super::text::{Text, Tone};
use super::touch::{bar, probe};
use crate::palette::Color;

/// What a thing does now. The words and the icons are the same on each screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Work {
    Running,
    NeedsYou,
    Failed,
    Done,
    Idle,
}

impl Work {
    pub const ALL: [Work; 5] = [
        Work::Running,
        Work::NeedsYou,
        Work::Failed,
        Work::Done,
        Work::Idle,
    ];

    pub const fn word(self) -> &'static str {
        match self {
            Work::Running => "Running",
            Work::NeedsYou => "Needs you",
            Work::Failed => "Failed",
            Work::Done => "Done",
            Work::Idle => "Idle",
        }
    }

    /// Each state has its own shape, so it reads with no color.
    pub const fn icon(self) -> Icon {
        match self {
            Work::Running => Icon::Running,
            Work::NeedsYou => Icon::NeedsYou,
            Work::Failed => Icon::Failed,
            Work::Done => Icon::Done,
            Work::Idle => Icon::Idle,
        }
    }

    pub(super) fn color(self) -> Color {
        let c = ink();
        match self {
            Work::Running => c.accent,
            Work::NeedsYou => c.warn,
            Work::Failed => c.danger,
            Work::Done => c.ok,
            Work::Idle => c.text_3,
        }
    }

    pub(super) fn tint(self) -> Color {
        let c = ink();
        match self {
            Work::Running => c.selected,
            Work::NeedsYou => c.warn_tint,
            Work::Failed => c.danger_tint,
            Work::Done => c.ok_tint,
            Work::Idle => c.hover,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Form {
    Mark,
    Word,
    Tag,
}

/// The state of a thing: a mark, a mark with its word, or a tag.
#[derive(IntoElement)]
pub struct Status {
    work: Work,
    form: Form,
    text: SharedString,
}

impl Status {
    fn of(form: Form, work: Work) -> Status {
        Status {
            work,
            form,
            text: work.word().into(),
        }
    }
    /// Only the mark, for a narrow place beside the name of the thing.
    pub fn mark(work: Work) -> Status {
        Status::of(Form::Mark, work)
    }
    pub fn word(work: Work) -> Status {
        Status::of(Form::Word, work)
    }
    /// The word on a tint, for a list where the state is what the owner looks for.
    pub fn tag(work: Work) -> Status {
        Status::of(Form::Tag, work)
    }
    /// Says more than the word: "Waiting for CI".
    pub fn text(mut self, text: impl Into<SharedString>) -> Status {
        self.text = text.into();
        self
    }
}

impl RenderOnce for Status {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let color = self.work.color();
        let mark = self.work.icon().draw(true, Some(color.into()));
        let label = Text::meta(self.text.clone()).color(color).one_line();
        bar(Gap::Tight)
            .id("status")
            .role(Role::Status)
            .aria_label(self.text)
            .debug_selector(probe("status"))
            .max_w_full()
            .map(|el| match self.form {
                Form::Mark => el.flex_none().child(mark),
                Form::Word => el.child(mark).child(label),
                Form::Tag => el
                    .child(mark)
                    .child(label)
                    .pl(Gap::Small.px())
                    .pr(Gap::Small.px())
                    .rounded(radius::CONTROL)
                    .bg(self.work.tint()),
            })
    }
}

/// A short word on a tint: a kind, a git letter, "archived".
#[derive(IntoElement)]
pub struct Badge {
    text: SharedString,
    tone: Tone,
}

impl Badge {
    pub fn new(text: impl Into<SharedString>) -> Badge {
        Badge {
            text: text.into(),
            tone: Tone::Quiet,
        }
    }
    pub fn tone(mut self, tone: Tone) -> Badge {
        self.tone = tone;
        self
    }
}

impl RenderOnce for Badge {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        div()
            .debug_selector(probe("status"))
            .flex_none()
            .max_w_full()
            .pl(Gap::Tight.px())
            .pr(Gap::Tight.px())
            .rounded(radius::CONTROL)
            .bg(self.tone.tint())
            .child(Text::meta(self.text).tone(self.tone).one_line())
    }
}
