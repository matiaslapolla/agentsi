//! The activity record (`activity`) and the values that let the core record a thing once
//! (`activity_state`). Spec: `docs/specs/redesign-l1-activity.md`.

use crate::Result;
use rusqlite::{Connection, OptionalExtension, Row, params, params_from_iter, types::Value};

/// The most entries of one project. The record keeps the newest ones: see [`prune`].
pub const KEEP: u32 = 2000;

/// The state key of the newest time that [`prune`] removed. Nothing that old is recorded again.
pub const FLOOR: &str = "floor";

/// One entry to record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct New {
    /// ISO 8601 UTC with 3 fraction digits.
    pub at: String,
    pub kind: &'static str,
    /// What makes the entry one thing: the record holds each key once in a project.
    pub key: String,
    pub actor: Option<(String, &'static str)>,
    pub text: String,
    pub state: Option<String>,
    /// JSON.
    pub reference: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub id: i64,
    pub product: String,
    pub at: String,
    pub kind: String,
    pub actor: Option<String>,
    pub actor_kind: Option<String>,
    pub text: String,
    pub state: Option<String>,
    pub reference: String,
}

const COLUMNS: &str = "id, product, at, type, actor, actor_kind, text, state, ref";

fn entry(r: &Row) -> rusqlite::Result<Entry> {
    Ok(Entry {
        id: r.get(0)?,
        product: r.get(1)?,
        at: r.get(2)?,
        kind: r.get(3)?,
        actor: r.get(4)?,
        actor_kind: r.get(5)?,
        text: r.get(6)?,
        state: r.get(7)?,
        reference: r.get(8)?,
    })
}

fn insert(c: &Connection, product: &str, new: &New, conflict: &str) -> Result<Option<Entry>> {
    let (actor, actor_kind) = match &new.actor {
        Some((name, kind)) => (Some(name.as_str()), Some(*kind)),
        None => (None, None),
    };
    let sql = format!(
        "insert into activity (product, at, type, key, actor, actor_kind, text, state, ref) \
         values (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) on conflict (product, key) do {conflict} \
         returning {COLUMNS}"
    );
    let args = params![
        product,
        new.at,
        new.kind,
        new.key,
        actor,
        actor_kind,
        new.text,
        new.state,
        new.reference
    ];
    Ok(c.query_row(&sql, args, entry).optional()?)
}

/// Records the entry. `None`: the record has this key already, and stays as it is.
pub fn add(c: &Connection, product: &str, new: &New) -> Result<Option<Entry>> {
    insert(c, product, new, "nothing")
}

/// Records the entry, or changes the entry of its key when the state or the text differs.
/// `None`: nothing changed.
pub fn put(c: &Connection, product: &str, new: &New) -> Result<Option<Entry>> {
    insert(
        c,
        product,
        new,
        "update set at = excluded.at, text = excluded.text, state = excluded.state, \
         ref = excluded.ref, actor = coalesce(excluded.actor, actor), \
         actor_kind = coalesce(excluded.actor_kind, actor_kind) \
         where state is not excluded.state or text <> excluded.text",
    )
}

/// Points the entry of `key` at another place, for a commit that a rebase rewrote. Gives the
/// entry when that changed it.
pub fn set_ref(c: &Connection, product: &str, key: &str, reference: &str) -> Result<Option<Entry>> {
    let sql = format!(
        "update activity set ref = ?3 where product = ?1 and key = ?2 and ref <> ?3 \
         returning {COLUMNS}"
    );
    Ok(c.query_row(&sql, params![product, key, reference], entry)
        .optional()?)
}

/// A page of the record, newest first. `kinds` empty means each type. `agent` keeps the
/// entries of one agent. `before` is the time and the id of the last entry of the page before.
pub fn page(
    c: &Connection,
    product: &str,
    kinds: &[&str],
    agent: Option<&str>,
    before: Option<(&str, i64)>,
    limit: u32,
) -> Result<Vec<Entry>> {
    let mut sql = format!("select {COLUMNS} from activity where product = ?");
    let mut args = vec![Value::from(product.to_string())];
    if !kinds.is_empty() {
        let marks = vec!["?"; kinds.len()].join(", ");
        sql.push_str(&format!(" and type in ({marks})"));
        args.extend(kinds.iter().map(|k| Value::from(k.to_string())));
    }
    if let Some(agent) = agent {
        sql.push_str(" and actor_kind = 'agent' and actor = ?");
        args.push(agent.to_string().into());
    }
    if let Some((at, id)) = before {
        sql.push_str(" and (at, id) < (?, ?)");
        args.push(at.to_string().into());
        args.push(id.into());
    }
    sql.push_str(" order by at desc, id desc limit ?");
    args.push(i64::from(limit).into());
    let rows = c
        .prepare(&sql)?
        .query_map(params_from_iter(args), entry)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// The agents that have an entry in the record of a project, by name.
pub fn agents(c: &Connection, product: &str) -> Result<Vec<String>> {
    let mut stmt = c.prepare(
        "select distinct actor from activity where product = ?1 and actor_kind = 'agent' \
         order by actor",
    )?;
    let names = stmt
        .query_map([product], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(names)
}

/// The newest entry of one type.
pub fn latest(c: &Connection, product: &str, kind: &str) -> Result<Option<Entry>> {
    let mut found = page(c, product, &[kind], None, None, 1)?;
    Ok(found.pop())
}

/// The newest entry that opens `reference`.
pub fn latest_of(c: &Connection, product: &str, reference: &str) -> Result<Option<Entry>> {
    let sql = format!(
        "select {COLUMNS} from activity where product = ?1 and ref = ?2 \
         order by at desc, id desc limit 1"
    );
    Ok(c.query_row(&sql, params![product, reference], entry)
        .optional()?)
}

/// The entry of `key`.
pub fn by_key(c: &Connection, product: &str, key: &str) -> Result<Option<Entry>> {
    let sql = format!("select {COLUMNS} from activity where product = ?1 and key = ?2");
    Ok(c.query_row(&sql, params![product, key], entry).optional()?)
}

pub fn state(c: &Connection, product: &str, key: &str) -> Result<Option<String>> {
    Ok(c.query_row(
        "select value from activity_state where product = ?1 and key = ?2",
        params![product, key],
        |r| r.get(0),
    )
    .optional()?)
}

pub fn set_state(c: &Connection, product: &str, key: &str, value: &str) -> Result<()> {
    c.execute(
        "insert into activity_state (product, key, value) values (?1, ?2, ?3) \
         on conflict (product, key) do update set value = excluded.value",
        params![product, key, value],
    )?;
    Ok(())
}

/// Removes the entries past the newest `keep` of a project, and keeps the newest time that
/// went in the state [`FLOOR`].
pub fn prune(c: &Connection, product: &str, keep: u32) -> Result<()> {
    let newest_gone: Option<String> = c
        .query_row(
            "select at from activity where product = ?1 order by at desc, id desc limit 1 offset ?2",
            params![product, keep],
            |r| r.get(0),
        )
        .optional()?;
    let Some(floor) = newest_gone else {
        return Ok(());
    };
    c.execute(
        "delete from activity where id in (select id from activity where product = ?1 \
         order by at desc, id desc limit -1 offset ?2)",
        params![product, keep],
    )?;
    set_state(c, product, FLOOR, &floor)
}
