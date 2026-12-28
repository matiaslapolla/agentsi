//! `agentsi activity`: the activity record of a product, the lines of all products and the
//! switch of the GitHub checks.

use super::{Fail, resolve_product};
use crate::args::{self, Kind};
use crate::core::Core;
use agentsi_proto::activity_api::{
    ActivityEntry, ActivityLines, ActivityList, ActivityListParams, ActivitySettings,
    ActivitySettingsParams, ActivityType,
};
use agentsi_proto::core_api::Empty;

pub const USAGE: &str = "agentsi activity [--product <id>] [--type <type>]... [--agent <name>] [--limit <n>] [--json] | agentsi activity lines | agentsi activity github [on|off]";

fn line(e: &ActivityEntry) -> String {
    // `2026-12-28T10:00:00.000Z` to `2026-12-28 10:00`.
    let at = e.at.get(..16).unwrap_or(&e.at).replace('T', " ");
    let who = e.actor.as_ref().map_or("-", |a| a.name.as_str());
    format!("{at}  {:7}  {who}  {}", e.kind.as_str(), e.text)
}

pub fn run(argv: &[String]) -> Result<i32, Fail> {
    match argv.first().map(String::as_str) {
        Some("lines") if argv.len() == 1 => lines(),
        Some("github") => github(&argv[1..]),
        _ => list(argv),
    }
}

fn lines() -> Result<i32, Fail> {
    let mut core = Core::connect()?;
    for l in core.call::<ActivityLines>(&Empty {})?.lines {
        println!("{}: {}", l.product, l.text);
    }
    Ok(0)
}

fn github(argv: &[String]) -> Result<i32, Fail> {
    let on = match argv {
        [] => None,
        [word] if word == "on" => Some(true),
        [word] if word == "off" => Some(false),
        _ => return Err(Fail::Usage(USAGE.into())),
    };
    let mut core = Core::connect()?;
    let now = core.write::<ActivitySettings>(&ActivitySettingsParams { github: on })?;
    let word = if now.github { "on" } else { "off" };
    println!("The GitHub checks are {word}.");
    Ok(0)
}

fn list(argv: &[String]) -> Result<i32, Fail> {
    let a = args::parse(
        argv,
        &[
            ("product", Kind::Text),
            ("type", Kind::Many),
            ("agent", Kind::Text),
            ("limit", Kind::Text),
            ("json", Kind::Flag),
        ],
    )
    .map_err(Fail::Error)?;
    let mut types = Vec::new();
    for word in a.many("type") {
        let kind = ActivityType::parse(word).ok_or_else(|| {
            let all: Vec<&str> = ActivityType::ALL.iter().map(|t| t.as_str()).collect();
            Fail::Usage(format!("--type is one of {}.", all.join(", ")))
        })?;
        types.push(kind);
    }
    let limit = match a.text("limit") {
        None => None,
        Some(n) => Some(
            n.parse::<u32>()
                .ok()
                .filter(|n| *n > 0)
                .ok_or_else(|| Fail::Usage("--limit is a number above 0.".into()))?,
        ),
    };
    let mut core = Core::connect()?;
    let product = resolve_product(&mut core, a.text("product"))?.product;
    let page = core.call::<ActivityList>(&ActivityListParams {
        product,
        types,
        agent: a.text("agent").map(String::from),
        before: None,
        limit,
    })?;
    if a.flag("json") {
        println!(
            "{}",
            serde_json::to_string_pretty(&page).map_err(|e| e.to_string())?
        );
        return Ok(0);
    }
    if page.entries.is_empty() {
        println!("No activity yet.");
    }
    for entry in &page.entries {
        println!("{}", line(entry));
    }
    Ok(0)
}
