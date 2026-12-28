use std::rc::Rc;

use gpui_kit::base;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::cursor::{Cursor, Move};
use super::field::Line;
use super::icon::Icon;
use super::scale::{self, Gap, ink, measure, radius};
use super::status::{Badge, Status, Work};
use super::text::{Text, Tone};
use super::touch::{Ring, Skin, Touch, bar, draw_ring, probe, stack};
use super::{Handler, handler};

/// One thing of a list: a name, and what the owner needs to choose it. Put rows in [`Rows`]. A
/// row alone takes the focus itself.
#[derive(IntoElement)]
pub struct Row {
    id: ElementId,
    title: SharedString,
    detail: Option<SharedString>,
    icon: Option<Icon>,
    work: Option<Work>,
    note: Option<SharedString>,
    badges: Vec<(SharedString, Tone)>,
    title_tone: Tone,
    depth: usize,
    open: Option<bool>,
    editing: Option<Line>,
    selected: bool,
    loading: bool,
    disabled: bool,
    on_open: Option<Handler>,
    /// In a list, whether the cursor of the list is here. The list has the focus.
    in_list: Option<bool>,
}

impl Row {
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>) -> Row {
        Row {
            id: id.into(),
            title: title.into(),
            detail: None,
            icon: None,
            work: None,
            note: None,
            badges: Vec::new(),
            title_tone: Tone::Plain,
            depth: 0,
            open: None,
            editing: None,
            selected: false,
            loading: false,
            disabled: false,
            on_open: None,
            in_list: None,
        }
    }
    /// A second line.
    pub fn detail(mut self, detail: impl Into<SharedString>) -> Row {
        self.detail = Some(detail.into());
        self
    }
    pub fn icon(mut self, icon: Icon) -> Row {
        self.icon = Some(icon);
        self
    }
    /// The state of the thing. It shows at the start of the row, in place of the icon.
    pub fn status(mut self, work: Work) -> Row {
        self.work = Some(work);
        self
    }
    /// A short fact at the end: a date, a count, the keys.
    pub fn note(mut self, note: impl Into<SharedString>) -> Row {
        self.note = Some(note.into());
        self
    }
    /// A short word on a tint at the end of the row: a git letter, a kind.
    pub fn badge(mut self, text: impl Into<SharedString>, tone: Tone) -> Row {
        self.badges.push((text.into(), tone));
        self
    }
    /// The color of the name: a changed or an ignored file.
    pub fn tone(mut self, tone: Tone) -> Row {
        self.title_tone = tone;
        self
    }
    /// The row is in a list that the screen draws itself, for example a long virtual one. The
    /// list takes the focus, and `shows` says that its cursor is here and visible.
    pub fn cursor(mut self, shows: bool) -> Row {
        self.in_list = Some(shows);
        self
    }
    /// The row is in a tree, `depth` levels down.
    pub fn depth(mut self, depth: usize) -> Row {
        self.depth = depth;
        self
    }
    /// The row is a folder of a tree: an arrow shows whether it is open.
    pub fn open(mut self, open: bool) -> Row {
        self.open = Some(open);
        self
    }
    /// The owner writes the name in place of the title. The row takes no press.
    pub fn editing(mut self, name: &Line) -> Row {
        self.editing = Some(name.clone());
        self
    }
    pub fn selected(mut self, selected: bool) -> Row {
        self.selected = selected;
        self
    }
    /// The row opens or changes now. It takes no press.
    pub fn loading(mut self, loading: bool) -> Row {
        self.loading = loading;
        self
    }
    pub fn disabled(mut self, disabled: bool) -> Row {
        self.disabled = disabled;
        self
    }
    pub fn on_open(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Row {
        self.on_open = Some(handler(f));
        self
    }
    fn can_open(&self) -> bool {
        !self.disabled && !self.loading
    }
}

impl RenderOnce for Row {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = ink();
        let skin = if self.selected {
            Skin::still(c.selected)
        } else {
            Skin::quiet()
        };
        let ring = Ring::Inside(radius::CONTROL);
        let touch = Touch::new(&self.id, skin, ring, self.disabled, window, cx);
        let focus = touch.focus.clone();
        let can_open = self.can_open();
        let name = match (&self.work, &self.detail) {
            (Some(w), _) => SharedString::from(format!("{}, {}", self.title, w.word())),
            (None, Some(d)) => SharedString::from(format!("{}, {d}", self.title)),
            _ => self.title.clone(),
        };
        let lead = if self.loading {
            Some(Status::mark(Work::Running).into_any_element())
        } else if let Some(work) = self.work {
            Some(Status::mark(work).into_any_element())
        } else {
            self.icon
                .map(|i| i.draw(false, Some(c.text_3.into())).into_any_element())
        };
        let note = if self.loading {
            Some("Loading".into())
        } else {
            self.note
        };
        let in_list = self.in_list;
        let icon_width = scale::icon(false);
        if let Some(line) = self.editing {
            // Not a button: a button takes Space and Enter from the text.
            return bar(Gap::Small)
                .id(self.id)
                .w_full()
                .min_w_0()
                .min_h(measure::ROW)
                .pl(Gap::Medium.px() + Gap::Large.px() * self.depth as f32)
                .pr(Gap::Medium.px())
                .children(lead.map(|lead| {
                    div()
                        .flex()
                        .flex_none()
                        .justify_center()
                        .w(icon_width)
                        .child(lead)
                }))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(&line).aria_label(self.title)),
                )
                .into_any_element();
        }
        let row = base::Button::new(self.id)
            .debug_selector(probe("control"))
            .accessibility_label(name)
            .disabled(self.disabled)
            .justify_start()
            .w_full()
            .min_w_0()
            .flex_none()
            .gap(Gap::Small.px())
            .min_h(if self.detail.is_some() {
                measure::ROW_TWO_LINES
            } else {
                measure::ROW
            })
            .pl(Gap::Medium.px() + Gap::Large.px() * self.depth as f32)
            .pr(Gap::Medium.px())
            .pt(Gap::Tight.px())
            .pb(Gap::Tight.px())
            .rounded(radius::CONTROL)
            .map(|el| match in_list {
                None => el.track_focus(&focus),
                Some(cursor) => el
                    .role(Role::ListBoxOption)
                    .focusable(false)
                    .aria_selected(self.selected)
                    .when(cursor, |el| el.aria_active_descendant()),
            })
            .when(self.selected, |el| {
                el.child(
                    div()
                        .absolute()
                        .left_0()
                        .top(Gap::Tight.px())
                        .bottom(Gap::Tight.px())
                        .w(measure::SIDE_LINE)
                        .rounded(radius::FULL)
                        .bg(c.accent),
                )
            })
            .children(self.open.map(|open| {
                let icon = if open { Icon::OpenList } else { Icon::Next };
                icon.draw(true, Some(c.text_3.into()))
            }))
            .children(lead.map(|lead| {
                // Marks and icons differ in size, and the names start at one edge.
                div()
                    .flex()
                    .flex_none()
                    .justify_center()
                    .w(icon_width)
                    .child(lead)
            }))
            .child(
                stack(Gap::Tight)
                    .gap_0()
                    .flex_1()
                    .child(
                        Text::ui(self.title)
                            .tone(self.title_tone)
                            .one_line()
                            .map(|t| if self.selected { t.strong() } else { t }),
                    )
                    .when_some(self.detail, |el, d| el.child(Text::meta(d).one_line())),
            )
            .when_some(note, |el, n| {
                el.child(
                    div()
                        .flex_none()
                        .max_w(relative(0.4))
                        .child(Text::meta(n).one_line()),
                )
            })
            .children(
                self.badges
                    .into_iter()
                    .map(|(text, tone)| Badge::new(text).tone(tone)),
            )
            .when_some(self.on_open.filter(|_| can_open), |el, f| {
                el.on_click(move |_, window, cx| f(window, cx))
            });
        touch
            .dress(row)
            .when(in_list == Some(true), |el| el.child(draw_ring(ring)))
            .into_any_element()
    }
}

/// A list of rows. It is one stop of the Tab key: the arrows, Home and End move in it, and Enter
/// opens the row.
#[derive(IntoElement)]
pub struct Rows {
    id: ElementId,
    name: SharedString,
    rows: Vec<Row>,
    scrolls: bool,
}

impl Rows {
    /// `name` is what a screen reader says: "Projects".
    pub fn new(id: impl Into<ElementId>, name: impl Into<SharedString>) -> Rows {
        Rows {
            id: id.into(),
            name: name.into(),
            rows: Vec::new(),
            scrolls: false,
        }
    }
    /// The list fills its parent and scrolls in it. The row of the cursor stays in view, so use
    /// this in place of a scroll area around the list.
    pub fn scrolls(mut self) -> Rows {
        self.scrolls = true;
        self
    }
    pub fn row(mut self, row: Row) -> Rows {
        self.rows.push(row);
        self
    }
    pub fn rows(mut self, rows: impl IntoIterator<Item = Row>) -> Rows {
        self.rows.extend(rows);
        self
    }
}

impl RenderOnce for Rows {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let open: Vec<Option<Handler>> = self
            .rows
            .iter()
            .map(|r| r.on_open.clone().filter(|_| r.can_open()))
            .collect();
        let enabled: Rc<[bool]> = self.rows.iter().map(Row::can_open).collect();
        let selected = self.rows.iter().position(|r| r.selected);
        let cursor = Cursor::of(&self.id, selected, &enabled, window, cx);
        let at = cursor.at(cx);
        let focus = cursor.focus(cx);
        let shown = focus.is_focused(window) && window.last_input_was_keyboard();
        let pointed = cursor.clone();
        bar(Gap::Tight)
            .gap_0()
            .flex_col()
            .items_stretch()
            .id(self.id)
            .role(Role::ListBox)
            .aria_label(self.name)
            .w_full()
            .when(self.scrolls, |el| {
                el.size_full()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&cursor.scroll(cx))
            })
            .track_focus(&focus)
            .on_key_down(move |event, window, cx| {
                let key = event.keystroke.key.as_str();
                if let Some(movement) = Move::of(&event.keystroke) {
                    cursor.go(movement, &enabled, window, cx);
                } else if (key == "enter" || key == "space")
                    && let Some(open) = open.get(cursor.at(cx)).cloned().flatten()
                {
                    open(window, cx);
                } else {
                    return;
                }
                cx.stop_propagation();
            })
            .children(self.rows.into_iter().enumerate().map(|(i, mut row)| {
                row.in_list = Some(shown && i == at);
                row.on_open = row.on_open.map(|open| {
                    let cursor = pointed.clone();
                    handler(move |window, cx| {
                        cursor.set(i, cx);
                        open(window, cx);
                    })
                });
                row
            }))
    }
}
