#![allow(dead_code)]

use agentsi_store::schema::{Kind, Table, table};
use rusqlite::types::Value;

pub fn t(s: &str) -> Value {
    Value::Text(s.to_string())
}

pub fn i(n: i64) -> Value {
    Value::Integer(n)
}

/// One valid row of `table`: each column gets a value of its kind, and
/// `with` sets the named ones.
pub fn row(table_name: &str, with: &[(&str, Value)]) -> Vec<Value> {
    let table = table(table_name).expect("a table of the schema");
    table
        .columns
        .iter()
        .map(|c| {
            if let Some((_, v)) = with.iter().find(|(n, _)| *n == c.name) {
                return v.clone();
            }
            match (table.name, c.name) {
                ("documents", "kind") => t("doc"),
                ("minutes", "status") => t("valid"),
                ("priorities", "mark") => t("accepted"),
                ("decisions", "status") => t("pending"),
                ("decisions", "kind") => t("minutes"),
                ("decision_delays", "status") => t("approved"),
                ("memory_changes", "action") => t("edited"),
                ("archive_records", "kind") => t("minutes"),
                ("tickets", "id") => t("C001"),
                ("tickets", "kind") => t("note"),
                ("tickets", "state") => t("open"),
                ("settings", "key") => t("appearance.theme"),
                ("imports", "state") => t("done"),
                ("activity", "actor_kind") => t("agent"),
                ("trigger_events", "state") => t("pending"),
                ("trigger_runs", "provider") => t("codex"),
                ("trigger_runs", "state") => t("done"),
                ("trigger_runs", "mark") => t("seen"),
                ("agent_versions", "author") => t("owner"),
                ("agent_versions" | "thread_agents", "provider") => t("codex"),
                ("threads", "model_for") => t("codex"),
                ("threads", "mode") => t("ask"),
                ("thread_permissions", "state") => t("waiting"),
                ("agent_versions", "access") => t("read"),
                _ => match c.kind {
                    Kind::Text => t(&format!("{}-{}", table.name, c.name)),
                    Kind::Json => t(r#"{"k":[1,"x"]}"#),
                    Kind::Time => t("2026-11-02T10:00:00.000Z"),
                    Kind::Bool => i(1),
                    Kind::Int => i(7),
                    Kind::Real => Value::Real(0.5),
                    Kind::Blob => Value::Blob(vec![0, 255]),
                },
            }
        })
        .collect()
}

/// Inserts one row that `row` makes.
pub fn insert(c: &rusqlite::Connection, table_name: &str, with: &[(&str, Value)]) {
    let values = row(table_name, with);
    let cols: Vec<String> = table(table_name)
        .expect("a table of the schema")
        .columns
        .iter()
        .map(|c| format!("\"{}\"", c.name))
        .collect();
    let marks: Vec<String> = (1..=values.len()).map(|k| format!("?{k}")).collect();
    c.execute(
        &format!(
            "insert into \"{table_name}\" ({}) values ({})",
            cols.join(", "),
            marks.join(", ")
        ),
        rusqlite::params_from_iter(values.iter()),
    )
    .unwrap();
}

pub fn select_all(c: &rusqlite::Connection, table: &Table) -> Vec<Vec<Value>> {
    let cols: Vec<String> = table
        .columns
        .iter()
        .map(|c| format!("\"{}\"", c.name))
        .collect();
    let mut stmt = c
        .prepare(&format!(
            "select {} from \"{}\" order by rowid",
            cols.join(", "),
            table.name
        ))
        .unwrap();
    let n = table.columns.len();
    stmt.query_map([], |r| {
        (0..n)
            .map(|k| r.get::<_, Value>(k))
            .collect::<rusqlite::Result<Vec<_>>>()
    })
    .unwrap()
    .collect::<rusqlite::Result<_>>()
    .unwrap()
}
