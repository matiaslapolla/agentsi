//! The screen columns: the side columns inside a screen whose width the owner drags.
//!
//! A double click on the edge gives the first width again. One width is kept for each screen column, in the
//! global [`ScreenColumns`], and the saved layout saves it.

use std::collections::BTreeMap;

use agentsi_ui::kit::layout;
use gpui_kit::base::InteractiveElementExt as _;
use gpui_kit::component::resizable::{HandleEdge, resize_handle};
use gpui_kit::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ScreenColumn {
    /// The section list of Settings.
    SettingsNav,
    /// The list of the Git screen.
    GitList,
    /// The commit list and the files of a commit, in the Git history view.
    GitHistory,
}

impl ScreenColumn {
    pub const ALL: [ScreenColumn; 3] = [
        ScreenColumn::SettingsNav,
        ScreenColumn::GitList,
        ScreenColumn::GitHistory,
    ];

    /// The key in the field `columns` of the saved layout.
    pub fn key(self) -> &'static str {
        match self {
            ScreenColumn::SettingsNav => "settings-nav",
            ScreenColumn::GitList => "git-list",
            ScreenColumn::GitHistory => "git-history",
        }
    }

    fn from_key(key: &str) -> Option<ScreenColumn> {
        ScreenColumn::ALL.into_iter().find(|c| c.key() == key)
    }

    /// The width before a drag, and the width that a double click on the edge gives.
    pub fn first_width(self) -> Pixels {
        match self {
            ScreenColumn::SettingsNav => layout::places_width(),
            ScreenColumn::GitList | ScreenColumn::GitHistory => layout::list_width(),
        }
    }
}

/// The widths that the owner gave the screen columns. A column that is not here has its first
/// width.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScreenColumns {
    widths: BTreeMap<ScreenColumn, f32>,
}

impl Global for ScreenColumns {}

impl ScreenColumns {
    /// The widths of the saved layout. A key that is not a screen column, or a width that is not
    /// a positive number, is dropped.
    pub fn load(saved: &BTreeMap<String, f32>) -> ScreenColumns {
        let widths = saved
            .iter()
            .filter(|(_, w)| w.is_finite() && **w > 0.)
            .filter_map(|(k, w)| ScreenColumn::from_key(k).map(|c| (c, *w)))
            .collect();
        ScreenColumns { widths }
    }

    pub fn save(&self) -> BTreeMap<String, f32> {
        self.widths
            .iter()
            .map(|(c, w)| (c.key().to_string(), *w))
            .collect()
    }

    /// The width of the column. The element keeps it to a half of its row.
    pub fn width(&self, column: ScreenColumn) -> Pixels {
        let wanted = self
            .widths
            .get(&column)
            .map_or(column.first_width(), |w| (*w).into());
        layout::column_width(wanted, None)
    }

    /// Sets the width from the width of the row. Returns false when it stays. A row too narrow
    /// for the minimum stores the minimum, and the element shows the half of the row.
    pub fn set(&mut self, column: ScreenColumn, wanted: Pixels, row: Pixels) -> bool {
        let width = layout::column_width(wanted, Some(row));
        if self.width(column) == width {
            return false;
        }
        self.widths.insert(column, width.into());
        true
    }

    /// The double click on the edge: back to the first width. Returns false when the column
    /// already has its first width.
    pub fn reset(&mut self, column: ScreenColumn) -> bool {
        self.widths.remove(&column).is_some()
    }
}

/// The drag of the edge of a screen column of the entity `owner`.
#[derive(Clone, Copy)]
pub struct ColumnDrag {
    column: ScreenColumn,
    owner: EntityId,
}

impl Render for ColumnDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

fn change(cx: &mut App, f: impl FnOnce(&mut ScreenColumns) -> bool) {
    let mut next = cx
        .try_global::<ScreenColumns>()
        .cloned()
        .unwrap_or_default();
    if f(&mut next) {
        cx.set_global(next);
    }
}

/// The shown width of `column`.
pub fn width(column: ScreenColumn, cx: &App) -> Pixels {
    cx.try_global::<ScreenColumns>().map_or_else(
        || ScreenColumns::default().width(column),
        |c| c.width(column),
    )
}

/// `content` in a column of the width of `column`, with the handle on its edge. The row that
/// holds the column must have [`on_column_drag`], and the column must touch the row edge on
/// the side away from the handle.
pub fn screen_column<T: 'static>(
    column: ScreenColumn,
    content: impl IntoElement,
    cx: &Context<T>,
) -> Div {
    let owner = cx.entity_id();
    let key = column.key();
    let edge = resize_handle::<ColumnDrag, ColumnDrag>(
        ElementId::Name(format!("column-edge-{key}").into()),
        Axis::Horizontal,
    )
    .inside(HandleEdge::Trailing)
    .debug_selector(move || format!("column-edge:{key}"))
    .on_drag(ColumnDrag { column, owner }, |d, _, _, cx| cx.new(|_| *d))
    .on_double_click(move |_, _, cx| change(cx, |c| c.reset(column)));
    layout::side_column(width(column, cx))
        .debug_selector(move || format!("screen-column:{key}"))
        .child(content)
        .child(edge)
}

/// The listener of the drags of `column` on the row that holds it. The bounds of the row give
/// the new width.
pub fn on_column_drag<E: InteractiveElement, T: 'static>(
    row: E,
    column: ScreenColumn,
    cx: &mut Context<T>,
) -> E {
    let owner = cx.entity_id();
    row.on_drag_move::<ColumnDrag>(move |e, _, cx| {
        let drag = *e.drag(cx);
        if drag.owner != owner || drag.column != column {
            return;
        }
        let wanted = e.event.position.x - e.bounds.left();
        let row = e.bounds.size.width;
        change(cx, |c| c.set(column, wanted, row));
    })
}

/// Draws the entity again when a width changes, also from a drag in another screen.
pub fn observe<T: 'static>(cx: &mut Context<T>) -> Subscription {
    cx.observe_global::<ScreenColumns>(|_, cx| cx.notify())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use agentsi_ui::kit::layout;
    use gpui_kit::{Pixels, px};

    use super::{ScreenColumn, ScreenColumns};

    fn min() -> f32 {
        layout::column_width(px(0.), None).into()
    }

    #[test]
    fn columns_width_starts_at_the_first_width_and_keeps_the_minimum() {
        let c = ScreenColumns::default();
        for column in ScreenColumn::ALL {
            assert_eq!(c.width(column), column.first_width());
        }
        let saved = BTreeMap::from([("git-list".to_string(), 40.)]);
        assert_eq!(
            ScreenColumns::load(&saved).width(ScreenColumn::GitList),
            Pixels::from(min())
        );
    }

    #[test]
    fn columns_set_clamps_to_the_min_and_the_half_of_the_row() {
        let mut c = ScreenColumns::default();
        let col = ScreenColumn::GitList;
        assert!(c.set(col, px(500.), px(1200.)));
        assert_eq!(c.width(col), Pixels::from(500.));
        assert!(
            !c.set(col, px(500.), px(1200.)),
            "the same width changes nothing"
        );
        assert!(c.set(col, px(40.), px(1200.)));
        assert_eq!(c.width(col), Pixels::from(min()));
        assert!(c.set(col, px(1000.), px(1200.)));
        assert_eq!(c.width(col), Pixels::from(600.));
        // A row narrower than two minimums stores the minimum once.
        assert!(c.set(col, px(200.), px(300.)));
        assert!(
            !c.set(col, px(200.), px(300.)),
            "a second move changes nothing"
        );
        assert_eq!(c.save(), BTreeMap::from([(col.key().to_string(), min())]));
    }

    #[test]
    fn columns_reset_gives_the_first_width() {
        let mut c = ScreenColumns::default();
        let col = ScreenColumn::SettingsNav;
        assert!(!c.reset(col), "nothing to reset");
        c.set(col, px(320.), px(1200.));
        assert!(c.reset(col));
        assert_eq!(c.width(col), col.first_width());
        assert!(c.save().is_empty());
    }

    #[test]
    fn columns_load_drops_a_bad_key_and_a_bad_width_and_save_reads_back() {
        let saved = BTreeMap::from([
            ("git-list".to_string(), 300.),
            ("git-history".to_string(), -2.),
            ("settings-nav".to_string(), f32::NAN),
            ("nope".to_string(), 300.),
        ]);
        let c = ScreenColumns::load(&saved);
        assert_eq!(c.save(), BTreeMap::from([("git-list".to_string(), 300.)]));
        assert_eq!(ScreenColumns::load(&c.save()), c);
    }
}

/// A drag and a double click on the edge of each screen column, over the real screens.
#[cfg(test)]
mod screen_tests {
    use std::os::unix::net::UnixStream;
    use std::sync::Arc;

    use gpui::{
        AppContext as _, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point,
        TestAppContext, VisualTestContext,
    };

    use super::ScreenColumn;
    use crate::link::Link;
    use crate::model::CoreState;
    use crate::screens::git::{GitScreen, Tab};
    use crate::screens::settings::SettingsScreen;

    fn draw(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    fn bounds(cx: &mut VisualTestContext, name: String) -> gpui::Bounds<Pixels> {
        let name: &'static str = Box::leak(name.into_boxed_str());
        cx.debug_bounds(name)
            .unwrap_or_else(|| panic!("{name} is drawn"))
    }

    fn width(cx: &mut VisualTestContext, column: ScreenColumn) -> Pixels {
        bounds(cx, format!("screen-column:{}", column.key()))
            .size
            .width
    }

    fn edge(cx: &mut VisualTestContext, column: ScreenColumn) -> Point<Pixels> {
        bounds(cx, format!("column-edge:{}", column.key())).center()
    }

    fn double_click(cx: &mut VisualTestContext, at: Point<Pixels>) {
        for count in [1, 2] {
            cx.simulate_event(MouseDownEvent {
                button: MouseButton::Left,
                position: at,
                modifiers: Modifiers::none(),
                click_count: count,
                first_mouse: false,
            });
            cx.simulate_event(MouseUpEvent {
                button: MouseButton::Left,
                position: at,
                modifiers: Modifiers::none(),
                click_count: count,
            });
        }
        draw(cx);
    }

    /// Drags the edge to 60 px past the first width, then double-clicks it.
    fn drag_and_reset(cx: &mut VisualTestContext, column: ScreenColumn) {
        cx.simulate_resize(gpui::size(Pixels::from(1600.), Pixels::from(900.)));
        draw(cx);
        assert_eq!(width(cx, column), column.first_width());
        let from = edge(cx, column);
        let shown = bounds(cx, format!("screen-column:{}", column.key()));
        let wide = column.first_width() + Pixels::from(60.);
        let x = shown.left() + wide;
        let held = MouseButton::Left;
        cx.simulate_mouse_down(from, held, Modifiers::none());
        cx.simulate_mouse_move(
            Point::new(from.x, from.y + Pixels::from(8.)),
            held,
            Modifiers::none(),
        );
        draw(cx);
        let to = Point::new(x, from.y + Pixels::from(8.));
        cx.simulate_mouse_move(to, held, Modifiers::none());
        draw(cx);
        cx.simulate_mouse_up(to, held, Modifiers::none());
        draw(cx);
        assert_eq!(width(cx, column), wide, "{column:?} follows the drag");
        let at = edge(cx, column);
        double_click(cx, at);
        assert_eq!(width(cx, column), column.first_width(), "{column:?} resets");
    }

    fn core(cx: &mut TestAppContext) -> gpui::Entity<CoreState> {
        cx.update(agentsi_ui::init);
        let (end, other) = UnixStream::pair().unwrap();
        // The other end stays open, so a call of the screen waits and does not fail.
        std::mem::forget(other);
        cx.new(|_| CoreState::new(Arc::new(Link::for_tests(end))))
    }

    #[gpui::test]
    fn the_settings_nav_resizes_and_resets(cx: &mut TestAppContext) {
        let core = core(cx);
        let (_, cx) = cx.add_window_view(|_, cx| SettingsScreen::new(core, cx));
        drag_and_reset(cx, ScreenColumn::SettingsNav);
    }

    #[gpui::test]
    fn the_git_list_and_the_git_history_resize_and_reset(cx: &mut TestAppContext) {
        let core = core(cx);
        let (screen, cx) = cx.add_window_view(|_, cx| GitScreen::new("demo".into(), core, cx));
        let status = serde_json::from_value(serde_json::json!({
            "repo": "/r", "branch": "main", "head": "abc12345", "upstream": null,
            "ahead": 0, "behind": 0, "worktrees": [], "files": [],
        }))
        .unwrap();
        screen.update(cx, |s, cx| s.status_loaded(Ok(status), cx));
        drag_and_reset(cx, ScreenColumn::GitList);
        screen.update(cx, |s, cx| s.set_tab(Tab::History, cx));
        drag_and_reset(cx, ScreenColumn::GitHistory);
    }
}
