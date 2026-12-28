//! The detail: one screen of a project beside the centre. It opens, closes, and keeps its width.

use agentsi_ui::kit;
use gpui_kit::*;

use super::Shell;
use crate::layout::DetailSave;
use crate::model::ProductRef;
use crate::screens::{ScreenKind, ScreenPanel, ScreenSpec};

/// The screens that the way back remembers.
const BACK_MAX: usize = 20;

/// The detail of the window.
pub(super) struct Detail {
    pub screen: Option<Entity<ScreenPanel>>,
    /// The screens before this one, the last one at the end.
    back: Vec<ScreenSpec>,
    pub open: bool,
    /// The detail has the place of the centre.
    pub wide: bool,
    pub width: f32,
}

impl Default for Detail {
    fn default() -> Self {
        Detail {
            screen: None,
            back: Vec::new(),
            open: false,
            wide: false,
            width: kit::Frame::DETAIL,
        }
    }
}

impl Detail {
    /// "What's new" opens one time, so the next start gets the screen before it.
    pub fn save(&self, cx: &App) -> DetailSave {
        let spec = self.screen.as_ref().map(|p| p.read(cx).spec());
        let news = spec.as_ref().is_some_and(|s| s.kind == ScreenKind::News);
        DetailSave {
            open: self.open && !news,
            wide: self.wide,
            width: (self.width != kit::Frame::DETAIL).then_some(self.width),
            screen: if news {
                self.back.last().cloned()
            } else {
                spec
            },
        }
    }
}

/// The screen has its own title, so the line over it names only the project.
fn has_title(kind: ScreenKind) -> bool {
    matches!(
        kind,
        ScreenKind::Git
            | ScreenKind::Tickets
            | ScreenKind::Ticket
            | ScreenKind::Stories
            | ScreenKind::Story
            | ScreenKind::Minutes
            | ScreenKind::Minute
            | ScreenKind::Meeting
            | ScreenKind::Project
            | ScreenKind::Activity
            | ScreenKind::Sessions
            | ScreenKind::Changes
            | ScreenKind::Decisions
            | ScreenKind::Roles
            | ScreenKind::Agent
            | ScreenKind::Agents
    )
}

impl Shell {
    /// Shows `panel` in the detail, and opens the detail.
    pub(super) fn show_detail(&mut self, panel: Entity<ScreenPanel>, cx: &mut Context<Self>) {
        let old = self.detail.screen.replace(panel.clone());
        if let Some(old) = old.filter(|old| *old != panel) {
            old.update(cx, |p, cx| p.set_shown(false, cx));
            let spec = old.read(cx).spec();
            // The way back goes past a screen only one time.
            self.detail.back.retain(|s| *s != spec);
            self.detail.back.push(spec);
            if self.detail.back.len() > BACK_MAX {
                self.detail.back.remove(0);
            }
        }
        self.detail.open = true;
        panel.update(cx, |p, cx| p.set_shown(true, cx));
        self.folded_open = false;
        self.schedule_save(cx);
        cx.notify();
    }

    /// The screen of the detail, while the detail is open.
    pub fn detail_screen(&self) -> Option<&Entity<ScreenPanel>> {
        self.detail.screen.as_ref().filter(|_| self.detail.open)
    }

    /// Closes the detail. After "What's new", the screen that was there before comes back with the
    /// next open.
    pub fn close_detail(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = self.detail_screen().cloned() else {
            return;
        };
        let focused = panel.focus_handle(cx).contains_focused(window, cx);
        self.detail.open = false;
        panel.update(cx, |p, cx| p.set_shown(false, cx));
        if focused {
            self.focus_centre(window, cx);
        }
        if panel.read(cx).kind == ScreenKind::News {
            let before = self.detail.back.pop();
            self.detail.screen = before.map(|spec| self.screen(spec, window, cx));
        }
        self.schedule_save(cx);
        cx.notify();
    }

    /// Opens the detail at its last screen, or closes it. The first time it opens the files of the
    /// active project.
    pub fn toggle_detail(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.detail.open {
            return self.close_detail(window, cx);
        }
        let last = self.detail.screen.as_ref().map(|p| p.read(cx).spec());
        let active = self.core.read(cx).active.clone();
        match last.or(active.map(|p| ScreenSpec::files(&p.id))) {
            Some(spec) => self.show_screen(spec, window, cx),
            None => self.notice("Add a project first.", cx),
        }
    }

    /// The centre comes into view: a detail that covers it goes beside it, or closes.
    pub(super) fn uncover_centre(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.detail.open {
            return;
        }
        if !kit::Frame::has_room(window, self.sidebar_shown(window)) {
            self.close_detail(window, cx);
        } else if self.detail.wide {
            self.widen_detail(cx);
        }
    }

    pub fn widen_detail(&mut self, cx: &mut Context<Self>) {
        if self.detail.open {
            self.detail.wide = !self.detail.wide;
            self.schedule_save(cx);
            cx.notify();
        }
    }

    /// Goes back to the screen before.
    pub fn detail_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(spec) = self.detail.back.pop() else {
            return;
        };
        let left = self.detail.screen.as_ref().map(|p| p.read(cx).spec());
        self.show_screen(spec, window, cx);
        if let Some(left) = left {
            self.detail.back.retain(|s| *s != left);
        }
    }

    pub(super) fn set_detail_width(&mut self, width: f32, cx: &mut Context<Self>) {
        if self.detail.width != width {
            self.detail.width = width;
            self.schedule_save(cx);
            cx.notify();
        }
    }

    /// The owner chose another project: a screen about all of a project shows the same of the new
    /// one. A ticket, a story or minutes stay.
    pub(super) fn follow_product(
        &mut self,
        product: &ProductRef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = self.detail_screen() else {
            return;
        };
        let mut spec = panel.read(cx).spec();
        if spec.arg.is_some() || spec.kind.of_no_product() || spec.product == product.id {
            return;
        }
        spec.product = product.id.clone();
        let panel = self.screen(spec, window, cx);
        self.show_detail(panel, cx);
        // This is no step of the way back.
        self.detail.back.pop();
    }

    pub(super) fn detail_view(&self, room: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let panel = self.detail_screen()?.clone();
        let (kind, arg, product) = {
            let p = panel.read(cx);
            (p.kind, p.arg.clone(), p.product.clone())
        };
        let name = self.core.read(cx).product(&product).map(|p| p.name.clone());
        let mut header = match name {
            Some(name) if has_title(kind) => kit::Header::new(name),
            name => {
                let header = kit::Header::new(kind.title(arg.as_deref()));
                match name {
                    Some(name) => header.meta(name),
                    None => header,
                }
            }
        };
        if !self.detail.back.is_empty() {
            header = header.lead(Self::button(
                "detail-back",
                kit::Icon::Back,
                "Back",
                cx,
                |this, window, cx| this.detail_back(window, cx),
            ));
        }
        let (icon, word) = if self.detail.wide {
            (kit::Icon::Smaller, "Beside the centre")
        } else {
            (kit::Icon::Wider, "In place of the centre")
        };
        if room {
            header = header.action(Self::button(
                "detail-wide",
                icon,
                word,
                cx,
                |this, _, cx| this.widen_detail(cx),
            ));
        }
        let header = header.action(Self::button(
            "detail-close",
            kit::Icon::Close,
            "Close the detail",
            cx,
            |this, window, cx| this.close_detail(window, cx),
        ));
        Some(
            kit::layout::surface()
                .size_full()
                .min_h_0()
                .child(header)
                .child(div().flex_1().min_h_0().w_full().child(panel))
                .into_any_element(),
        )
    }
}
