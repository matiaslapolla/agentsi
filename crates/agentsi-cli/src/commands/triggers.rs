//! `agentsi triggers`: the triggers of the agents, the switches, a try and the last runs.

use super::{Fail, resolve_product};
use crate::args::{self, Args, Kind};
use crate::core::Core;
use agentsi_proto::triggers_api::{
    Mark, Reason, TriggerRun, TriggerView, TriggersLimitsParams, TriggersLimitsSet, TriggersList,
    TriggersListParams, TriggersMark, TriggersMarkParams, TriggersRuns, TriggersRunsParams,
    TriggersSet, TriggersSetParams, TriggersSwitch, TriggersSwitchParams, TriggersTry,
    TriggersTryParams,
};

pub const USAGE: &str = "agentsi triggers [--product <id>] [--json] | agentsi triggers on|off [<agent>] [--product <id>] [--trigger <number>] | agentsi triggers try <agent> [--product <id>] | agentsi triggers runs [--product <id>] [--agent <id>] [--limit <n>] [--json] | agentsi triggers limits <agent> [--product <id>] [--starts <n>] [--usd <n>] [--tokens <n>] [--minutes <n>] | agentsi triggers mark <run> seen|approved|rejected";

const OPTIONS: &[(&str, Kind)] = &[
    ("product", Kind::Text),
    ("agent", Kind::Text),
    ("trigger", Kind::Text),
    ("limit", Kind::Text),
    ("starts", Kind::Text),
    ("usd", Kind::Text),
    ("tokens", Kind::Text),
    ("minutes", Kind::Text),
    ("json", Kind::Flag),
];

fn usage() -> Fail {
    Fail::Usage(USAGE.into())
}

fn number<T: std::str::FromStr>(a: &Args, name: &str) -> Result<Option<T>, Fail> {
    a.text(name)
        .map(|v| {
            v.parse()
                .map_err(|_| Fail::Usage(format!("--{name} is a number.")))
        })
        .transpose()
}

pub fn run(argv: &[String]) -> Result<i32, Fail> {
    let (a, words) = args::parse_positional(argv, OPTIONS).map_err(Fail::Error)?;
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    match words[..] {
        [] => list(&a),
        ["on"] => switch(true),
        ["off"] => switch(false),
        ["on", agent] => set(&a, agent, true),
        ["off", agent] => set(&a, agent, false),
        ["try", agent] => try_once(&a, agent),
        ["runs"] => runs(&a),
        ["limits", agent] => limits(&a, agent),
        ["mark", id, word] => mark(id, word),
        _ => Err(usage()),
    }
}

fn json(value: &impl serde::Serialize) -> Result<(), Fail> {
    println!(
        "{}",
        serde_json::to_string_pretty(value).map_err(|e| e.to_string())?
    );
    Ok(())
}

fn time(iso: &str) -> String {
    // `2026-12-28T10:00:00.000Z` to `2026-12-28 10:00 UTC`.
    let at = iso.get(..16).unwrap_or(iso).replace('T', " ");
    format!("{at} UTC")
}

fn trigger_line(number: usize, t: &TriggerView) -> String {
    let next = t
        .next_at
        .as_deref()
        .map_or(String::new(), |at| format!(", next {}", time(at)));
    let on = if t.on { "on " } else { "off" };
    format!("  {number}. {on}  {}{next}", t.text)
}

fn why(reason: &Reason) -> &str {
    match reason {
        Reason::Schedule { text }
        | Reason::Commit { text }
        | Reason::Ci { text }
        | Reason::Ticket { text }
        | Reason::Try { text } => text,
    }
}

fn print_run(r: &TriggerRun) {
    let state = serde_json::to_value(r.state)
        .ok()
        .and_then(|v| v.as_str().map(|s| s.replace('_', " ")))
        .unwrap_or_default();
    let cost = match r.cost_usd {
        Some(usd) => format!("{usd:.4} USD"),
        None => format!("{} tokens", r.tokens),
    };
    let reasons: Vec<&str> = r.reasons.iter().map(why).collect();
    println!(
        "{}  {}  {}/{}  {state}  {cost}  {} s",
        r.id,
        time(&r.started_at),
        r.product,
        r.agent,
        r.duration_ms / 1000,
    );
    println!("  why: {}", reasons.join("; "));
    if let Some(text) = r.answer.as_deref().or(r.message.as_deref()) {
        for line in text.lines() {
            println!("  {line}");
        }
    }
}

fn list(a: &Args) -> Result<i32, Fail> {
    let found = Core::connect()?.call::<TriggersList>(&TriggersListParams {
        product: a.text("product").map(String::from),
    })?;
    if a.flag("json") {
        json(&found)?;
        return Ok(0);
    }
    let switch = if found.enabled { "on" } else { "off" };
    println!("All triggers: {switch}");
    if found.agents.is_empty() {
        println!("No agent has a trigger.");
    }
    for agent in &found.agents {
        let l = &agent.limits;
        let limit = if agent.provider.experimental {
            format!("{} tokens", l.tokens)
        } else {
            format!("{} USD", l.usd)
        };
        println!(
            "\n{}/{}  {}  ({})",
            agent.product, agent.agent, agent.name, agent.provider.name
        );
        for (i, t) in agent.triggers.iter().enumerate() {
            println!("{}", trigger_line(i + 1, t));
        }
        println!("  {}", agent.state.message);
        println!(
            "  {} of {} starts today; a run stops at {limit} or {} minutes.",
            agent.starts_today, l.starts_a_day, l.minutes
        );
        if let Some(note) = &agent.note {
            println!("  Note: {note}");
        }
    }
    Ok(0)
}

fn switch(on: bool) -> Result<i32, Fail> {
    let now = Core::connect()?.write::<TriggersSwitch>(&TriggersSwitchParams { on: Some(on) })?;
    let word = if now.on { "on" } else { "off" };
    println!("All triggers are {word}.");
    Ok(0)
}

fn set(a: &Args, agent: &str, on: bool) -> Result<i32, Fail> {
    let mut core = Core::connect()?;
    let product = resolve_product(&mut core, a.text("product"))?.product;
    let trigger = match number::<usize>(a, "trigger")? {
        None => None,
        Some(n) => {
            let found = core.call::<TriggersList>(&TriggersListParams {
                product: Some(product.clone()),
            })?;
            let of = found.agents.iter().find(|x| x.agent == agent);
            let view = of.and_then(|x| n.checked_sub(1).and_then(|i| x.triggers.get(i)));
            let missing = || Fail::Error(format!("{agent} has no trigger {n}."));
            Some(view.ok_or_else(missing)?.trigger.clone())
        }
    };
    let now = core.write::<TriggersSet>(&TriggersSetParams {
        product,
        agent: agent.into(),
        trigger,
        on,
    })?;
    for x in now.agents.iter().filter(|x| x.agent == agent) {
        for (i, t) in x.triggers.iter().enumerate() {
            println!("{}", trigger_line(i + 1, t));
        }
    }
    if on && !now.enabled {
        println!("All triggers are off: `agentsi triggers on` turns them on.");
    }
    Ok(0)
}

fn try_once(a: &Args, agent: &str) -> Result<i32, Fail> {
    let mut core = Core::connect()?;
    let product = resolve_product(&mut core, a.text("product"))?.product;
    let done = core.write::<TriggersTry>(&TriggersTryParams {
        product,
        agent: agent.into(),
    })?;
    print_run(&done);
    Ok(0)
}

fn runs(a: &Args) -> Result<i32, Fail> {
    let found = Core::connect()?.call::<TriggersRuns>(&TriggersRunsParams {
        product: a.text("product").map(String::from),
        agent: a.text("agent").map(String::from),
        limit: number(a, "limit")?,
    })?;
    if a.flag("json") {
        json(&found)?;
        return Ok(0);
    }
    if found.runs.is_empty() {
        println!("No runs yet.");
    }
    for r in &found.runs {
        print_run(r);
    }
    Ok(0)
}

fn limits(a: &Args, agent: &str) -> Result<i32, Fail> {
    let mut core = Core::connect()?;
    let product = resolve_product(&mut core, a.text("product"))?.product;
    let l = core.write::<TriggersLimitsSet>(&TriggersLimitsParams {
        product,
        agent: agent.into(),
        starts_a_day: number(a, "starts")?,
        usd: number(a, "usd")?,
        tokens: number(a, "tokens")?,
        minutes: number(a, "minutes")?,
    })?;
    println!(
        "{} starts a day; a run stops at {} USD (Claude), {} tokens (Codex) or {} minutes.",
        l.starts_a_day, l.usd, l.tokens, l.minutes
    );
    Ok(0)
}

fn mark(id: &str, word: &str) -> Result<i32, Fail> {
    let id = id.parse().map_err(|_| usage())?;
    let mark = match word {
        "seen" => Mark::Seen,
        "approved" => Mark::Approved,
        "rejected" => Mark::Rejected,
        _ => return Err(usage()),
    };
    print_run(&Core::connect()?.write::<TriggersMark>(&TriggersMarkParams { id, mark })?);
    Ok(0)
}
