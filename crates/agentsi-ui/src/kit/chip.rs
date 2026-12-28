use gpui_kit::*;

use super::button::Button;
use super::icon::Icon;
use super::scale::{Gap, ink, measure, radius};
use super::text::Text;
use super::touch::{bar, probe};
use super::{Handler, handler};

/// A thing that goes with a message: a file, a ticket, an image. With `on_remove` the owner can
/// take it off.
#[derive(IntoElement)]
pub struct Chip {
    id: ElementId,
    icon: Icon,
    name: SharedString,
    on_remove: Option<Handler>,
}

impl Chip {
    pub fn new(id: impl Into<ElementId>, icon: Icon, name: impl Into<SharedString>) -> Chip {
        Chip {
            id: id.into(),
            icon,
            name: name.into(),
            on_remove: None,
        }
    }
    pub fn on_remove(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Chip {
        self.on_remove = Some(handler(f));
        self
    }
}

impl RenderOnce for Chip {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let c = ink();
        let remove = self.on_remove.map(|f| {
            let name = SharedString::from(format!("Remove {}", self.name));
            Button::icon((self.id.clone(), "remove"), Icon::Close, name)
                .small()
                .on_press_rc(Some(f))
        });
        bar(Gap::Tight)
            .id(self.id)
            .debug_selector(probe("chip"))
            .max_w_full()
            .min_h(measure::CONTROL_SMALL)
            .pl(Gap::Small.px())
            .pr(if remove.is_some() {
                Gap::Tight.px()
            } else {
                Gap::Small.px()
            })
            .rounded(radius::CONTROL)
            .border(measure::LINE)
            .border_color(c.line)
            .child(self.icon.draw(true, Some(c.text_3.into())))
            .child(div().min_w_0().child(Text::ui(self.name).quiet().path()))
            .children(remove)
    }
}
