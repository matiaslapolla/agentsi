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
use super::{Handler, Spot, handler};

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
    branch: Option<bool>,
    on_branch: Option<Handler>,
    on_menu: Option<Spot>,
    action: Option<(Icon, SharedString, Handler)>,
    heading: bool,
    stale: bool,
    /// In a list, whether the cursor of the list is here. The list has the focus.
    in_list: Option<bool>,
    /// The row is in [`Rows`]: a deeper row starts under the icon of the row above it.
    in_rows: bool,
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
            branch: None,
            on_branch: None,
            on_menu: None,
            action: None,
            heading: false,
            stale: false,
            in_list: None,
            in_rows: false,
        }
    }
    /// The name of the rows below it, in a list with several parts. The cursor skips it.
    pub fn heading(id: impl Into<ElementId>, title: impl Into<SharedString>) -> Row {
        let mut row = Row::new(id, title);
        row.heading = true;
        row
    }
    /// The row has rows under it, and `open` says if they show. The mark at its start, and the
    /// left and right arrows, call `toggle`.
    pub fn branch(mut self, open: bool, toggle: impl Fn(&mut Window, &mut App) + 'static) -> Row {
        self.branch = Some(open);
        self.on_branch = Some(handler(toggle));
        self
    }
    /// The menu of the row, for a right press, for "…" and for the keys of
    /// [`Rows::menu_action`]. `f` gets the place of the menu.
    pub fn on_menu(mut self, f: impl Fn(Point<Pixels>, &mut Window, &mut App) + 'static) -> Row {
        self.on_menu = Some(Rc::new(f));
        self
    }
    /// One more thing to do with the row, for the pointer. Put it in the menu too, for the
    /// keyboard.
    pub fn action(
        mut self,
        icon: Icon,
        name: impl Into<SharedString>,
        f: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Row {
        self.action = Some((icon, name.into(), handler(f)));
        self
    }
    /// The row shows what was true some time ago.
    pub fn stale(mut self, stale: bool) -> Row {
        self.stale = stale;
        self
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
    /// The row is a folder of a tree that the screen draws itself: an arrow shows whether it is
    /// open. In [`Rows`], use [`Row::branch`].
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
        !self.disabled && !self.loading && !self.heading
    }
}

impl RenderOnce for Row {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = ink();
        if self.heading {
            return bar(Gap::Small)
                .id(self.id)
                .role(Role::Heading)
                .aria_label(self.title.clone())
                .flex_none()
                .min_h(measure::ROW)
                .items_end()
                .pl(Gap::Medium.px())
                .pr(Gap::Medium.px())
                .pb(Gap::Tight.px())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Text::meta(self.title).one_line()),
                )
                .children(self.note.map(|n| div().flex_none().child(Text::meta(n))))
                .into_any_element();
        }
        let skin = if self.selected {
            Skin::still(c.selected)
        } else {
            Skin::quiet()
        };
        let ring = Ring::Inside(radius::CONTROL);
        let touch = Touch::new(&self.id, skin, ring, self.disabled, window, cx);
        let focus = touch.focus.clone();
        let can_open = self.can_open();
        let tools = (touch.is_hovered(cx) || self.in_list == Some(true)) && !self.disabled;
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
        let step = if self.in_rows {
            icon_width + Gap::Small.px()
        } else {
            Gap::Large.px()
        };
        let more = self.on_menu.clone().map(|menu| {
            tool("more", Icon::More, "More".into(), move |at, window, cx| {
                menu(at, window, cx)
            })
        });
        let extra = self
            .action
            .map(|(icon, name, f)| tool("action", icon, name, move |_, window, cx| f(window, cx)));
        let branch = self.branch.zip(self.on_branch).map(|(open, toggle)| {
            let icon = if open { Icon::OpenList } else { Icon::Next };
            let word = if open { "Close" } else { "Open" };
            tool("branch", icon, word.into(), move |_, window, cx| {
                toggle(window, cx)
            })
        });
        let has_tools = extra.is_some() || more.is_some();
        let on_menu = self.on_menu;
        let expanded = self.branch.or(self.open);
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
            .pl(Gap::Medium.px() + step * self.depth as f32)
            .pr(Gap::Medium.px())
            .pt(Gap::Tight.px())
            .pb(Gap::Tight.px())
            .rounded(radius::CONTROL)
            .when_some(expanded, |el, open| el.aria_expanded(open))
            .when(self.stale, |el| el.opacity(scale::STALE))
            .when_some(on_menu, |el, menu| {
                el.on_mouse_down(MouseButton::Right, move |e, window, cx| {
                    cx.stop_propagation();
                    menu(e.position, window, cx)
                })
            })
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
            .children(branch)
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
            .when(tools, |el| el.children(extra).children(more))
            .when_some(note.filter(|_| !tools || !has_tools), |el, n| {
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

/// A small control inside a row, for the pointer. The keys of the row do the same.
fn tool(
    id: &'static str,
    icon: Icon,
    name: SharedString,
    f: impl Fn(Point<Pixels>, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let c = ink();
    div()
        .id(id)
        .debug_selector(move || format!("row-{id}"))
        .aria_label(name)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(scale::icon(false))
        .rounded(radius::CONTROL)
        .text_color(c.text_2)
        .hover(|s| s.text_color(c.text))
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |e, window, cx| {
            cx.stop_propagation();
            f(e.position(), window, cx)
        })
        .child(icon.draw(false, None))
}

/// A list of rows. It is one stop of the Tab key: the arrows, Home and End move in it, and Enter
/// opens the row.
#[derive(IntoElement)]
pub struct Rows {
    id: ElementId,
    name: SharedString,
    rows: Vec<Row>,
    scrolls: bool,
    menu_action: Option<Box<dyn Action>>,
    focus: Option<FocusHandle>,
}

impl Rows {
    /// `name` is what a screen reader says: "Projects".
    pub fn new(id: impl Into<ElementId>, name: impl Into<SharedString>) -> Rows {
        Rows {
            id: id.into(),
            name: name.into(),
            rows: Vec::new(),
            scrolls: false,
            menu_action: None,
            focus: None,
        }
    }
    /// The list fills its parent and scrolls in it. The row of the cursor stays in view, so use
    /// this in place of a scroll area around the list.
    pub fn scrolls(mut self) -> Rows {
        self.scrolls = true;
        self
    }
    /// The action of the app that opens the menu of the row under the cursor.
    pub fn menu_action(mut self, action: Box<dyn Action>) -> Rows {
        self.menu_action = Some(action);
        self
    }
    /// The focus handle of the list, for a screen that moves the focus to it.
    pub fn focus(mut self, focus: &FocusHandle) -> Rows {
        self.focus = Some(focus.clone());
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
        let branches: Vec<Option<(bool, Handler)>> = self
            .rows
            .iter()
            .map(|r| r.branch.zip(r.on_branch.clone()))
            .collect();
        let menus: Vec<Option<Spot>> = self.rows.iter().map(|r| r.on_menu.clone()).collect();
        let ids: Vec<ElementId> = self.rows.iter().map(|r| r.id.clone()).collect();
        let cursor = Cursor::of_rows(&self.id, selected, &ids, &enabled, window, cx);
        if let Some(focus) = self.focus {
            cursor.use_focus(focus, cx);
        }
        let at = cursor.at(cx);
        let focus = cursor.focus(cx);
        let shown = focus.is_focused(window) && window.last_input_was_keyboard();
        let pointed = cursor.clone();
        let menu_cursor = cursor.clone();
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
            .when_some(self.menu_action, |el, action| {
                el.on_boxed_action(&*action, move |_, window, cx| {
                    let at = menu_cursor.at(cx);
                    let Some(menu) = menus.get(at).cloned().flatten() else {
                        cx.propagate();
                        return;
                    };
                    menu(menu_cursor.spot(cx), window, cx);
                })
            })
            .on_key_down(move |event, window, cx| {
                let key = event.keystroke.key.as_str();
                let plain = !event.keystroke.modifiers.modified();
                if let Some(movement) = Move::of(&event.keystroke) {
                    cursor.go(movement, &enabled, window, cx);
                } else if (key == "enter" || key == "space")
                    && let Some(open) = open.get(cursor.at(cx)).cloned().flatten()
                {
                    open(window, cx);
                } else if (key == "left" || key == "right")
                    && plain
                    && let Some((open, toggle)) = branches.get(cursor.at(cx)).cloned().flatten()
                    && open == (key == "left")
                {
                    toggle(window, cx);
                } else {
                    return;
                }
                cx.stop_propagation();
            })
            .children(self.rows.into_iter().enumerate().map(|(i, mut row)| {
                row.in_list = Some(shown && i == at);
                row.in_rows = true;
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
