//! The top row: the one row at the top of the window. Sidebar mode shows the app icon and name;
//! top bar mode shows the app icon and the top bar. Both end with the palette hint and the ☰
//! button of the app menu. The ☰ button shows the number of unseen alerts.

use std::sync::{Arc, LazyLock};

use agentsi_ui::style::StyleExt as _;
use agentsi_ui::tokens::{accent, control, radius, size, space, surface, text, weight};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::{IconName, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::actions;
use crate::appearance::Navigation;
use crate::keys;
use crate::panes::{PaneKind, Panes};

/// The icon of the desktop entry. `img` renders an SVG in its own colors.
static APP_ICON: LazyLock<Arc<Image>> = LazyLock::new(|| {
    Arc::new(Image::from_bytes(
        ImageFormat::Svg,
        include_bytes!("../../../packaging/icons/agentsi.svg").to_vec(),
    ))
});

/// What the app menu shows: the open panes, the navigation and the unseen alerts.
pub struct AppMenu {
    pub panes: Panes,
    pub navigation: Navigation,
    pub unseen: usize,
    /// The element that the entries act on: the shell root.
    pub context: FocusHandle,
}

/// The row. `top_bar` is the navigation of top bar mode; without it the row names the app.
pub fn top_row(top_bar: Option<Div>, menu: AppMenu, cx: &App) -> Div {
    div()
        .debug_selector(|| "top-row".into())
        .flex()
        .flex_none()
        .items_center()
        .gap(space(2))
        .w_full()
        .h(control::TOOLBAR_HEIGHT)
        .pad_x(space(4))
        .bg(surface::base())
        .child(img(APP_ICON.clone()).size(control::APP_ICON).flex_none())
        .map(|el| match top_bar {
            Some(bar) => el.child(bar),
            None => el.child(
                div()
                    .flex_1()
                    .text_size(size::md())
                    .font_weight(weight::SEMIBOLD)
                    .text_color(text::primary())
                    .child("AgentSI"),
            ),
        })
        .child(div().flex_none().child(keys::hint(cx, keys::PALETTE)))
        .child(app_menu_button(menu))
}

fn app_menu_button(menu: AppMenu) -> Div {
    let unseen = menu.unseen;
    let menu = std::rc::Rc::new(menu);
    div()
        .relative()
        .flex_none()
        .child(
            Button::new("app-menu")
                .icon(IconName::Menu)
                .small()
                .ghost()
                .tab_stop(false)
                .debug_selector(|| "app-menu".into())
                .tooltip("App menu")
                .dropdown_menu_with_anchor(Anchor::TopRight, move |popup, _, _| {
                    entries(popup, &menu)
                }),
        )
        .when(unseen > 0, |el| {
            el.child(
                div()
                    .debug_selector(move || format!("app-menu-count:{unseen}"))
                    .absolute()
                    .top(px(-2.))
                    .right(px(-2.))
                    .min_w(px(16.))
                    .h(px(16.))
                    .px(px(4.))
                    .rounded(radius::FULL)
                    .bg(accent::base())
                    .text_size(size::xs())
                    .font_weight(weight::SEMIBOLD)
                    .text_color(accent::on())
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(unseen.to_string()),
            )
        })
}

fn pane_action(kind: PaneKind) -> Box<dyn Action> {
    match kind {
        PaneKind::Products => Box::new(actions::ToggleProducts),
        PaneKind::Files => Box::new(actions::ToggleFiles),
        PaneKind::Alerts => Box::new(actions::ShowAlerts),
    }
}

/// The entries of D2 in `agentsi-browser-chrome.md`. The panes come first, in `PaneKind::ALL`
/// order, so a key press in a test picks them by position.
fn entries(popup: PopupMenu, menu: &AppMenu) -> PopupMenu {
    let popup = PaneKind::ALL.into_iter().fold(popup, |p, kind| {
        let label = match kind {
            PaneKind::Alerts if menu.unseen > 0 => format!("{} ({})", kind.name(), menu.unseen),
            _ => kind.name().to_string(),
        };
        p.item(
            PopupMenuItem::new(label)
                .checked(menu.panes.is_open(kind))
                .action(pane_action(kind)),
        )
    });
    let popup = popup
        .separator()
        .menu("New terminal", Box::new(actions::NewTerminal))
        .menu("Settings", Box::new(actions::OpenSettings))
        .menu("Guide", Box::new(actions::OpenGuide))
        .separator();
    let popup = Navigation::ALL.into_iter().fold(popup, |p, nav| {
        p.item(
            PopupMenuItem::new(format!("Terminals in the {}", nav.label()))
                .checked(menu.navigation == nav)
                .on_click(move |_, _, cx| {
                    if let Err(e) = crate::appearance::change(cx, |a| a.navigation = nav) {
                        eprintln!("agentsi: {e}");
                    }
                }),
        )
    });
    popup
        .separator()
        .menu("Quit", Box::new(actions::Quit))
        .action_context(menu.context.clone())
}
