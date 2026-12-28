//! "Add a project": a project is a folder. The core finds the repos in the usual places, and one
//! press on one of them, or on any folder that the owner chooses, makes the project and opens its
//! first chat.

use agentsi_proto::desk_api::ProductList;
use agentsi_proto::registry_api::{AddParams, RegistryAdd, RegistrySuggest, SuggestResult};
use agentsi_ui::kit::{
    Button, Field, Gap, Icon, Line, Notice, Page, Row, Rows, Section, Text, layout,
};
use gpui_kit::component::input::InputEvent;
use gpui_kit::*;

use super::ScreenSpec;
use super::detail::{self, Fetch};
use super::git::press;
use super::parts::first_screen_ready;
use crate::format;
use crate::model::CoreState;
use crate::nav::Nav;

pub struct AddProjectScreen {
    core: Entity<CoreState>,
    found: Fetch<SuggestResult>,
    path: Option<Line>,
    /// The folder that the core adds now.
    adding: Option<String>,
    /// Why the last folder was not added.
    refused: Option<String>,
    /// The first read runs, so the first show asks nothing.
    fresh: bool,
    focus: FocusHandle,
    _path_events: Option<Subscription>,
}

impl AddProjectScreen {
    pub fn new(core: Entity<CoreState>, cx: &mut Context<Self>) -> Self {
        let mut screen = AddProjectScreen {
            core,
            found: Fetch::default(),
            path: None,
            adding: None,
            refused: None,
            fresh: true,
            focus: cx.focus_handle(),
            _path_events: None,
        };
        screen.reload(cx);
        screen
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    /// No event says that a folder moved or came, so the page reads again when it comes back.
    pub fn show(&mut self, shown: bool, cx: &mut Context<Self>) {
        if shown && !std::mem::take(&mut self.fresh) {
            self.reload(cx);
        }
    }

    /// Looks for the repos again.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let call = self
            .core
            .read(cx)
            .link
            .call::<RegistrySuggest>(&Default::default());
        cx.spawn(async move |this, cx| {
            let result = call.await.map_err(|e| e.said());
            let _ = this.update(cx, |this, cx| this.suggested(result, cx));
        })
        .detach();
    }

    pub fn suggested(&mut self, result: Result<SuggestResult, String>, cx: &mut Context<Self>) {
        self.found.settle(result);
        first_screen_ready();
        cx.notify();
    }

    /// Makes a project of `path` and opens its chat.
    pub fn add(&mut self, path: String, cx: &mut Context<Self>) {
        let path = format::expand_home(path.trim());
        if self.adding.is_some() {
            return;
        }
        if path.is_empty() {
            self.refused = Some("Write the path of a folder first.".into());
            cx.notify();
            return;
        }
        let link = self.core.read(cx).link.clone();
        let call = link.call::<RegistryAdd>(&AddParams { path: path.clone() });
        self.adding = Some(path);
        self.refused = None;
        let core = self.core.clone();
        cx.spawn(async move |this, cx| {
            let result = match call.await {
                Ok(added) => {
                    // The shell opens only a project that it knows.
                    let products = link.call::<ProductList>(&Default::default()).await;
                    products.map(|list| (added.product, list.products))
                }
                Err(e) => Err(e),
            };
            let _ = this.update(cx, |this, cx| {
                this.adding = None;
                match result {
                    Ok((product, products)) => {
                        core.update(cx, |s, cx| s.set_products(products, cx));
                        Nav::open(cx, ScreenSpec::desk(&product));
                        this.reload(cx);
                    }
                    Err(e) => this.refused = Some(e.said()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn choose(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose the folder of the project".into()),
        });
        cx.spawn(async move |this, cx| {
            let answer = chosen.await;
            let _ = this.update(cx, |this, cx| match answer {
                Ok(Ok(Some(paths))) => {
                    if let Some(p) = paths.first() {
                        this.add(p.to_string_lossy().into_owned(), cx);
                    }
                }
                Ok(Err(e)) => {
                    this.refused = Some(format!(
                        "The system did not open its folder window: {e}. Write the path below."
                    ));
                    cx.notify();
                }
                // The owner closed the window.
                _ => {}
            });
        })
        .detach();
    }

    fn path_line(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Line {
        if let Some(line) = &self.path {
            return line.clone();
        }
        let line = agentsi_ui::kit::line("~/code/my-app", window, cx);
        self._path_events = Some(cx.subscribe(&line, |this, line, e: &InputEvent, cx| {
            if let InputEvent::PressEnter { .. } = e {
                let path = line.read(cx).value().to_string();
                this.add(path, cx);
            }
        }));
        self.path = Some(line.clone());
        line
    }

    fn repos(&self, cx: &mut Context<Self>) -> AnyElement {
        let again = press(cx, |this: &mut Self, _, cx| this.reload(cx));
        let Some(found) = self.found.value() else {
            return detail::not_loaded(&self.found, "the repos of this computer", again)
                .inline()
                .into_any_element();
        };
        if found.folders.is_empty() {
            let choose = press(cx, |this: &mut Self, _, cx| this.choose(cx));
            return Notice::empty(
                "no-repos",
                "No other repo is in the usual places.",
                Button::secondary("no-repos-choose", "Choose a folder").on_press(choose),
            )
            .inline()
            .into_any_element();
        }
        let rows = found.folders.iter().enumerate().map(|(i, f)| {
            let path = f.path.clone();
            Row::new(("repo", i), f.name.clone())
                .detail(format::short_home(&f.path))
                .icon(Icon::Folder)
                .loading(self.adding.as_deref() == Some(f.path.as_str()))
                .disabled(self.adding.is_some())
                .on_open(press(cx, move |this: &mut Self, _, cx| {
                    this.add(path.clone(), cx)
                }))
        });
        layout::column(Gap::Small)
            .child(Rows::new("repos", "Repos on this computer").rows(rows))
            .children((!found.complete).then(|| {
                Text::meta("There can be more. Choose the folder when yours is not in the list.")
            }))
            .into_any_element()
    }
}

impl Render for AddProjectScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let line = self.path_line(window, cx);
        let choose = press(cx, |this: &mut Self, _, cx| this.choose(cx));
        let add = press(cx, |this: &mut Self, _, cx| {
            let path = this.path.as_ref().map(|l| l.read(cx).value().to_string());
            this.add(path.unwrap_or_default(), cx);
        });
        let busy = self.adding.is_some();
        let repos = self.repos(cx);
        let again = press(cx, |this: &mut Self, _, cx| this.reload(cx));
        let look = press(cx, |this: &mut Self, _, cx| this.reload(cx));
        let stale = detail::stale(&self.found, &self.core, cx, again);
        detail::frame().child(
            Page::new("add-project")
                .focus(&self.focus)
                .child(
                    layout::column(Gap::Small)
                        .child(Text::title("Add a project"))
                        .child(Text::reading(
                            "A project is a folder on this computer. AgentSI writes nothing in it, and you can chat at once.",
                        )),
                )
                .children(stale)
                .child(
                    layout::form()
                        .child(
                            layout::line(Gap::Small).child(
                                Button::primary("choose-folder", "Choose a folder")
                                    .disabled(busy)
                                    .on_press(choose),
                            ),
                        )
                        .child(
                            Field::line("project-path", "Or write its path", &line)
                                .error(self.refused.clone())
                                .disabled(busy),
                        )
                        .child(
                            layout::line(Gap::Small).child(
                                Button::secondary("add-path", "Add this folder")
                                    .loading(busy)
                                    .on_press(add),
                            ),
                        ),
                )
                .child(Section::new("Repos on this computer")
                        .action(
                            Button::icon("repos-again", Icon::TryAgain, "Look again")
                                .on_press(look),
                        )
                        .child(repos)),
        )
    }
}

#[cfg(test)]
mod tests {
    use agentsi_proto::registry_api::{SuggestResult, SuggestedFolder};
    use gpui::TestAppContext;
    use gpui_kit::component::Root;
    use gpui_kit::{App, AppContext as _};
    use serde_json::json;

    use super::AddProjectScreen;
    use crate::model::test_core::{received, test_core};
    use crate::screens::ScreenKind;

    fn found(names: &[&str]) -> SuggestResult {
        SuggestResult {
            folders: names
                .iter()
                .map(|n| SuggestedFolder {
                    path: format!("/home/ana/code/{n}"),
                    name: (*n).into(),
                })
                .collect(),
            complete: true,
        }
    }

    #[gpui::test]
    fn one_press_adds_a_repo_and_opens_its_chat(cx: &mut TestAppContext) {
        let mut t = test_core(cx);
        let (nav, mut asked) = crate::nav::Nav::channel();
        cx.update(|cx| {
            agentsi_ui::init(cx);
            cx.set_global(nav);
        });
        let link = t.core.read_with(cx, |s, _| s.link.clone());
        let screen = cx.new(|cx| AddProjectScreen::new(t.core.clone(), cx));
        let view = screen.clone();
        // The root gives the Tab key.
        let (_, cx) = cx.add_window_view(|window, cx| Root::new(view, window, cx));
        screen.update(cx, |s, cx| s.suggested(Ok(found(&["lumen", "other"])), cx));
        cx.run_until_parked();
        received(&mut t.sent);
        // The keyboard alone: the button, the path, its button, and then the list.
        cx.simulate_keystrokes("tab tab tab tab tab down enter");
        cx.run_until_parked();
        let sent = received(&mut t.sent);
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert_eq!(sent[0]["method"], "registry.add");
        assert_eq!(sent[0]["params"]["path"], "/home/ana/code/other");
        // A second press while it runs asks nothing.
        screen.update(cx, |s, cx| s.add("/x".into(), cx));
        let reply =
            |id: &serde_json::Value, result| json!({"jsonrpc": "2.0", "id": id, "result": result});
        link.take(&reply(
            &sent[0]["id"],
            json!({"product": "other", "added": true}),
        ));
        cx.run_until_parked();
        let sent = received(&mut t.sent);
        assert_eq!(sent[0]["method"], "product.list");
        link.take(&reply(
            &sent[0]["id"],
            json!({"products": [{"id": "other", "name": "other", "path": "/home/ana/code/other"}]}),
        ));
        cx.run_until_parked();
        let request = asked.try_recv().unwrap();
        assert_eq!(
            (request.kind, request.product.as_str()),
            (ScreenKind::Desk, "other")
        );
        assert!(t.core.read_with(cx, |s, _| s.product("other").is_some()));
    }

    #[gpui::test]
    fn a_folder_that_is_refused_says_why(cx: &mut TestAppContext) {
        let mut t = test_core(cx);
        cx.update(agentsi_ui::init);
        let link = t.core.read_with(cx, |s, _| s.link.clone());
        let core = t.core.clone();
        let (screen, cx) = cx.add_window_view(|_, cx| AddProjectScreen::new(core, cx));
        cx.run_until_parked();
        received(&mut t.sent);
        screen.update(cx, |s, cx| s.add("  ".into(), cx));
        assert!(received(&mut t.sent).is_empty());
        screen.update(cx, |s, cx| s.add("/nope".into(), cx));
        cx.run_until_parked();
        let id = received(&mut t.sent)[0]["id"].clone();
        link.take(
            &json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32000,
            "message": "/nope is not a folder on this computer.",
            "data": {"kind": "invalid", "hint": ""}}}),
        );
        cx.run_until_parked();
        screen.read_with(cx, |s, _| {
            assert!(
                s.refused
                    .as_deref()
                    .unwrap()
                    .contains("/nope is not a folder")
            );
            assert!(s.adding.is_none());
        });
    }

    #[test]
    #[ignore = "writes images"]
    fn shots_of_add_project() {
        let view = |result: Option<Result<SuggestResult, String>>, refused: bool, cx: &mut App| {
            let (core, end) = crate::shots::core(cx);
            let screen = cx.new(|cx| {
                let mut s = AddProjectScreen::new(core, cx);
                if let Some(r) = result {
                    s.suggested(r, cx);
                }
                if refused {
                    s.refused = Some("/home/ana/old is not a folder on this computer.".into());
                }
                s
            });
            (screen.into(), end)
        };
        let some = || {
            let mut r = found(&["lumen", "orchard", "tidepool"]);
            r.folders.push(SuggestedFolder {
                path: "/home/ana/code/clients/northern-region/the-customer-portal-with-the-invoices-and-the-contracts".into(),
                name: "the-customer-portal-with-the-invoices-and-the-contracts".into(),
            });
            r.complete = false;
            r
        };
        crate::shots::take("add-project", |_, cx| view(Some(Ok(some())), false, cx));
        crate::shots::take("add-project-loading", |_, cx| view(None, false, cx));
        crate::shots::take("add-project-empty", |_, cx| {
            view(Some(Ok(found(&[]))), false, cx)
        });
        crate::shots::take("add-project-failed", |_, cx| {
            view(
                Some(Err("The core did not answer in time.".into())),
                true,
                cx,
            )
        });
    }
}
