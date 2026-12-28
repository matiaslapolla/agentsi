//! What floats: a menu, a popover, a dialog and a tip.
use std::rc::Rc;

use gpui_kit::base;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::button::Button;
use super::cursor::{Cursor, Move};
use super::icon::Icon;
use super::scale::{self, Gap, ink, measure, radius};
use super::text::Text;
use super::touch::{Ring, Skin, Touch, appear, bar, floating, natural, probe, stack};
use super::{Choose, Handler, handler};

/// The text of a tip.
pub(super) struct Tip(pub SharedString);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        tip(self.0.clone())
    }
}

fn tip(text: SharedString) -> Div {
    floating()
        .max_w(measure::MENU_MAX)
        .rounded(radius::CONTROL)
        .pl(Gap::Small.px())
        .pr(Gap::Small.px())
        .pt(Gap::Tight.px())
        .pb(Gap::Tight.px())
        .child(Text::meta(text).color(ink().text))
}

/// `control` with its tip open below it, for a control that has the keyboard focus.
pub(super) fn tip_beside(text: SharedString, control: impl IntoElement) -> Div {
    let tip = deferred(
        anchored().snap_to_window().child(
            div()
                .pt(Gap::Small.px())
                .child(tip(text).whitespace_nowrap()),
        ),
    )
    .with_priority(base::layer_priority(base::POPUP_PRIORITY));
    natural(control)
        .flex_none()
        .relative()
        .child(div().absolute().left_0().top(relative(1.)).child(tip))
}

/// The control that opens a menu or a popover.
#[derive(Clone, Copy)]
enum Trigger {
    Icon(Icon),
    Words,
}

#[derive(IntoElement)]
struct Opener {
    id: ElementId,
    kind: Trigger,
    name: SharedString,
    open: bool,
}

impl RenderOnce for Opener {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = ink();
        let (kind, name, open) = (self.kind, self.name, self.open);
        let id: ElementId = (self.id, "trigger").into();
        let skin = if open {
            Skin::still(c.selected)
        } else {
            Skin::quiet()
        };
        let ring = Ring::Outside(radius::CONTROL);
        let touch = Touch::new(&id, skin, ring, false, window, cx);
        let button = base::Button::new(id)
            .debug_selector(probe("control"))
            .accessibility_label(name.clone())
            .track_focus(&touch.focus)
            .aria_expanded(open)
            .min_h(measure::CONTROL)
            .max_w_full()
            .gap(Gap::Tight.px())
            .rounded(radius::CONTROL)
            .text_color(c.text_2)
            .map(|el| match kind {
                Trigger::Icon(icon) => el.min_w(measure::CONTROL).child(icon.draw(false, None)),
                Trigger::Words => el
                    .pl(Gap::Medium.px())
                    .pr(Gap::Medium.px())
                    .child(Text::ui(name).strong().one_line().inherit())
                    .child(Icon::OpenList.draw(true, None)),
            });
        natural(touch.dress(button))
    }
}

/// One action of a [`Menu`].
pub struct MenuItem {
    label: SharedString,
    icon: Option<Icon>,
    keys: Option<SharedString>,
    danger: bool,
    disabled: bool,
    line_above: bool,
    on_press: Handler,
}

impl MenuItem {
    pub fn new(
        label: impl Into<SharedString>,
        on_press: impl Fn(&mut Window, &mut App) + 'static,
    ) -> MenuItem {
        MenuItem {
            label: label.into(),
            icon: None,
            keys: None,
            danger: false,
            disabled: false,
            line_above: false,
            on_press: handler(on_press),
        }
    }
    pub fn icon(mut self, icon: Icon) -> MenuItem {
        self.icon = Some(icon);
        self
    }
    /// The keys that do the same.
    pub fn keys(mut self, keys: impl Into<SharedString>) -> MenuItem {
        self.keys = Some(keys.into());
        self
    }
    /// The action deletes something. Put it last.
    pub fn danger(mut self) -> MenuItem {
        self.danger = true;
        self
    }
    pub fn disabled(mut self, disabled: bool) -> MenuItem {
        self.disabled = disabled;
        self
    }
    /// A line above it starts a new group.
    pub fn group(mut self) -> MenuItem {
        self.line_above = true;
        self
    }
}

/// A button that opens a list of actions. The arrows move, Enter runs, Esc closes.
#[derive(IntoElement)]
pub struct Menu {
    id: ElementId,
    name: SharedString,
    trigger: Trigger,
    items: Vec<MenuItem>,
    start_open: bool,
}

impl Menu {
    /// A menu behind "…". `name` says what it is about: "Actions of Lumen".
    pub fn more(id: impl Into<ElementId>, name: impl Into<SharedString>) -> Menu {
        Menu {
            id: id.into(),
            name: name.into(),
            trigger: Trigger::Icon(Icon::More),
            items: Vec::new(),
            start_open: false,
        }
    }
    /// A menu behind a word.
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Menu {
        let mut menu = Menu::more(id, label);
        menu.trigger = Trigger::Words;
        menu
    }
    pub fn item(mut self, item: MenuItem) -> Menu {
        self.items.push(item);
        self
    }
    /// Open at the first draw, for the gallery.
    #[doc(hidden)]
    pub fn start_open(mut self) -> Menu {
        self.start_open = true;
        self
    }
}

impl RenderOnce for Menu {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = self.id.clone();
        let enabled: Rc<[bool]> = self.items.iter().map(|i| !i.disabled).collect();
        let cursor = Cursor::of(&id, None, &enabled, window, cx);
        let focus = cursor.focus(cx);
        let (kind, name) = (self.trigger, self.name.clone());
        let items = Rc::new(self.items);
        let popup_id = id.clone();
        let start = cursor.clone();
        let popup_focus = focus.clone();
        base::Popover::new((id.clone(), "menu"))
            .min_w_0()
            .max_w_full()
            .default_open(self.start_open)
            .track_focus(&popup_focus)
            .offset(Gap::Tight.px())
            .on_open_change(move |open, _, cx| {
                if *open {
                    start.set(0, cx);
                }
            })
            .trigger_with(move |open, _, _| {
                Opener {
                    id: id.clone(),
                    kind,
                    name: name.clone(),
                    open,
                }
                .into_any_element()
            })
            .content(move |_, _, cx| {
                let popover = cx.entity();
                let run: Choose = {
                    let items = items.clone();
                    Rc::new(move |i, window, cx| {
                        let Some(item) = items.get(i).filter(|item| !item.disabled) else {
                            return;
                        };
                        popover.update(cx, |p, cx| p.dismiss(window, cx));
                        (item.on_press)(window, cx);
                    })
                };
                let at = cursor.at(cx);
                let list = floating()
                    .min_w(measure::MENU_MIN)
                    .max_w(measure::MENU_MAX)
                    .p(Gap::Tight.px())
                    .id("items")
                    .role(Role::Menu)
                    // The keys go to the innermost element with the focus.
                    .track_focus(&focus)
                    .aria_label(self.name.clone())
                    .on_key_down({
                        let (cursor, enabled, run) = (cursor.clone(), enabled.clone(), run.clone());
                        move |event, window, cx| {
                            let key = event.keystroke.key.as_str();
                            if let Some(movement) = Move::of(&event.keystroke) {
                                cursor.go(movement, &enabled, window, cx);
                            } else if key == "enter" || key == "space" {
                                run(cursor.at(cx), window, cx);
                            } else {
                                return;
                            }
                            cx.stop_propagation();
                        }
                    })
                    .children(items.iter().enumerate().map(|(i, item)| {
                        let (cursor, run) = (cursor.clone(), run.clone());
                        menu_row(i, item, i == at)
                            .on_hover(move |on, window, cx| {
                                if *on {
                                    cursor.set(i, cx);
                                    window.refresh();
                                }
                            })
                            .on_click(move |_, window, cx| run(i, window, cx))
                    }));
                appear((popup_id.clone(), "in"), div().child(list))
            })
    }
}

fn menu_row(i: usize, item: &MenuItem, here: bool) -> Stateful<Div> {
    let c = ink();
    let color = if item.danger { c.danger } else { c.text };
    bar(Gap::Small)
        .id(i)
        .role(Role::MenuItem)
        .aria_label(item.label.clone())
        .debug_selector(probe("control"))
        .min_h(measure::ROW)
        .pl(Gap::Small.px())
        .pr(Gap::Small.px())
        .rounded(radius::CONTROL)
        .text_color(color)
        .when(item.line_above, |el| {
            el.mt(Gap::Small.px()).child(
                div()
                    .absolute()
                    .top(-Gap::Tight.px())
                    .left_0()
                    .right_0()
                    .h(measure::LINE)
                    .bg(c.line),
            )
        })
        .relative()
        .when(here && !item.disabled, |el| {
            el.aria_active_descendant()
                .bg(if item.danger { c.danger_tint } else { c.hover })
                .child(super::touch::draw_ring(Ring::Inside(radius::CONTROL)))
        })
        .when(item.disabled, |el| el.opacity(scale::DISABLED))
        .when(!item.disabled, |el| el.cursor_pointer())
        .children(item.icon.map(|i| i.draw(false, None)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(Text::ui(item.label.clone()).one_line().inherit()),
        )
        .children(
            item.keys
                .clone()
                .map(|k| div().flex_none().child(Text::meta(k))),
        )
}

type Content = Rc<dyn Fn(Handler, &mut Window, &mut App) -> AnyElement>;

/// A button that opens a small area beside it. Esc or a press outside closes it, and so does the
/// handler that `content` gets.
#[derive(IntoElement)]
pub struct Popover {
    id: ElementId,
    label: SharedString,
    content: Content,
    start_open: bool,
}

impl Popover {
    pub fn new<E: IntoElement>(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        content: impl Fn(Handler, &mut Window, &mut App) -> E + 'static,
    ) -> Popover {
        Popover {
            id: id.into(),
            label: label.into(),
            content: Rc::new(move |close, window, cx| {
                content(close, window, cx).into_any_element()
            }),
            start_open: false,
        }
    }
    /// Open at the first draw, for the gallery.
    #[doc(hidden)]
    pub fn start_open(mut self) -> Popover {
        self.start_open = true;
        self
    }
}

impl RenderOnce for Popover {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let (id, label, content) = (self.id.clone(), self.label, self.content);
        base::Popover::new((self.id.clone(), "popover"))
            .min_w_0()
            .max_w_full()
            .default_open(self.start_open)
            .offset(Gap::Tight.px())
            .trigger_with(move |open, _, _| {
                Opener {
                    id: id.clone(),
                    kind: Trigger::Words,
                    name: label.clone(),
                    open,
                }
                .into_any_element()
            })
            .content(move |_, window, cx| {
                let popover = cx.entity();
                let close =
                    handler(move |window, cx| popover.update(cx, |p, cx| p.dismiss(window, cx)));
                let area = floating()
                    .max_w(measure::MENU_MAX)
                    .p(Gap::Large.px())
                    .gap(Gap::Medium.px())
                    .child(content(close, window, cx));
                appear((self.id.clone(), "in"), div().child(area))
            })
    }
}

/// A question that stops the work: a merge, a delete or a cost. Keep it in the tree with
/// `open` false, so that the focus goes back to where it was.
#[derive(IntoElement)]
pub struct Dialog {
    id: ElementId,
    title: SharedString,
    text: Option<SharedString>,
    children: Vec<AnyElement>,
    actions: Vec<Button>,
    open: bool,
    on_close: Option<Handler>,
}

impl Dialog {
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>, open: bool) -> Dialog {
        Dialog {
            id: id.into(),
            title: title.into(),
            text: None,
            children: Vec::new(),
            actions: Vec::new(),
            open,
            on_close: None,
        }
    }
    /// What happens if the owner says yes.
    pub fn text(mut self, text: impl Into<SharedString>) -> Dialog {
        self.text = Some(text.into());
        self
    }
    /// The main action goes last.
    pub fn action(mut self, button: Button) -> Dialog {
        self.actions.push(button);
        self
    }
    /// Esc, or a press outside. The screen draws the dialog with `open` false after it.
    pub fn on_close(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Dialog {
        self.on_close = Some(handler(f));
        self
    }
}

impl ParentElement for Dialog {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

struct DialogFocus {
    own: FocusHandle,
    before: Option<FocusHandle>,
    open: bool,
}

impl RenderOnce for Dialog {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state((self.id.clone(), "focus"), cx, |_, cx| DialogFocus {
            own: cx.focus_handle(),
            before: None,
            open: false,
        });
        let own = state.read(cx).own.clone();
        if state.read(cx).open != self.open {
            let target = if self.open {
                let before = window.focused(cx);
                state.update(cx, |s, _| s.before = before);
                Some(own.clone())
            } else {
                state.update(cx, |s, _| s.before.take())
            };
            state.update(cx, |s, _| s.open = self.open);
            if let Some(target) = target {
                window.defer(cx, move |window, cx| target.focus(window, cx));
            }
        }
        if !self.open {
            return div().into_any_element();
        }
        let c = ink();
        let on_close = self.on_close;
        let box_ = floating()
            .id("dialog-box")
            // With large text it can be higher than the window.
            .max_h_full()
            .overflow_y_scroll()
            .occlude()
            // `gpui-component` binds Enter to nothing in this context, so a button gets the key.
            .key_context("DialogContent")
            .w(measure::DIALOG)
            .max_w_full()
            .p(Gap::Wide.px())
            .gap(Gap::Large.px())
            .child(
                stack(Gap::Small)
                    .child(Text::heading(self.title.clone()))
                    .children(self.text.clone().map(|t| Text::ui(t).quiet())),
            )
            .children(self.children)
            .child(
                bar(Gap::Small)
                    .flex_wrap()
                    .justify_end()
                    .children(self.actions),
            );
        base::Dialog::new(cx)
            .open(true)
            .focus_handle(own)
            .accessibility_label(self.title)
            .when_some(self.text, |el, t| el.accessibility_description(t))
            .p(Gap::Page.px())
            .backdrop(div().size_full().bg(c.canvas.alpha(scale::SCRIM)))
            .popup(appear(
                (self.id, "in"),
                div().max_w_full().max_h_full().child(box_),
            ))
            // Enter with no button in focus decides nothing.
            .on_ok(|_, _, _| false)
            .on_open_change(move |open, _, window, cx| {
                if !open && let Some(f) = &on_close {
                    f(window, cx);
                }
            })
            .into_any_element()
    }
}
