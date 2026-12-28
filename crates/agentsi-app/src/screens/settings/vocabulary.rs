//! The words that dictation corrects: a term, and how the speech model writes it by mistake. The
//! core keeps the list, and answers each change with the cleaned one.

use agentsi_proto::core_api::Empty;
use agentsi_proto::vocabulary_api::{
    VocabularyEntry, VocabularyGet, VocabularyList, VocabularySet, VocabularySetParams,
};
use agentsi_ui::kit::{self, Gap, layout};
use gpui_kit::component::input::InputEvent;
use gpui_kit::*;

use super::{Load, SettingsScreen, named, problem};

#[derive(Default)]
pub(super) struct VocabState {
    /// The term and its heard forms. The first draw makes the fields.
    lines: Option<(kit::Line, kit::Line)>,
    /// The entry that the form replaces, or none for a new one.
    editing: Option<usize>,
    error: Option<String>,
    /// A list is on its way. The next one starts from its answer, so no word comes back.
    saving: bool,
}

/// The forms in a "heard as" field: separated by commas or lines.
fn parse_heard(text: &str) -> Vec<String> {
    text.split([',', '\n'])
        .map(|h| h.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|h| !h.is_empty())
        .collect()
}

/// The list after the owner adds an entry, or replaces entry `editing`. An entry with the term
/// of another entry (ignoring case) joins that entry, in the core.
fn with_entry(
    entries: &[VocabularyEntry],
    editing: Option<usize>,
    entry: VocabularyEntry,
) -> Vec<VocabularyEntry> {
    let mut out = entries.to_vec();
    match editing.filter(|i| *i < out.len()) {
        Some(i) => out[i] = entry,
        None => out.push(entry),
    }
    out
}

impl SettingsScreen {
    pub(super) fn load_vocabulary(&mut self, cx: &mut Context<Self>) {
        self.ask::<VocabularyGet>(&Empty {}, cx, |this, result, _| this.vocab.settle(result));
    }

    fn vocab_lines(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (kit::Line, kit::Line) {
        if let Some(lines) = &self.vocab_form.lines {
            return lines.clone();
        }
        let term = kit::line("AgentSI", window, cx);
        let heard = kit::line("Agent C, Agent see", window, cx);
        for line in [&term, &heard] {
            self._inputs.push(cx.subscribe_in(
                line,
                window,
                |this, _, e: &InputEvent, window, cx| {
                    if let InputEvent::PressEnter { .. } = e {
                        this.save_word(window, cx);
                    }
                },
            ));
        }
        self.vocab_form.lines = Some((term.clone(), heard.clone()));
        (term, heard)
    }

    /// Sends the whole list to the core.
    fn save_words(
        &mut self,
        entries: Vec<VocabularyEntry>,
        clear: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.vocab_form.error = None;
        self.vocab_form.saving = true;
        cx.notify();
        let call = self
            .core
            .read(cx)
            .link
            .call::<VocabularySet>(&VocabularySetParams { entries });
        cx.spawn_in(window, async move |this, cx| {
            let result = call.await.map_err(|e| super::why(&e));
            let _ = this.update_in(cx, |this, window, cx| {
                this.vocab_form.saving = false;
                match result {
                    Ok(list) => {
                        this.vocab = Load::Ready(list);
                        if clear {
                            this.clear_word(window, cx);
                        }
                    }
                    Err(e) => this.vocab_form.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn clear_word(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.vocab_form.editing = None;
        if let Some((term, heard)) = self.vocab_form.lines.clone() {
            for line in [term, heard] {
                line.update(cx, |l, cx| l.set_value("", window, cx));
            }
        }
        cx.notify();
    }

    fn save_word(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some((term, heard)), Load::Ready(list)) = (&self.vocab_form.lines, &self.vocab) else {
            return;
        };
        if self.vocab_form.saving {
            return;
        }
        let term = term.read(cx).value().trim().to_string();
        if term.is_empty() {
            self.vocab_form.error = Some("Write the word first.".into());
            cx.notify();
            return;
        }
        let heard = parse_heard(heard.read(cx).value().as_ref());
        let entry = VocabularyEntry { term, heard };
        let entries = with_entry(&list.entries, self.vocab_form.editing, entry);
        self.save_words(entries, true, window, cx);
    }

    fn edit_word(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let (Some((term, heard)), Load::Ready(list)) = (self.vocab_form.lines.clone(), &self.vocab)
        else {
            return;
        };
        let Some(entry) = list.entries.get(i).cloned() else {
            return;
        };
        term.update(cx, |l, cx| {
            l.set_value(entry.term, window, cx);
            l.focus(window, cx);
        });
        heard.update(cx, |l, cx| l.set_value(entry.heard.join(", "), window, cx));
        self.vocab_form.editing = Some(i);
        self.vocab_form.error = None;
        cx.notify();
    }

    fn delete_word(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Load::Ready(list) = &self.vocab else {
            return;
        };
        if self.vocab_form.saving {
            return;
        }
        let mut entries = list.entries.clone();
        if i < entries.len() {
            entries.remove(i);
        }
        // A word removed above the one in the form moves the place of the form up by one.
        match self.vocab_form.editing {
            Some(e) if e == i => self.clear_word(window, cx),
            Some(e) if e > i => self.vocab_form.editing = Some(e - 1),
            _ => {}
        }
        self.save_words(entries, false, window, cx);
    }

    pub(super) fn vocabulary_section(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let (term, heard) = self.vocab_lines(window, cx);
        let section = kit::Section::new("Words that dictation corrects");
        let list: &VocabularyList = match &self.vocab {
            Load::Loading => {
                return section.child(kit::Notice::loading("words", "Loading the words").inline());
            }
            Load::Failed(e) => {
                let retry = self.press(cx, |this, _, cx| this.load_vocabulary(cx));
                return section.child(
                    kit::Notice::error("words", "The words did not load", e, retry).inline(),
                );
            }
            Load::Ready(list) => list,
        };
        let editing = self.vocab_form.editing.is_some();
        let save = self.press(cx, |this, window, cx| this.save_word(window, cx));
        let cancel = self.press(cx, |this, window, cx| this.clear_word(window, cx));
        let rows = list.entries.iter().enumerate().map(|(i, e)| {
            let edit = self.press(cx, move |this, window, cx| this.edit_word(i, window, cx));
            let delete = self.press(cx, move |this, window, cx| this.delete_word(i, window, cx));
            let heard = if e.heard.is_empty() {
                "Kept as it is".to_string()
            } else {
                format!("Heard as {}", e.heard.join(", "))
            };
            layout::line(Gap::Medium)
                .justify_between()
                .child(
                    layout::column(Gap::Tight)
                        .child(kit::Text::ui(e.term.clone()).strong())
                        .child(kit::Text::meta(heard)),
                )
                .child(
                    layout::line(Gap::Small)
                        .child(
                            kit::Button::quiet(("word-edit", i), "Edit")
                                .small()
                                .on_press(edit),
                        )
                        .child(named(
                            format!("word-delete:{i}"),
                            kit::Button::quiet(("word-delete", i), "Delete")
                                .disabled(self.vocab_form.saving)
                                .small()
                                .on_press(delete),
                        )),
                )
        });
        section
            .count(list.entries.len())
            .child(
                kit::Text::ui("A speech model writes some names wrong. When it writes one of the wrong forms, AgentSI types your word.").quiet(),
            )
            .child(layout::column(Gap::Medium).children(rows))
            .child(
                layout::form()
                    .child(kit::Field::line("word", "Word", &term))
                    .child(
                        kit::Field::line("heard", "Wrong forms", &heard)
                            .hint("Separate them with commas."),
                    )
                    .children(problem(self.vocab_form.error.clone()))
                    .child(
                        layout::line(Gap::Small)
                            .child(named(
                                "word-save",
                                kit::Button::secondary(
                                    "word-save",
                                    if editing { "Change word" } else { "Add word" },
                                )
                                .on_press(save),
                            ))
                            .children(
                                editing.then(|| {
                                    kit::Button::quiet("word-cancel", "Cancel").on_press(cancel)
                                }),
                            ),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{VocabularyEntry, parse_heard, with_entry};

    #[test]
    fn heard_forms_split_at_commas_and_lines() {
        assert_eq!(
            parse_heard("Agent C,  agent  SI\n, ,Agent see"),
            ["Agent C", "agent SI", "Agent see"]
        );
        assert!(parse_heard(" , \n").is_empty());
    }

    #[test]
    fn the_form_adds_an_entry_or_replaces_the_one_it_edits() {
        let entry = |t: &str| VocabularyEntry {
            term: t.into(),
            heard: vec![],
        };
        let list = [entry("a"), entry("b")];
        assert_eq!(with_entry(&list, None, entry("c")).len(), 3);
        let edited = with_entry(&list, Some(0), entry("z"));
        assert_eq!(edited[0].term, "z");
        assert_eq!(edited.len(), 2);
        // A row that no longer exists adds a new entry.
        assert_eq!(with_entry(&list, Some(9), entry("c")).len(), 3);
    }
}
