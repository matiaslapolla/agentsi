//! The name and the language of the owner. The prompts of the agents use both, and the voice
//! speaks the language, so the section "Voice" has the same choice.

use agentsi_proto::agency_api::Owner;
use agentsi_proto::registry_api::{
    OwnerChange, RegistryGet, RegistryResult, RegistryUpdate, RegistryUpdateParams,
};
use agentsi_ui::kit::{self, Gap, layout};
use gpui_kit::*;

use super::{Load, SettingsScreen, named};

/// The languages of the voice. An owner can write any other one.
const LANGUAGES: [&str; 2] = ["English", "Spanish"];

#[derive(Default)]
pub(super) struct YouState {
    owner: Load<Owner>,
    name: Option<kit::Line>,
    other: Option<kit::Line>,
    /// The owner chose "Another", and did not write it yet.
    writes_other: bool,
    /// The fields take the stored values at the next draw, which has the window.
    fill: bool,
}

#[cfg(test)]
impl YouState {
    pub(super) fn name(&self) -> kit::Line {
        self.name.clone().expect("the section drew")
    }
}

/// The place of a stored language in the choice: [`LANGUAGES`], then "Another".
fn place(language: &str) -> usize {
    let language = language.trim().to_lowercase();
    match language.as_str() {
        "english" => 0,
        "spanish" | "español" => 1,
        _ => LANGUAGES.len(),
    }
}

impl SettingsScreen {
    pub(super) fn load_you(&mut self, cx: &mut Context<Self>) {
        self.ask::<RegistryGet>(&Default::default(), cx, |this, result, cx| {
            this.you_loaded(result, cx)
        });
    }

    pub(super) fn you_loaded(
        &mut self,
        result: Result<RegistryResult, String>,
        cx: &mut Context<Self>,
    ) {
        if self.writing {
            return;
        }
        self.you.owner.settle(result.map(|r| r.owner));
        self.you.fill = true;
        cx.notify();
    }

    fn set_owner(&mut self, change: OwnerChange, cx: &mut Context<Self>) {
        let Load::Ready(owner) = &mut self.you.owner else {
            return;
        };
        let control = if change.name.is_some() {
            "name"
        } else {
            "language"
        };
        if let Some(name) = &change.name {
            owner.name.clone_from(name);
        }
        if let Some(language) = &change.language {
            owner.language.clone_from(language);
        }
        let params = RegistryUpdateParams {
            owner: Some(change),
            product: None,
        };
        self.write::<RegistryUpdate>(control, params, cx);
    }

    fn set_name(&mut self, name: String, cx: &mut Context<Self>) {
        match &self.you.owner {
            Load::Ready(o) if o.name != name => {}
            _ => return,
        }
        if name.is_empty() {
            let empty = "A name cannot be empty, so the one before is back.".to_string();
            self.refused.insert("name".into(), empty);
            self.you.fill = true;
            cx.notify();
            return;
        }
        let name = Some(name);
        self.set_owner(
            OwnerChange {
                name,
                language: None,
            },
            cx,
        );
    }

    pub(super) fn set_language(&mut self, language: String, cx: &mut Context<Self>) {
        match &self.you.owner {
            Load::Ready(o) if o.language != language && !language.is_empty() => {}
            _ => return,
        }
        self.you.writes_other = place(&language) == LANGUAGES.len();
        let language = Some(language);
        self.set_owner(
            OwnerChange {
                name: None,
                language,
            },
            cx,
        );
    }

    fn you_lines(&mut self, window: &mut Window, cx: &mut Context<Self>) -> (kit::Line, kit::Line) {
        if self.you.name.is_none() {
            let name = kit::line("Your name", window, cx);
            let other = kit::line("For example, Portuguese", window, cx);
            self.on_text(&name, window, cx, Self::set_name);
            self.on_text(&other, window, cx, Self::set_language);
            (self.you.name, self.you.other) = (Some(name), Some(other));
        }
        let (Some(name), Some(other)) = (self.you.name.clone(), self.you.other.clone()) else {
            unreachable!("made above");
        };
        if let Load::Ready(o) = &self.you.owner
            && std::mem::take(&mut self.you.fill)
        {
            let written = if place(&o.language) == LANGUAGES.len() {
                o.language.clone()
            } else {
                String::new()
            };
            for (line, value) in [(&name, o.name.clone()), (&other, written)] {
                // A field that the owner writes in keeps its text.
                if !line.focus_handle(cx).is_focused(window) {
                    line.update(cx, |l, cx| l.set_value(value, window, cx));
                }
            }
        }
        (name, other)
    }

    /// The choice of the language, for this section and for "Voice".
    pub(super) fn language_choice(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let (_, other) = self.you_lines(window, cx);
        let (language, off) = match &self.you.owner {
            Load::Ready(o) => (o.language.as_str(), false),
            _ => (LANGUAGES[0], true),
        };
        let stored = place(language);
        let now = if self.you.writes_other {
            LANGUAGES.len()
        } else {
            stored
        };
        let choose = self.on(cx, |this, i: usize, _, cx| match LANGUAGES.get(i) {
            Some(language) => {
                this.you.writes_other = false;
                this.set_language(language.to_string(), cx);
                cx.notify();
            }
            None => {
                this.you.writes_other = true;
                cx.notify();
            }
        });
        let refusal = self.refusal("language");
        let writes = now == LANGUAGES.len();
        let mut choice = kit::Choice::one_of(
            "language",
            "Language",
            LANGUAGES.into_iter().chain(["Another"]),
            now,
            choose,
        )
        .disabled(off)
        .hint("Your agents write in it, and the voice speaks it.");
        if !writes {
            choice = choice.error(refusal.clone());
        }
        let part = layout::column(Gap::Medium).child(named("language", choice));
        if !writes {
            return part;
        }
        part.child(
            kit::Field::line("language-other", "Another language", &other)
                .error(refusal)
                .hint("Press Enter to use it. The local voice speaks only English and Spanish."),
        )
    }

    pub(super) fn you_section(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        if let Load::Failed(e) = &self.you.owner {
            let retry = self.press(cx, |this, _, cx| this.load_you(cx));
            return layout::form().child(
                kit::Notice::error("you", "Your name and language did not load", e, retry).inline(),
            );
        }
        let (name, _) = self.you_lines(window, cx);
        layout::form()
            .debug_selector(|| "you-section".into())
            .child(
                kit::Field::line("name", "Name", &name)
                    .loading(matches!(self.you.owner, Load::Loading))
                    .error(self.refusal("name"))
                    .hint("Press Enter or leave the field to use it."),
            )
            .child(self.language_choice(window, cx))
    }
}
