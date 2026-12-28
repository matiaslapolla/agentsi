use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::base;
use gpui_kit::component::input::{Enter, Escape, Input, InputState, MoveDown, MoveUp};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::cursor::{Cursor, Move};
use super::icon::Icon;
use super::scale::{self, Gap, Type, ink, measure, radius};
use super::text::Text;
use super::touch::{Ring, Skin, Touch, appear, bar, draw_ring, error_line, floating, probe, stack};
use super::{Choose, Handler, handler};

enum Options {
    Ready(Vec<SharedString>),
    Loading,
    Failed { why: SharedString, retry: Handler },
}

/// The options that a list draws. The search finds the others.
const SHOWN: usize = 200;

/// One of many options, behind a button. Down opens it, letters find an option, Enter chooses.
#[derive(IntoElement)]
pub struct Select {
    id: ElementId,
    label: SharedString,
    options: Options,
    chosen: Option<usize>,
    searchable: bool,
    disabled: bool,
    start_open: bool,
    on_choose: Option<Choose>,
}

impl Select {
    pub fn new<S: Into<SharedString>>(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        options: impl IntoIterator<Item = S>,
        chosen: Option<usize>,
    ) -> Select {
        Select {
            id: id.into(),
            label: label.into(),
            options: Options::Ready(options.into_iter().map(Into::into).collect()),
            chosen,
            searchable: false,
            disabled: false,
            start_open: false,
            on_choose: None,
        }
    }
    /// A field at the top of the list finds an option. Use it for more than 10 options.
    pub fn searchable(mut self) -> Select {
        self.searchable = true;
        self
    }
    /// The options load.
    pub fn loading(mut self) -> Select {
        self.options = Options::Loading;
        self
    }
    /// The options did not load.
    pub fn error(
        mut self,
        why: impl Into<SharedString>,
        retry: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Select {
        self.options = Options::Failed {
            why: why.into(),
            retry: handler(retry),
        };
        self
    }
    pub fn disabled(mut self, disabled: bool) -> Select {
        self.disabled = disabled;
        self
    }
    pub fn on_choose(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Select {
        self.on_choose = Some(Rc::new(f));
        self
    }
    /// Open at the first draw, for the gallery.
    #[doc(hidden)]
    pub fn start_open(mut self) -> Select {
        self.start_open = true;
        self
    }
}

impl RenderOnce for Select {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = ink();
        let id = self.id;
        let start_open = self.start_open;
        let open = window.use_keyed_state((id.clone(), "open"), cx, |_, _| start_open);
        let (options, problem) = match self.options {
            Options::Ready(options) => (options, None),
            Options::Loading => (Vec::new(), Some(("Loading".into(), None))),
            Options::Failed { why, retry } => (Vec::new(), Some((why, Some(retry)))),
        };
        let loading = matches!(problem, Some((_, None)));
        let off = self.disabled || problem.is_some();
        let is_open = *open.read(cx) && !off;
        let value = match (&problem, self.chosen.and_then(|i| options.get(i))) {
            (Some((_, None)), _) => "Loading\u{2026}".into(),
            (Some((_, Some(_))), _) => "Not loaded".into(),
            (None, Some(v)) => v.clone(),
            (None, None) => SharedString::from("Choose\u{2026}"),
        };
        let query = self
            .searchable
            .then(|| super::field::keyed_line(&id, "Search", window, cx));
        let mut found = matching(
            &options,
            query.as_ref().map(|q| q.read(cx).value().to_string()),
        );
        let more = match query {
            Some(_) => found.len().saturating_sub(SHOWN),
            None => 0,
        };
        found.truncate(found.len() - more);
        let enabled: Rc<[bool]> = vec![true; found.len()].into();
        let at_chosen = found.iter().position(|(i, _)| Some(*i) == self.chosen);
        let cursor = Cursor::of(&id, at_chosen, &enabled, window, cx);
        if let Some(q) = &query {
            cursor.search(q.read(cx).value(), cx);
        }
        let list_focus = cursor.focus(cx);
        let content_focus = match &query {
            Some(q) => q.focus_handle(cx),
            None => list_focus.clone(),
        };

        let touch = Touch::new(
            &id,
            Skin::quiet(),
            Ring::Outside(radius::CONTROL),
            self.disabled,
            window,
            cx,
        );
        let trigger_focus = touch.focus.clone();
        // Each way to open it starts with an empty search and the chosen option in view.
        let set_open = {
            let (open, query, cursor) = (open.clone(), query.clone(), cursor.clone());
            move |now: bool, window: &mut Window, cx: &mut App| {
                if now && !*open.read(cx) {
                    if let Some(q) = &query {
                        q.update(cx, |q, cx| q.set_value("", window, cx));
                    }
                    cursor.reveal(cx);
                }
                open.update(cx, |o, cx| {
                    *o = now;
                    cx.notify();
                });
            }
        };
        let toggle = {
            let (open, content_focus) = (open.clone(), content_focus.clone());
            let set_open = set_open.clone();
            move |window: &mut Window, cx: &mut App| {
                let now = !*open.read(cx);
                set_open(now, window, cx);
                if now {
                    let focus = content_focus.clone();
                    window.defer(cx, move |window, cx| focus.focus(window, cx));
                }
            }
        };
        let button_bounds = window
            .use_keyed_state((id.clone(), "bounds"), cx, |_, _| {
                Rc::new(Cell::new(Bounds::default()))
            })
            .read(cx)
            .clone();
        let trigger = touch.dress(
            div()
                .id("trigger")
                .debug_selector(probe("control"))
                .flex()
                .items_center()
                .gap(Gap::Small.px())
                .w_full()
                .min_h(measure::CONTROL)
                .pl(Gap::Medium.px())
                .pr(Gap::Small.px())
                .rounded(radius::CONTROL)
                .border(measure::LINE)
                .border_color(c.control_border)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Text::ui(value.clone()).one_line().map(|t| {
                            if self.chosen.is_none() || problem.is_some() {
                                t.faint()
                            } else {
                                t
                            }
                        })),
                )
                .child(if loading {
                    Icon::Running.draw(true, Some(c.accent.into()))
                } else {
                    Icon::OpenList.draw(true, Some(c.text_3.into()))
                })
                .child({
                    let bounds = button_bounds.clone();
                    canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {})
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                })
                .when(!off, |el| {
                    let toggle = toggle.clone();
                    el.on_click(move |_, window, cx| toggle(window, cx))
                }),
        );

        let choose: Choose = {
            let (open, trigger_focus, f) =
                (open.clone(), trigger_focus.clone(), self.on_choose.clone());
            let found: Vec<usize> = found.iter().map(|(i, _)| *i).collect();
            Rc::new(move |row, window, cx| {
                let Some(&option) = found.get(row) else {
                    return;
                };
                open.update(cx, |o, cx| {
                    *o = false;
                    cx.notify();
                });
                trigger_focus.focus(window, cx);
                if let Some(f) = &f {
                    f(option, window, cx);
                }
            })
        };
        let close = {
            let (open, trigger_focus) = (open.clone(), trigger_focus.clone());
            move |window: &mut Window, cx: &mut App| {
                open.update(cx, |o, cx| {
                    *o = false;
                    cx.notify();
                });
                trigger_focus.focus(window, cx);
            }
        };

        let popup = is_open.then(|| {
            let list = option_list(&found, self.chosen, &cursor, &choose, cx);
            let keys = {
                let (cursor, enabled) = (cursor.clone(), enabled.clone());
                let names: Vec<String> = found.iter().map(|(_, n)| n.to_lowercase()).collect();
                move |event: &KeyDownEvent, window: &mut Window, cx: &mut App| {
                    let key = event.keystroke.key.as_str();
                    if let Some(movement) = Move::of(&event.keystroke) {
                        cursor.go(movement, &enabled, window, cx);
                    } else if let Some(i) = starts_with(&names, cursor.at(cx), key) {
                        cursor.set(i, cx);
                        window.refresh();
                    } else {
                        return;
                    }
                    cx.stop_propagation();
                }
            };
            let area = floating()
                .occlude()
                .min_w(measure::MENU_MIN)
                .max_w(measure::MENU_MAX)
                .p(Gap::Tight.px())
                .gap(Gap::Tight.px())
                .on_mouse_down_out({
                    let (close, button_bounds) = (close.clone(), button_bounds.clone());
                    move |event: &MouseDownEvent, window, cx| {
                        // A press on the button closes the list with its own click.
                        if !button_bounds.get().contains(&event.position) {
                            close(window, cx);
                        }
                    }
                })
                .map(|el| match query {
                    Some(query) => el
                        .child(search_line(&query, &cursor, &enabled, &choose))
                        .capture_action({
                            let close = close.clone();
                            move |_: &Escape, window, cx| {
                                close(window, cx);
                                cx.stop_propagation();
                            }
                        }),
                    None => el.track_focus(&list_focus).on_key_down(keys),
                })
                .child(if found.is_empty() {
                    div()
                        .p(Gap::Small.px())
                        .child(Text::meta("No option matches."))
                        .into_any_element()
                } else {
                    list.into_any_element()
                })
                .when(more > 0, |el| {
                    el.child(
                        div()
                            .p(Gap::Small.px())
                            .child(Text::meta(format!("{more} more. Type to find one."))),
                    )
                });
            appear((id.clone(), "in"), div().child(area))
        });

        let below = problem.and_then(|(why, retry)| retry.map(|f| (why, f)));
        stack(Gap::Tight)
            .child(
                bar(Gap::Tight)
                    .when(self.disabled, |el| el.opacity(scale::DISABLED))
                    .child(Text::ui(self.label.clone()).strong()),
            )
            .child(
                base::Select::new(id.clone())
                    .open(is_open)
                    .disabled(off)
                    .focus_handle(&trigger_focus)
                    .content_focus_handle(&content_focus)
                    .accessibility_label(self.label)
                    .accessibility_value(value)
                    // Enter and Space, while the list has the focus.
                    .on_confirm({
                        let (cursor, choose) = (cursor.clone(), choose.clone());
                        move |window, cx| {
                            // The root moves the focus to the list after this, so choose later.
                            let (row, choose) = (cursor.at(cx), choose.clone());
                            window.defer(cx, move |window, cx| choose(row, window, cx));
                        }
                    })
                    .on_open_change(set_open)
                    .child(
                        base::Popup::new((id.clone(), "popup"), trigger)
                            .offset(Gap::Tight.px())
                            .when_some(popup, |el, p| el.content(p)),
                    ),
            )
            .children(below.map(|(why, retry)| {
                bar(Gap::Small).child(error_line(why).flex_1()).child(
                    super::Button::quiet((id, "retry"), "Try again")
                        .small()
                        .on_press_rc(Some(retry)),
                )
            }))
    }
}

/// The options that contain `query`, with their place in the full list.
fn matching(options: &[SharedString], query: Option<String>) -> Vec<(usize, SharedString)> {
    let query = query.unwrap_or_default().trim().to_lowercase();
    options
        .iter()
        .cloned()
        .enumerate()
        .filter(|(_, o)| o.to_lowercase().contains(&query))
        .collect()
}

/// The next option after `at` that starts with the letter `key`.
fn starts_with(names: &[String], at: usize, key: &str) -> Option<usize> {
    if key.chars().count() != 1 {
        return None;
    }
    let n = names.len();
    (1..=n)
        .map(|d| (at + d) % n)
        .find(|&i| names[i].starts_with(key))
}

/// The search field of a list. The arrows and Enter go to the list below it.
pub(super) fn search_line(
    query: &Entity<InputState>,
    cursor: &Cursor,
    enabled: &Rc<[bool]>,
    choose: &Choose,
) -> Div {
    let c = ink();
    let go = |movement| {
        let (cursor, enabled) = (cursor.clone(), enabled.clone());
        move |window: &mut Window, cx: &mut App| {
            cursor.go(movement, &enabled, window, cx);
            cx.stop_propagation();
        }
    };
    let (up, down) = (go(Move::Previous), go(Move::Next));
    let (cursor, choose) = (cursor.clone(), choose.clone());
    // The input has its own space at the left.
    bar(Gap::Small)
        .gap_0()
        .min_h(measure::CONTROL)
        .pl(Gap::Small.px())
        .border_b(measure::LINE)
        .border_color(c.line)
        .capture_action(move |_: &MoveUp, window, cx| up(window, cx))
        .capture_action(move |_: &MoveDown, window, cx| down(window, cx))
        .capture_action(move |_: &Enter, window, cx| {
            choose(cursor.at(cx), window, cx);
            cx.stop_propagation();
        })
        .child(Icon::Search.draw(false, Some(c.text_3.into())))
        .child(
            div().flex_1().min_w_0().child(
                Input::new(query)
                    .appearance(false)
                    .bordered(false)
                    .focus_bordered(false)
                    .aria_label("Search")
                    .text_size(Type::UI.size()),
            ),
        )
}

fn option_list(
    found: &[(usize, SharedString)],
    chosen: Option<usize>,
    cursor: &Cursor,
    choose: &Choose,
    cx: &App,
) -> Stateful<Div> {
    let c = ink();
    let at = cursor.at(cx);
    div()
        .id("options")
        .role(Role::ListBox)
        .flex()
        .flex_col()
        .max_h(measure::LIST_MAX_HEIGHT)
        .overflow_y_scroll()
        .track_scroll(&cursor.scroll(cx))
        .children(found.iter().enumerate().map(|(row, (i, name))| {
            let on = Some(*i) == chosen;
            let here = row == at;
            let (cursor, choose) = (cursor.clone(), choose.clone());
            bar(Gap::Small)
                .id(row)
                .role(Role::ListBoxOption)
                .aria_label(name.clone())
                .aria_selected(on)
                .debug_selector(probe("control"))
                .relative()
                .flex_none()
                .min_h(measure::ROW)
                .pl(Gap::Small.px())
                .pr(Gap::Small.px())
                .rounded(radius::CONTROL)
                .cursor_pointer()
                .when(on, |el| el.bg(c.selected))
                .when(here, |el| {
                    el.aria_active_descendant()
                        .when(!on, |el| el.bg(c.hover))
                        .child(draw_ring(Ring::Inside(radius::CONTROL)))
                })
                .on_hover(move |on, window, cx| {
                    if *on {
                        cursor.set(row, cx);
                        window.refresh();
                    }
                })
                .on_click(move |_, window, cx| choose(row, window, cx))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Text::ui(name.clone()).one_line()),
                )
                .child(
                    div()
                        .flex_none()
                        .when(!on, |el| el.opacity(scale::HIDDEN))
                        .child(Icon::Check.draw(true, None)),
                )
        }))
}

#[cfg(test)]
mod tests {
    use gpui_kit::SharedString;

    use super::{matching, starts_with};

    #[test]
    fn a_letter_goes_to_the_next_option_with_it() {
        let names = ["claude", "codex", "local"].map(String::from);
        assert_eq!(starts_with(&names, 0, "c"), Some(1));
        assert_eq!(starts_with(&names, 1, "c"), Some(0));
        assert_eq!(starts_with(&names, 0, "z"), None);
        assert_eq!(starts_with(&names, 0, "tab"), None);
        assert_eq!(starts_with(&[], 0, "c"), None);
    }

    #[test]
    fn a_search_keeps_the_place_of_each_option() {
        let options = ["Main", "Develop", "Domain"].map(SharedString::from);
        let found = matching(&options, Some(" main ".into()));
        assert_eq!(found, [(0, "Main".into()), (2, "Domain".into())]);
        assert_eq!(matching(&options, None).len(), 3);
    }
}
