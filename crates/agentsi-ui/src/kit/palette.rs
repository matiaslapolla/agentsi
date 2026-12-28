use std::rc::Rc;

use gpui_kit::component::input::Escape;
use gpui_kit::component::{IconName, IconNamed as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::cursor::Cursor;
use super::field::Line;
use super::icon::Icon;
use super::scale::{Gap, ink, measure, radius};
use super::select::search_line;
use super::text::Text;
use super::touch::{Ring, appear, bar, draw_ring, floating, probe, stack};
use super::{Choose, Handler, handler};

/// One thing that the palette found.
pub struct Found {
    id: SharedString,
    title: SharedString,
    detail: Option<SharedString>,
    kind: SharedString,
    group: Option<SharedString>,
    stays: bool,
    icon: Option<SharedString>,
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
        let title = title.into();
        Found {
            id: title.clone(),
            title,
            detail: None,
            kind: kind.into(),
            group: None,
            stays: false,
            icon: None,
            keys: None,
            on_run: handler(on_run),
        }
    }
    /// Names it between two searches, when two things can have one title.
    pub fn id(mut self, id: impl Into<SharedString>) -> Found {
        self.id = id.into();
        self
    }
    /// A second line: the words around what was found.
    pub fn detail(mut self, detail: impl Into<SharedString>) -> Found {
        self.detail = Some(detail.into());
        self
    }
    /// The name of its group. The ones of a group come one after the other, and the first one has
    /// the name over it.
    pub fn group(mut self, group: impl Into<SharedString>) -> Found {
        self.group = Some(group.into());
        self
    }
    /// The palette stays open when it runs: "Show all".
    pub fn stays(mut self) -> Found {
        self.stays = true;
        self
    }
    pub fn icon(mut self, icon: Icon) -> Found {
        self.icon = Some(icon.path());
        self
    }
    /// The icon of a command, which the app names.
    pub fn icon_name(mut self, icon: IconName) -> Found {
        self.icon = Some(icon.path());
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
    notes: Vec<SharedString>,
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
            notes: Vec::new(),
            loading: false,
            on_close: handler(on_close),
        }
    }
    /// A line below the results: a part of the search failed, or has more.
    pub fn note(mut self, note: impl Into<SharedString>) -> Palette {
        self.notes.push(note.into());
        self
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
        let ids: Vec<ElementId> = self.found.iter().map(|f| f.id.clone().into()).collect();
        cursor.follow(&ids, cx);
        let at = cursor.at(cx);
        let runs: Vec<(bool, Handler)> = self
            .found
            .iter()
            .map(|f| (f.stays, f.on_run.clone()))
            .collect();
        let close = self.on_close.clone();
        let run: Choose = Rc::new(move |i, window, cx| {
            if let Some((stays, f)) = runs.get(i) {
                if !stays {
                    close(window, cx);
                }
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
        let mut last = None;
        let rows = self.found.into_iter().enumerate().map(|(i, found)| {
            let (cursor, run) = (cursor.clone(), run.clone());
            let here = i == at;
            let heading = found.group.clone().filter(|_| found.group != last);
            last = found.group;
            let row = bar(Gap::Small)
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
                .children(
                    found
                        .icon
                        .map(|i| Icon::draw_path(i, false, Some(c.text_3.into()))),
                )
                .child(
                    stack(Gap::Tight)
                        .gap_0()
                        .flex_1()
                        .child(Text::ui(found.title).one_line())
                        .children(found.detail.map(|d| Text::meta(d).one_line())),
                )
                .child(
                    div()
                        .flex_none()
                        .max_w(relative(0.4))
                        .child(Text::meta(found.kind).one_line()),
                )
                .children(
                    found
                        .keys
                        .map(|k| div().flex_none().child(Text::mono(k).quiet())),
                );
            // The name of a group scrolls with its first row, so the row keeps its place in the
            // list.
            stack(Gap::Tight)
                .gap_0()
                .flex_none()
                .children(heading.map(|name| {
                    div()
                        .id("group")
                        .role(Role::Heading)
                        .aria_label(name.clone())
                        .pl(Gap::Small.px())
                        .pt(Gap::Small.px())
                        .pb(Gap::Tight.px())
                        .child(Text::meta(name))
                }))
                .child(row)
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
                    .max_h(measure::PALETTE_LIST.min(window.viewport_size().height / 2.))
                    .overflow_y_scroll()
                    .track_scroll(&cursor.scroll(cx))
                    .children(rows),
            )
            .children(
                self.notes
                    .into_iter()
                    .chain(line)
                    .map(|l| div().p(Gap::Small.px()).child(Text::meta(l))),
            );
        appear((self.id, "in"), div().max_w_full().child(area))
    }
}
