//! The table `settings`: one JSON value for each `<section>.<name>`.

use crate::error::Result;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Map, Value};

fn parsed(text: String) -> rusqlite::Result<Value> {
    serde_json::from_str(&text).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
    })
}

pub fn get(c: &Connection, key: &str) -> Result<Option<Value>> {
    Ok(
        c.prepare_cached("select value from settings where key = ?1")?
            .query_row([key], |r| parsed(r.get(0)?))
            .optional()?,
    )
}

/// Each setting, by key.
pub fn all(c: &Connection) -> Result<Map<String, Value>> {
    let mut stmt = c.prepare_cached("select key, value from settings order by key")?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, parsed(r.get(1)?)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The values of one section, by the name after the dot.
pub fn section(c: &Connection, section: &str) -> Result<Map<String, Value>> {
    let prefix = format!("{section}.");
    Ok(all(c)?
        .into_iter()
        .filter_map(|(k, v)| Some((k.strip_prefix(&prefix)?.to_string(), v)))
        .collect())
}

/// Sets `key`, or removes it when `value` is `None`. True when the stored value changed.
pub fn put(c: &Connection, key: &str, value: Option<&Value>) -> Result<bool> {
    let old: Option<String> = c
        .prepare_cached("select value from settings where key = ?1")?
        .query_row([key], |r| r.get(0))
        .optional()?;
    // As text: the order of the keys of an object counts.
    if old == value.map(Value::to_string) {
        return Ok(false);
    }
    match value {
        Some(v) => c.execute(
            "insert into settings (key, value, updated_at)
             values (?1, ?2, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
             on conflict (key) do update set value = excluded.value, updated_at = excluded.updated_at",
            params![key, v.to_string()],
        )?,
        None => c.execute("delete from settings where key = ?1", [key])?,
    };
    Ok(true)
}
