//! `agentsi agents`: the agents of a product. `validate` and `apply` are the ones of `roles`.

use super::meet::fixed;
use super::{Fail, interrupt, resolve_product, roles};
use crate::args::{self, Args, Kind};
use crate::core::Core;
use crate::json;
use agentsi_proto::agents_api::{
    Access, AgentContent, AgentFull, AgentRef, AgentView, AgentsArchive, AgentsCreate,
    AgentsCreateParams, AgentsDraft, AgentsDraftParams, AgentsDraftResult, AgentsDuplicate,
    AgentsDuplicateParams, AgentsEnable, AgentsEnableParams, AgentsGet, AgentsList,
    AgentsListParams, AgentsProviders, AgentsProvidersParams, AgentsRestore, AgentsRevert,
    AgentsRevertParams, AgentsTemplates, AgentsTry, AgentsTryParams, AgentsUpdate,
    AgentsUpdateParams, AgentsVersions, ProviderId, ProviderState, ProviderStateKind, RunCost,
};
use agentsi_proto::core_api::Empty;
use std::io::Read;

pub const USAGE: &str = "agentsi agents [--all] [--archived] [--json] [--product <id>]
       agentsi agents show <agent> [--json]
       agentsi agents new [--name <name>] (--prompt <file> | --template <id> | --draft <file>) [--id <id>] [--off] [<fields>]
       agentsi agents edit <agent> [--name <name>] [--prompt <file>] [<fields>]
       agentsi agents copy <agent> [--id <id>] [--to <product> | --to-all]
       agentsi agents on|off|archive|restore <agent>
       agentsi agents versions <agent> [--json]
       agentsi agents back <agent> <version>
       agentsi agents draft \"<sentence>\" [--provider <provider>] [--json]
       agentsi agents try (<agent> | --draft <file>) \"<question>\"
       agentsi agents templates | providers [--recheck] [--json]
       agentsi agents validate [--json]
       agentsi agents apply <staging-dir> [--yes] [--register --product <id> --name <n> --path <abs>]
Fields: --purpose <line> --provider claude|codex --model <model> --effort <effort> --access read|work --turn-tokens <n>
Each takes --product <id>, or --for-all for the agent of all products. --prompt - reads stdin. codex is OpenAI Codex (Experimental).";

pub fn run(argv: &[String]) -> Result<i32, Fail> {
    let Some((sub, rest)) = argv.split_first() else {
        return list(argv);
    };
    match sub.as_str() {
        "show" => show(rest),
        "new" => new(rest),
        "edit" => edit(rest),
        "copy" => copy(rest),
        "on" | "off" => switch(rest, sub == "on"),
        "archive" | "restore" => archive(rest, sub == "archive"),
        "versions" => versions(rest),
        "back" => back(rest),
        "draft" => draft(rest),
        "try" => try_out(rest),
        "templates" => templates(rest),
        "providers" => providers(rest),
        "validate" | "apply" => roles::run(argv),
        _ if sub.starts_with('-') => list(argv),
        _ => Err(Fail::Usage(USAGE.into())),
    }
}

const PLACE: [(&str, Kind); 2] = [("product", Kind::Text), ("for-all", Kind::Flag)];
const FIELDS: [(&str, Kind); 8] = [
    ("name", Kind::Text),
    ("purpose", Kind::Text),
    ("provider", Kind::Text),
    ("model", Kind::Text),
    ("effort", Kind::Text),
    ("access", Kind::Text),
    ("turn-tokens", Kind::Text),
    ("prompt", Kind::Text),
];

/// The options and exactly `n` words.
fn parse(
    argv: &[String],
    more: &[(&'static str, Kind)],
    n: usize,
) -> Result<(Args, Vec<String>), Fail> {
    let options: Vec<_> = PLACE.iter().chain(more).copied().collect();
    let (a, words) = args::parse_positional(argv, &options).map_err(Fail::Error)?;
    if words.len() != n {
        return Err(Fail::Usage(USAGE.into()));
    }
    Ok((a, words))
}

fn product(core: &mut Core, a: &Args) -> Result<String, Fail> {
    Ok(resolve_product(core, a.text("product"))?.product)
}

/// The agent that `id` names: with no flag, the one that works in the product.
fn find(core: &mut Core, a: &Args, id: &str) -> Result<AgentRef, Fail> {
    if a.flag("for-all") {
        return Ok(AgentRef {
            product: None,
            id: id.into(),
        });
    }
    let product = product(core, a)?;
    let list = core.call::<AgentsList>(&AgentsListParams {
        product: Some(product.clone()),
        archived: true,
    })?;
    let mut same = list.agents.into_iter().filter(|g| g.id == id);
    // The live ones come first.
    let found = same
        .next()
        .ok_or_else(|| Fail::Error(format!("There is no agent \"{id}\" in {product}.")))?;
    Ok(AgentRef {
        product: found.product,
        id: found.id,
    })
}

fn state(s: &ProviderState) -> &str {
    match s.kind {
        ProviderStateKind::Unknown | ProviderStateKind::Ready => "",
        ProviderStateKind::Missing => "not installed",
        ProviderStateKind::SignedOut => "not signed in",
        ProviderStateKind::Outdated => "too old",
        ProviderStateKind::UsageLimit => "at its usage limit",
        ProviderStateKind::Failed => "does not answer",
    }
}

fn line(a: &AgentView, product: Option<&str>) -> Vec<String> {
    let place = match (&a.product, product) {
        (None, _) => "all products".to_string(),
        (Some(p), _) => p.clone(),
    };
    let on = match product {
        _ if a.archived_at.is_some() => "archived".to_string(),
        Some(p) if a.on_in.iter().any(|on| on == p) => "on".into(),
        Some(_) => "off".into(),
        None if a.on_in.is_empty() => "off".into(),
        None => format!("on in {}", a.on_in.join(", ")),
    };
    let mut runs = a.provider.name.clone();
    if let Some(model) = &a.model {
        runs.push_str(&format!(", {model}"));
    }
    if let Some(effort) = &a.effort {
        runs.push_str(&format!(", {effort}"));
    }
    let state = state(&a.state);
    if !state.is_empty() {
        runs.push_str(&format!(" ({state})"));
    }
    vec![a.id.clone(), on, place, runs, a.name.clone()]
}

fn table(rows: &[Vec<String>]) {
    let columns = rows.first().map_or(0, Vec::len);
    let width = |k: usize| rows.iter().map(|r| r[k].chars().count()).max().unwrap_or(0);
    let widths: Vec<usize> = (0..columns).map(width).collect();
    for row in rows {
        let cells: Vec<String> = row
            .iter()
            .zip(&widths)
            .map(|(cell, w)| format!("{cell:w$}"))
            .collect();
        println!("{}", cells.join("  ").trim_end());
    }
}

fn list(argv: &[String]) -> Result<i32, Fail> {
    let options = [
        ("all", Kind::Flag),
        ("archived", Kind::Flag),
        ("json", Kind::Flag),
    ];
    let (a, _) = parse(argv, &options, 0)?;
    let mut core = Core::connect()?;
    let product = if a.flag("all") {
        None
    } else {
        Some(product(&mut core, &a)?)
    };
    let mut r = core.call::<AgentsList>(&AgentsListParams {
        product: product.clone(),
        archived: a.flag("archived"),
    })?;
    if a.flag("for-all") {
        r.agents.retain(|g| g.product.is_none());
    }
    if a.flag("json") {
        println!("{}", json::pretty(&r));
        return Ok(0);
    }
    if r.agents.is_empty() {
        println!("There are no agents yet. agentsi agents templates lists the ones to start from.");
    }
    let rows: Vec<_> = r
        .agents
        .iter()
        .map(|g| line(g, product.as_deref()))
        .collect();
    table(&rows);
    Ok(0)
}

fn print(a: &AgentFull) {
    let v = &a.agent;
    let place = v.product.as_deref().unwrap_or("all products");
    println!("{} ({}), for {place}, version {}", v.name, v.id, v.version);
    if !v.purpose.is_empty() {
        println!("{}", v.purpose);
    }
    println!("{}", line(v, None)[3]);
    if let Some(message) = &v.state.message {
        println!("{message}");
    }
    let access = match v.access {
        Access::Read => "It only reads.",
        Access::Work => "It reads, and it can write the code of an approved story.",
    };
    println!("{access}");
}

fn show(argv: &[String]) -> Result<i32, Fail> {
    let (a, words) = parse(argv, &[("json", Kind::Flag)], 1)?;
    let mut core = Core::connect()?;
    let agent = find(&mut core, &a, &words[0])?;
    let full = core.call::<AgentsGet>(&agent)?;
    if a.flag("json") {
        println!("{}", json::pretty(&full));
    } else {
        print(&full);
        println!("\n{}", full.prompt);
    }
    Ok(0)
}

fn read_prompt(path: &str) -> Result<String, Fail> {
    if path == "-" {
        let mut text = String::new();
        std::io::stdin()
            .read_to_string(&mut text)
            .map_err(|e| e.to_string())?;
        return Ok(text);
    }
    std::fs::read_to_string(path).map_err(|e| Fail::Error(format!("cannot read {path}: {e}")))
}

/// Puts the fields of the command line into `c`. Another provider drops the model, the effort
/// and the limit of the one before, because they are not of it.
fn set(a: &Args, c: &mut AgentContent) -> Result<(), Fail> {
    if let Some(word) = a.text("provider") {
        let provider = ProviderId::parse(word).ok_or_else(|| {
            Fail::Error(format!("Unknown provider \"{word}\". Use claude or codex."))
        })?;
        if provider != c.provider {
            (c.model, c.effort, c.turn_tokens) = (None, None, None);
        }
        c.provider = provider;
    }
    if let Some(word) = a.text("access") {
        c.access = Access::parse(word)
            .ok_or_else(|| Fail::Error(format!("Unknown access \"{word}\". Use read or work.")))?;
    }
    if let Some(n) = a.text("turn-tokens") {
        let n = n
            .parse()
            .map_err(|_| Fail::Error(format!("\"{n}\" is not a number of tokens.")))?;
        c.turn_tokens = Some(n);
    }
    let own = |name: &str| a.text(name).map(String::from);
    c.name = own("name").unwrap_or(std::mem::take(&mut c.name));
    c.purpose = own("purpose").unwrap_or(std::mem::take(&mut c.purpose));
    c.model = own("model").or(c.model.take());
    c.effort = own("effort").or(c.effort.take());
    if let Some(path) = a.text("prompt") {
        c.prompt = read_prompt(path)?;
    }
    Ok(())
}

/// The present content of an agent.
fn content(a: AgentFull) -> AgentContent {
    let v = a.agent;
    AgentContent {
        name: v.name,
        purpose: v.purpose,
        provider: v.provider.id,
        model: v.model,
        effort: v.effort,
        access: v.access,
        tools: v.tools,
        turn_tokens: v.turn_tokens,
        triggers: v.triggers,
        prompt: a.prompt,
    }
}

fn new(argv: &[String]) -> Result<i32, Fail> {
    let mut options = FIELDS.to_vec();
    options.extend([
        ("id", Kind::Text),
        ("template", Kind::Text),
        ("draft", Kind::Text),
        ("off", Kind::Flag),
    ]);
    let (a, _) = parse(argv, &options, 0)?;
    let mut core = Core::connect()?;
    let template = a.text("template").map(String::from);
    let draft = a.text("draft").map(read_draft).transpose()?;
    if template.is_some() && draft.is_some() {
        return Err(Fail::Usage(USAGE.into()));
    }
    let drafted = draft.is_some();
    let mut id = a.text("id").map(String::from);
    let mut content = match (&template, draft) {
        (_, Some(d)) => {
            id = id.or(Some(d.id));
            d.content
        }
        (Some(id), None) => {
            let all = core.call::<AgentsTemplates>(&Empty {})?.templates;
            let known = all.into_iter().find(|t| t.id == *id);
            known
                .ok_or_else(|| Fail::Error(format!("There is no template \"{id}\".")))?
                .content
        }
        (None, None) => AgentContent::default(),
    };
    set(&a, &mut content)?;
    let product = if a.flag("for-all") {
        None
    } else {
        Some(product(&mut core, &a)?)
    };
    let on_in = product.iter().filter(|_| !a.flag("off")).cloned().collect();
    let made = core.call::<AgentsCreate>(&AgentsCreateParams {
        product,
        id,
        content,
        template,
        drafted,
        voice: None,
        on_in,
    })?;
    print(&made);
    Ok(0)
}

fn edit(argv: &[String]) -> Result<i32, Fail> {
    let (a, words) = parse(argv, &FIELDS, 1)?;
    let mut core = Core::connect()?;
    let agent = find(&mut core, &a, &words[0])?;
    let now = core.call::<AgentsGet>(&agent)?;
    let version = now.agent.version;
    let mut content = content(now);
    set(&a, &mut content)?;
    let done = core.call::<AgentsUpdate>(&AgentsUpdateParams {
        agent,
        base_version: version,
        content,
        voice: None,
    })?;
    if done.agent.version == version {
        println!("Nothing changed.");
    } else {
        print(&done);
    }
    Ok(0)
}

fn copy(argv: &[String]) -> Result<i32, Fail> {
    let options = [
        ("id", Kind::Text),
        ("to", Kind::Text),
        ("to-all", Kind::Flag),
        ("name", Kind::Text),
    ];
    let (a, words) = parse(argv, &options, 1)?;
    let mut core = Core::connect()?;
    let agent = find(&mut core, &a, &words[0])?;
    let to_product = match (a.flag("to-all"), a.text("to")) {
        (true, _) => None,
        (false, Some(p)) => Some(p.to_string()),
        (false, None) => Some(product(&mut core, &a)?),
    };
    let made = core.call::<AgentsDuplicate>(&AgentsDuplicateParams {
        agent,
        to_product,
        new_id: a.text("id").map(String::from),
        name: a.text("name").map(String::from),
    })?;
    print(&made);
    Ok(0)
}

fn switch(argv: &[String], on: bool) -> Result<i32, Fail> {
    let (a, words) = parse(argv, &[], 1)?;
    let mut core = Core::connect()?;
    let product = product(&mut core, &a)?;
    core.call::<AgentsEnable>(&AgentsEnableParams {
        product: product.clone(),
        id: words[0].clone(),
        on,
    })?;
    let word = if on { "on" } else { "off" };
    println!("{} is {word} in {product}.", words[0]);
    Ok(0)
}

fn archive(argv: &[String], away: bool) -> Result<i32, Fail> {
    let (a, words) = parse(argv, &[], 1)?;
    let mut core = Core::connect()?;
    let agent = find(&mut core, &a, &words[0])?;
    let id = agent.id.clone();
    if away {
        core.call::<AgentsArchive>(&agent)?;
        println!("{id} is archived. Its versions and its memory stay.");
    } else {
        core.call::<AgentsRestore>(&agent)?;
        println!("{id} is back.");
    }
    Ok(0)
}

fn versions(argv: &[String]) -> Result<i32, Fail> {
    let (a, words) = parse(argv, &[("json", Kind::Flag)], 1)?;
    let mut core = Core::connect()?;
    let agent = find(&mut core, &a, &words[0])?;
    let r = core.call::<AgentsVersions>(&agent)?;
    if a.flag("json") {
        println!("{}", json::pretty(&r));
        return Ok(0);
    }
    let rows: Vec<_> = r
        .versions
        .iter()
        .map(|v| {
            vec![
                v.version.to_string(),
                v.at.clone(),
                v.author.key().to_string(),
                v.note.clone().unwrap_or_default(),
            ]
        })
        .collect();
    table(&rows);
    Ok(0)
}

fn back(argv: &[String]) -> Result<i32, Fail> {
    let (a, words) = parse(argv, &[], 2)?;
    let version = words[1]
        .parse()
        .map_err(|_| Fail::Error(format!("\"{}\" is not a version.", words[1])))?;
    let mut core = Core::connect()?;
    let agent = find(&mut core, &a, &words[0])?;
    let done = core.call::<AgentsRevert>(&AgentsRevertParams { agent, version })?;
    print(&done);
    Ok(0)
}

fn cost(c: &RunCost) -> String {
    let u = &c.usage;
    match c.cost_usd {
        Some(usd) => format!("Cost: ${}", fixed(usd, 4)),
        None => format!(
            "{} tokens. {} gives no cost.",
            u.input_tokens + u.cache_read + u.cache_write + u.output_tokens,
            u.provider.label()
        ),
    }
}

fn draft(argv: &[String]) -> Result<i32, Fail> {
    let options = [("provider", Kind::Text), ("json", Kind::Flag)];
    let (a, words) = parse(argv, &options, 1)?;
    let mut core = Core::connect()?;
    let product = product(&mut core, &a)?;
    let mut content = AgentContent::default();
    set(&a, &mut content)?;
    let r = core.call::<AgentsDraft>(&AgentsDraftParams {
        product,
        sentence: words[0].clone(),
        provider: content.provider,
    })?;
    if a.flag("json") {
        println!("{}", json::pretty(&r));
        return Ok(0);
    }
    println!("{} ({}). {}\n", r.content.name, r.id, r.content.purpose);
    println!("{}", r.content.prompt);
    for t in &r.content.triggers {
        println!("\nPossible trigger: {}", json::pretty(t));
    }
    eprintln!("\n{}. {}", r.provider.name, cost(&r.cost));
    eprintln!(
        "Nothing is saved. With --json you get a file for agentsi agents try --draft and agentsi agents new --draft."
    );
    Ok(0)
}

/// The answer of `draft --json`.
fn read_draft(path: &str) -> Result<AgentsDraftResult, Fail> {
    serde_json::from_str(&read_prompt(path)?)
        .map_err(|e| Fail::Error(format!("{path} is not a draft: {e}")))
}

fn try_out(argv: &[String]) -> Result<i32, Fail> {
    let mut options = FIELDS.to_vec();
    options.push(("draft", Kind::Text));
    let drafted = argv
        .iter()
        .any(|w| w == "--draft" || w.starts_with("--draft="));
    let (a, mut words) = parse(argv, &options, if drafted { 1 } else { 2 })?;
    let question = words.pop().unwrap_or_default();
    let mut core = Core::connect()?;
    let product = product(&mut core, &a)?;
    let (id, mut content) = match a.text("draft") {
        Some(path) => (None, read_draft(path)?.content),
        None => {
            let agent = find(&mut core, &a, &words[0])?;
            let now = core.call::<AgentsGet>(&agent)?;
            (Some(agent.id), content(now))
        }
    };
    set(&a, &mut content)?;
    let name = interrupt::name();
    interrupt::cancel_on_signal(&name);
    let reply = core.call::<AgentsTry>(&AgentsTryParams {
        product,
        content,
        id,
        question,
        meeting: Some(name),
    });
    if interrupt::happened() {
        return Ok(interrupt::EXIT_CODE);
    }
    let r = reply?;
    println!("{}", r.answer);
    eprintln!("\n{}. {}", r.provider.name, cost(&r.cost));
    Ok(0)
}

fn templates(argv: &[String]) -> Result<i32, Fail> {
    let (a, _) = parse(argv, &[("json", Kind::Flag)], 0)?;
    let r = Core::connect()?.call::<AgentsTemplates>(&Empty {})?;
    if a.flag("json") {
        println!("{}", json::pretty(&r));
        return Ok(0);
    }
    let rows: Vec<_> = r
        .templates
        .into_iter()
        .map(|t| vec![t.id, t.content.name, t.content.purpose])
        .collect();
    table(&rows);
    Ok(0)
}

fn providers(argv: &[String]) -> Result<i32, Fail> {
    let options = [("recheck", Kind::Flag), ("json", Kind::Flag)];
    let (a, _) = parse(argv, &options, 0)?;
    let r = Core::connect()?.call::<AgentsProviders>(&AgentsProvidersParams {
        recheck: a.flag("recheck"),
    })?;
    if a.flag("json") {
        println!("{}", json::pretty(&r));
        return Ok(0);
    }
    for p in &r.providers {
        let state = match (&p.state.message, &p.state.version) {
            (Some(message), _) => message.clone(),
            (None, Some(version)) => format!("Ready, version {version}."),
            (None, None) => "Ready.".into(),
        };
        println!("{} ({}): {state}", p.provider.name, p.provider.id.key());
        let models: Vec<&str> = p.models.iter().map(|m| m.id.as_str()).collect();
        if !models.is_empty() {
            println!("  Models: {}", models.join(", "));
        }
    }
    Ok(0)
}
