//! The keyboard cursor of each list of the kit: rows, menus, selects and the palette.
use gpui_kit::*;

/// Where a key moves the cursor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Move {
    Previous,
    Next,
    First,
    Last,
}

impl Move {
    pub(super) fn of(key: &Keystroke) -> Option<Move> {
        if key.modifiers.modified() {
            return None;
        }
        match key.key.as_str() {
            "up" => Some(Move::Previous),
            "down" => Some(Move::Next),
            "home" => Some(Move::First),
            "end" => Some(Move::Last),
            _ => None,
        }
    }
}

/// The next index from `at`. It skips what is off and goes round at both ends.
pub(super) fn step(at: usize, movement: Move, enabled: &[bool]) -> usize {
    let n = enabled.len();
    if n == 0 {
        return 0;
    }
    let order: Vec<usize> = match movement {
        Move::Next => (1..=n).map(|d| (at + d) % n).collect(),
        Move::Previous => (1..=n).map(|d| (at + 2 * n - d) % n).collect(),
        Move::First => (0..n).collect(),
        Move::Last => (0..n).rev().collect(),
    };
    order.into_iter().find(|&i| enabled[i]).unwrap_or(at)
}

struct State {
    at: usize,
    /// The row of `at`, and the selected row, of a list whose rows have names.
    here: Option<ElementId>,
    chosen: Option<ElementId>,
    /// The selected row when the cursor last went to it.
    selected: Option<usize>,
    /// The search text when the list was last drawn.
    query: SharedString,
    /// The owner moved the cursor since the search text changed.
    moved: bool,
    focus: FocusHandle,
    scroll: ScrollHandle,
}

impl State {
    /// Moves the cursor off a row that is gone or off.
    fn keep_on(&mut self, enabled: &[bool]) {
        if enabled.get(self.at).copied().unwrap_or(false) {
            return;
        }
        let near = self.at.min(enabled.len());
        let before = enabled[..near].iter().rposition(|on| *on);
        let first = || enabled.iter().position(|on| *on);
        self.at = before.or_else(first).unwrap_or(0);
    }
}

/// The cursor of the list `id`, kept between frames.
#[derive(Clone)]
pub(super) struct Cursor(Entity<State>);

impl Cursor {
    /// The cursor starts on the selected row, and goes there when the selection changes.
    pub(super) fn of(
        id: &ElementId,
        selected: Option<usize>,
        enabled: &[bool],
        window: &mut Window,
        cx: &mut App,
    ) -> Cursor {
        let cursor = Cursor::kept(id, window, cx);
        cursor.0.update(cx, |s, _| {
            if s.selected != selected {
                s.selected = selected;
                s.at = selected.unwrap_or(s.at);
            }
            s.keep_on(enabled);
        });
        cursor
    }

    /// The cursor of a list whose rows come and go. It stays on its row when others come above
    /// it, and goes to the selected row only when another row is selected.
    pub(super) fn of_rows(
        id: &ElementId,
        selected: Option<usize>,
        rows: &[ElementId],
        enabled: &[bool],
        window: &mut Window,
        cx: &mut App,
    ) -> Cursor {
        let cursor = Cursor::kept(id, window, cx);
        cursor.0.update(cx, |s, _| {
            if let Some(here) = &s.here
                && let Some(at) = rows.iter().position(|r| r == here)
            {
                s.at = at;
            }
            let chosen = selected.and_then(|i| rows.get(i)).cloned();
            if s.chosen != chosen {
                s.at = selected.unwrap_or(s.at);
                s.chosen = chosen;
                s.scroll.scroll_to_item(s.at);
            }
            s.keep_on(enabled);
            s.here = rows.get(s.at).cloned();
        });
        cursor
    }

    fn kept(id: &ElementId, window: &mut Window, cx: &mut App) -> Cursor {
        Cursor(
            window.use_keyed_state((id.clone(), "cursor"), cx, |_, cx| State {
                at: 0,
                here: None,
                chosen: None,
                selected: None,
                query: SharedString::default(),
                moved: false,
                focus: cx.focus_handle().tab_stop(true),
                scroll: ScrollHandle::new(),
            }),
        )
    }

    /// Puts the cursor on the first match when the search text changes, and back on the selected
    /// row when it is empty again.
    pub(super) fn search(&self, query: SharedString, cx: &mut App) {
        self.0.update(cx, |s, _| {
            if s.query != query {
                s.at = s.selected.filter(|_| query.is_empty()).unwrap_or(0);
                s.query = query;
                s.moved = false;
                s.scroll.scroll_to_item(s.at);
            }
        });
    }

    /// The cursor of a search whose results come one after the other. It stays on the first one
    /// until the owner moves it, and then on its row.
    pub(super) fn follow(&self, rows: &[ElementId], cx: &mut App) {
        self.0.update(cx, |s, _| {
            if !s.moved {
                s.at = 0;
            } else if let Some(here) = &s.here
                && let Some(at) = rows.iter().position(|r| r == here)
            {
                s.at = at;
            }
            s.here = rows.get(s.at).cloned();
        });
    }

    /// The scroll position of the list. The rows must be its only children.
    pub(super) fn scroll(&self, cx: &App) -> ScrollHandle {
        self.0.read(cx).scroll.clone()
    }

    /// Scrolls the row of the cursor into view at the next draw.
    pub(super) fn reveal(&self, cx: &App) {
        let s = self.0.read(cx);
        s.scroll.scroll_to_item(s.at);
    }

    pub(super) fn at(&self, cx: &App) -> usize {
        self.0.read(cx).at
    }

    pub(super) fn focus(&self, cx: &App) -> FocusHandle {
        self.0.read(cx).focus.clone()
    }

    /// The list takes the focus of `focus`, which its screen keeps.
    pub(super) fn use_focus(&self, focus: FocusHandle, cx: &mut App) {
        self.0.update(cx, |s, _| s.focus = focus.tab_stop(true));
    }

    /// Where a menu of the row of the cursor opens: under its name. The list must track
    /// [`Cursor::scroll`].
    pub(super) fn spot(&self, cx: &App) -> Point<Pixels> {
        let s = self.0.read(cx);
        let row = s.scroll.bounds_for_item(s.at).unwrap_or(s.scroll.bounds());
        let (across, up) = (super::scale::Gap::Page.px(), super::scale::Gap::Tight.px());
        point(row.left() + across, row.bottom() - up)
    }

    pub(super) fn set(&self, at: usize, cx: &mut App) {
        self.0.update(cx, |s, cx| {
            if s.at != at {
                s.at = at;
                s.moved = true;
                s.here = None;
                cx.notify();
            }
        });
    }

    pub(super) fn go(&self, movement: Move, enabled: &[bool], window: &mut Window, cx: &mut App) {
        self.set(step(self.at(cx), movement, enabled), cx);
        self.reveal(cx);
        window.refresh();
    }
}

#[cfg(test)]
mod tests {
    use super::{Move, step};

    #[test]
    fn the_cursor_skips_what_is_off_and_goes_round() {
        let on = [true, false, true, true];
        assert_eq!(step(0, Move::Next, &on), 2);
        assert_eq!(step(3, Move::Next, &on), 0);
        assert_eq!(step(0, Move::Previous, &on), 3);
        assert_eq!(step(2, Move::Previous, &on), 0);
        assert_eq!(step(2, Move::First, &on), 0);
        assert_eq!(step(0, Move::Last, &on), 3);
        assert_eq!(step(0, Move::Next, &[false, false]), 0);
        assert_eq!(step(0, Move::Next, &[]), 0);
    }
}
