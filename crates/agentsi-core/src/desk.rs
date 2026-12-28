//! The calls of the present front desk screen, on the newest conversation of the project. They
//! go away with that screen. Spec: `docs/specs/redesign-c1-threads.md`.

use crate::state::Core;
use crate::threads::{
    self, Source, auth, known_product, open_store, own_choice, resolve, rpc_store,
};
use agentsi_agency::agents::{Agent, LEAD};
use agentsi_agency::desk::auth::Auth;
use agentsi_proto::agents_api::ProviderId;
use agentsi_proto::desk_session_api::{
    AuthState, DESK_EFFORTS, DESK_MODELS, DeskChoice, DeskEntry, DeskHistoryParams,
    DeskHistoryResult, DeskItem, DeskState,
};
use agentsi_proto::permission_api::PermissionState;
use agentsi_proto::rpc::RpcError;
use agentsi_proto::threads_api::{Message, StepStatus, ThreadItem};
use agentsi_store::Store;
use agentsi_store::threads as rows;
use std::sync::Arc;

/// The items that a history gives with no `limit`.
const HISTORY_LIMIT: u32 = 200;

/// An item as the present screen knows it. `None` for one that it cannot show.
pub fn item_of(item: &ThreadItem) -> Option<DeskItem> {
    Some(match item.clone() {
        ThreadItem::Owner { text, attachments } if text.is_empty() => DeskItem::Owner {
            text: format!("{} attachments", attachments.len()),
        },
        ThreadItem::Owner { text, .. } => DeskItem::Owner { text },
        ThreadItem::Reply { text, .. } | ThreadItem::Text { text } => DeskItem::Reply { text },
        ThreadItem::Step { title, status, .. } => DeskItem::Tool {
            line: match status {
                StepStatus::Failed | StepStatus::Denied => format!("{title} (failed)"),
                _ => title,
            },
        },
        ThreadItem::Tool { line } => DeskItem::Tool { line },
        ThreadItem::View {
            view,
            checked,
            html_len,
        } => DeskItem::View {
            view,
            checked,
            html_len,
        },
        ThreadItem::Note { text, .. } | ThreadItem::Info { text } => DeskItem::Note { text },
        ThreadItem::Link { name, title, .. } => DeskItem::Note {
            text: format!("Another conversation, with {name}: {title}"),
        },
        ThreadItem::Permission { permission: p } => DeskItem::Note {
            text: match p.state {
                PermissionState::Waiting => format!("Waits for you: {}", p.title),
                PermissionState::Allowed | PermissionState::AllowedInChat => {
                    format!("You allowed: {}", p.title)
                }
                PermissionState::Denied => format!("You denied: {}", p.title),
                PermissionState::Ended => format!("Not done: {}", p.title),
            },
        },
        ThreadItem::End {
            cost_usd,
            tokens,
            duration_ms,
            error,
            ..
        } => DeskItem::End {
            cost_usd,
            tokens,
            duration_ms,
            error,
        },
        ThreadItem::Error { message } => DeskItem::Error { message },
        // This screen has no meetings. It shows what they say as text.
        ThreadItem::Answer { text, .. } | ThreadItem::Card { text, .. } => DeskItem::Reply { text },
        ThreadItem::Brief { ask } => DeskItem::Note { text: ask.text },
        ThreadItem::Meeting { .. } => return None,
    })
}

/// The agent of the front desk of a project: the one of its newest conversation.
fn agent(store: &Store, core: &Core, product: &str) -> Result<Agent, RpcError> {
    let id = threads::newest(core, product);
    let row = id
        .map(|id| store.read(|c| rows::get(c, &id)))
        .transpose()
        .map_err(rpc_store)?
        .flatten();
    resolve(store, product, row.as_ref().map_or(LEAD, |r| &r.agent))
}

/// The login of the provider that the front desk of `product` uses.
pub fn login(core: &Core, product: Option<&str>, recheck: bool) -> Result<Auth, RpcError> {
    let provider = match product {
        Some(p) => agent(&*open_store(core)?, core, p)?.content.provider,
        None => ProviderId::Claude,
    };
    Ok(auth::state(core, provider, recheck))
}

/// The newest conversation of a project, or a new one.
fn newest_or_new(core: &Core, product: &str) -> Result<String, RpcError> {
    known_product(core, product)?;
    match threads::newest(core, product) {
        Some(id) => Ok(id),
        None => threads::create(core, product, None).map(|t| t.id),
    }
}

pub fn history(core: &Core, p: &DeskHistoryParams) -> Result<DeskHistoryResult, RpcError> {
    known_product(core, &p.product)?;
    // The first request of the screen checks the login. A check at the start of the core would
    // run `claude` for each core, also for one that never opens the front desk.
    let login = login(core, Some(&p.product), false)?;
    let id = threads::newest(core, &p.product);
    let (mut state, mut message) = id
        .as_deref()
        .map_or((DeskState::Stopped, None), |id| core.threads.desk_state(id));
    if state == DeskState::Stopped && login.state != AuthState::Ready {
        (state, message) = (DeskState::Auth, login.message);
    }
    let (Some(id), Some(store)) = (id, core.store().map_err(rpc_store)?) else {
        return Ok(DeskHistoryResult {
            session: None,
            state,
            message,
            items: Vec::new(),
        });
    };
    let limit = p.limit.unwrap_or(HISTORY_LIMIT);
    store
        .read(|c| {
            let row = rows::get(c, &id)?;
            let member = row
                .map(|r| rows::member_of(c, &id, &r.agent))
                .transpose()?
                .flatten();
            let mut names = threads::Names::new(c, &p.product);
            let items = rows::items(c, &id, p.before, None, limit)?
                .iter()
                .filter_map(|row| {
                    let entry = threads::entry_of(&mut names, row);
                    Some(DeskEntry {
                        seq: entry.seq,
                        at: entry.at,
                        item: item_of(&entry.item)?,
                    })
                })
                .collect();
            Ok(DeskHistoryResult {
                session: member.map(|m| m.session),
                state,
                message,
                items,
            })
        })
        .map_err(rpc_store)
}

pub fn send(core: &Arc<Core>, product: &str, text: &str) -> Result<i64, RpcError> {
    let id = newest_or_new(core, product)?;
    let message = Message {
        text: text.to_string(),
        attachments: Vec::new(),
    };
    threads::send(core, &id, message, Source::Desk)?
        .seq
        .ok_or_else(|| RpcError::internal("The message was not stored."))
}

/// Stops the run, or ends the process at rest. False when none ran.
pub fn stop(core: &Core, product: &str) -> Result<bool, RpcError> {
    known_product(core, product)?;
    Ok(threads::newest(core, product)
        .is_some_and(|id| threads::stop(core, &id) || threads::rest(core, &id)))
}

/// Starts a new conversation with the agent and the model of the present one, which stays.
/// Gives the id of its session.
pub fn reset(core: &Core, product: &str) -> Result<String, RpcError> {
    known_product(core, product)?;
    let store = open_store(core)?;
    let old = threads::newest(core, product)
        .map(|id| threads::row(&store, &id))
        .transpose()?;
    if let Some(old) = &old {
        threads::stop(core, &old.id);
    }
    let new = threads::create(core, product, old.as_ref().map(|o| o.agent.as_str()))?;
    if let Some(provider) = old.as_ref().and_then(|o| o.model_for.clone()) {
        let (id, old) = (new.id.clone(), old.clone());
        store
            .write(move |tx| {
                let old = old.expect("the provider is of the old conversation");
                rows::set_model(
                    tx,
                    &id,
                    old.model.as_deref(),
                    old.effort.as_deref(),
                    &provider,
                )
            })
            .map_err(rpc_store)?;
    }
    Ok(new.id)
}

fn choice(model: Option<String>, effort: Option<String>, agent: &Agent) -> DeskChoice {
    let own = agent.content.model.clone();
    DeskChoice {
        model,
        effort,
        role_model: own.unwrap_or_else(|| agent.content.provider.label().into()),
        role_effort: agent.content.effort.clone(),
    }
}

/// The model and the effort of the newest conversation, with those of its agent.
pub fn settings(core: &Core, product: &str) -> Result<DeskChoice, RpcError> {
    known_product(core, product)?;
    let store = open_store(core)?;
    let agent = agent(&store, core, product)?;
    let (model, effort) = match threads::newest(core, product) {
        Some(id) => own_choice(&threads::row(&store, &id)?, agent.content.provider),
        None => (None, None),
    };
    Ok(choice(model, effort, &agent))
}

fn check_value(what: &str, value: Option<&str>, allowed: &[&str]) -> Result<(), RpcError> {
    match value {
        Some(v) if !allowed.contains(&v) => Err(RpcError::invalid_params(format!(
            "Unknown {what} \"{v}\". Use one of: {}.",
            allowed.join(", ")
        ))),
        _ => Ok(()),
    }
}

/// Chooses the model and the effort of the newest conversation.
pub fn configure(
    core: &Core,
    product: &str,
    model: Option<String>,
    effort: Option<String>,
) -> Result<DeskChoice, RpcError> {
    known_product(core, product)?;
    let models: Vec<&str> = DESK_MODELS.iter().map(|(id, _)| *id).collect();
    check_value("model", model.as_deref(), &models)?;
    check_value("effort", effort.as_deref(), &DESK_EFFORTS)?;
    let store = open_store(core)?;
    let agent = agent(&store, core, product)?;
    let provider = agent.content.provider;
    if !provider.is_claude() && (model.is_some() || effort.is_some()) {
        return Err(RpcError::invalid_params(format!(
            "The front desk of {product} runs on {}. Choose its model in the agent {}.",
            provider.label(),
            agent.content.name
        )));
    }
    let id = newest_or_new(core, product)?;
    threads::configure(core, &id, model.clone(), effort.clone())?;
    Ok(choice(model, effort, &agent))
}
