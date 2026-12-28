use std::rc::Rc;

use gpui_kit::base;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::icon::Icon;
use super::scale::{self, Gap, ink, measure, radius};
use super::text::Text;
use super::touch::{Ring, Skin, Touch, bar, draw_ring, error_line, probe, stack};

type Change<T> = Rc<dyn Fn(T, &mut Window, &mut App)>;

enum Kind {
    OneOf {
        options: Vec<SharedString>,
        chosen: usize,
        on_choose: Option<Change<usize>>,
    },
    Check(bool, Option<Change<bool>>),
    Switch(bool, Option<Change<bool>>),
}

/// A choice that is always in view: one of 2 to 5 words, a tick, or a switch. For more options,
/// use [`super::Select`].
#[derive(IntoElement)]
pub struct Choice {
    id: ElementId,
    label: SharedString,
    kind: Kind,
    hint: Option<SharedString>,
    error: Option<SharedString>,
    disabled: bool,
}

impl Choice {
    fn of(id: impl Into<ElementId>, label: impl Into<SharedString>, kind: Kind) -> Choice {
        Choice {
            id: id.into(),
            label: label.into(),
            kind,
            hint: None,
            error: None,
            disabled: false,
        }
    }
    /// One of a few words. The arrows move the choice.
    pub fn one_of<S: Into<SharedString>>(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        options: impl IntoIterator<Item = S>,
        chosen: usize,
        on_choose: impl Fn(usize, &mut Window, &mut App) + 'static,
    ) -> Choice {
        let kind = Kind::OneOf {
            options: options.into_iter().map(Into::into).collect(),
            chosen,
            on_choose: Some(Rc::new(on_choose)),
        };
        Choice::of(id, label, kind)
    }
    /// Yes or no, for a form that the owner sends later.
    pub fn check(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        checked: bool,
        on_change: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> Choice {
        Choice::of(id, label, Kind::Check(checked, Some(Rc::new(on_change))))
    }
    /// On or off, for a setting that applies at once.
    pub fn switch(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        on: bool,
        on_change: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> Choice {
        Choice::of(id, label, Kind::Switch(on, Some(Rc::new(on_change))))
    }
    pub fn hint(mut self, hint: impl Into<SharedString>) -> Choice {
        self.hint = Some(hint.into());
        self
    }
    /// Why the choice did not apply. It takes the place of the hint.
    pub fn error(mut self, error: Option<impl Into<SharedString>>) -> Choice {
        self.error = error.map(Into::into);
        self
    }
    pub fn disabled(mut self, disabled: bool) -> Choice {
        self.disabled = disabled;
        self
    }
}

impl RenderOnce for Choice {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let below = match (self.error, self.hint) {
            (Some(e), _) => Some(error_line(e)),
            (None, Some(h)) => Some(bar(Gap::Tight).child(Text::meta(h))),
            _ => None,
        };
        let (id, label, disabled) = (self.id, self.label, self.disabled);
        let control = match self.kind {
            Kind::OneOf {
                options,
                chosen,
                on_choose,
            } => stack(Gap::Tight)
                .child(Text::ui(label.clone()).strong())
                .child(one_of(
                    &id, label, options, chosen, on_choose, disabled, window, cx,
                )),
            Kind::Check(on, f) => check(&id, label, on, f, disabled, window, cx),
            Kind::Switch(on, f) => switch(&id, label, on, f, disabled, window, cx),
        };
        stack(Gap::Tight).child(control).children(below)
    }
}

#[expect(clippy::too_many_arguments, reason = "one call, from the render above")]
fn one_of(
    id: &ElementId,
    label: SharedString,
    options: Vec<SharedString>,
    chosen: usize,
    on_choose: Option<Change<usize>>,
    disabled: bool,
    window: &mut Window,
    cx: &mut App,
) -> base::RadioGroup {
    let c = ink();
    let count = options.len();
    let options: Vec<AnyElement> = options
        .into_iter()
        .enumerate()
        .map(|(i, option)| {
            let on = i == chosen;
            let part: ElementId = (id.clone(), SharedString::from(i.to_string())).into();
            let skin = if on {
                Skin::still(c.selected)
            } else {
                Skin::quiet()
            };
            let ring = Ring::Outside(radius::CONTROL);
            let touch = Touch::new(&part, skin, ring, disabled, window, cx);
            let f = on_choose.clone();
            let radio = base::Radio::new(part)
                .debug_selector(probe("control"))
                .track_focus(&touch.focus)
                .accessibility_label(option.clone())
                .checked(on)
                .disabled(disabled)
                .set_position(i + 1, count)
                .on_change(move |_, _, window, cx| {
                    if let Some(f) = &f {
                        f(i, window, cx);
                    }
                })
                .flex()
                .items_center()
                .justify_center()
                .max_w_full()
                .gap(Gap::Tight.px())
                .min_h(measure::CONTROL_SMALL)
                .pl(Gap::Medium.px())
                .pr(Gap::Medium.px())
                .rounded(radius::CONTROL)
                .border(measure::LINE)
                .border_color(if on { c.accent } else { c.control_border })
                .when(on, |el| el.child(Icon::Check.draw(true, None)))
                .child(
                    Text::ui(option)
                        .one_line()
                        .map(|t| if on { t.strong() } else { t.quiet() }),
                );
            touch.dress(radio).into_any_element()
        })
        .collect();
    base::RadioGroup::new(id.clone())
        .aria_label(label)
        .flex()
        .flex_wrap()
        .gap(Gap::Small.px())
        .children(options)
}

/// A tick or a switch, with its label. The label is a part of what the owner presses.
fn with_label<E>(el: E, label: SharedString, mark: Div) -> E
where
    E: ParentElement + Styled + InteractiveElement,
{
    el.debug_selector(probe("control"))
        .flex()
        .items_center()
        .gap(Gap::Small.px())
        .min_h(measure::CONTROL_SMALL)
        .max_w_full()
        .child(mark)
        .child(Text::ui(label))
}

fn check(
    id: &ElementId,
    label: SharedString,
    on: bool,
    f: Option<Change<bool>>,
    disabled: bool,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let c = ink();
    let skin = if on { Skin::on() } else { Skin::quiet() };
    let touch = Touch::new(
        id,
        skin,
        Ring::Outside(radius::CONTROL),
        disabled,
        window,
        cx,
    );
    let (focus, fill, ring, sense) = touch.apart();
    let mark = div()
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(measure::CHECKBOX)
        .rounded(Gap::Tight.px())
        .border(measure::LINE)
        .border_color(if on { c.accent } else { c.control_border })
        .bg(fill)
        .children(ring.then(|| draw_ring(Ring::Outside(Gap::Tight.px()))))
        .when(on, |el| {
            el.child(Icon::Check.draw(true, Some(c.surface.into())))
        });
    let control = base::Checkbox::new(id.clone())
        .track_focus(&focus)
        .accessibility_label(label.clone())
        .checked(on)
        .disabled(disabled)
        .on_change(move |state, _, window, cx| {
            if let Some(f) = &f {
                f(state == base::CheckboxState::Checked, window, cx);
            }
        });
    div()
        .flex()
        .child(sense.dress(with_label(control, label, mark)))
}

fn switch(
    id: &ElementId,
    label: SharedString,
    on: bool,
    f: Option<Change<bool>>,
    disabled: bool,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let c = ink();
    let skin = if on { Skin::on() } else { Skin::quiet() };
    let touch = Touch::new(id, skin, Ring::Outside(radius::FULL), disabled, window, cx);
    let (focus, fill, ring, sense) = touch.apart();
    let travel = measure::SWITCH_WIDTH
        - measure::SWITCH_THUMB
        - (measure::SWITCH_INSET + measure::LINE) * 2.;
    let x = super::touch::glide(
        id,
        "thumb",
        if on { travel } else { scale::NONE },
        window,
        cx,
    );
    let mark = div()
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .w(measure::SWITCH_WIDTH)
        .h(measure::SWITCH_HEIGHT)
        .p(measure::SWITCH_INSET)
        .rounded(radius::FULL)
        .border(measure::LINE)
        .border_color(if on { c.accent } else { c.control_border })
        .bg(fill)
        .children(ring.then(|| draw_ring(Ring::Outside(radius::FULL))))
        .child(
            div()
                .ml(x)
                .size(measure::SWITCH_THUMB)
                .rounded(radius::FULL)
                .bg(if on { c.surface } else { c.control_border }),
        );
    let control = base::Switch::new(id.clone())
        .track_focus(&focus)
        .accessibility_label(label.clone())
        .checked(on)
        .disabled(disabled)
        .on_change(move |on, _, window, cx| {
            if let Some(f) = &f {
                f(on, window, cx);
            }
        });
    div().flex().child(
        sense.dress(
            with_label(control, label, mark)
                // The word says the state, so the color is not the only sign.
                .child(
                    div()
                        .flex_none()
                        .child(Text::meta(if on { "On" } else { "Off" })),
                ),
        ),
    )
}
