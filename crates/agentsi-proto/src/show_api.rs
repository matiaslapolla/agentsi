//! What an agent shows in a conversation: the components behind the one MCP tool `show`, and
//! `threads.show`, which stores one. Spec: `docs/specs/redesign-u1-chat.md`.
//!
//! A conversation has 12 components. The screen makes two of them from the work of the agent, the
//! block of steps and the permission card. The other ten are the variants of [`View`] that
//! [`offered`] has. The last four variants are from before 0.3.0: no agent can show one now, and
//! an old conversation still has them.

use std::path::Component;

use crate::method::{Catalog, Method};
use crate::rpc::ErrorKind;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub fn register(c: &mut Catalog) {
    c.method::<ThreadsShow>();
}

/// The limits of the data that an agent gives.
pub const TEXT_MAX: usize = 200;
/// The longest link and path, in bytes.
const LINK_MAX: usize = 2000;
pub const COLUMNS_MAX: usize = 12;
pub const ROWS_MAX: usize = 200;
pub const POINTS_MAX: usize = 50;
pub const ITEMS_MAX: usize = 30;
pub const QUESTIONS_MAX: usize = 4;
pub const OPTIONS_MAX: usize = 6;

/// One component. The doc comment of each variant tells an agent when to show it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum View {
    /// Asks the owner 1 to 4 questions with 2 to 6 options each. The owner can also write another
    /// answer. The next message has the answers. Use it when you cannot go on without a choice.
    Question { questions: Vec<Question> },
    /// Shows the steps of a plan, 1 to 30, with the state of each one. The owner can approve it
    /// or change it. Use it before work with several steps, and show it again when it changes.
    Plan {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        steps: Vec<PlanStep>,
    },
    /// Shows the changed files with their diff: the ones of this conversation, or with `story` the
    /// ones of the branch of a story. Use it after you changed files.
    Changes {
        /// The id of a story, such as S014. Without it: this conversation.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        story: Option<String>,
    },
    /// Shows the results of tests, builds or CI, 1 to 30. Use it when you ran or read checks.
    Checks { title: String, checks: Vec<Check> },
    /// Shows decisions of the project with Approve and Reject. Use it when the owner asks what
    /// waits, or when your answer names decisions. The ids come from pending_decisions.
    Decisions { ids: Vec<i64> },
    /// Shows one story with its state and its acceptance criteria. The id looks like S014 or T003.
    Story { id: String },
    /// Shows 1 to 30 tickets with their state. The ids, such as C007, come from list_tickets.
    Tickets { ids: Vec<String> },
    /// Shows a small table: 1 to 12 columns, at most 200 rows, each row as long as columns, at
    /// most 200 characters in a cell. Use it to compare things on a few fields.
    Table {
        title: String,
        columns: Vec<String>,
        rows: Vec<Vec<String>>,
    },
    /// Shows a chart of one series: 1 to 50 finite values, and one label for each. A pie takes no
    /// negative value. Use it when numbers read better as a picture.
    Chart {
        chart: ChartKind,
        title: String,
        labels: Vec<String>,
        values: Vec<f64>,
    },
    /// Shows one file of the project with a button that opens it. The path is relative to the
    /// project folder. Use it for a report or a file that you wrote.
    File {
        path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
    },
    /// Before 0.3.0: the priorities of one minutes.
    Priorities { minutes_id: String },
    /// Before 0.3.0: the diff of the branch of a story.
    Diff { story_id: String },
    /// Before 0.3.0: a list that the owner could check.
    Checklist { title: String, items: Vec<String> },
    /// Before 0.3.0: a page of HTML. The app never draws it and never opens it.
    Page { title: String, html: String },
}

/// The kinds that an agent can show now, in the order of [`View`].
const OFFERED: [&str; 10] = [
    "question",
    "plan",
    "changes",
    "checks",
    "decisions",
    "story",
    "tickets",
    "table",
    "chart",
    "file",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Question {
    pub text: String,
    pub options: Vec<String>,
    /// True: the owner can choose several options.
    #[serde(default)]
    pub multi: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanStep {
    pub text: String,
    #[serde(default)]
    pub status: PlanStatus,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PlanStatus {
    #[default]
    Todo,
    Doing,
    Done,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Check {
    pub name: String,
    pub state: CheckState,
    /// An address that starts with `https://`. It opens in the browser when the owner presses it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CheckState {
    Passed,
    Failed,
    Running,
    Skipped,
}

/// The kind of a chart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChartKind {
    Bar,
    Line,
    Area,
    Pie,
}

fn long(what: &str, text: &str) -> Result<(), String> {
    match text.chars().count() {
        0 => Err(format!("{what} is empty.")),
        n if n > TEXT_MAX => Err(format!(
            "{what} has {n} characters. The limit is {TEXT_MAX}."
        )),
        _ => Ok(()),
    }
}

/// The limit of a link and of a path.
fn short(what: &str, text: &str) -> Result<(), String> {
    match text.len() {
        n if n > LINK_MAX => Err(format!("{what} has {n} bytes. The limit is {LINK_MAX}.")),
        _ => Ok(()),
    }
}

fn count(what: &str, n: usize, min: usize, max: usize) -> Result<(), String> {
    if n < min || n > max {
        return Err(format!("{what} has {n} entries. Give {min} to {max}."));
    }
    Ok(())
}

impl View {
    /// The component of `data`, as an agent gives it, or why it is none.
    pub fn read(data: &Value) -> Result<View, String> {
        let kind = data["kind"].as_str().unwrap_or_default();
        if !OFFERED.contains(&kind) {
            return Err(format!(
                "The kind \"{kind}\" does not exist. Use one of: {}.",
                OFFERED.join(", ")
            ));
        }
        let view: View = serde_json::from_value(data.clone())
            .map_err(|e| format!("The {kind} is not valid: {e}."))?;
        view.check()?;
        Ok(view)
    }

    /// The limits that the schema cannot say. The text names the place, for the agent.
    fn check(&self) -> Result<(), String> {
        match self {
            View::Question { questions } => {
                count("questions", questions.len(), 1, QUESTIONS_MAX)?;
                for (n, q) in questions.iter().enumerate() {
                    long(&format!("Question {}", n + 1), &q.text)?;
                    count(
                        &format!("options of question {}", n + 1),
                        q.options.len(),
                        2,
                        OPTIONS_MAX,
                    )?;
                    for o in &q.options {
                        long(&format!("An option of question {}", n + 1), o)?;
                    }
                }
            }
            View::Plan { title, steps } => {
                title.as_deref().map_or(Ok(()), |t| long("title", t))?;
                count("steps", steps.len(), 1, ITEMS_MAX)?;
                for (n, s) in steps.iter().enumerate() {
                    long(&format!("Step {}", n + 1), &s.text)?;
                }
            }
            View::Checks { title, checks } => {
                long("title", title)?;
                count("checks", checks.len(), 1, ITEMS_MAX)?;
                for (n, c) in checks.iter().enumerate() {
                    long(&format!("Check {}", n + 1), &c.name)?;
                    if let Some(link) = &c.link {
                        short(&format!("The link of check {}", n + 1), link)?;
                    }
                    if c.link
                        .as_deref()
                        .is_some_and(|l| !l.starts_with("https://"))
                    {
                        return Err(format!(
                            "The link of check {} does not start with https://.",
                            n + 1
                        ));
                    }
                }
            }
            View::Decisions { ids } => count("ids", ids.len(), 1, ITEMS_MAX)?,
            View::Tickets { ids } => count("ids", ids.len(), 1, ITEMS_MAX)?,
            View::Table {
                title,
                columns,
                rows,
            } => {
                long("title", title)?;
                count("columns", columns.len(), 1, COLUMNS_MAX)?;
                count("rows", rows.len(), 0, ROWS_MAX)?;
                for (n, row) in rows.iter().enumerate() {
                    if row.len() != columns.len() {
                        return Err(format!(
                            "Row {} has {} cells, but the table has {} columns.",
                            n + 1,
                            row.len(),
                            columns.len()
                        ));
                    }
                }
                let cells = columns.iter().chain(rows.iter().flatten());
                for cell in cells.filter(|c| !c.is_empty()) {
                    long("A cell", cell)?;
                }
            }
            View::Chart {
                chart,
                title,
                labels,
                values,
            } => {
                long("title", title)?;
                count("values", values.len(), 1, POINTS_MAX)?;
                if labels.len() != values.len() {
                    return Err(format!(
                        "labels has {} entries and values has {}. Give one label for each value.",
                        labels.len(),
                        values.len()
                    ));
                }
                for (n, (label, value)) in labels.iter().zip(values).enumerate() {
                    if !label.is_empty() {
                        long(&format!("Label {}", n + 1), label)?;
                    }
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
            }
            View::File { path, title } => {
                title.as_deref().map_or(Ok(()), |t| long("title", t))?;
                short("path", path)?;
                let parts = || std::path::Path::new(path).components();
                let inside = parts().all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
                    && parts().any(|c| matches!(c, Component::Normal(_)));
                if !inside {
                    return Err(format!(
                        "\"{path}\" is not a relative path inside the project folder. Give one \
                         such as docs/plan.md."
                    ));
                }
            }
            View::Changes { .. }
            | View::Story { .. }
            | View::Priorities { .. }
            | View::Diff { .. }
            | View::Checklist { .. }
            | View::Page { .. } => {}
        }
        Ok(())
    }
}

/// The JSON Schema of each component that an agent can show, in the order of [`View`].
pub fn offered() -> Vec<Value> {
    let generator = schemars::generate::SchemaSettings::draft2020_12()
        .with(|s| s.inline_subschemas = true)
        .into_generator();
    let root = generator.into_root_schema_for::<View>().to_value();
    let all = root["oneOf"].as_array().cloned().unwrap_or_default();
    all.into_iter()
        .filter(|v| {
            v["properties"]["kind"]["const"]
                .as_str()
                .is_some_and(|k| OFFERED.contains(&k))
        })
        .collect()
}

/// The name of the MCP tool.
pub const TOOL: &str = "show";

/// The `tools/list` entry of the tool: one argument, `view`, which is one of the components. A
/// model provider takes no `oneOf` at the top of a schema.
pub fn tool() -> Value {
    json!({
        "name": TOOL,
        "description": "Shows one component in the conversation, in place of a long text. Say \
            what matters in your answer too. Data that is not valid shows as text.",
        "inputSchema": {
            "type": "object",
            "properties": {"view": {"oneOf": offered()}},
            "required": ["view"],
            "additionalProperties": false,
        },
    })
}

pub struct ThreadsShow;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsShowParams {
    /// The session id of `agentsi mcp`. It names one agent in one conversation.
    pub session: String,
    /// The component, as the agent gave it.
    pub view: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsShowResult {
    /// The item in the conversation.
    pub seq: i64,
    /// Why the data is there as text and not as a component. Null: the component shows.
    pub as_text: Option<String>,
}

impl Method for ThreadsShow {
    const NAME: &'static str = "threads.show";
    const DESCRIPTION: &'static str = "For agentsi mcp: an agent shows a component in its \
        conversation. Data that is no component, or that names a thing that the project does not \
        have, is stored as a `text` item, and `as_text` says why. `not_found` when the \
        conversation is gone.";
    const ERRORS: &'static [ErrorKind] = &[ErrorKind::NotFound, ErrorKind::Unavailable];
    type Params = ThreadsShowParams;
    type Result = ThreadsShowResult;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tool_offers_ten_components_and_none_of_the_old_ones() {
        let all = offered();
        let kinds: Vec<_> = all
            .iter()
            .map(|v| v["properties"]["kind"]["const"].as_str().unwrap())
            .collect();
        assert_eq!(kinds, OFFERED);
        assert!(all.iter().all(|v| v["description"].is_string()));
        assert_eq!(tool()["inputSchema"]["type"], "object");
        for old in [
            json!({"kind": "page", "title": "T", "html": "<p>"}),
            json!({"kind": "checklist", "title": "T", "items": ["a"]}),
        ] {
            assert!(View::read(&old).unwrap_err().contains("does not exist"));
        }
    }

    #[test]
    fn data_that_is_not_valid_says_why() {
        for (data, why) in [
            (json!("x"), "does not exist"),
            (json!({"kind": "map"}), "\"map\" does not exist"),
            (json!({"kind": "story"}), "missing field `id`"),
            (
                json!({"kind": "story", "id": "S1", "x": 1}),
                "unknown field",
            ),
            (json!({"kind": "tickets", "ids": []}), "ids has 0 entries"),
            (
                json!({"kind": "table", "title": "T", "columns": ["a"], "rows": [["1", "2"]]}),
                "Row 1 has 2 cells",
            ),
            (
                json!({"kind": "chart", "chart": "pie", "title": "T", "labels": ["a"], "values": [-1.0]}),
                "negative",
            ),
            (
                json!({"kind": "question", "questions": [{"text": "Q", "options": ["one"]}]}),
                "options of question 1",
            ),
            (
                json!({"kind": "checks", "title": "T",
                    "checks": [{"name": "a", "state": "passed", "link": "file:///etc/passwd"}]}),
                "https://",
            ),
            (
                json!({"kind": "file", "path": "../secret"}),
                "inside the project",
            ),
            (
                json!({"kind": "file", "path": "/etc/passwd"}),
                "inside the project",
            ),
        ] {
            let e = View::read(&data).unwrap_err();
            assert!(e.contains(why), "{data}: {e}");
        }
    }

    #[test]
    fn each_component_reads() {
        for data in [
            json!({"kind": "question", "questions": [{"text": "Q", "options": ["a", "b"]}]}),
            json!({"kind": "plan", "steps": [{"text": "a"}, {"text": "b", "status": "done"}]}),
            json!({"kind": "changes"}),
            json!({"kind": "file", "path": "./docs/plan.md"}),
            json!({"kind": "chart", "chart": "bar", "title": "T", "labels": ["a", ""], "values": [1.0, 2.0]}),
            json!({"kind": "changes", "story": "S1"}),
            json!({"kind": "checks", "title": "CI", "checks": [{"name": "a", "state": "failed"}]}),
            json!({"kind": "decisions", "ids": [1]}),
            json!({"kind": "story", "id": "S1"}),
            json!({"kind": "tickets", "ids": ["C1"]}),
            json!({"kind": "table", "title": "T", "columns": ["a"], "rows": [[""]]}),
            json!({"kind": "chart", "chart": "bar", "title": "T", "labels": ["a"], "values": [1.0]}),
            json!({"kind": "file", "path": "docs/plan.md"}),
        ] {
            View::read(&data).unwrap();
        }
    }
}
