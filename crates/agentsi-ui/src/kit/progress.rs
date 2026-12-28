use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::scale::{Gap, ink, measure, radius};
use super::text::Text;
use super::touch::{bar, stack};

/// How much of a known whole is there: a download, or the use of a limit. It moves only when its
/// value does, so a download draws no frame of its own.
#[derive(IntoElement)]
pub struct Progress {
    label: SharedString,
    done: u64,
    whole: u64,
    full: bool,
    text: SharedString,
}

impl Progress {
    /// `text` says the amount in words: "120 MB of 310 MB".
    pub fn new(
        label: impl Into<SharedString>,
        done: u64,
        whole: u64,
        text: impl Into<SharedString>,
    ) -> Progress {
        Progress {
            label: label.into(),
            done,
            whole,
            full: false,
            text: text.into(),
        }
    }
    /// The whole is a limit, and to reach it is a problem: the bar then has the warning color.
    pub fn limit(mut self) -> Progress {
        self.full = self.done >= self.whole;
        self
    }
}

impl RenderOnce for Progress {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let c = ink();
        let part = match self.whole {
            0 => 0.,
            whole => (self.done as f64 / whole as f64).clamp(0., 1.) as f32,
        };
        stack(Gap::Tight)
            .id("progress")
            .role(Role::ProgressIndicator)
            .aria_label(SharedString::from(format!("{}, {}", self.label, self.text)))
            .w_full()
            .child(
                bar(Gap::Medium)
                    .flex_wrap()
                    .justify_between()
                    .child(Text::ui(self.label))
                    .child(Text::meta(self.text)),
            )
            .child(
                div()
                    .w_full()
                    .h(measure::CHART_BAR)
                    .rounded(radius::FULL)
                    .bg(c.line)
                    .when(part > 0., |el| {
                        el.child(
                            div()
                                .h_full()
                                .w(relative(part))
                                .rounded(radius::FULL)
                                .bg(if self.full { c.warn } else { c.accent }),
                        )
                    }),
            )
    }
}
