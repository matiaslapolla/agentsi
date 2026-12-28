//! The tables of the triggers. Spec: `docs/specs/redesign-t1-triggers.md`.

use crate::Result;
use rusqlite::{Connection, OptionalExtension, Row, params};

/// The runs that a project keeps. A run that waits for the owner is never dropped.
const KEEP_RUNS: u32 = 500;
/// How long an event is remembered, so it starts nothing twice.
const KEEP_EVENTS_MS: i64 = 30 * 24 * 60 * 60 * 1000;

/// A trigger that is on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct On {
    pub product: String,
    pub agent: String,
    /// JSON.
    pub trigger: String,
    pub agent_product: String,
    pub since_ms: i64,
}

fn on_row(r: &Row) -> rusqlite::Result<On> {
    Ok(On {
        product: r.get(0)?,
        agent: r.get(1)?,
        trigger: r.get(2)?,
        agent_product: r.get(3)?,
        since_ms: r.get(4)?,
    })
}

/// Each trigger that is on.
pub fn on(c: &Connection) -> Result<Vec<On>> {
    let mut stmt = c.prepare_cached(
        "select product, agent, trigger, agent_product, since_ms from trigger_on
         order by product, agent, trigger",
    )?;
    let rows = stmt
        .query_map([], on_row)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// Turns a trigger on. One that is on already keeps its time.
pub fn turn_on(c: &Connection, row: &On) -> Result<()> {
    c.execute(
        "insert into trigger_on (product, agent, trigger, agent_product, since_ms)
         values (?1, ?2, ?3, ?4, ?5) on conflict (product, agent, trigger) do update set
         since_ms = case when agent_product = excluded.agent_product then since_ms
                    else excluded.since_ms end,
         agent_product = excluded.agent_product",
        params![
            row.product,
            row.agent,
            row.trigger,
            row.agent_product,
            row.since_ms
        ],
    )?;
    Ok(())
}

/// Turns one trigger off, or each one of the agent.
pub fn turn_off(c: &Connection, product: &str, agent: &str, trigger: Option<&str>) -> Result<()> {
    c.execute(
        "delete from trigger_on where product = ?1 and agent = ?2 and (?3 is null or trigger = ?3)",
        params![product, agent, trigger],
    )?;
    Ok(())
}

/// Moves the start of each trigger that is on, so that nothing from before counts.
pub fn restart(c: &Connection, now_ms: i64) -> Result<()> {
    c.execute("update trigger_on set since_ms = ?1", [now_ms])?;
    c.execute("delete from trigger_state where key like 'head:%'", [])?;
    Ok(())
}

/// The limits that the owner set. `None` takes the default.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Limits {
    pub starts: Option<u32>,
    pub usd: Option<f64>,
    pub tokens: Option<u64>,
    pub minutes: Option<u32>,
}

pub fn limits(c: &Connection, agent_product: &str, agent: &str) -> Result<Limits> {
    Ok(c.query_row(
        "select starts, usd, tokens, minutes from trigger_limits
         where agent_product = ?1 and agent = ?2",
        params![agent_product, agent],
        |r| {
            Ok(Limits {
                starts: r.get(0)?,
                usd: r.get(1)?,
                tokens: r.get::<_, Option<i64>>(2)?.map(|n| n as u64),
                minutes: r.get(3)?,
            })
        },
    )
    .optional()?
    .unwrap_or_default())
}

pub fn set_limits(c: &Connection, agent_product: &str, agent: &str, l: &Limits) -> Result<()> {
    c.execute(
        "insert into trigger_limits (agent_product, agent, starts, usd, tokens, minutes)
         values (?1, ?2, ?3, ?4, ?5, ?6) on conflict (agent_product, agent) do update set
         starts = excluded.starts, usd = excluded.usd, tokens = excluded.tokens,
         minutes = excluded.minutes",
        params![
            agent_product,
            agent,
            l.starts,
            l.usd,
            l.tokens.map(|n| n as i64),
            l.minutes
        ],
    )?;
    Ok(())
}

/// One thing that can start a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewEvent<'a> {
    pub product: &'a str,
    pub agent: &'a str,
    pub key: &'a str,
    pub at_ms: i64,
    /// JSON.
    pub reason: &'a str,
    pub detail: &'a str,
}

/// Keeps an event. False: this agent had this key already. `pending` false: it starts
/// nothing, and is kept so that it stays so.
pub fn add_event(c: &Connection, e: &NewEvent, pending: bool) -> Result<bool> {
    c.execute(
        "delete from trigger_events where state <> 'pending' and at_ms < ?1",
        [e.at_ms - KEEP_EVENTS_MS],
    )?;
    let added = c.execute(
        "insert into trigger_events (product, agent, key, at_ms, reason, detail, state)
         values (?1, ?2, ?3, ?4, ?5, ?6, ?7) on conflict (product, agent, key) do nothing",
        params![
            e.product,
            e.agent,
            e.key,
            e.at_ms,
            e.reason,
            e.detail,
            if pending { "pending" } else { "dropped" }
        ],
    )?;
    Ok(added == 1)
}

pub fn has_event(c: &Connection, product: &str, agent: &str, key: &str) -> Result<bool> {
    Ok(c.query_row(
        "select exists(select 1 from trigger_events where product = ?1 and agent = ?2 and key = ?3)",
        params![product, agent, key],
        |r| r.get(0),
    )?)
}

/// An event that waits for its run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    pub id: i64,
    pub product: String,
    pub agent: String,
    pub at_ms: i64,
    pub reason: String,
    pub detail: String,
}

/// The events that wait, oldest first.
pub fn pending(c: &Connection) -> Result<Vec<Pending>> {
    let mut stmt = c.prepare_cached(
        "select id, product, agent, at_ms, reason, detail from trigger_events
         where state = 'pending' order by id",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok(Pending {
                id: r.get(0)?,
                product: r.get(1)?,
                agent: r.get(2)?,
                at_ms: r.get(3)?,
                reason: r.get(4)?,
                detail: r.get(5)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// The end of a pending event: `used` by a run, or `dropped`. Its text goes.
pub fn close_event(c: &Connection, id: i64, used: bool) -> Result<()> {
    c.execute(
        "update trigger_events set state = ?2, detail = '' where id = ?1",
        params![id, if used { "used" } else { "dropped" }],
    )?;
    Ok(())
}

pub fn drop_pending(c: &Connection) -> Result<()> {
    c.execute(
        "update trigger_events set state = 'dropped', detail = '' where state = 'pending'",
        [],
    )?;
    Ok(())
}

/// One row of `trigger_runs`.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub id: i64,
    pub product: String,
    pub agent_product: String,
    pub agent: String,
    pub name: String,
    pub provider: String,
    /// JSON.
    pub reasons: String,
    pub started_ms: i64,
    pub ended_ms: Option<i64>,
    pub state: String,
    pub answer: Option<String>,
    pub message: Option<String>,
    pub cost_usd: Option<f64>,
    pub tokens: u64,
    pub duration_ms: u64,
    pub mark: Option<String>,
}

const COLUMNS: &str = "id, product, agent_product, agent, name, provider, reasons, started_ms, \
    ended_ms, state, answer, message, cost_usd, tokens, duration_ms, mark";

fn run_row(r: &Row) -> rusqlite::Result<Run> {
    Ok(Run {
        id: r.get(0)?,
        product: r.get(1)?,
        agent_product: r.get(2)?,
        agent: r.get(3)?,
        name: r.get(4)?,
        provider: r.get(5)?,
        reasons: r.get(6)?,
        started_ms: r.get(7)?,
        ended_ms: r.get(8)?,
        state: r.get(9)?,
        answer: r.get(10)?,
        message: r.get(11)?,
        cost_usd: r.get(12)?,
        tokens: r.get::<_, i64>(13)? as u64,
        duration_ms: r.get::<_, i64>(14)? as u64,
        mark: r.get(15)?,
    })
}

/// What a run starts with.
pub struct NewRun<'a> {
    pub product: &'a str,
    pub agent_product: &'a str,
    pub agent: &'a str,
    pub name: &'a str,
    pub provider: &'a str,
    pub reasons: &'a str,
    pub started_ms: i64,
}

pub fn start_run(c: &Connection, r: &NewRun) -> Result<i64> {
    c.execute(
        "insert into trigger_runs (product, agent_product, agent, name, provider, reasons,
         started_ms, state) values (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'running')",
        params![
            r.product,
            r.agent_product,
            r.agent,
            r.name,
            r.provider,
            r.reasons,
            r.started_ms
        ],
    )?;
    let id = c.last_insert_rowid();
    c.execute(
        "delete from trigger_runs where id in (select id from trigger_runs where product = ?1
         and state <> 'running' and (mark is not null or state = 'nothing')
         order by id desc limit -1 offset ?2)",
        params![r.product, KEEP_RUNS],
    )?;
    Ok(id)
}

/// How a run ended.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct End {
    pub state: &'static str,
    pub answer: Option<String>,
    pub message: Option<String>,
    pub cost_usd: Option<f64>,
    pub tokens: u64,
    pub duration_ms: u64,
}

/// False when a delete took the row of the run.
pub fn end_run(
    c: &Connection,
    id: i64,
    ended_ms: i64,
    end: &End,
    mark: Option<&str>,
) -> Result<bool> {
    let n = c.execute(
        "update trigger_runs set ended_ms = ?2, state = ?3, answer = ?4, message = ?5,
         cost_usd = ?6, tokens = ?7, duration_ms = ?8, mark = ?9 where id = ?1",
        params![
            id,
            ended_ms,
            end.state,
            end.answer,
            end.message,
            end.cost_usd,
            end.tokens as i64,
            end.duration_ms as i64,
            mark
        ],
    )?;
    Ok(n > 0)
}

/// Ends the runs that a stopped core left: the ones that started before `started_ms`, when
/// this core started.
pub fn fail_left_running(c: &Connection, started_ms: i64) -> Result<()> {
    c.execute(
        "update trigger_runs set state = 'failed', ended_ms = ?1,
         message = 'The core stopped during this run.'
         where state = 'running' and started_ms < ?1",
        [started_ms],
    )?;
    Ok(())
}

pub fn run(c: &Connection, id: i64) -> Result<Option<Run>> {
    let sql = format!("select {COLUMNS} from trigger_runs where id = ?1");
    Ok(c.query_row(&sql, [id], run_row).optional()?)
}

/// The newest runs first.
pub fn runs(
    c: &Connection,
    product: Option<&str>,
    agent: Option<&str>,
    limit: u32,
) -> Result<Vec<Run>> {
    let sql = format!(
        "select {COLUMNS} from trigger_runs where (?1 is null or product = ?1)
         and (?2 is null or agent = ?2) order by id desc limit ?3"
    );
    let rows = c
        .prepare(&sql)?
        .query_map(params![product, agent, limit], run_row)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// The runs that wait for the owner, newest first.
pub fn needs_you(c: &Connection, product: Option<&str>) -> Result<Vec<Run>> {
    let sql = format!(
        "select {COLUMNS} from trigger_runs where (?1 is null or product = ?1) and mark is null
         and state in ('done','failed','cost_limit','time_limit') order by id desc"
    );
    let rows = c
        .prepare(&sql)?
        .query_map([product], run_row)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

pub fn set_mark(c: &Connection, id: i64, mark: &str) -> Result<()> {
    c.execute(
        "update trigger_runs set mark = ?2 where id = ?1",
        params![id, mark],
    )?;
    Ok(())
}

/// The starts of an agent since `since_ms`, over all its projects.
pub fn starts_since(
    c: &Connection,
    agent_product: &str,
    agent: &str,
    since_ms: i64,
) -> Result<u32> {
    Ok(c.query_row(
        "select count(*) from trigger_runs
         where agent_product = ?1 and agent = ?2 and started_ms >= ?3",
        params![agent_product, agent, since_ms],
        |r| r.get(0),
    )?)
}

/// A value of `trigger_state`. `product` is empty for a value of the whole machine.
pub fn state(c: &Connection, product: &str, key: &str) -> Result<Option<String>> {
    Ok(c.query_row(
        "select value from trigger_state where product = ?1 and key = ?2",
        params![product, key],
        |r| r.get(0),
    )
    .optional()?)
}

/// The product and the key of each value of `trigger_state` whose key starts with `prefix`.
pub fn keys(c: &Connection, prefix: &str) -> Result<Vec<(String, String)>> {
    let mut stmt =
        c.prepare("select product, key from trigger_state where substr(key, 1, length(?1)) = ?1")?;
    let rows = stmt
        .query_map([prefix], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

pub fn set_state(c: &Connection, product: &str, key: &str, value: Option<&str>) -> Result<()> {
    match value {
        Some(value) => c.execute(
            "insert into trigger_state (product, key, value) values (?1, ?2, ?3)
             on conflict (product, key) do update set value = excluded.value",
            params![product, key, value],
        )?,
        None => c.execute(
            "delete from trigger_state where product = ?1 and key = ?2",
            params![product, key],
        )?,
    };
    Ok(())
}
