//! The git config of every project. A project overrides a key on its git screen, which has its
//! own editor. The rules of a table are in `git_config`.
//!
//! A key that starts a program (`core.sshCommand`, any `alias.*`) asks first, because the agents
//! then run that program.

use agentsi_proto::git_api::{
    GitConfigEntry, GitConfigGet, GitConfigGetParams, GitConfigResult, GitConfigSet,
    GitConfigSetParams, starts_program,
};
use agentsi_ui::kit::{self, Gap, Work, layout};
use gpui_kit::component::input::InputEvent;
use gpui_kit::*;

use super::{Load, SettingsScreen, named, problem, said};
use crate::screens::git_config::{programs_added, with_key, without_key};

#[derive(Default)]
pub(super) struct GitState {
    pub(super) table: Load<Vec<GitConfigEntry>>,
    /// The key and the value of the form. The first draw makes the fields.
    lines: Option<(kit::Line, kit::Line)>,
    /// A table that waits for a yes, with its keys that start a program.
    asks: Option<(Vec<GitConfigEntry>, Vec<String>)>,
    error: Option<String>,
    /// A table is on its way. The next one starts from its answer, so no key comes back.
    saving: bool,
}

impl SettingsScreen {
    pub(super) fn load_git(&mut self, cx: &mut Context<Self>) {
        let shared = GitConfigGetParams { product: None };
        self.ask::<GitConfigGet>(&shared, cx, |this, result, _| {
            this.git.table.settle(result.map(|r| r.shared))
        });
    }

    fn git_lines(&mut self, window: &mut Window, cx: &mut Context<Self>) -> (kit::Line, kit::Line) {
        if let Some(lines) = &self.git.lines {
            return lines.clone();
        }
        let key = kit::line("user.email", window, cx);
        let value = kit::line("you@example.com", window, cx);
        for line in [&key, &value] {
            self._inputs.push(cx.subscribe_in(
                line,
                window,
                |this, _, e: &InputEvent, window, cx| {
                    if let InputEvent::PressEnter { .. } = e {
                        this.add_git_key(window, cx);
                    }
                },
            ));
        }
        self.git.lines = Some((key.clone(), value.clone()));
        (key, value)
    }

    fn add_git_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some((key_line, value_line)), Load::Ready(table)) =
            (self.git.lines.clone(), &self.git.table)
        else {
            return;
        };
        let key = key_line.read(cx).value().trim().to_string();
        if key.is_empty() {
            self.git.error = Some("Write the key first, for example user.email.".into());
            cx.notify();
            return;
        }
        let next = with_key(table, &key, value_line.read(cx).value().as_ref());
        self.save_git(next, window, cx);
    }

    /// Saves the table, or asks first when a key starts a program.
    fn save_git(&mut self, next: Vec<GitConfigEntry>, window: &mut Window, cx: &mut Context<Self>) {
        let Load::Ready(table) = &self.git.table else {
            return;
        };
        if self.git.saving {
            return;
        }
        self.git.error = None;
        let programs = programs_added(table, &next);
        if programs.is_empty() {
            self.send_git(next, window, cx);
        } else {
            self.git.asks = Some((next, programs));
        }
        cx.notify();
    }

    fn send_git(
        &mut self,
        entries: Vec<GitConfigEntry>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.git.asks = None;
        self.git.saving = true;
        let call = self
            .core
            .read(cx)
            .link
            .call::<GitConfigSet>(&GitConfigSetParams {
                product: None,
                entries,
            });
        cx.spawn_in(window, async move |this, cx| {
            let result = call.await.map_err(|e| super::why(&e));
            let _ = this.update_in(cx, |this, window, cx| this.git_saved(result, window, cx));
        })
        .detach();
    }

    /// A refusal keeps the form, so the owner corrects it there.
    pub(super) fn git_saved(
        &mut self,
        result: Result<GitConfigResult, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.git.saving = false;
        match result {
            Ok(r) => {
                // A key that another row removed leaves the form alone.
                let written = self.git.lines.clone().filter(|(key, value)| {
                    let (key, value) = (key.read(cx).value(), value.read(cx).value());
                    r.shared
                        .iter()
                        .any(|e| e.key.eq_ignore_ascii_case(key.trim()) && e.value == value)
                });
                self.git.table = Load::Ready(r.shared);
                if let Some((key, value)) = written {
                    for line in [key, value] {
                        line.update(cx, |l, cx| l.set_value("", window, cx));
                    }
                }
            }
            Err(e) => self.git.error = Some(e),
        }
        cx.notify();
    }

    fn edit_git(&mut self, entry: &GitConfigEntry, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((key, value)) = self.git.lines.clone() {
            key.update(cx, |l, cx| l.set_value(entry.key.clone(), window, cx));
            value.update(cx, |l, cx| {
                l.set_value(entry.value.clone(), window, cx);
                l.focus(window, cx);
            });
        }
    }

    pub(super) fn git_section(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let (key, value) = self.git_lines(window, cx);
        let table = match &self.git.table {
            Load::Loading => {
                return layout::form()
                    .child(kit::Notice::loading("git", "Loading the git config").inline());
            }
            Load::Failed(e) => {
                let retry = self.press(cx, |this, _, cx| this.load_git(cx));
                return layout::form().child(
                    kit::Notice::error("git", "The git config did not load", e, retry).inline(),
                );
            }
            Load::Ready(t) => t,
        };
        let rows: Vec<Div> = table
            .iter()
            .enumerate()
            .map(|(i, e)| {
                let (entry, name) = (e.clone(), e.key.clone());
                let edit = self.press(cx, move |this, window, cx| {
                    this.edit_git(&entry, window, cx)
                });
                let remove = self.press(cx, move |this, window, cx| {
                    if let Load::Ready(t) = &this.git.table {
                        let next = without_key(t, &name);
                        this.save_git(next, window, cx);
                    }
                });
                layout::line(Gap::Medium)
                    .justify_between()
                    .child(
                        layout::column(Gap::Tight)
                            .child(kit::Text::ui(e.key.clone()).strong())
                            .child(kit::Text::mono(e.value.clone()))
                            .children(
                                starts_program(&e.key)
                                    .then(|| kit::Text::meta("git starts this program")),
                            ),
                    )
                    .child(
                        layout::line(Gap::Small)
                            .child(
                                kit::Button::quiet(("git-edit", i), "Edit")
                                    .small()
                                    .on_press(edit),
                            )
                            .child(named(
                                format!("git-remove:{i}"),
                                kit::Button::quiet(("git-remove", i), "Remove")
                                    .disabled(self.git.saving)
                                    .small()
                                    .on_press(remove),
                            )),
                    )
            })
            .collect();
        let none = table
            .is_empty()
            .then(|| kit::Text::ui("AgentSI adds nothing to your own git config now.").quiet());
        let count = table.len();
        let save = self.press(cx, |this, window, cx| this.add_git_key(window, cx));
        layout::column(Gap::Page)
            .child(
                kit::Section::new("For all projects")
                    .count(count)
                    .child(kit::Text::ui("A project can have its own value on its Git screen. AgentSI never changes .git/config or ~/.gitconfig. A terminal that runs now keeps its old values.").quiet())
                    .children(none)
                    .child(layout::column(Gap::Medium).children(rows)),
            )
            .child(
                kit::Section::new("Add or change a key").child(
                    layout::form()
                        .child(kit::Field::line("git-key", "Key", &key))
                        .child(kit::Field::line("git-value", "Value", &value))
                        .children(problem(self.git.error.clone()).map(|p| named("git-error", p)))
                        .children(self.git_question(cx))
                        .child(named(
                            "git-save",
                            kit::Button::secondary("git-save", "Use this key")
                                .loading(self.git.saving)
                                .on_press(save),
                        )),
                ),
            )
    }

    fn git_question(&self, cx: &mut Context<Self>) -> Option<Div> {
        let (_, programs) = self.git.asks.as_ref()?;
        let yes = self.press(cx, |this, window, cx| {
            if let Some((next, _)) = this.git.asks.take() {
                this.send_git(next, window, cx);
            }
        });
        let no = self.press(cx, |this, _, cx| {
            this.git.asks = None;
            cx.notify();
        });
        Some(
            layout::column(Gap::Small)
                .child(said(
                    Work::NeedsYou,
                    format!(
                        "With {}, git starts a program. AgentSI and your agents then run that program in each project.",
                        programs.join(" and ")
                    ),
                ))
                .child(
                    layout::line(Gap::Small)
                        .child(named(
                            "git-yes",
                            kit::Button::danger("git-yes", "Let git start it").on_press(yes),
                        ))
                        .child(named(
                            "git-no",
                            kit::Button::quiet("git-no", "Cancel").on_press(no),
                        )),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use agentsi_proto::git_api::GitConfigResult;
    use gpui::{TestAppContext, VisualTestContext};
    use serde_json::json;

    use crate::screens::settings::Section;
    use crate::screens::settings::tests::support::{Setup, draw, press, sent, setup};

    fn result(shared: serde_json::Value) -> GitConfigResult {
        serde_json::from_value(json!({
            "path": "", "shared": shared, "product": [], "result": []
        }))
        .unwrap()
    }

    fn fill(t: &Setup, cx: &mut VisualTestContext, key: &str, value: &str) {
        let (k, v) = t.screen.read_with(cx, |s, _| s.git.lines.clone().unwrap());
        k.update_in(cx, |l, window, cx| l.set_value(key.to_string(), window, cx));
        v.update_in(cx, |l, window, cx| {
            l.set_value(value.to_string(), window, cx)
        });
    }

    #[gpui::test]
    fn a_plain_key_saves_at_once_and_one_that_starts_a_program_asks_first(cx: &mut TestAppContext) {
        let (mut t, cx) = setup(cx, None);
        t.open(cx, Section::Git);
        t.screen.update(cx, |s, cx| {
            s.git.table.settle(Ok(result(json!([])).shared));
            cx.notify();
        });
        draw(cx);
        sent(&mut t);
        fill(&t, cx, "user.email", "a@example.com");
        press(cx, "git-save");
        let asked = sent(&mut t);
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0]["method"], "git.config.set");
        assert_eq!(
            asked[0]["params"]["entries"],
            json!([{"key": "user.email", "value": "a@example.com"}])
        );
        let now = result(json!([{"key": "user.email", "value": "a@example.com"}]));
        t.screen
            .update_in(cx, |s, window, cx| s.git_saved(Ok(now), window, cx));
        draw(cx);

        fill(&t, cx, "alias.st", "!sh -c x");
        press(cx, "git-save");
        assert!(sent(&mut t).is_empty(), "it asks first");
        press(cx, "git-no");
        assert!(cx.debug_bounds("git-yes").is_none());
        press(cx, "git-save");
        press(cx, "git-yes");
        assert_eq!(sent(&mut t)[0]["params"]["entries"][1]["key"], "alias.st");

        // A refusal shows, and the form keeps what the owner wrote.
        t.screen.update_in(cx, |s, window, cx| {
            s.git_saved(Err("This is a secret.".into()), window, cx)
        });
        draw(cx);
        assert!(cx.debug_bounds("git-error").is_some());
        let key = t.screen.read_with(cx, |s, cx| {
            s.git.lines.as_ref().unwrap().0.read(cx).value().to_string()
        });
        assert_eq!(key, "alias.st");
    }
}
