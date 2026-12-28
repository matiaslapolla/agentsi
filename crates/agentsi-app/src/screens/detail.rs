//! What the screens of the Detail panel share: their load states, the frame and the width. A
//! screen here works from a narrow panel to the full center, and does not know where it is.

use std::cell::Cell;
use std::rc::Rc;

use agentsi_ui::kit::{self, CopyButton, Gap, Notice, Scroller, layout};
use gpui_kit::component::text::{TextView, TextViewState};
use gpui_kit::*;

use crate::model::{CoreState, LinkState};

/// What a screen has of the data that it reads: nothing yet, the data, or an error. A reload that
/// fails keeps the old data and marks it as old.
pub struct Fetch<T> {
    value: Option<T>,
    error: Option<String>,
}

impl<T> Default for Fetch<T> {
    fn default() -> Self {
        Fetch {
            value: None,
            error: None,
        }
    }
}

impl<T> Fetch<T> {
    pub fn settle(&mut self, result: Result<T, String>) {
        match result {
            Ok(value) => {
                self.value = Some(value);
                self.error = None;
            }
            Err(e) => self.error = Some(e),
        }
    }

    /// The data, new or old.
    pub fn value(&self) -> Option<&T> {
        self.value.as_ref()
    }

    /// Why the last read failed.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
}

/// The root of a screen: the header, then [`body`] or a notice.
pub fn frame() -> Div {
    layout::fill()
}

/// The part below the header that scrolls, also with the keys.
pub fn body(id: &'static str, name: impl Into<SharedString>, content: Div) -> Div {
    layout::rest().child(Scroller::new(
        id,
        name,
        layout::panel(Gap::Wide).child(content),
    ))
}

/// What a screen shows in place of data that it does not have: it loads, or it failed. `what`
/// names the data: "the tickets".
pub fn not_loaded<T>(
    fetch: &Fetch<T>,
    what: &str,
    retry: impl Fn(&mut Window, &mut App) + 'static,
) -> Notice {
    match fetch.error() {
        Some(why) => Notice::error(
            "not-loaded",
            sentence(what, "did not load"),
            why.to_string(),
            retry,
        ),
        None => Notice::loading("loading", format!("Loading {what}")),
    }
}

/// The line above data that may be old: the last read failed, or the core is gone. `None` when
/// the data is current.
pub fn stale<T>(
    fetch: &Fetch<T>,
    core: &Entity<CoreState>,
    cx: &App,
    retry: impl Fn(&mut Window, &mut App) + 'static,
) -> Option<Notice> {
    fetch.value()?;
    let why = match (&core.read(cx).link_state, fetch.error()) {
        (LinkState::Off(why), _) => why.clone(),
        (_, Some(why)) => why.to_string(),
        _ => return None,
    };
    Some(Notice::error("stale", "This may be out of date", why, retry).inline())
}

fn sentence(what: &str, rest: &str) -> String {
    let mut chars = what.chars();
    let first = chars.next().map(|c| c.to_uppercase().collect::<String>());
    format!("{}{} {rest}", first.unwrap_or_default(), chars.as_str())
}

/// Markdown that the owner can select, with a copy button on each block of code.
pub fn markdown(page: &Entity<TextViewState>) -> impl IntoElement {
    TextView::new(page)
        .selectable(true)
        .code_block_actions(|block, _, _| {
            let code = block.code();
            CopyButton::new(SharedString::from(format!("code:{code}")), code)
        })
}

/// The size that a screen had at its last draw. The screen chooses its layout from it.
#[derive(Clone, Default)]
pub struct Room(Rc<Cell<Size<Pixels>>>);

impl Room {
    /// Whether there is room for a list beside its detail. Before the first draw, yes.
    pub fn side_by_side(&self) -> bool {
        let width = self.0.get().width;
        width.is_zero() || layout::side_by_side(width)
    }

    /// Whether there is room for two lists under a header. Before the first draw, yes.
    pub fn tall(&self) -> bool {
        let height = self.0.get().height;
        height.is_zero() || layout::room_for_lists(height)
    }

    /// An element that measures the area around it. A change that moves the layout draws `view`
    /// again. Put it in a [`frame`].
    pub fn measure(&self, view: EntityId) -> impl IntoElement {
        let room = self.clone();
        canvas(
            move |bounds, window, cx| {
                let before = (room.side_by_side(), room.tall());
                room.0.set(bounds.size);
                if (room.side_by_side(), room.tall()) != before {
                    window.defer(cx, move |_, cx| cx.notify(view));
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full()
    }
}

/// An empty list: one sentence and one button.
pub fn empty(sentence: impl Into<SharedString>, action: kit::Button) -> Notice {
    Notice::empty("empty", sentence, action)
}

#[cfg(test)]
mod tests {
    use super::Fetch;

    #[test]
    fn a_read_that_fails_keeps_the_old_data_and_says_why() {
        let mut fetch: Fetch<u32> = Fetch::default();
        fetch.settle(Err("no core".into()));
        assert_eq!((fetch.value(), fetch.error()), (None, Some("no core")));
        fetch.settle(Ok(1));
        assert_eq!((fetch.value(), fetch.error()), (Some(&1), None));
        fetch.settle(Err("gone".into()));
        assert_eq!((fetch.value(), fetch.error()), (Some(&1), Some("gone")));
    }
}
