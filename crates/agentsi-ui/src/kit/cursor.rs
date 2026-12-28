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
    /// The selected row when the cursor last went to it.
    selected: Option<usize>,
    /// The search text when the list was last drawn.
    query: SharedString,
    focus: FocusHandle,
    scroll: ScrollHandle,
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
        let state = window.use_keyed_state((id.clone(), "cursor"), cx, |_, cx| State {
            at: 0,
            selected: None,
            query: SharedString::default(),
            focus: cx.focus_handle().tab_stop(true),
            scroll: ScrollHandle::new(),
        });
        state.update(cx, |s, _| {
            if s.selected != selected {
                s.selected = selected;
                s.at = selected.unwrap_or(s.at);
            }
            // The list can get shorter, or its row can go off.
            if !enabled.get(s.at).copied().unwrap_or(false) {
                s.at = enabled.iter().position(|e| *e).unwrap_or(0);
            }
        });
        Cursor(state)
    }

    /// Puts the cursor on the first match when the search text changes, and back on the selected
    /// row when it is empty again.
    pub(super) fn search(&self, query: SharedString, cx: &mut App) {
        self.0.update(cx, |s, _| {
            if s.query != query {
                s.at = s.selected.filter(|_| query.is_empty()).unwrap_or(0);
                s.query = query;
                s.scroll.scroll_to_item(s.at);
            }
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

    pub(super) fn set(&self, at: usize, cx: &mut App) {
        self.0.update(cx, |s, cx| {
            if s.at != at {
                s.at = at;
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
