//! The model and the effort of a conversation, as choices. The first one is the choice of the
//! agent.

use agentsi_proto::agents_api::{ModelView, ProviderView};
use agentsi_proto::threads_api::ThreadView;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Model,
    Effort,
}

/// One choice. An empty value is the one of the agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pick {
    pub label: String,
    pub value: String,
}

fn of_provider<'a>(t: &ThreadView, all: &'a [ProviderView]) -> &'a [ModelView] {
    all.iter()
        .find(|p| p.provider.id == t.agent.provider.id)
        .map_or(&[], |p| &p.models)
}

fn name(models: &[ModelView], id: &str) -> String {
    models
        .iter()
        .find(|m| m.id == id)
        .map_or_else(|| id.to_string(), |m| m.name.clone())
}

/// `own` first, then `others`, and a stored value that the provider does not list any more.
fn picks(own: String, others: Vec<Pick>, chosen: Option<&str>) -> Vec<Pick> {
    let mut all = vec![Pick {
        label: own,
        value: String::new(),
    }];
    all.extend(others);
    if let Some(id) = chosen.filter(|id| !all.iter().any(|p| p.value == *id)) {
        all.push(Pick {
            label: id.into(),
            value: id.into(),
        });
    }
    all
}

pub fn models(t: &ThreadView, all: &[ProviderView]) -> Vec<Pick> {
    let models = of_provider(t, all);
    let own = match &t.agent.model {
        Some(id) => format!("{} (agent)", name(models, id)),
        None => "Default".into(),
    };
    let others = models.iter().map(|m| Pick {
        label: m.name.clone(),
        value: m.id.clone(),
    });
    picks(own, others.collect(), t.model.as_deref())
}

/// The efforts of `model`, or of the model of the agent.
pub fn efforts(t: &ThreadView, model: Option<&str>, all: &[ProviderView]) -> Vec<Pick> {
    let models = of_provider(t, all);
    let id = model.or(t.agent.model.as_deref());
    let model = models
        .iter()
        .find(|m| id.map_or(m.default, |id| m.id == id));
    let own = match &t.agent.effort {
        Some(e) => format!("{e} (agent)"),
        None => "Default".into(),
    };
    let others = model.map_or(&[][..], |m| &m.efforts).iter().map(|e| Pick {
        label: e.clone(),
        value: e.clone(),
    });
    picks(own, others.collect(), t.effort.as_deref())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_choice_of_the_agent_is_first_and_a_stored_one_is_never_lost() {
        let mut t = crate::chats::tests::thread("c", "a", "idle", None);
        let none = models(&t, &[]);
        assert_eq!(none.len(), 1);
        assert_eq!(
            (none[0].label.as_str(), none[0].value.as_str()),
            ("Default", "")
        );
        let all: Vec<ProviderView> = serde_json::from_value(json!([{
            "id": "claude", "name": "Claude", "experimental": false, "state": {"kind": "ready", "message": null, "version": null, "resets_at": null},
            "models": [
                {"id": "big", "name": "Big", "description": "", "efforts": ["low", "high"], "default": true},
                {"id": "fast", "name": "Fast", "description": "", "efforts": [], "default": false}],
            "turn_tokens": null}]))
        .unwrap();
        t.agent.model = Some("fast".into());
        t.model = Some("gone".into());
        let labels: Vec<_> = models(&t, &all).into_iter().map(|p| p.label).collect();
        assert_eq!(labels, ["Fast (agent)", "Big", "Fast", "gone"]);
        assert_eq!(efforts(&t, None, &all).len(), 1, "Fast has no effort");
        assert_eq!(efforts(&t, Some("big"), &all).len(), 3);
    }
}
