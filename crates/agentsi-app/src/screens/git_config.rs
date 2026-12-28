//! The editor of the git settings. The git screen shows it in its Config tab
//! with the shared table, the table of the product and the result. The settings screen shows
//! it as the section "Git" with the shared table only.
//!
//! Each save sends one whole table to the core. A key that starts a program (`core.sshCommand`,
//! `credential.helper`, any `alias.*`) asks one Confirm first, because the agents then run that
//! program.

use agentsi_proto::git_api::{
    GitConfigEntry, GitConfigGet, GitConfigGetParams, GitConfigResult, GitConfigSet,
    GitConfigSetParams, starts_program,
};
use agentsi_ui::kit::{self, Badge, Gap, Text, Tone, layout};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::detail::{self, Fetch};
use super::git::press;
use crate::model::CoreState;

/// The table that an action writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Table {
    Shared,
    Product,
}

/// A save that waits for the Confirm of the owner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Save {
    pub table: Table,
    pub entries: Vec<GitConfigEntry>,
    /// The keys that start a program.
    pub programs: Vec<String>,
}

/// The table with `key` set to `value`. A key that git reads the same way replaces the old one.
pub fn with_key(entries: &[GitConfigEntry], key: &str, value: &str) -> Vec<GitConfigEntry> {
    let mut out = without_key(entries, key);
    out.push(GitConfigEntry {
        key: key.into(),
        value: value.into(),
    });
    out
}

pub fn without_key(entries: &[GitConfigEntry], key: &str) -> Vec<GitConfigEntry> {
    entries
        .iter()
        .filter(|e| !e.key.eq_ignore_ascii_case(key))
        .cloned()
        .collect()
}

/// The keys of `new` that start a program and are not in `old` with the same value.
pub fn programs_added(old: &[GitConfigEntry], new: &[GitConfigEntry]) -> Vec<String> {
    new.iter()
        .filter(|e| starts_program(&e.key) && !old.contains(e))
        .map(|e| e.key.clone())
        .collect()
}

/// The words under the editor. A pane keeps the values that it started with.
pub const PANE_NOTE: &str = "A terminal that runs now keeps its old values. A new terminal, story session or meeting gets the new ones.";

struct Form {
    key: Entity<InputState>,
    value: Entity<InputState>,
}

pub struct GitConfigEditor {
    /// The product of the second table, or none for the shared table only.
    product: Option<String>,
    core: Entity<CoreState>,
    data: Fetch<GitConfigResult>,
    form: Option<Form>,
    /// The table that the form adds to.
    target: Table,
    pending: Option<Save>,
    note: Option<String>,
    _inputs: Vec<Subscription>,
}

impl GitConfigEditor {
    pub fn new(product: Option<String>, core: Entity<CoreState>, cx: &mut Context<Self>) -> Self {
        let mut editor = GitConfigEditor {
            product,
            core,
            data: Fetch::default(),
            form: None,
            target: Table::Shared,
            pending: None,
            note: None,
            _inputs: Vec::new(),
        };
        editor.reload(cx);
        editor
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let call = self
            .core
            .read(cx)
            .link
            .call::<GitConfigGet>(&GitConfigGetParams {
                product: self.product.clone(),
            });
        cx.spawn(async move |this, cx| {
            let result = call.await.map_err(|e| e.to_string());
            let _ = this.update(cx, |this, cx| this.loaded(result, cx));
        })
        .detach();
    }

    /// The answer of `git.config.get`.
    pub fn loaded(&mut self, result: Result<GitConfigResult, String>, cx: &mut Context<Self>) {
        self.data.settle(result);
        cx.notify();
    }

    fn table(&self, table: Table) -> Vec<GitConfigEntry> {
        match (self.data.value(), table) {
            (Some(d), Table::Shared) => d.shared.clone(),
            (Some(d), Table::Product) => d.product.clone(),
            _ => Vec::new(),
        }
    }

    /// Asks for the Confirm when a key starts a program, else saves at once.
    pub fn request_save(
        &mut self,
        table: Table,
        entries: Vec<GitConfigEntry>,
        cx: &mut Context<Self>,
    ) {
        self.note = None;
        let programs = programs_added(&self.table(table), &entries);
        let save = Save {
            table,
            entries,
            programs,
        };
        if save.programs.is_empty() {
            self.pending = None;
            self.send(save, cx);
        } else {
            self.pending = Some(save);
            cx.notify();
        }
    }

    pub fn confirm(&mut self, cx: &mut Context<Self>) {
        if let Some(save) = self.pending.take() {
            self.send(save, cx);
        }
    }

    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        self.pending = None;
        cx.notify();
    }

    #[cfg(test)]
    pub fn pending(&self) -> Option<&Save> {
        self.pending.as_ref()
    }

    fn send(&mut self, save: Save, cx: &mut Context<Self>) {
        let product = match save.table {
            Table::Shared => None,
            Table::Product => self.product.clone(),
        };
        let call = self
            .core
            .read(cx)
            .link
            .call::<GitConfigSet>(&GitConfigSetParams {
                product,
                entries: save.entries,
            });
        cx.spawn(async move |this, cx| {
            let result = call.await.map_err(|e| e.to_string());
            let _ = this.update(cx, |this, cx| this.saved(result, cx));
        })
        .detach();
    }

    /// The answer of `git.config.set`.
    pub fn saved(&mut self, result: Result<GitConfigResult, String>, cx: &mut Context<Self>) {
        match result {
            Ok(r) => {
                self.data.settle(Ok(r));
                self.note = None;
            }
            Err(e) => self.note = Some(format!("The git config was not saved: {e}")),
        }
        cx.notify();
    }

    fn remove(&mut self, table: Table, key: &str, cx: &mut Context<Self>) {
        let entries = without_key(&self.table(table), key);
        self.request_save(table, entries, cx);
    }

    fn edit(
        &mut self,
        table: Table,
        entry: &GitConfigEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.target = table;
        if let Some(f) = &self.form {
            let (k, v) = (entry.key.clone(), entry.value.clone());
            f.key.update(cx, |i, cx| i.set_value(k, window, cx));
            f.value.update(cx, |i, cx| i.set_value(v, window, cx));
        }
        cx.notify();
    }

    /// Adds the key and value of the form to the target table.
    pub fn add_from_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((key_input, value_input)) =
            self.form.as_ref().map(|f| (f.key.clone(), f.value.clone()))
        else {
            return;
        };
        let key = key_input.read(cx).value().trim().to_string();
        let value = value_input.read(cx).value().to_string();
        if key.is_empty() {
            self.note = Some("Write the key first, for example user.email.".into());
            cx.notify();
            return;
        }
        let table = if self.product.is_some() {
            self.target
        } else {
            Table::Shared
        };
        let entries = with_key(&self.table(table), &key, &value);
        self.request_save(table, entries, cx);
        key_input.update(cx, |i, cx| i.set_value("", window, cx));
        value_input.update(cx, |i, cx| i.set_value("", window, cx));
    }

    /// Sets the form fields, for the tests.
    #[cfg(test)]
    pub fn fill(&mut self, key: &str, value: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (k, v) = self.form(window, cx);
        k.update(cx, |i, cx| i.set_value(key.to_string(), window, cx));
        v.update(cx, |i, cx| i.set_value(value.to_string(), window, cx));
    }

    fn form(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<InputState>, Entity<InputState>) {
        if let Some(f) = &self.form {
            return (f.key.clone(), f.value.clone());
        }
        let key =
            cx.new(|cx| InputState::new(window, cx).placeholder("Key, for example user.email"));
        let value = cx.new(|cx| InputState::new(window, cx).placeholder("Value"));
        for input in [&key, &value] {
            self._inputs.push(cx.subscribe_in(
                input,
                window,
                |this, _, e: &InputEvent, window, cx| {
                    if let InputEvent::PressEnter { .. } = e {
                        this.add_from_form(window, cx);
                    }
                },
            ));
        }
        self.form = Some(Form {
            key: key.clone(),
            value: value.clone(),
        });
        (key, value)
    }
}

impl GitConfigEditor {
    /// One table: its rows with Edit and Remove.
    fn rows(
        &self,
        id: &'static str,
        table: Table,
        entries: &[GitConfigEntry],
        cx: &mut Context<Self>,
    ) -> Div {
        let col = layout::column(Gap::Tight);
        if entries.is_empty() {
            return col.child(Text::meta("No keys."));
        }
        col.children(entries.iter().enumerate().map(|(i, e)| {
            let (edit, key) = (e.clone(), e.key.clone());
            let shown = if e.value.is_empty() {
                format!("{} = (removed for this project)", e.key)
            } else {
                format!("{} = {}", e.key, e.value)
            };
            layout::column(Gap::Tight).child(Text::mono(shown)).child(
                layout::line(Gap::Small)
                    .items_center()
                    .child(
                        kit::Button::quiet((id, i * 2), "Edit")
                            .small()
                            .on_press(press(cx, move |this: &mut Self, window, cx| {
                                this.edit(table, &edit, window, cx)
                            })),
                    )
                    .child(
                        kit::Button::quiet((id, i * 2 + 1), "Remove")
                            .small()
                            .on_press(press(cx, move |this: &mut Self, _, cx| {
                                this.remove(table, &key, cx)
                            })),
                    )
                    .when(starts_program(&e.key), |el| {
                        el.child(Badge::new("starts a program").tone(Tone::Warn))
                    }),
            )
        }))
    }

    fn confirm_card(&self, cx: &mut Context<Self>) -> Option<Div> {
        let save = self.pending.as_ref()?;
        let lines = save
            .programs
            .iter()
            .map(|k| format!("{k} makes git start a program."))
            .chain(["AgentSI and the agents then run that program in this project.".to_string()]);
        Some(
            layout::column(Gap::Small)
                .child(Text::heading("Save a key that starts a program"))
                .children(lines.map(|l| Text::ui(l).quiet()))
                .child(
                    layout::line(Gap::Small)
                        .child(
                            kit::Button::danger("git-config-confirm", "Confirm")
                                .small()
                                .on_press(press(cx, |this: &mut Self, _, cx| this.confirm(cx))),
                        )
                        .child(
                            kit::Button::secondary("git-config-cancel", "Cancel")
                                .small()
                                .on_press(press(cx, |this: &mut Self, _, cx| this.cancel(cx))),
                        ),
                ),
        )
    }
}

impl Render for GitConfigEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = layout::column(Gap::Large).w_full();
        let again = press(cx, |this: &mut Self, _, cx| this.reload(cx));
        let Some(d) = self.data.value().cloned() else {
            return root.child(detail::not_loaded(&self.data, "the git config", again));
        };
        let stale = detail::stale(&self.data, &self.core, cx, again);
        let (key, value) = self.form(window, cx);
        let two = self.product.is_some();
        let none = d.shared.is_empty() && d.product.is_empty() && d.result.is_empty();
        let tables = if none {
            let first = key.clone();
            let set = kit::Button::secondary("git-config-first", "Set a key").on_press(
                move |window, cx| {
                    first.update(cx, |i, cx| i.focus(window, cx));
                },
            );
            layout::column(Gap::Small).child(detail::empty("No key is set.", set).inline())
        } else {
            layout::column(Gap::Large)
                .child(
                    kit::Section::new("Shared for all projects")
                        .count(d.shared.len())
                        .child(self.rows("git-shared", Table::Shared, &d.shared, cx)),
                )
                .when(two, |el| {
                    el.child(
                        kit::Section::new("Override for this project")
                            .count(d.product.len())
                            .child(self.rows("git-product", Table::Product, &d.product, cx)),
                    )
                    .child(
                        kit::Section::new("Result for this project")
                            .count(d.result.len())
                            .children(d.result.iter().map(|r| {
                                layout::line(Gap::Small)
                                    .items_center()
                                    .child(Text::mono(format!("{} = {}", r.key, r.value)))
                                    .child(Badge::new(r.source.clone()))
                            })),
                    )
                })
        };
        let target = usize::from(self.target == Table::Product);
        let this = cx.weak_entity();
        root.children(stale)
            .child(tables)
            .child(
                layout::column(Gap::Small)
                    .child(kit::Field::line(
                        "git-config-key",
                        "Key, for example user.email",
                        &key,
                    ))
                    .child(kit::Field::line("git-config-value", "Value", &value))
                    .when(two, |el| {
                        el.child(kit::Choice::one_of(
                            "git-config-target",
                            "Save for",
                            ["All projects", "This project"],
                            target,
                            move |i, _, cx| {
                                let _ = this.update(cx, |this, cx| {
                                    this.target = if i == 0 {
                                        Table::Shared
                                    } else {
                                        Table::Product
                                    };
                                    cx.notify();
                                });
                            },
                        ))
                    })
                    .child(
                        layout::line(Gap::Small).child(
                            kit::Button::primary("git-config-add", "Save key")
                                .on_press(press(cx, |this: &mut Self, window, cx| {
                                    this.add_from_form(window, cx)
                                })),
                        ),
                    ),
            )
            .when(two, |el| {
                el.child(Text::meta(
                    "An empty value in the override removes the shared key for this project.",
                ))
            })
            .children(self.confirm_card(cx))
            .when_some(self.note.clone(), |el, n| {
                el.child(
                    div()
                        .debug_selector(|| "git-config-note".into())
                        .child(Text::ui(n).tone(Tone::Danger)),
                )
            })
            .child(Text::meta(format!("{} · {PANE_NOTE}", d.path)))
    }
}

#[cfg(test)]
mod tests {
    use super::{GitConfigEntry, programs_added, with_key, without_key};

    fn e(key: &str, value: &str) -> GitConfigEntry {
        GitConfigEntry {
            key: key.into(),
            value: value.into(),
        }
    }

    #[test]
    fn a_key_replaces_the_old_one_that_git_reads_the_same_way() {
        let t = vec![e("user.name", "A"), e("user.email", "a@x")];
        let got = with_key(&t, "User.Email", "b@x");
        assert_eq!(got, vec![e("user.name", "A"), e("User.Email", "b@x")]);
        assert_eq!(without_key(&got, "user.name"), vec![e("User.Email", "b@x")]);
    }

    #[test]
    fn only_a_new_or_changed_program_key_needs_a_confirm() {
        let old = vec![e("core.sshCommand", "ssh -i k"), e("user.name", "A")];
        // The same table again, and a plain key, need none.
        assert!(programs_added(&old, &old).is_empty());
        assert!(programs_added(&old, &with_key(&old, "user.email", "a@x")).is_empty());
        // A changed value of a program key and a new alias do.
        assert_eq!(
            programs_added(&old, &with_key(&old, "core.sshCommand", "ssh -i other")),
            ["core.sshCommand"]
        );
        assert_eq!(
            programs_added(&old, &with_key(&old, "alias.st", "!sh -c x")),
            ["alias.st"]
        );
        // Removing a program key needs none.
        assert!(programs_added(&old, &without_key(&old, "core.sshCommand")).is_empty());
    }
}

#[cfg(test)]
mod editor_tests {
    use super::{GitConfigEditor, Table};
    use crate::link::Link;
    use crate::model::{CoreState, test_core::received};
    use agentsi_proto::git_api::GitConfigResult;
    use gpui::{AppContext as _, Entity, TestAppContext, VisualTestContext};
    use serde_json::json;
    use std::os::unix::net::UnixStream;
    use std::sync::Arc;

    struct Ui<'a> {
        editor: Entity<GitConfigEditor>,
        sock: UnixStream,
        cx: &'a mut VisualTestContext,
    }

    fn result(shared: serde_json::Value) -> GitConfigResult {
        serde_json::from_value(json!({
            "path": "/c/agentsi/git.toml", "shared": shared, "product": [], "result": [],
        }))
        .unwrap()
    }

    fn ui(cx: &mut TestAppContext) -> Ui<'_> {
        cx.update(agentsi_ui::init);
        let (end, sock) = UnixStream::pair().unwrap();
        sock.set_nonblocking(true).unwrap();
        let core = cx.new(|_| CoreState::new(Arc::new(Link::for_tests(end))));
        let (editor, cx) = cx.add_window_view(|_, cx| GitConfigEditor::new(None, core, cx));
        let mut ui = Ui { editor, sock, cx };
        assert_eq!(ui.sent(), ["git.config.get"]);
        ui.editor
            .update(ui.cx, |e, cx| e.loaded(Ok(result(json!([]))), cx));
        ui.cx.update(|window, cx| window.draw(cx).clear(cx));
        ui
    }

    impl Ui<'_> {
        fn sent(&mut self) -> Vec<String> {
            received(&mut self.sock)
                .iter()
                .map(|r| r["method"].as_str().unwrap_or_default().to_string())
                .collect()
        }

        fn add(&mut self, key: &str, value: &str) {
            let (key, value) = (key.to_string(), value.to_string());
            self.editor.update_in(self.cx, |e, window, cx| {
                e.fill(&key, &value, window, cx);
                e.add_from_form(window, cx);
            });
        }
    }

    #[gpui::test]
    fn a_plain_key_is_saved_at_once(cx: &mut TestAppContext) {
        let mut ui = ui(cx);
        ui.add("user.email", "me@example.invalid");
        let sent = received(&mut ui.sock);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0]["method"], "git.config.set");
        assert_eq!(
            sent[0]["params"],
            json!({"entries": [{"key": "user.email", "value": "me@example.invalid"}]})
        );
        assert!(ui.editor.read_with(ui.cx, |e, _| e.pending().is_none()));
    }

    #[gpui::test]
    fn a_key_that_starts_a_program_asks_one_confirm_and_sends_nothing_before_it(
        cx: &mut TestAppContext,
    ) {
        let mut ui = ui(cx);
        ui.add("core.sshCommand", "ssh -i /k");
        assert_eq!(
            ui.sent(),
            Vec::<String>::new(),
            "nothing is sent before the Confirm"
        );
        ui.editor.read_with(ui.cx, |e, _| {
            let p = e.pending().unwrap();
            assert_eq!(
                (p.table, p.programs.clone()),
                (Table::Shared, vec!["core.sshCommand".to_string()])
            );
        });
        ui.cx.update(|window, cx| window.draw(cx).clear(cx));
        // Cancel drops it. Nothing is sent.
        ui.editor.update(ui.cx, |e, cx| e.cancel(cx));
        assert_eq!(ui.sent(), Vec::<String>::new());
        // Asked again, one Confirm sends it, one time.
        ui.add("core.sshCommand", "ssh -i /k");
        ui.editor.update(ui.cx, |e, cx| e.confirm(cx));
        let sent = received(&mut ui.sock);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0]["method"], "git.config.set");
        assert_eq!(sent[0]["params"]["entries"][0]["key"], "core.sshCommand");
        assert!(ui.editor.read_with(ui.cx, |e, _| e.pending().is_none()));
    }

    #[gpui::test]
    fn a_refused_save_shows_its_error_and_keeps_the_table(cx: &mut TestAppContext) {
        let ui = ui(cx);
        ui.editor.update(ui.cx, |e, cx| {
            e.saved(Err("\"name\" is not a git config key".into()), cx)
        });
        ui.cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(ui.cx.debug_bounds("git-config-note").is_some());
    }
}
