//! The downloads of the voice models. The events `models.*` give the progress. The screen draws
//! at most 10 times each second for them.

use std::collections::BTreeMap;
use std::time::Duration;

use agentsi_proto::core_api::Empty;
use agentsi_proto::events::{ModelsDone, ModelsError, ModelsProgress};
use agentsi_proto::models_api::{
    ModelInfo, ModelParams, ModelState, ModelsDelete, ModelsDownload, ModelsList,
};
use agentsi_proto::rpc::Notification;
use agentsi_ui::kit::{self, Gap, Work, layout};
use gpui_kit::*;

use super::{Load, ModelsListResult, SettingsScreen, named, problem};

/// Two downloads at once send up to 20 events each second.
const REDRAW_EVERY: Duration = Duration::from_millis(100);

#[derive(Default)]
pub(super) struct ModelsState {
    pub(super) list: Load<ModelsListResult>,
    /// Why the last call for a model was refused, by its id.
    refused: BTreeMap<String, String>,
    /// The events that arrive while `models.list` runs. They apply to its answer, which may be
    /// older than they are.
    pending: Option<Vec<Notification>>,
    /// The draw that the events since the last draw wait for.
    redraw: Option<Task<()>>,
}

/// Takes one `models.*` event into the list. Returns false when it changed nothing.
fn apply(models: &mut [ModelInfo], n: &Notification) -> bool {
    let (id, state) = if let Some(p) = n.parse::<ModelsProgress>() {
        let state = ModelState::Downloading {
            bytes: p.bytes,
            total: p.total,
            verifying: p.verifying,
        };
        (p.id, state)
    } else if let Some(p) = n.parse::<ModelsDone>() {
        (p.id, ModelState::Downloaded)
    } else if let Some(p) = n.parse::<ModelsError>() {
        (p.id.clone(), ModelState::from(&p))
    } else {
        return false;
    };
    match models.iter_mut().find(|m| m.id == id) {
        Some(m) if m.state != state => {
            m.state = state;
            true
        }
        _ => false,
    }
}

/// `1.2 GB`, `310.4 MB`, `12.0 KB`. Decimal units, as the download sizes of Hugging Face.
pub(super) fn bytes(n: u64) -> String {
    const UNITS: [(u64, &str); 3] = [(1_000_000_000, "GB"), (1_000_000, "MB"), (1_000, "KB")];
    for (unit, name) in UNITS {
        if n >= unit {
            return format!("{:.1} {name}", n as f64 / unit as f64);
        }
    }
    format!("{n} B")
}

/// What the owner uses the model for.
fn purpose(m: &ModelInfo) -> &'static str {
    match m.kind.as_str() {
        "speech-out" => "The local voice needs it.",
        "speech-in" => "Dictation and Talk need it.",
        _ => "",
    }
}

impl SettingsScreen {
    pub(super) fn load_models(&mut self, cx: &mut Context<Self>) {
        self.models.pending.get_or_insert_default();
        self.ask::<ModelsList>(&Empty {}, cx, |this, result, _| {
            this.models.list.settle(result);
            let pending = this.models.pending.take().unwrap_or_default();
            if let Load::Ready(list) = &mut this.models.list {
                for n in &pending {
                    apply(&mut list.models, n);
                }
            }
        });
    }

    pub(super) fn on_model_event(&mut self, n: &Notification, cx: &mut Context<Self>) {
        // A download that ends changes what can play.
        if n.parse::<ModelsDone>().is_some() {
            self.reread(cx);
        }
        if let Some(pending) = &mut self.models.pending {
            pending.push(n.clone());
            return;
        }
        if let Load::Ready(list) = &mut self.models.list
            && apply(&mut list.models, n)
            && self.models.redraw.is_none()
        {
            self.models.redraw = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(REDRAW_EVERY).await;
                let _ = this.update(cx, |this, cx| {
                    this.models.redraw = None;
                    cx.notify();
                });
            }));
        }
    }

    fn download(&mut self, id: String, cx: &mut Context<Self>) {
        self.models.refused.remove(&id);
        let params = ModelParams { id: id.clone() };
        self.ask::<ModelsDownload>(&params, cx, |this, result, cx| match result {
            // The events give the state. The first one comes at once, and it may come before
            // this answer.
            Ok(r) if r.started => {}
            // It runs already, or it is downloaded: the list tells which.
            Ok(_) => this.load_models(cx),
            Err(e) => {
                this.models.refused.insert(id, e);
            }
        });
        cx.notify();
    }

    fn delete_model(&mut self, id: String, cx: &mut Context<Self>) {
        self.models.refused.remove(&id);
        let params = ModelParams { id: id.clone() };
        self.ask::<ModelsDelete>(&params, cx, |this, result, cx| match result {
            Ok(info) => {
                if let Load::Ready(list) = &mut this.models.list
                    && let Some(m) = list.models.iter_mut().find(|m| m.id == id)
                {
                    m.state = info.state;
                }
                this.reread(cx);
            }
            Err(e) => {
                this.models.refused.insert(id, e);
            }
        });
        cx.notify();
    }

    pub(super) fn downloads(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let section = kit::Section::new("Downloads");
        let list = match &self.models.list {
            Load::Loading => {
                return section
                    .child(kit::Notice::loading("models", "Loading the models").inline());
            }
            Load::Failed(e) => {
                let retry = self.press(cx, |this, _, cx| this.load_models(cx));
                return section.child(
                    kit::Notice::error("models", "The models did not load", e, retry).inline(),
                );
            }
            Load::Ready(list) => list,
        };
        section
            .child(
                kit::Text::ui(
                    "The models come from Hugging Face one time. They then work with no network.",
                )
                .quiet(),
            )
            .path("Folder", list.root.clone())
            .child(
                layout::column(Gap::Wide).children(list.models.iter().map(|m| self.model(m, cx))),
            )
    }

    fn model(&self, m: &ModelInfo, cx: &mut Context<Self>) -> Div {
        let (work, word) = match &m.state {
            ModelState::Missing => (Work::Idle, "Not downloaded"),
            ModelState::Partial { .. } => (Work::Idle, "Partly downloaded"),
            ModelState::Downloading { .. } => (Work::Running, "Downloading"),
            ModelState::Downloaded => (Work::Done, "Downloaded"),
            ModelState::Conflict { .. } => (Work::NeedsYou, "Another file is there"),
            ModelState::Error { .. } => (Work::Failed, "Failed"),
        };
        let detail = match &m.state {
            ModelState::Partial { bytes: b } => Some(kit::Text::ui(format!(
                "{} of {} are here. The download continues from there.",
                bytes(*b),
                bytes(m.size)
            ))),
            ModelState::Conflict { message, .. } => Some(kit::Text::ui(format!(
                "{message}. Move that file away, then download again. Delete removes only the files that AgentSI wrote."
            ))),
            _ => None,
        };
        let failed = match &m.state {
            ModelState::Error { message, .. } => Some(message.clone()),
            _ => self.models.refused.get(&m.id).cloned(),
        };
        let progress = match m.state {
            ModelState::Downloading {
                bytes: b,
                total,
                verifying,
            } => Some(kit::Progress::new(
                if verifying {
                    "Checks the file"
                } else {
                    "Downloads"
                },
                b,
                total,
                format!("{} of {}", bytes(b), bytes(total)),
            )),
            _ => None,
        };
        let get = match m.state {
            ModelState::Missing => Some("Download"),
            ModelState::Partial { .. } => Some("Continue"),
            ModelState::Error { .. } | ModelState::Conflict { .. } => Some("Try again"),
            _ => None,
        };
        let can_delete = !matches!(
            m.state,
            ModelState::Missing | ModelState::Downloading { .. }
        );
        let button = |what: &str, id: &str| SharedString::from(format!("model-{what}-{id}"));
        let mut actions = layout::line(Gap::Small);
        if let Some(label) = get {
            let id = m.id.clone();
            let name = button("get", &m.id);
            let press = self.press(cx, move |this, _, cx| this.download(id.clone(), cx));
            let main = if m.state == ModelState::Missing {
                kit::Button::primary(name.clone(), label)
            } else {
                kit::Button::secondary(name.clone(), label)
            };
            actions = actions.child(named(name, main.on_press(press)));
        }
        if can_delete {
            let id = m.id.clone();
            let name = button("delete", &m.id);
            let press = self.press(cx, move |this, _, cx| this.delete_model(id.clone(), cx));
            actions = actions.child(named(
                name.clone(),
                kit::Button::quiet(name, format!("Delete {}", m.name)).on_press(press),
            ));
        }
        layout::column(Gap::Small)
            .child(
                layout::line(Gap::Medium)
                    .child(kit::Text::ui(m.name.clone()).strong())
                    .child(kit::Status::word(work).text(word)),
            )
            .child(
                kit::Text::ui(
                    format!("{} {}", purpose(m), m.description)
                        .trim()
                        .to_string(),
                )
                .quiet(),
            )
            .child(kit::Text::meta(format!("{}, {}", bytes(m.size), m.license)))
            .children(progress)
            .children(detail)
            .children(problem(failed))
            .child(actions)
    }
}

#[cfg(test)]
mod tests {
    use super::{ModelInfo, ModelState, Notification, apply, bytes};
    use serde_json::json;

    fn model(id: &str) -> ModelInfo {
        ModelInfo {
            id: id.into(),
            name: id.into(),
            kind: "speech-out".into(),
            license: "Apache-2.0".into(),
            description: String::new(),
            size: 100,
            state: ModelState::Missing,
        }
    }

    fn note(method: &str, params: serde_json::Value) -> Notification {
        serde_json::from_value(json!({"jsonrpc": "2.0", "method": method, "params": params}))
            .unwrap()
    }

    #[test]
    fn a_hash_error_event_puts_the_error_of_the_core_in_its_row() {
        let mut rows = [model("kokoro"), model("other")];
        let message = "`a.onnx` failed the SHA-256 check (expected 1, got 2) and was deleted";
        assert!(apply(
            &mut rows,
            &note(
                "models.error",
                json!({"id": "kokoro", "error": "hash_mismatch", "message": message})
            )
        ));
        assert_eq!(
            rows[0].state,
            ModelState::Error {
                error: "hash_mismatch".into(),
                message: message.into()
            }
        );
        assert_eq!(rows[1].state, ModelState::Missing);
    }

    #[test]
    fn progress_done_and_conflict_events_change_the_row() {
        let mut rows = [model("kokoro")];
        let progress = note(
            "models.progress",
            json!({"id": "kokoro", "bytes": 40, "total": 100, "verifying": false}),
        );
        assert!(apply(&mut rows, &progress));
        assert!(
            !apply(&mut rows, &progress),
            "the same event changes nothing"
        );
        assert!(matches!(
            rows[0].state,
            ModelState::Downloading { bytes: 40, .. }
        ));
        assert!(apply(
            &mut rows,
            &note("models.done", json!({"id": "kokoro"}))
        ));
        assert_eq!(rows[0].state, ModelState::Downloaded);
        let conflict = note(
            "models.error",
            json!({"id": "kokoro", "error": "conflict", "message": "m", "file": "a.onnx"}),
        );
        assert!(apply(&mut rows, &conflict));
        assert!(matches!(&rows[0].state, ModelState::Conflict { file, .. } if file == "a.onnx"));
        // Another event or another model changes nothing.
        assert!(!apply(
            &mut rows,
            &note("terminal.title", json!({"id": "t1", "title": "x"}))
        ));
        assert!(!apply(
            &mut rows,
            &note("models.done", json!({"id": "nope"}))
        ));
    }

    #[test]
    fn sizes_read_in_decimal_units() {
        assert_eq!(bytes(325_532_387), "325.5 MB");
        assert_eq!(bytes(1_200_000_000), "1.2 GB");
        assert_eq!(bytes(12_000), "12.0 KB");
        assert_eq!(bytes(999), "999 B");
    }

    #[gpui::test]
    fn an_event_that_comes_before_the_list_applies_after_it(cx: &mut gpui::TestAppContext) {
        use crate::screens::settings::tests::support::{sent, setup};
        use crate::screens::settings::{Load, Section};
        let (mut t, cx) = setup(cx, None);
        t.open(cx, Section::Voice);
        let asked = sent(&mut t);
        let list = asked.iter().find(|r| r["method"] == "models.list").unwrap();
        // The core read its list while the download ran, and the end came first.
        let done = note("models.done", json!({"id": "kokoro"}));
        t.screen.update(cx, |s, cx| s.on_event(&done, cx));
        let old = json!({"root": "/m", "models": [{"id": "kokoro", "name": "Kokoro",
            "kind": "speech-out", "license": "Apache-2.0", "description": "", "size": 100,
            "state": "downloading", "bytes": 10, "total": 100, "verifying": false}]});
        t.answer(cx, list, old);
        t.screen.read_with(cx, |s, _| {
            let Load::Ready(list) = &s.models.list else {
                panic!("the list is there");
            };
            assert_eq!(list.models[0].state, ModelState::Downloaded);
        });
    }
}
