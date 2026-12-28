//! `roles apply`: `roster-apply.ts`. A stage is a folder with `brief.json`,
//! `roster.json`, `agents/<id>.md` and, optionally, `stories.json`. The plan
//! compares it with the database. `write_plan` stores it: the brief, the
//! agents of the project, the roster and the stories block, in one transaction. An inline stage holds the same files as text: `InlineStage`
//! writes them into a private temporary folder, so the folder rules apply.

use crate::agents::{self, Agent, New, text};
use crate::registry::{self, Product, Registry};
use crate::roster::{Brief, check_roster, js_text};
use agentsi_proto::agents_api::Author;
use agentsi_proto::roles_api::{ApplyPlan, ChangeStatus, FileChange};
use agentsi_store::read;
use rusqlite::{Connection, Transaction, params};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;

/// The stage in `stories.json`.
#[derive(Debug, Clone, PartialEq)]
enum StageStories {
    /// No file: leave the block as it is.
    Absent,
    /// `null`: turn Stories mode off.
    Off,
    Block(Value),
}

#[derive(Debug, Clone)]
pub struct Stage {
    roster: Vec<String>,
    /// Stage-relative path to file text: `brief.json` and `agents/<id>.md`.
    files: BTreeMap<String, String>,
    brief: Value,
    overlays: BTreeMap<String, String>,
    /// The agents that the overlays make.
    agents: Vec<Agent>,
    stories: StageStories,
}

/// A plan with the stage that it comes from.
#[derive(Debug, Clone)]
pub struct Planned {
    pub plan: ApplyPlan,
    stage: Stage,
    /// The product as the registry will hold it.
    product: Product,
}

pub type Outcome = std::result::Result<Planned, Vec<String>>;

/// The outcome of a plan, and the warnings that loading the roster gave.
pub type Planning = (Outcome, Vec<String>);

fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

fn read_stage(dir: &Path) -> (Option<Stage>, Vec<String>) {
    let mut failures = Vec::new();
    let text = |name: &str| std::fs::read_to_string(dir.join(name)).ok();
    let brief_text = text("brief.json");
    let roster_text = text("roster.json");
    if brief_text.is_none() {
        failures.push("Stage has no brief.json.".to_string());
    }
    if roster_text.is_none() {
        failures.push("Stage has no roster.json.".to_string());
    }
    let mut roster = Vec::new();
    if let Some(t) = &roster_text {
        match serde_json::from_str::<Value>(t) {
            Ok(Value::Array(items)) if items.iter().all(Value::is_string) => {
                roster = items
                    .iter()
                    .filter_map(|i| i.as_str().map(String::from))
                    .collect();
            }
            Ok(_) => failures.push("roster.json must be an array of agent ids.".into()),
            Err(e) => failures.push(format!("roster.json is not valid JSON: {e}")),
        }
    }
    let mut brief = None;
    if let Some(t) = &brief_text {
        match serde_json::from_str::<Value>(t) {
            Ok(v) => brief = Some(v),
            Err(e) => failures.push(format!("brief.json is not valid JSON: {e}")),
        }
    }
    let mut stories = StageStories::Absent;
    if let Some(t) = text("stories.json") {
        match serde_json::from_str::<Value>(&t) {
            Ok(Value::Null) => stories = StageStories::Off,
            Ok(v @ Value::Object(_)) => stories = StageStories::Block(v),
            Ok(_) => failures.push("stories.json must be an object or null.".into()),
            Err(e) => failures.push(format!("stories.json is not valid JSON: {e}")),
        }
    }
    let mut files = BTreeMap::new();
    if let Some(t) = brief_text {
        files.insert("brief.json".to_string(), t);
    }
    let mut overlays = BTreeMap::new();
    if let Ok(entries) = std::fs::read_dir(dir.join("agents")) {
        let mut names: Vec<String> = entries
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|n| n.ends_with(".md"))
            .collect();
        names.sort();
        for name in names {
            let body = std::fs::read_to_string(dir.join("agents").join(&name)).unwrap_or_default();
            overlays.insert(name[..name.len() - 3].to_string(), body.clone());
            files.insert(format!("agents/{name}"), body);
        }
    }
    // A brief that is `null` (or another falsy value) gives no stage and no failure, as in TypeScript.
    match brief {
        Some(brief) if failures.is_empty() && truthy(&brief) => (
            Some(Stage {
                roster,
                files,
                brief,
                overlays,
                agents: Vec::new(),
                stories,
            }),
            failures,
        ),
        _ => (None, failures),
    }
}

/// The file names that a stage can hold: `brief.json`, `roster.json`, `stories.json`
/// and `agents/<id>.md`. An agent id has letters, digits, `.`, `-` and `_`, and does not
/// start with `.`.
pub fn stage_key_ok(key: &str) -> bool {
    if matches!(key, "brief.json" | "roster.json" | "stories.json") {
        return true;
    }
    let Some(id) = key
        .strip_prefix("agents/")
        .and_then(|k| k.strip_suffix(".md"))
    else {
        return false;
    };
    !id.is_empty()
        && !id.starts_with('.')
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

/// An inline stage on disk: a temporary folder with mode 0700. Drop deletes it.
pub struct InlineStage(tempfile::TempDir);

impl InlineStage {
    /// Writes `files` into a new folder. Each key must pass `stage_key_ok`.
    pub fn write(files: &BTreeMap<String, String>) -> std::result::Result<InlineStage, String> {
        if let Some(bad) = files.keys().find(|k| !stage_key_ok(k)) {
            return Err(format!(
                "\"{bad}\" is not a stage file. Use brief.json, roster.json, stories.json or agents/<id>.md."
            ));
        }
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::Builder::new()
            .prefix("agentsi-stage-")
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir()
            .map_err(|e| format!("cannot make the stage folder: {e}"))?;
        std::fs::create_dir(dir.path().join("agents"))
            .map_err(|e| format!("cannot make the stage folder: {e}"))?;
        for (name, text) in files {
            std::fs::write(dir.path().join(name), text)
                .map_err(|e| format!("cannot write the stage file {name}: {e}"))?;
        }
        Ok(InlineStage(dir))
    }

    pub fn path(&self) -> &Path {
        self.0.path()
    }
}

/// The block with its keys in registry order, so two blocks compare by value.
pub fn normal_stories(block: &Value) -> Value {
    let mut out = Map::new();
    for key in ["repo", "test", "gate", "budget_usd"] {
        if let Some(v) = block.get(key) {
            out.insert(key.into(), v.clone());
        }
    }
    Value::Object(out)
}

/// Why the stories block `block` cannot be the one of `product`.
pub fn stories_problems(product: &Product, block: &Value) -> Vec<String> {
    let allowed = ["repo", "test", "gate", "budget_usd"];
    let extra: Vec<&str> = block
        .as_object()
        .into_iter()
        .flat_map(|m| m.keys().map(String::as_str))
        .filter(|k| !allowed.contains(k))
        .collect();
    if !extra.is_empty() {
        return vec![format!(
            "stories.json has unknown keys: {}.",
            extra.join(", ")
        )];
    }
    let repo = block.get("repo");
    if let Some(r) = repo {
        let ok = r
            .as_str()
            .is_some_and(|p| Path::new(p).is_absolute() && Path::new(p).is_dir());
        if !ok {
            return vec![format!(
                "stories.json repo must be an existing absolute path to a directory, got \"{}\".",
                js_text(Some(r))
            )];
        }
    }
    let id = &product.id;
    if repo.is_none() && product.paths.is_empty() {
        return vec![format!("Product {id} has no path for its stories repo.")];
    }
    if !block
        .get("test")
        .and_then(Value::as_str)
        .is_some_and(|t| t.contains("{files}"))
    {
        return vec![format!(
            "The stories block of {id} needs a test command with {{files}}."
        )];
    }
    let gate_ok = block
        .get("gate")
        .and_then(Value::as_array)
        .is_some_and(|g| {
            !g.is_empty()
                && g.iter()
                    .all(|c| c.as_str().is_some_and(|s| !s.trim().is_empty()))
        });
    if !gate_ok {
        return vec![format!(
            "The stories block of {id} needs gate as a list of commands."
        )];
    }
    let budget = block.get("budget_usd");
    let budget_ok = budget.is_none_or(|b| b.as_f64().is_some_and(|f| f.is_finite() && f > 0.0));
    if !budget_ok {
        return vec![format!(
            "The stories block of {id} needs budget_usd as a positive number of USD, got {}.",
            budget.map_or("undefined".into(), Value::to_string)
        )];
    }
    Vec::new()
}

fn unified_diff(before: &str, after: &str) -> String {
    let Ok(dir) = tempfile::tempdir() else {
        return String::new();
    };
    if std::fs::write(dir.path().join("before"), before).is_err()
        || std::fs::write(dir.path().join("after"), after).is_err()
    {
        return String::new();
    }
    let out = Command::new("git")
        .args([
            "diff",
            "--no-index",
            "--no-color",
            "--unified=2",
            "--",
            "before",
            "after",
        ])
        .current_dir(dir.path())
        .env("GIT_TERMINAL_PROMPT", "0")
        .output();
    let text = out
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    text.split('\n')
        .filter(|l| {
            !(l.starts_with("diff --git")
                || l.starts_with("index ")
                || l.starts_with("--- ")
                || l.starts_with("+++ "))
        })
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

/// What the database holds, as the stage files it would come from. A brief
/// equal to the stage's keeps the stage's text. An agent that was off before is not a part of
/// the setup, so a stage without it leaves it alone.
fn current_files(
    c: &Connection,
    product: &Product,
    stage: &Stage,
) -> super::Result<BTreeMap<String, String>> {
    let mut files = BTreeMap::new();
    if let Some(brief) = read::brief(c, &product.id)? {
        let text = if brief == stage.brief {
            stage.files["brief.json"].clone()
        } else {
            serde_json::to_string_pretty(&brief).unwrap_or_default() + "\n"
        };
        files.insert("brief.json".to_string(), text);
    }
    for agent in agents::of(c, &product.id)? {
        let named = product.roles.contains(&agent.id) || stage.roster.contains(&agent.id);
        if agent.archived_at.is_none() && (named || stage.overlays.contains_key(&agent.id)) {
            files.insert(
                format!("agents/{}.md", agent.id),
                agents::text_of(c, &agent)?,
            );
        }
    }
    Ok(files)
}

/// The agents that the overlays of a stage make, and their texts in place of the ones of the
/// stage, so two texts compare by what the agent does. The roster check found each `extends`.
fn stage_agents(
    c: &Connection,
    product: &str,
    stage: &mut Stage,
    warnings: &mut Vec<String>,
) -> super::Result<()> {
    for (id, body) in &stage.overlays {
        let parts = text::parse(id, body, warnings);
        let template = parts.extends.clone();
        let before = agents::find(c, product, id)?;
        let before = before.as_ref().filter(|a| a.archived_at.is_none());
        let parent = match &template {
            Some(t) => agents::shared(c, t)?.map(|a| agents::base_of(before, a)),
            None => None,
        };
        let agent = Agent {
            product: product.into(),
            id: id.clone(),
            template,
            version: 0,
            at: String::new(),
            author: Author::Owner,
            archived_at: None,
            content: parts.agent(id, parent.as_ref(), before.map(|a| &a.content)),
        };
        stage.files.insert(
            format!("agents/{id}.md"),
            text::render(&agent, parent.as_ref()),
        );
        stage.agents.push(agent);
    }
    Ok(())
}

/// The value as JavaScript holds it: a number such as `5.0` is `5`.
fn canon(v: &Value) -> Value {
    match v {
        Value::Array(items) => items.iter().map(canon).collect(),
        Value::Object(map) => {
            Value::Object(map.iter().map(|(k, x)| (k.clone(), canon(x))).collect())
        }
        Value::Number(n) if n.is_f64() => match n.as_f64() {
            Some(f) if f.fract() == 0.0 && f.abs() < 9e15 => Value::from(f as i64),
            _ => v.clone(),
        },
        other => other.clone(),
    }
}

fn stories_changed(before: &Option<Value>, after: &Option<Value>) -> bool {
    let norm = |s: &Option<Value>| s.as_ref().map(|b| canon(&normal_stories(b)));
    norm(before) != norm(after)
}

/// Validates the stage and compares it with the database. Nothing is written.
/// `product` is the registered product, or the product to register.
pub fn plan_apply(
    c: &Connection,
    stage_dir: &Path,
    product: &Product,
    register: bool,
) -> super::Result<Planning> {
    let (stage, failures) = read_stage(stage_dir);
    let Some(mut stage) = stage else {
        return Ok((Err(failures), Vec::new()));
    };
    if register && Registry::load(c)?.product(&product.id).is_ok() {
        let taken = format!("Product \"{}\" is already registered.", product.id);
        return Ok((Err(vec![taken]), Vec::new()));
    }
    let stories_before = registry::stories(c, &product.id)?.filter(|_| !register);
    let stories_after = match &stage.stories {
        StageStories::Absent => stories_before.clone(),
        StageStories::Off => None,
        StageStories::Block(b) => Some(normal_stories(b)),
    };
    let next = Product {
        roles: stage.roster.clone(),
        ..product.clone()
    };

    let brief: Brief = serde_json::from_value(stage.brief.clone()).unwrap_or_default();
    let mut warnings = Vec::new();
    stage_agents(c, &next.id, &mut stage, &mut warnings)?;
    let mut problems = check_roster(c, &next, Some(&stage.overlays), Some(&brief))?;
    if let StageStories::Block(b) = &stage.stories {
        problems.extend(stories_problems(&next, b));
    }
    if !problems.is_empty() {
        return Ok((Err(problems), warnings));
    }

    let before = current_files(c, product, &stage)?;
    let paths: BTreeSet<&String> = before.keys().chain(stage.files.keys()).collect();
    let mut changes = Vec::new();
    for path in paths {
        let (a, b) = (before.get(path), stage.files.get(path));
        if a == b {
            continue;
        }
        let (status, diff) = match (a, b) {
            (None, _) => (ChangeStatus::New, String::new()),
            (_, None) => (ChangeStatus::Removed, String::new()),
            (Some(a), Some(b)) => (ChangeStatus::Changed, unified_diff(a, b)),
        };
        changes.push(FileChange {
            path: path.clone(),
            status,
            diff,
        });
    }
    let plan = ApplyPlan {
        product: product.id.clone(),
        register,
        roster_before: if register {
            Vec::new()
        } else {
            product.roles.clone()
        },
        roster_after: stage.roster.clone(),
        changes,
        stories_changed: stories_changed(&stories_before, &stories_after),
        stories_before,
        stories_after,
    };
    let planned = Planned {
        plan,
        stage,
        product: next,
    };
    Ok((Ok(planned), warnings))
}

/// Saves an agent of a stage: a new one, or the next version of the one that it replaces.
fn write_agent(tx: &Transaction, next: &Agent) -> super::Result<()> {
    let Some(before) = agents::find(tx, &next.product, &next.id)? else {
        let new = New {
            product: &next.product,
            id: &next.id,
            template: next.template.as_deref(),
            author: Author::Owner,
            note: Some("Setup"),
        };
        agents::add(tx, &new, &next.content)?;
        return Ok(());
    };
    agents::set_live(tx, &before)?;
    tx.execute(
        "update agents set template = ?3 where product = ?1 and id = ?2",
        params![next.product, next.id, next.template],
    )?;
    agents::save(tx, &before, &next.content, Author::Owner, Some("Setup"))?;
    Ok(())
}

/// Writes a plan in the transaction `tx`.
pub fn write_plan(tx: &Transaction, planned: &Planned) -> super::Result<()> {
    let id = &planned.plan.product;
    for change in &planned.plan.changes {
        if change.path == "brief.json" {
            if change.status == ChangeStatus::Removed {
                tx.execute("delete from briefs where product = ?1", [id])?;
            } else {
                let data = serde_json::to_string(&planned.stage.brief).unwrap_or_default();
                tx.execute(
                    "insert into briefs (product, data) values (?1, ?2) \
                     on conflict (product) do update set data = excluded.data",
                    params![id, data],
                )?;
            }
            continue;
        }
        let agent = &change.path["agents/".len()..change.path.len() - ".md".len()];
        if change.status == ChangeStatus::Removed {
            let own = agents::get(tx, id, agent)?;
            let left = !planned.plan.roster_after.iter().any(|a| a == agent);
            let was_on = left.then(|| (id.clone(), String::new()));
            agents::set_archived(tx, &own, &was_on.into_iter().collect())?;
        } else if let Some(next) = planned.stage.agents.iter().find(|a| a.id == agent) {
            write_agent(tx, next)?;
        }
    }
    if planned.plan.register {
        registry::add(tx, &planned.product)?;
    }
    registry::set_roster(tx, id, &planned.plan.roster_after)?;
    if planned.plan.stories_changed {
        let block = planned.plan.stories_after.as_ref().map(canon);
        registry::set_stories(tx, id, block.as_ref())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const BRIEF: &str = r#"{"version":1,"product":{"what":"w","audience":"a","stage":"idea"},"objectives":[{"id":"o1","text":"t","signal":"s","due":"2030-01-01"}],"north_stars":[],"roles":{"pm":"x","dev":"y","dev.api":"z"}}"#;

    struct Env {
        _dir: tempfile::TempDir,
        stage: std::path::PathBuf,
        conn: Connection,
    }

    fn env() -> Env {
        let dir = tempfile::tempdir().unwrap();
        let stage = dir.path().join("stage");
        std::fs::create_dir_all(stage.join("agents")).unwrap();
        std::fs::write(stage.join("brief.json"), BRIEF).unwrap();
        std::fs::write(stage.join("roster.json"), r#"["pm","dev","dev.api"]"#).unwrap();
        std::fs::write(
            stage.join("agents/dev.api.md"),
            "---\nextends: dev\n---\nAPI.",
        )
        .unwrap();
        let conn = agentsi_store::db::open_writer(&dir.path().join("t.db")).unwrap();
        registry::add(&conn, &product()).unwrap();
        agents::bring::run(&conn).unwrap();
        Env {
            stage,
            conn,
            _dir: dir,
        }
    }

    fn product() -> Product {
        Product {
            id: "p".into(),
            name: "P".into(),
            paths: vec!["/x".into()],
            status: "active".into(),
            roles: vec!["pm".into()],
        }
    }

    fn plan(e: &Env) -> Outcome {
        let registry = Registry::load(&e.conn).unwrap();
        let product = registry.product("p").unwrap();
        plan_apply(&e.conn, &e.stage, product, false).unwrap().0
    }

    #[test]
    fn a_valid_stage_plans_two_new_files_and_a_new_roster() {
        let e = env();
        let p = plan(&e).unwrap();
        let paths: Vec<_> = p
            .plan
            .changes
            .iter()
            .map(|c| (c.path.as_str(), c.status))
            .collect();
        assert_eq!(
            paths,
            [
                ("agents/dev.api.md", ChangeStatus::New),
                ("brief.json", ChangeStatus::New)
            ]
        );
        assert_eq!(p.plan.roster_after, ["pm", "dev", "dev.api"]);
        assert!(!p.plan.stories_changed);
    }

    #[test]
    fn a_stage_with_a_missing_file_or_a_bad_roster_fails() {
        let e = env();
        std::fs::remove_file(e.stage.join("brief.json")).unwrap();
        std::fs::write(e.stage.join("roster.json"), r#"[1]"#).unwrap();
        assert_eq!(
            plan(&e).unwrap_err(),
            [
                "Stage has no brief.json.",
                "roster.json must be an array of agent ids."
            ]
        );
    }

    #[test]
    fn a_stage_that_breaks_the_roster_rules_lists_each_failure() {
        let e = env();
        std::fs::write(e.stage.join("roster.json"), r#"["pm","pm","nobody"]"#).unwrap();
        let failures = plan(&e).unwrap_err();
        assert!(failures.contains(&"Agent \"pm\" is repeated in the roster.".to_string()));
        assert!(
            failures
                .iter()
                .any(|f| f.starts_with("Agent \"nobody\": There is no agent"))
        );
    }

    #[test]
    fn writing_a_plan_stores_the_files_and_the_roster() {
        let mut e = env();
        let p = plan(&e).unwrap();
        let tx = e.conn.transaction().unwrap();
        write_plan(&tx, &p).unwrap();
        tx.commit().unwrap();
        let api = agents::get(&e.conn, "p", "dev.api").unwrap();
        assert_eq!(
            agents::text_of(&e.conn, &api).unwrap(),
            "---\nextends: dev\n---\nAPI."
        );
        let dev = agents::templates::get("dev").unwrap();
        assert_eq!(
            api.content.prompt,
            format!("{}\n\n## This product\n\nAPI.", dev.prompt)
        );
        assert_eq!(
            read::brief(&e.conn, "p").unwrap().unwrap()["product"]["stage"],
            "idea"
        );
        let after = Registry::load(&e.conn).unwrap();
        assert_eq!(after.products[0].roles, ["pm", "dev", "dev.api"]);
        assert_eq!(registry::stories(&e.conn, "p").unwrap(), None);
        // The same stage again changes nothing in the database.
        let again = plan(&e).unwrap();
        assert!(again.plan.changes.is_empty());
    }

    #[test]
    fn a_changed_overlay_has_a_diff_and_a_missing_one_is_removed() {
        let mut e = env();
        let p = plan(&e).unwrap();
        let tx = e.conn.transaction().unwrap();
        write_plan(&tx, &p).unwrap();
        tx.commit().unwrap();
        std::fs::write(
            e.stage.join("agents/dev.api.md"),
            "---\nextends: dev\n---\nREST API.",
        )
        .unwrap();
        let p = plan(&e).unwrap();
        assert_eq!(p.plan.changes.len(), 1);
        assert_eq!(p.plan.changes[0].status, ChangeStatus::Changed);
        assert!(p.plan.changes[0].diff.contains("-API."));
        assert!(p.plan.changes[0].diff.contains("+REST API."));
        std::fs::remove_file(e.stage.join("agents/dev.api.md")).unwrap();
        std::fs::write(e.stage.join("roster.json"), r#"["pm","dev"]"#).unwrap();
        std::fs::write(
            e.stage.join("brief.json"),
            BRIEF.replace(r#","dev.api":"z""#, ""),
        )
        .unwrap();
        let p = plan(&e).unwrap();
        assert_eq!(p.plan.changes[0].status, ChangeStatus::Removed);
    }

    #[test]
    fn stories_are_checked_and_a_registered_product_is_added() {
        let mut e = env();
        std::fs::write(
            e.stage.join("stories.json"),
            r#"{"test":"run","gate":["g"]}"#,
        )
        .unwrap();
        assert_eq!(
            plan(&e).unwrap_err(),
            ["The stories block of p needs a test command with {files}."]
        );
        std::fs::write(
            e.stage.join("stories.json"),
            r#"{"test":"run {files}","gate":["g"],"x":1}"#,
        )
        .unwrap();
        assert_eq!(plan(&e).unwrap_err(), ["stories.json has unknown keys: x."]);
        std::fs::write(
            e.stage.join("stories.json"),
            r#"{"test":"run {files}","gate":["g"],"budget_usd":2}"#,
        )
        .unwrap();
        let p = plan(&e).unwrap();
        assert!(p.plan.stories_changed);

        let new = Product {
            id: "q".into(),
            name: "Q".into(),
            paths: vec!["/q".into()],
            status: "active".into(),
            roles: vec![],
        };
        let p = plan_apply(&e.conn, &e.stage, &new, true)
            .unwrap()
            .0
            .unwrap();
        assert_eq!(p.plan.roster_before, Vec::<String>::new());
        let tx = e.conn.transaction().unwrap();
        write_plan(&tx, &p).unwrap();
        tx.commit().unwrap();
        let after = Registry::load(&e.conn).unwrap();
        assert_eq!(after.products.len(), 2);
        assert_eq!(
            after.products[1],
            Product {
                roles: ["pm", "dev", "dev.api"].map(String::from).to_vec(),
                ..new.clone()
            }
        );
        assert_eq!(
            registry::stories(&e.conn, "q").unwrap().unwrap(),
            serde_json::json!({"test": "run {files}", "gate": ["g"], "budget_usd": 2})
        );
        let twice = plan_apply(&e.conn, &e.stage, &new, true).unwrap().0;
        assert_eq!(twice.unwrap_err(), ["Product \"q\" is already registered."]);
    }

    #[test]
    fn an_inline_stage_takes_only_the_stage_names_and_is_private() {
        for ok in [
            "brief.json",
            "roster.json",
            "stories.json",
            "agents/dev.api.md",
        ] {
            assert!(stage_key_ok(ok), "{ok}");
        }
        for bad in [
            "../brief.json",
            "agents/.md",
            "agents/../x.md",
            "agents/a/b.md",
            "notes.txt",
            "agents/.x.md",
        ] {
            assert!(!stage_key_ok(bad), "{bad}");
        }
        use std::os::unix::fs::PermissionsExt;
        let files = BTreeMap::from([("agents/dev.api.md".to_string(), "x".to_string())]);
        let stage = InlineStage::write(&files).unwrap();
        let path = stage.path().to_path_buf();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
        assert_eq!(
            std::fs::read_to_string(path.join("agents/dev.api.md")).unwrap(),
            "x"
        );
        drop(stage);
        assert!(!path.exists());
    }
}
