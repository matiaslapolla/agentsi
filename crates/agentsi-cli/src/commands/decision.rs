//! `agentsi decision`: `pending` lists the decisions that wait, and `add` records one outside a
//! meeting.

use super::{Fail, resolve_product};
use crate::args::{self, Kind};
use crate::core::Core;
use crate::json;
use agentsi_proto::marks_api::{
    DecisionAdd, DecisionAddParams, DecisionPending, DecisionPendingParams,
};

pub const USAGE: &str = "agentsi decision add --text \"<text>\" --why \"<why>\" [--action \"<what to run once approved>\"] [--product <id>]\n       agentsi decision pending [--json] [--product <id>]";

pub fn run(argv: &[String]) -> Result<i32, Fail> {
    let (sub, rest) = argv
        .split_first()
        .map_or((None, &[][..]), |(s, r)| (Some(s), r));
    if sub.map(String::as_str) == Some("pending") {
        return pending(rest);
    }
    let (a, positionals) = args::parse_positional(
        rest,
        &[
            ("product", Kind::Text),
            ("text", Kind::Text),
            ("why", Kind::Text),
            ("action", Kind::Text),
        ],
    )
    .map_err(Fail::Error)?;
    let text = a.text("text").map(str::trim).unwrap_or_default();
    let why = a.text("why").map(str::trim).unwrap_or_default();
    if sub.map(String::as_str) != Some("add")
        || !positionals.is_empty()
        || text.is_empty()
        || why.is_empty()
    {
        return Err(Fail::Usage(USAGE.into()));
    }
    let mut core = Core::connect()?;
    let product = resolve_product(&mut core, a.text("product"))?.product;
    let added = core.call::<DecisionAdd>(&DecisionAddParams {
        product: product.clone(),
        text: text.into(),
        why: why.into(),
        action: a.text("action").map(|s| s.trim().to_string()),
        agent: None,
    })?;
    println!("Decision {} pending in {product}.", added.id);
    Ok(0)
}

fn pending(argv: &[String]) -> Result<i32, Fail> {
    let a =
        args::parse(argv, &[("product", Kind::Text), ("json", Kind::Flag)]).map_err(Fail::Error)?;
    let mut core = Core::connect()?;
    let product = resolve_product(&mut core, a.text("product"))?.product;
    let found = core.call::<DecisionPending>(&DecisionPendingParams { product })?;
    if a.flag("json") {
        println!("{}", json::pretty(&found.decisions));
        return Ok(0);
    }
    if found.decisions.is_empty() {
        println!("Nothing waits.");
    }
    for d in &found.decisions {
        let by = d.agent.as_ref().map(|a| format!(" ({a})"));
        println!("[{}] {}{}", d.id, d.text, by.unwrap_or_default());
        for (name, text) in [("Why", &d.why), ("Action", &d.action)] {
            if let Some(text) = text.as_deref().filter(|t| !t.is_empty()) {
                println!("    {name}: {text}");
            }
        }
    }
    Ok(0)
}
