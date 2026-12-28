use gpui_kit::base;
use gpui_kit::component::chart::LineChart;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::icon::Icon;
use super::message::CopyButton;
use super::notice::Notice;
use super::scale::{self, Gap, ink, measure, radius};
use super::scroll::ScrollArea;
use super::status::{Status, Work};
use super::text::Text;
use super::touch::{Ring, Skin, Touch, bar, probe, stack};
use super::{Handler, handler};

/// What an [`ObjectBlock`] shows.
pub enum Object {
    Table {
        columns: Vec<SharedString>,
        rows: Vec<Vec<SharedString>>,
    },
    /// A unified diff.
    Diff(SharedString),
    Ticket {
        status: Work,
        text: SharedString,
    },
    Story {
        status: Work,
        text: SharedString,
    },
    /// The parts of a whole, each with its state: the steps of a plan, the checks of a commit.
    Parts(Vec<(Work, SharedString)>),
    /// Only the children show.
    Own(Icon),
    /// One bar for each name.
    Chart(Vec<(SharedString, f64)>),
    /// A line from the first name to the last, for values over time.
    Trend(Vec<(SharedString, f64)>),
    Loading,
    Failed {
        why: SharedString,
        retry: Handler,
    },
}

impl Object {
    pub fn failed(
        why: impl Into<SharedString>,
        retry: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Object {
        Object::Failed {
            why: why.into(),
            retry: handler(retry),
        }
    }
}

/// A thing of the project inside a conversation. Its title opens it in Detail.
#[derive(IntoElement)]
pub struct ObjectBlock {
    id: ElementId,
    title: SharedString,
    icon: Icon,
    note: Option<SharedString>,
    object: Object,
    on_open: Option<Handler>,
    children: Vec<AnyElement>,
    copy: Option<SharedString>,
}

impl ObjectBlock {
    pub fn new(
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        object: Object,
    ) -> ObjectBlock {
        let icon = match &object {
            Object::Table { .. } => Icon::Table,
            Object::Diff(_) => Icon::File,
            Object::Ticket { .. } => Icon::Ticket,
            Object::Story { .. } => Icon::Book,
            Object::Chart(_) | Object::Trend(_) => Icon::Chart,
            Object::Parts(_) => Icon::Check,
            Object::Own(icon) => *icon,
            Object::Loading => Icon::File,
            Object::Failed { .. } => Icon::File,
        };
        ObjectBlock {
            id: id.into(),
            title: title.into(),
            icon,
            note: None,
            object,
            on_open: None,
            children: Vec::new(),
            copy: None,
        }
    }
    /// A short fact beside the title: "+120 -14".
    pub fn note(mut self, note: impl Into<SharedString>) -> ObjectBlock {
        self.note = Some(note.into());
        self
    }
    /// A button that copies the data as text.
    pub fn copies(mut self, text: impl Into<SharedString>) -> ObjectBlock {
        self.copy = Some(text.into());
        self
    }
    pub fn on_open(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> ObjectBlock {
        self.on_open = Some(handler(f));
        self
    }
}

/// The children show under the object: its actions, its rows.
impl ParentElement for ObjectBlock {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for ObjectBlock {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = ink();
        let parts = |el: Div| {
            el.child(self.icon.draw(false, Some(c.text_3.into())))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Text::ui(self.title.clone()).strong().one_line()),
                )
                .children(
                    self.note
                        .clone()
                        .map(|n| div().flex_none().child(Text::meta(n))),
                )
        };
        let head = match self.on_open {
            Some(open) => {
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
                    .accessibility_label(SharedString::from(format!("Open {}", self.title)))
                    .track_focus(&touch.focus)
                    .justify_start()
                    .w_full()
                    .min_h(measure::CONTROL)
                    .pl(Gap::Small.px())
                    .pr(Gap::Small.px())
                    .gap(Gap::Small.px())
                    .rounded(radius::CONTROL)
                    .on_click(move |_, window, cx| open(window, cx))
                    .child(parts(bar(Gap::Small).flex_1()))
                    .child(Icon::Open.draw(true, Some(c.text_3.into())));
                touch.dress(button).into_any_element()
            }
            None => parts(bar(Gap::Small))
                .min_h(measure::CONTROL)
                .pl(Gap::Small.px())
                .pr(Gap::Small.px())
                .into_any_element(),
        };
        let body = match self.object {
            Object::Table { columns, rows } => table(&self.id, columns, rows).into_any_element(),
            Object::Diff(text) => diff(&self.id, self.title.clone(), &text).into_any_element(),
            Object::Ticket { status, text } | Object::Story { status, text } => stack(Gap::Tight)
                .child(Status::word(status))
                .child(Text::ui(text).quiet())
                .into_any_element(),
            Object::Chart(bars) => chart(bars).into_any_element(),
            Object::Trend(points) => trend(&self.id, points).into_any_element(),
            Object::Parts(parts) => stack(Gap::Tight)
                .children(parts.into_iter().map(|(work, text)| {
                    bar(Gap::Small)
                        .items_start()
                        .child(Status::mark(work))
                        .child(div().flex_1().min_w_0().child(Text::ui(text)))
                }))
                .into_any_element(),
            Object::Own(_) => div().into_any_element(),
            Object::Loading => Notice::loading((self.id.clone(), "loading"), "Loading\u{2026}")
                .inline()
                .into_any_element(),
            Object::Failed { why, retry } => {
                Notice::error((self.id.clone(), "error"), "It did not load", why, {
                    move |window, cx| retry(window, cx)
                })
                .inline()
                .into_any_element()
            }
        };
        stack(Gap::Tight)
            .w_full()
            .border_t(measure::LINE)
            .border_b(measure::LINE)
            .border_color(c.line)
            .pt(Gap::Tight.px())
            .pb(Gap::Small.px())
            .child(
                bar(Gap::Tight)
                    .child(div().flex_1().min_w_0().child(head))
                    .children(
                        self.copy
                            .map(|t| CopyButton::new((self.id.clone(), "copy"), t)),
                    ),
            )
            .child(
                div()
                    .min_w_0()
                    .pl(Gap::Small.px())
                    .pr(Gap::Small.px())
                    .child(body),
            )
            .when(!self.children.is_empty(), |el| {
                el.child(
                    stack(Gap::Small)
                        .pl(Gap::Small.px())
                        .pr(Gap::Small.px())
                        .children(self.children),
                )
            })
    }
}

fn table(
    id: &ElementId,
    mut columns: Vec<SharedString>,
    rows: Vec<Vec<SharedString>>,
) -> Stateful<Div> {
    let c = ink();
    // A row can have more cells than there are names, or fewer. No cell is lost.
    let count = rows.iter().map(Vec::len).fold(columns.len(), usize::max);
    columns.resize(count, SharedString::default());
    let line = |cells: Vec<Text>, last: bool| {
        div()
            .flex()
            .gap(Gap::Medium.px())
            .pt(Gap::Tight.px())
            .pb(Gap::Tight.px())
            .when(!last, |el| el.border_b(measure::LINE).border_color(c.line))
            .children(
                cells
                    .into_iter()
                    .map(|cell| div().flex_1().min_w_0().child(cell)),
            )
    };
    let end = rows.len();
    let head = columns
        .into_iter()
        .map(|name| Text::meta(name).strong())
        .collect();
    div()
        .id((id.clone(), "table"))
        .role(Role::Table)
        .flex()
        .flex_col()
        .child(line(head, end == 0))
        .children(rows.into_iter().enumerate().map(|(i, mut row)| {
            row.resize(count, SharedString::default());
            line(row.into_iter().map(Text::ui).collect(), i + 1 == end)
        }))
}

/// Each line keeps its `+` or `-`, so the change reads with no color.
fn diff(id: &ElementId, name: SharedString, text: &str) -> ScrollArea {
    let c = ink();
    // The lines before the first `@@` of a file name the file. A removed line can start with
    // `---` too.
    let mut header = text.lines().any(|l| l.starts_with("@@"));
    let lines = text.lines().map(|line| {
        if line.starts_with("@@") {
            header = false;
        } else if line.starts_with("diff ") {
            header = true;
        }
        let fill = match line.chars().next() {
            Some('+') if !header => Some(c.ok_tint),
            Some('-') if !header => Some(c.danger_tint),
            _ => None,
        };
        let quiet = header || line.starts_with("@@");
        div()
            .flex_none()
            .min_w_0()
            .pl(Gap::Small.px())
            .pr(Gap::Small.px())
            .when_some(fill, |el, f| el.bg(f))
            .child(Text::mono(line.to_string()).map(|t| if quiet { t.faint() } else { t }))
    });
    ScrollArea::new(
        (id.clone(), "diff"),
        name,
        div().flex().flex_col().children(lines.collect::<Vec<_>>()),
    )
}

/// A line in ink. Each value is in a table of the screen reader, as the names of the bars are.
fn trend(id: &ElementId, points: Vec<(SharedString, f64)>) -> impl IntoElement {
    let said: Vec<String> = points.iter().map(|(n, v)| format!("{n} {v}")).collect();
    div()
        .id((id.clone(), "trend"))
        .role(Role::Image)
        .aria_label(said.join(", "))
        .w_full()
        .h(measure::CHART_HEIGHT)
        .child(
            LineChart::new(points)
                .id((id.clone(), "line"))
                .x(|p: &(SharedString, f64)| p.0.clone())
                .y(|p: &(SharedString, f64)| p.1)
                .stroke(ink().text_2)
                // A curve would show values that nobody measured.
                .linear()
                .dot(),
        )
}

/// Bars in ink: the length says the value, and the number is beside it.
fn chart(bars: Vec<(SharedString, f64)>) -> Div {
    let c = ink();
    let most = bars.iter().map(|(_, v)| *v).fold(0., f64::max);
    stack(Gap::Small).children(bars.into_iter().map(|(name, value)| {
        let part = if most > 0. {
            (value.max(0.) / most) as f32
        } else {
            0.
        };
        bar(Gap::Small)
            .child(
                div()
                    .w(measure::CHART_LABEL)
                    .max_w(relative(0.4))
                    .flex_none()
                    .child(Text::meta(name).quiet().one_line()),
            )
            .child(
                div().flex_1().min_w_0().child(
                    div()
                        .h(measure::CHART_BAR)
                        .w(relative(part))
                        .min_w(scale::measure::SIDE_LINE)
                        .rounded_r(Gap::Tight.px())
                        .bg(c.text_3),
                ),
            )
            .child(div().flex_none().child(Text::meta(value.to_string())))
    }))
}
