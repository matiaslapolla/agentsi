//! `desk.*`: the calls of the present front desk screen on the newest conversation of a product
//! (`crate::desk`), and `desk.show`, with which an agent shows a view in its own conversation.

use super::{Ctx, Router};
use crate::desk;
use crate::state::Core;
use crate::threads::{self, known_product, open_store};
use agentsi_proto::desk_session_api::{
    ChartKind, DeskAuth, DeskAuthParams, DeskAuthResult, DeskCheck, DeskCheckParams, DeskChoice,
    DeskConfigure, DeskConfigureParams, DeskHistory, DeskHistoryParams, DeskHistoryResult,
    DeskPage, DeskPageParams, DeskPageResult, DeskProductParams, DeskReset, DeskResetResult,
    DeskSend, DeskSendParams, DeskSendResult, DeskSeqResult, DeskSettings, DeskShow,
    DeskShowParams, DeskShowResult, DeskStop, DeskStopResult, View,
};
use agentsi_proto::rpc::{ErrorKind, RpcError};
use agentsi_proto::threads_api::ThreadItem;
use agentsi_store::threads as rows;

pub fn register(r: Router) -> Router {
    r.add(DeskHistory, history)
        .add(DeskSend, send)
        .add(DeskStop, stop)
        .add(DeskReset, reset)
        .add(DeskSettings, settings)
        .add(DeskConfigure, configure)
        .add(DeskShow, show)
        .add(DeskAuth, auth)
        .add(DeskCheck, check)
        .add(DeskPage, page)
}

/// The limits of the generic views.
const MAX_TEXT: usize = 200;
const MAX_COLUMNS: usize = 12;
const MAX_ROWS: usize = 200;
const MAX_POINTS: usize = 50;
const MAX_ITEMS: usize = 30;
const MAX_PAGE_TITLE: usize = 120;
const MAX_HTML: usize = 512_000;

fn join(e: tokio::task::JoinError) -> RpcError {
    RpcError::internal(e.to_string())
}

fn store_error(e: agentsi_store::Error) -> RpcError {
    RpcError::internal(e.to_string())
}

async fn history(ctx: Ctx, p: DeskHistoryParams) -> Result<DeskHistoryResult, RpcError> {
    crate::blocking::spawn(move || desk::history(&ctx.core, &p))
        .await
        .map_err(join)?
}

async fn send(ctx: Ctx, p: DeskSendParams) -> Result<DeskSendResult, RpcError> {
    crate::blocking::spawn(move || desk::send(&ctx.core, &p.product, &p.text))
        .await
        .map_err(join)?
        .map(|seq| DeskSendResult { seq })
}

async fn stop(ctx: Ctx, p: DeskProductParams) -> Result<DeskStopResult, RpcError> {
    crate::blocking::spawn(move || {
        desk::stop(&ctx.core, &p.product).map(|stopped| DeskStopResult { stopped })
    })
    .await
    .map_err(join)?
}

async fn reset(ctx: Ctx, p: DeskProductParams) -> Result<DeskResetResult, RpcError> {
    crate::blocking::spawn(move || {
        desk::reset(&ctx.core, &p.product).map(|session| DeskResetResult { session })
    })
    .await
    .map_err(join)?
}

async fn settings(ctx: Ctx, p: DeskProductParams) -> Result<DeskChoice, RpcError> {
    crate::blocking::spawn(move || desk::settings(&ctx.core, &p.product))
        .await
        .map_err(join)?
}

async fn configure(ctx: Ctx, p: DeskConfigureParams) -> Result<DeskChoice, RpcError> {
    crate::blocking::spawn(move || desk::configure(&ctx.core, &p.product, p.model, p.effort))
        .await
        .map_err(join)?
}

async fn auth(ctx: Ctx, p: DeskAuthParams) -> Result<DeskAuthResult, RpcError> {
    crate::blocking::spawn(move || {
        if let Some(product) = &p.product {
            known_product(&ctx.core, product)?;
        }
        let result = desk::login(&ctx.core, p.product.as_deref(), p.recheck)?;
        Ok(DeskAuthResult {
            state: result.state,
            message: result.message,
        })
    })
    .await
    .map_err(join)?
}

/// Shows a view in the conversation of the session: `agentsi mcp` has the session of one agent
/// in one conversation.
async fn show(ctx: Ctx, p: DeskShowParams) -> Result<DeskShowResult, RpcError> {
    crate::blocking::spawn(move || {
        let store = open_store(&ctx.core)?;
        let member = store
            .read(|c| rows::by_session(c, &p.session))
            .map_err(store_error)?
            .ok_or_else(|| {
                RpcError::new(
                    ErrorKind::NotFound,
                    format!("No conversation has the session \"{}\".", p.session),
                    "The owner deleted the conversation. Answer in text.",
                )
            })?;
        let product = threads::row(&store, &member.thread)?.product;
        check_view(&store, &product, &p.view)?;
        let view_id = threads::show(&ctx.core, &member, p.view)?;
        Ok(DeskShowResult { view_id })
    })
    .await
    .map_err(join)?
}

/// The objects that a view names must exist in its product.
fn check_view(store: &agentsi_store::Store, product: &str, view: &View) -> Result<(), RpcError> {
    match view {
        View::Decisions { ids } => check_decisions(store, product, ids),
        View::Priorities { minutes_id } => {
            let id = minutes_id.clone();
            let found = store
                .read(move |c| crate::desk_data::minutes(c, &id))
                .map_err(store_error)?;
            match found {
                Some(m) if m.product == product => Ok(()),
                _ => Err(RpcError::new(
                    ErrorKind::NotFound,
                    format!("The product {product} has no minutes with the id {minutes_id}."),
                    "Use list_minutes for the ids that exist.",
                )),
            }
        }
        View::Story { id } | View::Diff { story_id: id } => {
            let (p, wanted) = (product.to_string(), id.clone());
            let found = store
                .read(move |c| agentsi_store::read::story(c, &p, &wanted))
                .map_err(store_error)?;
            match found {
                Some(_) => Ok(()),
                None => Err(RpcError::new(
                    ErrorKind::NotFound,
                    format!("The product {product} has no story with the id {id}."),
                    "Use search or the docs of the product for the story ids.",
                )),
            }
        }
        View::Tickets { ids } => check_tickets(store, product, ids),
        generic => check_limits(generic).map_err(RpcError::invalid_params),
    }
}

fn long(what: &str, text: &str, max: usize) -> Result<(), String> {
    let n = text.chars().count();
    if n > max {
        return Err(format!("{what} has {n} characters. The limit is {max}."));
    }
    Ok(())
}

fn count(what: &str, n: usize, min: usize, max: usize) -> Result<(), String> {
    if n < min || n > max {
        return Err(format!("{what} has {n} entries. Give {min} to {max}."));
    }
    Ok(())
}

/// The limits of a generic view. The error text names the row or the point, for Claude.
fn check_limits(view: &View) -> Result<(), String> {
    match view {
        View::Table {
            title,
            columns,
            rows,
        } => {
            long("title", title, MAX_TEXT)?;
            count("columns", columns.len(), 1, MAX_COLUMNS)?;
            count("rows", rows.len(), 0, MAX_ROWS)?;
            for (n, c) in columns.iter().enumerate() {
                long(&format!("Column {}", n + 1), c, MAX_TEXT)?;
            }
            for (n, row) in rows.iter().enumerate() {
                if row.len() != columns.len() {
                    return Err(format!(
                        "Row {} has {} cells, but the table has {} columns. Give each row one \
                         cell for each column.",
                        n + 1,
                        row.len(),
                        columns.len()
                    ));
                }
                for (k, cell) in row.iter().enumerate() {
                    long(&format!("Row {} cell {}", n + 1, k + 1), cell, MAX_TEXT)?;
                }
            }
            Ok(())
        }
        View::Chart {
            chart,
            title,
            labels,
            values,
        } => {
            long("title", title, MAX_TEXT)?;
            count("values", values.len(), 1, MAX_POINTS)?;
            if labels.len() != values.len() {
                return Err(format!(
                    "labels has {} entries and values has {}. Give one label for each value.",
                    labels.len(),
                    values.len()
                ));
            }
            for (n, (label, value)) in labels.iter().zip(values).enumerate() {
                long(&format!("Label {}", n + 1), label, MAX_TEXT)?;
                if !value.is_finite() {
                    return Err(format!("Value {} is not a finite number.", n + 1));
                }
                if *chart == ChartKind::Pie && *value < 0.0 {
                    return Err(format!(
                        "Value {} is negative. A pie takes no negative value.",
                        n + 1
                    ));
                }
            }
            Ok(())
        }
        View::Checklist { title, items } => {
            long("title", title, MAX_TEXT)?;
            count("items", items.len(), 1, MAX_ITEMS)?;
            for (n, item) in items.iter().enumerate() {
                long(&format!("Item {}", n + 1), item, MAX_TEXT)?;
            }
            Ok(())
        }
        View::Page { title, html } => {
            long("title", title, MAX_PAGE_TITLE)?;
            if html.trim().is_empty() {
                return Err("html is empty.".into());
            }
            long("html", html, MAX_HTML)
        }
        View::Decisions { .. }
        | View::Priorities { .. }
        | View::Story { .. }
        | View::Diff { .. }
        | View::Tickets { .. } => Ok(()),
    }
}

/// The conversation of the front desk, or `not_found`.
fn newest(core: &Core, product: &str) -> Result<String, RpcError> {
    known_product(core, product)?;
    threads::newest(core, product).ok_or_else(|| {
        RpcError::new(
            ErrorKind::NotFound,
            format!("{product} has no conversation."),
            "Read desk.history again.",
        )
    })
}

/// `desk.check`: stores the checked items of a checklist and a desk note. No product data.
async fn check(ctx: Ctx, p: DeskCheckParams) -> Result<DeskSeqResult, RpcError> {
    crate::blocking::spawn(move || {
        let id = newest(&ctx.core, &p.product)?;
        threads::store_checked(&ctx.core, &id, p.seq, p.checked)?;
        Ok(DeskSeqResult { seq: p.seq })
    })
    .await
    .map_err(join)?
}

/// `desk.page`: the HTML of a page view.
async fn page(ctx: Ctx, p: DeskPageParams) -> Result<DeskPageResult, RpcError> {
    crate::blocking::spawn(move || {
        let id = newest(&ctx.core, &p.product)?;
        match threads::item(&ctx.core, &id, p.seq)?.entry.item {
            ThreadItem::View {
                view: View::Page { title, html },
                ..
            } => Ok(DeskPageResult { title, html }),
            _ => Err(RpcError::invalid_params(format!(
                "Item {} is not a page.",
                p.seq
            ))),
        }
    })
    .await
    .map_err(join)?
}

fn check_tickets(
    store: &agentsi_store::Store,
    product: &str,
    ids: &[String],
) -> Result<(), RpcError> {
    count("ids", ids.len(), 1, MAX_ITEMS).map_err(RpcError::invalid_params)?;
    let (p, wanted) = (product.to_string(), ids.to_vec());
    let found = store
        .read(move |c| {
            Ok(wanted
                .iter()
                .map(|id| agentsi_agency::tickets::find(c, &p, id).map(|t| t.is_some()))
                .collect::<Result<Vec<bool>, _>>())
        })
        .map_err(store_error)?
        .map_err(|e| RpcError::internal(e.to_string()))?;
    let missing: Vec<&str> = ids
        .iter()
        .zip(found)
        .filter(|(_, f)| !f)
        .map(|(id, _)| id.as_str())
        .collect();
    if !missing.is_empty() {
        return Err(RpcError::new(
            ErrorKind::NotFound,
            format!(
                "The product {product} has no ticket with the id {}.",
                missing.join(", ")
            ),
            "Use list_tickets for the ids that exist.",
        ));
    }
    Ok(())
}

fn check_decisions(
    store: &agentsi_store::Store,
    product: &str,
    ids: &[i64],
) -> Result<(), RpcError> {
    if ids.is_empty() {
        return Err(RpcError::invalid_params(
            "ids is empty. Give the ids of one or more decisions.",
        ));
    }
    let (p, wanted) = (product.to_string(), ids.to_vec());
    let found = store
        .read(move |c| {
            agentsi_store::read::decisions_by_id(c, &p, &wanted)
                .map(|d| d.into_iter().map(|d| d.id).collect::<Vec<_>>())
        })
        .map_err(store_error)?;
    let missing: Vec<String> = ids
        .iter()
        .filter(|id| !found.contains(id))
        .map(i64::to_string)
        .collect();
    if !missing.is_empty() {
        return Err(RpcError::new(
            ErrorKind::NotFound,
            format!(
                "The product {product} has no decision with the id {}.",
                missing.join(", ")
            ),
            "Use pending_decisions for the ids that exist.",
        ));
    }
    Ok(())
}
