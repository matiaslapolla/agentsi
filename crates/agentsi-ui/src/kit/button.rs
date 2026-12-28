use gpui_kit::base;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::icon::Icon;
use super::overlay::{Tip, tip_beside};
use super::scale::{Gap, ink, measure, radius};
use super::text::Text;
use super::touch::{Ring, Skin, Touch, natural, probe};
use super::{Handler, handler};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Primary,
    Secondary,
    Quiet,
    Danger,
}

/// An action.
#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    kind: Kind,
    label: SharedString,
    icon: Option<Icon>,
    icon_only: bool,
    small: bool,
    loading: bool,
    disabled: bool,
    keys: Option<SharedString>,
    focus: Option<FocusHandle>,
    on_press: Option<Handler>,
}

impl Button {
    fn of(kind: Kind, id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
        Button {
            id: id.into(),
            kind,
            label: label.into(),
            icon: None,
            icon_only: false,
            small: false,
            loading: false,
            disabled: false,
            keys: None,
            focus: None,
            on_press: None,
        }
    }
    /// The one main action of an area.
    pub fn primary(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
        Button::of(Kind::Primary, id, label)
    }
    /// Another action of the area.
    pub fn secondary(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
        Button::of(Kind::Secondary, id, label)
    }
    /// An action that many rows repeat, or that few people need.
    pub fn quiet(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
        Button::of(Kind::Quiet, id, label)
    }
    /// An action that deletes something.
    pub fn danger(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
        Button::of(Kind::Danger, id, label)
    }
    /// A quiet action with only an icon. `name` shows when the pointer or the focus is on it.
    pub fn icon(id: impl Into<ElementId>, icon: Icon, name: impl Into<SharedString>) -> Button {
        let mut button = Button::quiet(id, name).with_icon(icon);
        button.icon_only = true;
        button
    }
    pub fn with_icon(mut self, icon: Icon) -> Button {
        self.icon = Some(icon);
        self
    }
    pub fn small(mut self) -> Button {
        self.small = true;
        self
    }
    /// The action runs. The button keeps its width and takes no press.
    pub fn loading(mut self, loading: bool) -> Button {
        self.loading = loading;
        self
    }
    pub fn disabled(mut self, disabled: bool) -> Button {
        self.disabled = disabled;
        self
    }
    /// The keys that do the same, for example "Ctrl+N". They show with the name of an icon button.
    pub fn keys(mut self, keys: impl Into<SharedString>) -> Button {
        self.keys = Some(keys.into());
        self
    }
    pub fn on_press(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Button {
        self.on_press = Some(handler(f));
        self
    }
    /// The focus stays when another button with the same handle takes this place.
    pub(super) fn focus(mut self, focus: &FocusHandle) -> Button {
        self.focus = Some(focus.clone());
        self
    }
    pub(super) fn on_press_rc(mut self, f: Option<Handler>) -> Button {
        self.on_press = f;
        self
    }
}

impl RenderOnce for Button {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = ink();
        let (skin, fg, edge) = match self.kind {
            Kind::Primary => (Skin::ink(), c.surface, None),
            Kind::Secondary => (Skin::quiet(), c.text, Some(c.control_border)),
            Kind::Quiet => (Skin::quiet(), c.text_2, None),
            Kind::Danger => (Skin::danger(), c.danger, Some(c.danger)),
        };
        let off = self.disabled || self.loading;
        let touch = Touch::with_focus(
            self.focus,
            &self.id,
            skin,
            Ring::Outside(radius::CONTROL),
            // A loading button keeps its full color: it is not off, it works.
            self.disabled,
            window,
            cx,
        );
        let focused_by_key = touch.shows_focus();
        let height = if self.small {
            measure::CONTROL_SMALL
        } else {
            measure::CONTROL
        };
        let icon = if self.loading {
            Some(Icon::Running)
        } else {
            self.icon
        };
        let name = match &self.keys {
            Some(keys) => SharedString::from(format!("{} ({keys})", self.label)),
            None => self.label.clone(),
        };
        let label = if self.loading {
            SharedString::from(format!("{}, running", self.label))
        } else {
            self.label.clone()
        };
        let on_press = self.on_press;
        let button = base::Button::new(self.id)
            .debug_selector(probe("control"))
            .accessibility_label(label)
            .track_focus(&touch.focus)
            .disabled(self.disabled)
            .min_w_0()
            .max_w_full()
            .gap(Gap::Tight.px())
            .min_h(height)
            .rounded(radius::CONTROL)
            .border(measure::LINE)
            .border_color(edge.map_or(c.line.alpha(0.), Into::into))
            .text_color(fg)
            .map(|el| {
                if self.icon_only {
                    el.min_w(height)
                } else {
                    el.pl(Gap::Medium.px()).pr(Gap::Medium.px())
                }
            })
            .children(icon.map(|i| i.draw(self.small, None)))
            .when(!self.icon_only, |el| {
                el.child(Text::ui(self.label).strong().one_line().inherit())
            })
            .when_some(on_press.filter(|_| !off), |el, f| {
                el.on_click(move |_, window, cx| f(window, cx))
            });
        let button = touch.dress(button);
        if !self.icon_only {
            return natural(button).into_any_element();
        }
        let tip = name.clone();
        let button = button.tooltip(move |_, cx| cx.new(|_| Tip(tip.clone())).into());
        if focused_by_key {
            tip_beside(name, button).into_any_element()
        } else {
            natural(button).flex_none().into_any_element()
        }
    }
}
