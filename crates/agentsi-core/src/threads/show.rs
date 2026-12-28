//! `threads.show`: the component that an agent shows with the tool `show` of `agentsi mcp`.

use super::items::outside_run;
use super::{open_store, row, rpc_store};
use crate::state::Core;
use agentsi_agency::tickets;
use agentsi_proto::rpc::{ErrorKind, RpcError};
use agentsi_proto::show_api::{ThreadsShowParams, ThreadsShowResult, View};
use agentsi_proto::threads_api::{TEXT_MAX, ThreadItem, plain};
use agentsi_store::threads::{self as rows, By};
use agentsi_store::{Store, read};
use serde_json::{Value, json};

/// Stores what the agent of a session shows. Data that is no component becomes text, so the
/// owner always sees it.
pub fn show(core: &Core, p: &ThreadsShowParams) -> Result<ThreadsShowResult, RpcError> {
    let store = open_store(core)?;
    let member = store
        .read(|c| rows::by_session(c, &p.session))
        .map_err(rpc_store)?
        .ok_or_else(|| {
            RpcError::new(
                ErrorKind::NotFound,
                format!("No conversation has the session \"{}\".", p.session),
                "The owner deleted the conversation. Answer in text.",
            )
        })?;
    let product = row(&store, &member.thread)?.product;
    let read = match View::read(&p.view) {
        Ok(view) => match missing(&store, &product, &view)? {
            Some(why) => Err(why),
            None => Ok(view),
        },
        Err(why) => Err(why),
    };
    let (item, as_text) = match read {
        Ok(view) => {
            let item = ThreadItem::View {
                view,
                checked: Vec::new(),
                html_len: None,
            };
            (item, None)
        }
        Err(mut why) => {
            let all = words(&p.view);
            let mut text: String = all.chars().take(TEXT_MAX).collect();
            if text.len() < all.len() {
                text.push('…');
                why += &format!(" The owner sees only the first {TEXT_MAX} characters.");
            }
            (ThreadItem::Text { text }, Some(why))
        }
    };
    let by = By {
        agent: member.agent.clone(),
        provider: Some(member.provider.clone()),
        model: None,
    };
    let seq = outside_run(core, &member.thread, &item, Some(by))?;
    Ok(ThreadsShowResult { seq, as_text })
}

/// The data as text: its words when it has nothing else, else all of it. `plain` alone gives
/// only the title of a table.
fn words(data: &Value) -> String {
    let only_text = data
        .as_object()
        .is_some_and(|o| o.contains_key("text") && o.keys().all(|k| k == "text" || k == "kind"));
    match data {
        Value::String(text) => text.clone(),
        _ if only_text => plain(&data.to_string()),
        _ => plain(&json!({"view": data}).to_string()),
    }
}

/// What `view` names and the project does not have, for the agent.
fn missing(store: &Store, product: &str, view: &View) -> Result<Option<String>, RpcError> {
    let (what, ids, hint) = match view {
        View::Decisions { ids } => {
            let found = store
                .read(|c| read::decisions_by_id(c, product, ids))
                .map_err(rpc_store)?;
            let gone = ids.iter().filter(|id| !found.iter().any(|d| d.id == **id));
            (
                "decision",
                gone.map(i64::to_string).collect::<Vec<_>>(),
                "Use pending_decisions for the ids that exist.",
            )
        }
        View::Story { id } | View::Changes { story: Some(id) } => {
            let found = store
                .read(|c| read::story(c, product, id))
                .map_err(rpc_store)?;
            let gone = found.is_none().then(|| id.clone());
            (
                "story",
                gone.into_iter().collect(),
                "Use search for the ids that exist.",
            )
        }
        View::Tickets { ids } => {
            let mut gone = Vec::new();
            for id in ids {
                let found = store
                    .read(|c| Ok(tickets::find(c, product, id)))
                    .map_err(rpc_store)?
                    .map_err(|e| RpcError::internal(e.to_string()))?;
                if found.is_none() {
                    gone.push(id.clone());
                }
            }
            ("ticket", gone, "Use list_tickets for the ids that exist.")
        }
        _ => return Ok(None),
    };
    Ok((!ids.is_empty()).then(|| {
        format!(
            "The project {product} has no {what} with the id {}. {hint}",
            ids.join(", ")
        )
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_that_is_no_component_keeps_all_of_its_words() {
        for (data, want) in [
            (json!("Two builds failed."), "Two builds failed."),
            (
                json!({"kind": "note", "text": "Look at CI."}),
                "Look at CI.",
            ),
            (
                json!({"kind": "table", "rows": [["1"]], "title": "T"}),
                "{\n  \"kind\": \"table\",\n  \"rows\": [\n    [\n      \"1\"\n    ]\n  ],\n  \"title\": \"T\"\n}",
            ),
            (json!([1]), "{\n  \"view\": [\n    1\n  ]\n}"),
        ] {
            assert_eq!(words(&data), want);
        }
    }
}
