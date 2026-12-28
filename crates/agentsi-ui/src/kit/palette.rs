use std::rc::Rc;

use gpui_kit::component::input::Escape;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::cursor::Cursor;
use super::field::Line;
use super::icon::Icon;
use super::scale::{Gap, ink, measure, radius};
use super::select::search_line;
use super::text::Text;
use super::touch::{Ring, appear, bar, draw_ring, floating, probe};
use super::{Choose, Handler, handler};

/// One thing that the palette found.
pub struct Found {
    title: SharedString,
    kind: SharedString,
    icon: Option<Icon>,
    keys: Option<SharedString>,
    on_run: Handler,
}

impl Found {
    /// `kind` says what it is: "Conversation", "Command".
    pub fn new(
        title: impl Into<SharedString>,
        kind: impl Into<SharedString>,
        on_run: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Found {
        Found {
            title: title.into(),
            kind: kind.into(),
            icon: None,
            keys: None,
            on_run: handler(on_run),
        }
    }
    pub fn icon(mut self, icon: Icon) -> Found {
        self.icon = Some(icon);
        self
    }
    pub fn keys(mut self, keys: impl Into<SharedString>) -> Found {
        self.keys = Some(keys.into());
        self
    }
}

/// One field that finds things and commands. The screen searches with the text of `query` and
/// gives what it found. The focus belongs in `query`.
#[derive(IntoElement)]
pub struct Palette {
    id: ElementId,
    query: Line,
    found: Vec<Found>,
    loading: bool,
    on_close: Handler,
}

impl Palette {
    pub fn new(
        id: impl Into<ElementId>,
        query: &Line,
        found: impl IntoIterator<Item = Found>,
        on_close: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Palette {
        Palette {
            id: id.into(),
            query: query.clone(),
            found: found.into_iter().collect(),
            loading: false,
            on_close: handler(on_close),
        }
    }
    /// The search runs. The old results stay.
    pub fn loading(mut self, loading: bool) -> Palette {
        self.loading = loading;
        self
    }
}

impl RenderOnce for Palette {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = ink();
        let enabled: Rc<[bool]> = vec![true; self.found.len()].into();
        let cursor = Cursor::of(&self.id, None, &enabled, window, cx);
        cursor.search(self.query.read(cx).value(), cx);
        let at = cursor.at(cx);
        let runs: Vec<Handler> = self.found.iter().map(|f| f.on_run.clone()).collect();
        let close = self.on_close.clone();
        let run: Choose = Rc::new(move |i, window, cx| {
            if let Some(f) = runs.get(i) {
                close(window, cx);
                f(window, cx);
            }
        });
        let text = self.query.read(cx).value();
        let line = if self.loading {
            Some(SharedString::from("Searching\u{2026}"))
        } else if self.found.is_empty() && text.trim().is_empty() {
            Some("Type a name, a word or a command.".into())
        } else if self.found.is_empty() {
            Some(format!("Nothing matches \u{201c}{}\u{201d}.", text.trim()).into())
        } else {
            None
        };
        let (esc, out) = (self.on_close.clone(), self.on_close);
        let rows = self.found.into_iter().enumerate().map(|(i, found)| {
            let (cursor, run) = (cursor.clone(), run.clone());
            let here = i == at;
            bar(Gap::Small)
                .id(i)
                .role(Role::ListBoxOption)
                .aria_label(SharedString::from(format!(
                    "{}, {}",
                    found.title, found.kind
                )))
                .debug_selector(probe("control"))
                .relative()
                .flex_none()
                .min_h(measure::ROW)
                .pl(Gap::Small.px())
                .pr(Gap::Small.px())
                .rounded(radius::CONTROL)
                .cursor_pointer()
                .when(here, |el| {
                    el.aria_active_descendant()
                        .bg(c.hover)
                        .child(draw_ring(Ring::Inside(radius::CONTROL)))
                })
                .on_hover(move |on, window, cx| {
                    if *on {
                        cursor.set(i, cx);
                        window.refresh();
                    }
                })
                .on_click(move |_, window, cx| run(i, window, cx))
                .children(found.icon.map(|i| i.draw(false, Some(c.text_3.into()))))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Text::ui(found.title).one_line()),
                )
                .child(div().flex_none().child(Text::meta(found.kind)))
                .children(
                    found
                        .keys
                        .map(|k| div().flex_none().child(Text::mono(k).quiet())),
                )
        });
        let area = floating()
            .occlude()
            .w(measure::PALETTE)
            .max_w_full()
            .p(Gap::Tight.px())
            .gap(Gap::Tight.px())
            .capture_action(move |_: &Escape, window, cx| {
                esc(window, cx);
                cx.stop_propagation();
            })
            .on_mouse_down_out(move |_, window, cx| out(window, cx))
            .child(search_line(&self.query, &cursor, &enabled, &run))
            .child(
                div()
                    .id("found")
                    .role(Role::ListBox)
                    .aria_label("Results")
                    .flex()
                    .flex_col()
                    .max_h(measure::LIST_MAX_HEIGHT)
                    .overflow_y_scroll()
                    .track_scroll(&cursor.scroll(cx))
                    .children(rows),
            )
            .children(line.map(|l| div().p(Gap::Small.px()).child(Text::meta(l))));
        appear((self.id, "in"), div().max_w_full().child(area))
    }
}
