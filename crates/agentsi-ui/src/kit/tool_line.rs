use gpui_kit::base;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::icon::Icon;
use super::scale::{Gap, ink, measure, radius};
use super::scroll::ScrollArea;
use super::status::{Status, Work};
use super::text::Text;
use super::touch::{Ring, Skin, Touch, bar, probe, stack};
use super::{Handler, handler};

/// One step of an agent, in one line. Enter shows what it gave. The error of a failed step is
/// always in view.
#[derive(IntoElement)]
pub struct ToolLine {
    id: ElementId,
    what: SharedString,
    work: Work,
    note: Option<SharedString>,
    why: Option<SharedString>,
    output: Option<SharedString>,
    start_open: bool,
    follows: bool,
    toggles: Option<(bool, Handler)>,
}

impl ToolLine {
    /// `what` says the step in plain words: "Read 3 files", "Ran the tests".
    pub fn new(id: impl Into<ElementId>, what: impl Into<SharedString>, work: Work) -> ToolLine {
        ToolLine {
            id: id.into(),
            what: what.into(),
            work,
            note: None,
            why: None,
            output: None,
            start_open: false,
            follows: false,
            toggles: None,
        }
    }
    /// A short fact at the end: the time, the count.
    pub fn note(mut self, note: impl Into<SharedString>) -> ToolLine {
        self.note = Some(note.into());
        self
    }
    /// Why the step failed.
    pub fn error(mut self, why: impl Into<SharedString>) -> ToolLine {
        self.work = Work::Failed;
        self.why = Some(why.into());
        self
    }
    /// What the step gave. It shows when the line is open.
    pub fn output(mut self, output: impl Into<SharedString>) -> ToolLine {
        self.output = Some(output.into());
        self
    }
    /// The screen keeps whether the line is open. For a line that opens other lines, or whose
    /// output loads when it opens.
    pub fn toggles(
        mut self,
        open: bool,
        toggle: impl Fn(&mut Window, &mut App) + 'static,
    ) -> ToolLine {
        self.toggles = Some((open, handler(toggle)));
        self
    }
    /// The output still grows: it stays at its end until the owner scrolls up.
    pub fn follows(mut self) -> ToolLine {
        self.follows = true;
        self
    }
    /// Open at the first draw.
    pub fn start_open(mut self) -> ToolLine {
        self.start_open = true;
        self
    }
}

impl RenderOnce for ToolLine {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = ink();
        let start = self.start_open;
        let open = window.use_keyed_state((self.id.clone(), "open"), cx, |_, _| start);
        let expands = self.output.is_some() || self.toggles.is_some();
        let (is_open, toggle) = match self.toggles.clone() {
            Some((is_open, toggle)) => (is_open, toggle),
            None => {
                let is_open = *open.read(cx) && expands;
                let toggle = handler(move |_, cx| {
                    open.update(cx, |o, cx| {
                        *o = !*o;
                        cx.notify();
                    })
                });
                (is_open, toggle)
            }
        };
        let parts = |el: Div| {
            el.child(Status::mark(self.work))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Text::ui(self.what.clone()).quiet().one_line()),
                )
                .children(
                    self.note
                        .clone()
                        .map(|n| div().flex_none().child(Text::meta(n))),
                )
        };
        let name = SharedString::from(format!("{}, {}", self.what, self.work.word()));
        let line = if expands {
            let touch = Touch::new(
                &self.id,
                Skin::quiet(),
                Ring::Inside(radius::CONTROL),
                false,
                window,
                cx,
            );
            let button = base::Button::new(self.id.clone())
                .debug_selector(probe("control"))
                .accessibility_label(name)
                .aria_expanded(is_open)
                .track_focus(&touch.focus)
                .justify_start()
                .w_full()
                .min_h(measure::CONTROL_SMALL)
                .pl(Gap::Tight.px())
                .pr(Gap::Tight.px())
                .gap(Gap::Small.px())
                .rounded(radius::CONTROL)
                .on_click(move |_, window, cx| toggle(window, cx))
                .child(parts(bar(Gap::Small).flex_1()))
                .child(
                    if is_open { Icon::OpenList } else { Icon::Next }
                        .draw(true, Some(c.text_3.into())),
                );
            touch.dress(button).into_any_element()
        } else {
            parts(bar(Gap::Small))
                .id(self.id.clone())
                .aria_label(name)
                .min_h(measure::CONTROL_SMALL)
                .pl(Gap::Tight.px())
                .pr(Gap::Tight.px())
                .into_any_element()
        };
        // The text under the line starts where the words start.
        let under = || div().pl(Gap::Wide.px()).min_w_0();
        stack(Gap::Tight)
            .w_full()
            .child(line)
            .children(
                self.why
                    .map(|w| under().child(Text::meta(w).color(c.danger))),
            )
            .when_some(self.output.filter(|_| is_open), |el, output| {
                let output = div().p(Gap::Small.px()).child(Text::mono(output));
                let area = ScrollArea::new((self.id, "output"), self.what, output);
                el.child(under().child(area.follows(self.follows)))
            })
    }
}
