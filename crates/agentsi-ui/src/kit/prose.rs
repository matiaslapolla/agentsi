//! The Markdown of a message, also while a stream adds to it.
//!
//! The renderer lays out and paints all of a text in each frame, also what is out of view. So a
//! text that grows is a row of parts, each with some finished blocks. Only the last part takes
//! new text. A finished part keeps its height, and out of view it is only that height.
//!
//! The parts look and act as one text: see [`Prose::needs_all`] and [`draw`].
use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::base::{TextSelection, TextViewStyle};
use gpui_kit::component::input::{Copy, SelectAll};
use gpui_kit::component::text::{RangeHighlight, TextView, TextViewState};
use gpui_kit::*;

use super::message::agent_text;
use super::prose_cut::{Between, Cut, cut, over};
use super::scale::{Type, ink, measure};
use super::transcript::Place;

/// A part has at least this many bytes, so that a long text is not a lot of parts.
const PART_LEAST: usize = 1024;

pub struct Prose {
    parts: Vec<Part>,
    /// The start of a line that does not say yet if it starts a part. It shows with the next
    /// characters.
    waits: String,
    place: Place,
    laid_out: Rc<Cell<usize>>,
}

struct Part {
    source: String,
    text: Entity<TextViewState>,
    /// The room over it. The first part has none.
    over: Option<Between>,
    height: Rc<Cell<Option<Height>>>,
    _changed: Subscription,
}

/// The height of a part, and what it depends on.
#[derive(Clone, Copy, PartialEq)]
struct Height {
    fit: Fit,
    height: Pixels,
}

#[derive(Clone, Copy, PartialEq)]
struct Fit {
    width: Pixels,
    text: Pixels,
    rem: Pixels,
}

impl Part {
    fn new(over: Option<Between>, cx: &mut Context<Prose>) -> Part {
        let text = cx.new(|cx| TextViewState::markdown("", cx));
        let height = Rc::new(Cell::new(None));
        let old = height.clone();
        // A long text parses in the background, so its height changes after the text came.
        let _changed = cx.observe(&text, move |_, _, cx| {
            old.set(None);
            cx.notify();
        });
        Part {
            source: String::new(),
            text,
            over,
            height,
            _changed,
        }
    }

    fn push(&mut self, more: &str, cx: &mut Context<Prose>) {
        let first = self.source.is_empty();
        self.source.push_str(more);
        self.over = self.over.map(|room| over(room, &self.source));
        self.height.set(None);
        self.text.update(cx, |t, cx| match first {
            // The first text of a part shows in the same frame as the room over it.
            true => t.set_text(more, cx),
            false => t.push_str(more, cx),
        });
    }
}

impl Prose {
    /// A whole text is one part. It shows in the list of `place`.
    pub fn new(text: &str, place: &Place, cx: &mut Context<Prose>) -> Prose {
        let mut part = Part::new(None, cx);
        if !text.is_empty() {
            part.push(text, cx);
        }
        Prose {
            parts: vec![part],
            waits: String::new(),
            place: place.clone(),
            laid_out: Rc::default(),
        }
    }

    /// Adds what a stream sent.
    pub fn push_str(&mut self, more: &str, cx: &mut Context<Prose>) {
        let mut more = std::mem::take(&mut self.waits) + more;
        while let Some(last) = self.parts.last_mut() {
            let here = last.source.len();
            let all = format!("{}{more}", last.source);
            match cut(&all, here.max(PART_LEAST)) {
                Cut::At(at, over) => {
                    if at > here {
                        last.push(&all[here..at], cx);
                    }
                    self.parts.push(Part::new(Some(over), cx));
                    more = all[at..].to_string();
                }
                Cut::Unsure(at) => {
                    if at > here {
                        last.push(&all[here..at], cx);
                    }
                    self.waits = all[at..].to_string();
                    break;
                }
                Cut::None => {
                    if !more.is_empty() {
                        last.push(&more, cx);
                    }
                    break;
                }
            }
        }
        cx.notify();
    }

    /// The whole text. The parts that it starts with stay, so the end of a stream changes nothing
    /// that shows.
    pub fn set_text(&mut self, text: &str, cx: &mut Context<Prose>) {
        self.waits.clear();
        let mut rest = text;
        let same = self.parts.iter().take_while(|p| {
            let after = rest.strip_prefix(p.source.as_str());
            rest = after.unwrap_or(rest);
            after.is_some()
        });
        let same = same.count();
        if same < self.parts.len() {
            self.parts.truncate(same + 1);
            let part = &mut self.parts[same];
            part.source.clear();
            if rest.is_empty() {
                part.push("", cx);
            }
        }
        // In parts again, because a long text would show only after it parsed.
        self.push_str(rest, cx);
        let waits = std::mem::take(&mut self.waits);
        if let Some(last) = self.parts.last_mut()
            && !waits.is_empty()
        {
            last.push(&waits, cx);
        }
        cx.notify();
    }

    /// A long text that is new is not in view yet.
    pub fn is_parsing(&self, cx: &App) -> bool {
        self.parts.iter().any(|p| p.text.read(cx).is_parsing())
    }

    /// What shows, with no Markdown marks.
    pub fn rendered_text(&self, cx: &App) -> String {
        let texts = self.parts.iter().map(|p| p.text.read(cx).rendered_text());
        texts.map(|t| t.as_str().to_string()).collect()
    }

    /// Marks the sentence that the voice speaks. The voice says some things in other words, such
    /// as a path, so a sentence with one has no mark, and the message has its state "Speaking"
    /// anyway.
    pub fn mark_sentence(&mut self, sentence: &str, cx: &mut Context<Prose>) {
        let found = find_sentence(&self.rendered_text(cx), sentence).unwrap_or(0..0);
        let mut from = 0;
        for part in &self.parts {
            part.text.update(cx, |t, cx| {
                let len = t.rendered_text().as_str().len();
                match within(&found, from, len) {
                    Some(here) => {
                        let mark = RangeHighlight::new(here, ink().selected);
                        let _ = t.set_range_highlights([mark], cx);
                    }
                    None => t.clear_range_highlights(cx),
                }
                from += len;
            });
        }
    }

    pub fn clear_mark(&mut self, cx: &mut Context<Prose>) {
        for part in &self.parts {
            part.text.update(cx, |t, cx| t.clear_range_highlights(cx));
        }
    }

    /// The bytes of Markdown that were laid out since the start, for the tests.
    #[doc(hidden)]
    pub fn laid_out(&self) -> usize {
        self.laid_out.get()
    }

    #[doc(hidden)]
    pub fn parts(&self) -> usize {
        self.parts.len()
    }

    /// A selection takes only text that is drawn, Tab goes only to a control that is drawn, and a
    /// screen reader reads only what is drawn.
    fn needs_all(&self, window: &mut Window, cx: &mut App) -> bool {
        self.place.has_keyboard()
            || window.is_a11y_active()
            || TextSelection::has_selection(window, cx)
    }

    /// Ctrl+A in one part selects all of them.
    fn select_all(&self, cx: &mut App) {
        for part in &self.parts {
            part.text.update(cx, |t, cx| t.select_all(cx));
        }
    }

    /// What is selected in the window. The window puts an empty line between two texts, and the
    /// parts are one text.
    fn selected(&self, window: &mut Window, cx: &mut App) -> String {
        let all = TextSelection::selected_text(window, cx);
        let parts = self.parts.iter().map(|p| p.text.read(cx).selected_text());
        let parts: Vec<String> = parts.filter(|t| !t.trim().is_empty()).collect();
        all.replacen(&parts.join("\n"), &parts.concat(), 1)
    }
}

/// The parts of `prose`, one under the other.
pub(super) fn draw(prose: &Entity<Prose>, window: &mut Window, cx: &mut App) -> Div {
    let all = prose.update(cx, |p, cx| p.needs_all(window, cx));
    let this = prose.read(cx);
    let size = Type::READING.size();
    let fit = Fit {
        width: this.place.width(),
        text: size,
        rem: window.rem_size(),
    };
    let blocks = TextViewStyle::default()
        .paragraph_gap()
        .to_pixels(window.rem_size());
    let last = this.parts.len() - 1;
    let mut out = div().w_full();
    for (i, part) in this.parts.iter().enumerate() {
        let over = match part.over {
            None => Pixels::ZERO,
            Some(Between::Blocks) => blocks,
            Some(Between::Heading(level)) => {
                let room = measure::OVER_HEADING[usize::from(level) - 1];
                (size * room).max(blocks)
            }
        };
        out = out.child(PartView {
            text: part.text.clone(),
            bytes: part.source.len(),
            fit,
            height: (i < last).then(|| part.height.clone()),
            // A press on a text puts the focus there, and Shift and a press select from it.
            all: all
                || part
                    .text
                    .read(cx)
                    .focus_handle()
                    .contains_focused(window, cx),
            laid_out: this.laid_out.clone(),
            over,
        });
    }
    if last == 0 {
        return out;
    }
    let (select, copy) = (prose.clone(), prose.clone());
    out.capture_action(move |_: &SelectAll, _, cx| {
        cx.stop_propagation();
        select.update(cx, |p, cx| p.select_all(cx));
    })
    .capture_action(move |_: &Copy, window, cx| {
        let text = copy.update(cx, |p, cx| p.selected(window, cx));
        if !text.trim().is_empty() {
            cx.stop_propagation();
            cx.write_to_clipboard(ClipboardItem::new_string(text.trim().to_string()));
        }
    })
}

/// One part. When its height is known, it is laid out only in view.
struct PartView {
    text: Entity<TextViewState>,
    /// The room over it is a part of the text, so a press there puts the focus in the text.
    over: Pixels,
    bytes: usize,
    fit: Fit,
    /// Where a finished part keeps its height.
    height: Option<Rc<Cell<Option<Height>>>>,
    all: bool,
    laid_out: Rc<Cell<usize>>,
}

impl PartView {
    fn build(&self) -> AnyElement {
        self.laid_out.set(self.laid_out.get() + self.bytes);
        div()
            .w_full()
            .child(agent_text(TextView::new(&self.text).pt(self.over)))
            .into_any_element()
    }

    fn known(&self) -> Option<Pixels> {
        let known = self.height.as_ref()?.get()?;
        (known.fit == self.fit).then_some(known.height)
    }
}

impl Element for PartView {
    type RequestLayoutState = Option<AnyElement>;
    type PrepaintState = Option<AnyElement>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        if let Some(height) = self.known() {
            let mut style = Style::default();
            style.size.width = relative(1.).into();
            style.size.height = height.into();
            style.flex_shrink = 0.;
            return (window.request_layout(style, None, cx), None);
        }
        let mut element = self.build();
        (element.request_layout(window, cx), Some(element))
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        element: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let shows = self.all || bounds.intersects(&window.content_mask().bounds);
        if let Some(mut element) = element.take() {
            if let Some(height) = &self.height {
                height.set(Some(Height {
                    fit: self.fit,
                    height: bounds.size.height,
                }));
            }
            return shows.then(|| {
                element.prepaint(window, cx);
                element
            });
        }
        shows.then(|| {
            let mut element = self.build();
            let room = size(
                AvailableSpace::Definite(bounds.size.width),
                AvailableSpace::MinContent,
            );
            element.layout_as_root(room, window, cx);
            element.prepaint_at(bounds.origin, window, cx);
            element
        })
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        element: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(element) = element {
            element.paint(window, cx);
        }
    }
}

/// What of `found` is in the part of `len` bytes that starts at `from`, from its start.
fn within(found: &Range<usize>, from: usize, len: usize) -> Option<Range<usize>> {
    let here = found.start.max(from)..found.end.min(from + len);
    (!here.is_empty()).then(|| here.start - from..here.end - from)
}

/// Where `sentence` is in `text`. A line that wraps, and more than one space, do not count.
fn find_sentence(text: &str, sentence: &str) -> Option<Range<usize>> {
    let mut words = sentence.split_whitespace();
    let first = words.next()?;
    let rest: Vec<&str> = words.collect();
    text.match_indices(first).find_map(|(start, _)| {
        let mut at = start + first.len();
        for word in &rest {
            let left = &text[at..];
            let gap = left.len() - left.trim_start().len();
            if gap == 0 || !left[gap..].starts_with(word) {
                return None;
            }
            at += gap + word.len();
        }
        Some(start..at)
    })
}

#[cfg(test)]
mod tests {
    use super::{find_sentence, within};

    #[test]
    fn a_mark_goes_to_each_part_that_has_some_of_it() {
        assert_eq!(within(&(4..9), 0, 6), Some(4..6));
        assert_eq!(within(&(4..9), 6, 6), Some(0..3));
        assert_eq!(within(&(4..9), 12, 6), None);
        assert_eq!(within(&(0..0), 0, 6), None);
    }

    #[test]
    fn a_sentence_is_found_over_a_line_end_and_not_when_the_voice_says_other_words() {
        let text = "Two things block it.\nThe queue drops\na job after one failure.";
        let at = |s: &str| find_sentence(text, s).map(|r| &text[r]);
        assert_eq!(
            at("The queue drops a job after one failure."),
            Some("The queue drops\na job after one failure.")
        );
        assert_eq!(at("Two things block it."), Some("Two things block it."));
        assert_eq!(at("The queue drops a file."), None);
        assert_eq!(at(""), None);
    }
}
