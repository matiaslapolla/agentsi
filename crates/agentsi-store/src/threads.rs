//! The conversations of each project: `threads`, their agents, items, queue and images. The
//! body of an item is the JSON of the item of the protocol. Spec:
//! `docs/specs/redesign-c1-threads.md`.

use crate::error::Result;
use rusqlite::{Connection, OptionalExtension, Row, params};

/// One conversation, with the provider of its agent in charge and the length of its queue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thread {
    pub n: i64,
    pub id: String,
    pub product: String,
    /// The agent in charge.
    pub agent: String,
    pub title: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub archived_at: Option<String>,
    pub parent: Option<String>,
    pub parent_seq: Option<i64>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub model_for: Option<String>,
    pub draft: String,
    /// `read`, `ask` or `auto_edit`: what the owner chose.
    pub mode: String,
    pub queued: u32,
}

const COLUMNS: &str = "t.n, t.id, t.product, t.agent, t.title, t.created_at, t.updated_at, \
    t.archived_at, t.parent, t.parent_seq, t.model, t.effort, t.model_for, t.draft, t.mode, \
    (select count(*) from thread_queue q where q.thread = t.id)";

fn thread_of(r: &Row) -> rusqlite::Result<Thread> {
    Ok(Thread {
        n: r.get(0)?,
        id: r.get(1)?,
        product: r.get(2)?,
        agent: r.get(3)?,
        title: r.get(4)?,
        created_at: r.get(5)?,
        updated_at: r.get(6)?,
        archived_at: r.get(7)?,
        parent: r.get(8)?,
        parent_seq: r.get(9)?,
        model: r.get(10)?,
        effort: r.get(11)?,
        model_for: r.get(12)?,
        draft: r.get(13)?,
        mode: r.get(14)?,
        queued: r.get(15)?,
    })
}

/// A new conversation.
#[derive(Debug, Clone)]
pub struct New<'a> {
    pub id: &'a str,
    pub product: &'a str,
    pub agent: &'a str,
    pub provider: &'a str,
    pub at: &'a str,
    /// The conversation and the `seq` where the owner named the agent.
    pub parent: Option<(&'a str, i64)>,
}

/// Adds a conversation. `agentsi mcp` of the agent in charge gets its id as the session.
pub fn add(c: &Connection, new: &New) -> Result<()> {
    c.execute(
        "insert into threads (id, product, agent, created_at, updated_at, parent, parent_seq)
         values (?1, ?2, ?3, ?4, ?4, ?5, ?6)",
        params![
            new.id,
            new.product,
            new.agent,
            new.at,
            new.parent.map(|p| p.0),
            new.parent.map(|p| p.1)
        ],
    )?;
    c.execute(
        "insert into thread_agents (thread, agent, session, provider) values (?1, ?2, ?1, ?3)",
        params![new.id, new.agent, new.provider],
    )?;
    Ok(())
}

pub fn get(c: &Connection, id: &str) -> Result<Option<Thread>> {
    Ok(
        c.prepare_cached(&format!("select {COLUMNS} from threads t where t.id = ?1"))?
            .query_row([id], thread_of)
            .optional()?,
    )
}

/// The newest conversation of a project that is not archived: the one of the front desk.
pub fn newest(c: &Connection, product: &str) -> Result<Option<String>> {
    Ok(c.query_row(
        "select id from threads where product = ?1 and archived_at is null order by n desc limit 1",
        [product],
        |r| r.get(0),
    )
    .optional()?)
}

/// The newest conversation, not archived, where the owner wrote something.
pub fn newest_with_owner(c: &Connection, product: &str) -> Result<Option<String>> {
    Ok(c.query_row(
        "select id from threads t where product = ?1 and archived_at is null
           and exists (select 1 from thread_items i where i.thread = t.id and i.kind = 'owner')
         order by n desc limit 1",
        [product],
        |r| r.get(0),
    )
    .optional()?)
}

/// True when the owner put nothing into the conversation: no item, no queue and no draft.
pub fn is_blank(c: &Connection, id: &str) -> Result<bool> {
    Ok(c.query_row(
        "select not exists (select 1 from thread_items where thread = ?1)
            and not exists (select 1 from thread_queue where thread = ?1)
            and exists (select 1 from threads where id = ?1 and title is null and draft = '{}')",
        [id],
        |r| r.get(0),
    )?)
}

#[derive(Debug, Clone, Default)]
pub struct Filter<'a> {
    pub product: Option<&'a str>,
    pub agent: Option<&'a str>,
    pub archived: bool,
    /// The `updated_at` and the `n` of the last one of the page before.
    pub before: Option<(&'a str, i64)>,
    pub limit: u32,
}

/// The conversations with the newest message first.
pub fn list(c: &Connection, f: &Filter) -> Result<Vec<Thread>> {
    let mut stmt = c.prepare_cached(&format!(
        "select {COLUMNS} from threads t
         where (?1 is null or t.product = ?1) and (?2 is null or t.agent = ?2)
           and (t.archived_at is not null) = ?3
           and (?4 is null or (t.updated_at, t.n) < (?4, ?5))
         order by t.updated_at desc, t.n desc limit ?6"
    ))?;
    let rows = stmt.query_map(
        params![
            f.product,
            f.agent,
            f.archived,
            f.before.map(|b| b.0),
            f.before.map(|b| b.1),
            f.limit
        ],
        thread_of,
    )?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn set_title(c: &Connection, id: &str, title: &str) -> Result<()> {
    c.execute("update threads set title = ?2 where id = ?1", [id, title])?;
    Ok(())
}

/// Archives with a time, and restores with `None`.
pub fn set_archived(c: &Connection, id: &str, at: Option<&str>) -> Result<()> {
    c.execute(
        "update threads set archived_at = ?2 where id = ?1",
        params![id, at],
    )?;
    Ok(())
}

/// What the owner chose for this conversation, on the provider `provider`. Null: what the agent
/// has.
pub fn set_model(
    c: &Connection,
    id: &str,
    model: Option<&str>,
    effort: Option<&str>,
    provider: &str,
) -> Result<()> {
    c.execute(
        "update threads set model = ?2, effort = ?3, model_for = ?4 where id = ?1",
        params![id, model, effort, provider],
    )?;
    Ok(())
}

pub fn set_mode(c: &Connection, id: &str, mode: &str) -> Result<()> {
    c.execute("update threads set mode = ?2 where id = ?1", [id, mode])?;
    Ok(())
}

pub fn set_draft(c: &Connection, id: &str, draft: &str) -> Result<()> {
    c.execute("update threads set draft = ?2 where id = ?1", [id, draft])?;
    Ok(())
}

/// Deletes a conversation with all that it holds. False when there is none.
pub fn delete(c: &Connection, id: &str) -> Result<bool> {
    for table in [
        "thread_permissions",
        "thread_allowed",
        "thread_work",
        "thread_images",
        "thread_queue",
        "thread_items",
        "thread_agents",
    ] {
        c.execute(&format!("delete from {table} where thread = ?1"), [id])?;
    }
    // The minutes of a meeting stay, with no link to what is gone.
    c.execute(
        "update minutes set thread = null, turn = null where thread = ?1",
        [id],
    )?;
    Ok(c.execute("delete from threads where id = ?1", [id])? == 1)
}

// ---- The agents of a conversation -----------------------------------------------------------

/// What one agent needs to go on in a conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    pub thread: String,
    pub agent: String,
    /// The id for `agentsi mcp`.
    pub session: String,
    pub provider: String,
    /// The id of the conversation at the provider. `None`: it does not know it.
    pub provider_session: Option<String>,
}

fn member(c: &Connection, filter: &str, args: &[&str]) -> Result<Option<Member>> {
    Ok(c.prepare_cached(&format!(
        "select thread, agent, session, provider, provider_session from thread_agents where {filter}"
    ))?
    .query_row(rusqlite::params_from_iter(args), |r| {
        Ok(Member {
            thread: r.get(0)?,
            agent: r.get(1)?,
            session: r.get(2)?,
            provider: r.get(3)?,
            provider_session: r.get(4)?,
        })
    })
    .optional()?)
}

pub fn member_of(c: &Connection, thread: &str, agent: &str) -> Result<Option<Member>> {
    member(c, "thread = ?1 and agent = ?2", &[thread, agent])
}

/// The conversation and the agent of a session of `agentsi mcp`.
pub fn by_session(c: &Connection, session: &str) -> Result<Option<Member>> {
    member(c, "session = ?1", &[session])
}

/// The ids of all conversations at their providers, so nobody takes them for sessions that the
/// owner started.
pub fn provider_sessions(c: &Connection) -> Result<std::collections::HashSet<String>> {
    let mut stmt = c.prepare_cached(
        "select session from thread_agents
         union select provider_session from thread_agents where provider_session is not null",
    )?;
    let rows = stmt.query_map([], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Keeps the id with which the provider goes on.
pub fn set_provider_session(
    c: &Connection,
    thread: &str,
    agent: &str,
    provider: &str,
    session: Option<&str>,
) -> Result<()> {
    c.execute(
        "update thread_agents set provider = ?3, provider_session = ?4
         where thread = ?1 and agent = ?2",
        params![thread, agent, provider, session],
    )?;
    Ok(())
}

// ---- Items ----------------------------------------------------------------------------------

/// Who wrote an item.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct By {
    pub agent: String,
    pub provider: Option<String>,
    pub model: Option<String>,
}

/// One item to store.
#[derive(Debug, Clone, Default)]
pub struct NewItem {
    /// `None` for a new turn: the item is the owner message that starts it.
    pub turn: Option<i64>,
    pub kind: String,
    pub by: Option<By>,
    pub body: String,
    pub output: Option<String>,
    pub sent: bool,
    pub at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub seq: i64,
    pub turn: Option<i64>,
    pub kind: String,
    pub by: Option<By>,
    pub body: String,
    pub sent: bool,
    pub at: String,
}

fn item_of(r: &Row) -> rusqlite::Result<Item> {
    let agent: Option<String> = r.get(3)?;
    let (provider, model) = (r.get(4)?, r.get(5)?);
    Ok(Item {
        seq: r.get(0)?,
        turn: r.get(1)?,
        kind: r.get(2)?,
        by: agent.map(|agent| By {
            agent,
            provider,
            model,
        }),
        body: r.get(6)?,
        sent: r.get(7)?,
        at: r.get(8)?,
    })
}

const ITEM: &str = "seq, turn, kind, agent, provider, model, body, sent, at";

/// Stores an item after the last one, and gives its `seq`. `None`: the conversation is gone.
/// A message moves the conversation to the top of the list.
pub fn add_item(c: &Connection, thread: &str, item: &NewItem) -> Result<Option<i64>> {
    let seq: Option<i64> = c
        .prepare_cached(
            "select (select coalesce(max(seq), 0) + 1 from thread_items where thread = ?1)
             from threads where id = ?1",
        )?
        .query_row([thread], |r| r.get(0))
        .optional()?;
    let Some(seq) = seq else {
        return Ok(None);
    };
    let turn = match item.kind.as_str() {
        "owner" => item.turn.or(Some(seq)),
        _ => item.turn,
    };
    let by = item.by.as_ref();
    c.prepare_cached(
        "insert into thread_items (thread, seq, turn, kind, agent, provider, model, body, output,
           sent, at)
         values (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
    )?
    .execute(params![
        thread,
        seq,
        turn,
        item.kind,
        by.map(|b| &b.agent),
        by.and_then(|b| b.provider.as_ref()),
        by.and_then(|b| b.model.as_ref()),
        item.body,
        item.output,
        item.sent,
        item.at
    ])?;
    if matches!(
        item.kind.as_str(),
        "owner" | "reply" | "answer" | "card" | "end" | "error"
    ) {
        c.execute(
            "update threads set updated_at = ?2 where id = ?1",
            [thread, &item.at],
        )?;
    }
    Ok(Some(seq))
}

/// Replaces the body of an item, and its output when there is a new one. False when there is no
/// such item.
pub fn set_item(
    c: &Connection,
    thread: &str,
    seq: i64,
    body: &str,
    output: Option<&str>,
) -> Result<bool> {
    let n = c.execute(
        "update thread_items set body = ?3, output = coalesce(?4, output) where thread = ?1 and seq = ?2",
        params![thread, seq, body, output],
    )?;
    Ok(n == 1)
}

/// The items of one kind of a run, oldest first.
pub fn items_of_turn(c: &Connection, thread: &str, turn: i64, kind: &str) -> Result<Vec<Item>> {
    let mut stmt = c.prepare_cached(&format!(
        "select {ITEM} from thread_items where thread = ?1 and turn = ?2 and kind = ?3 order by seq"
    ))?;
    let rows = stmt.query_map(params![thread, turn, kind], item_of)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The meetings that did not end, by conversation and `seq`. A core that starts finds here what
/// a crash left.
pub fn open_meetings(c: &Connection) -> Result<Vec<(String, i64)>> {
    let mut stmt = c.prepare(
        "select thread, seq from thread_items where kind = 'meeting'
           and json_extract(body, '$.run.state') in ('answering','summing')",
    )?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// True when a conversation of the project has an item of this kind.
pub fn has_kind(c: &Connection, product: &str, kind: &str) -> Result<bool> {
    Ok(c.query_row(
        "select exists (select 1 from thread_items i join threads t on t.id = i.thread
           where t.product = ?1 and i.kind = ?2)",
        [product, kind],
        |r| r.get(0),
    )?)
}

/// Ends the steps that a core left open when it stopped in the middle of a run. Call it before
/// anything runs.
pub fn close_steps(c: &Connection) -> Result<usize> {
    Ok(c.execute(
        "update thread_items set body = json_set(body, '$.status', 'stopped')
         where kind = 'step' and json_extract(body, '$.status') = 'running'",
        [],
    )?)
}

/// A page of items, oldest first: the last ones before `before`, or the first ones after
/// `after`.
pub fn items(
    c: &Connection,
    thread: &str,
    before: Option<i64>,
    after: Option<i64>,
    limit: u32,
) -> Result<Vec<Item>> {
    let (order, newest_first) = match (before, after) {
        (None, Some(_)) => ("asc", false),
        _ => ("desc", true),
    };
    let mut stmt = c.prepare_cached(&format!(
        "select {ITEM} from thread_items
         where thread = ?1 and seq < ?2 and seq > ?3 order by seq {order} limit ?4"
    ))?;
    let mut rows = stmt
        .query_map(
            params![
                thread,
                before.unwrap_or(i64::MAX),
                after.unwrap_or(0),
                limit
            ],
            item_of,
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if newest_first {
        rows.reverse();
    }
    Ok(rows)
}

/// The first and the last `seq`, or `None` for an empty conversation.
pub fn ends(c: &Connection, thread: &str) -> Result<Option<(i64, i64)>> {
    let (first, last): (Option<i64>, Option<i64>) = c.query_row(
        "select min(seq), max(seq) from thread_items where thread = ?1",
        [thread],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    Ok(first.zip(last))
}

/// One item with its output.
pub fn item(c: &Connection, thread: &str, seq: i64) -> Result<Option<(Item, Option<String>)>> {
    Ok(c.prepare_cached(&format!(
        "select {ITEM}, output from thread_items where thread = ?1 and seq = ?2"
    ))?
    .query_row(params![thread, seq], |r| Ok((item_of(r)?, r.get(9)?)))
    .optional()?)
}

pub fn has_owner(c: &Connection, thread: &str) -> Result<bool> {
    Ok(c.query_row(
        "select exists (select 1 from thread_items where thread = ?1 and kind = 'owner')",
        [thread],
        |r| r.get(0),
    )?)
}

/// The last messages before `before`, newest first: the kind, the agent and the text.
pub fn last_messages(
    c: &Connection,
    thread: &str,
    before: i64,
    limit: u32,
) -> Result<Vec<(String, Option<String>, String)>> {
    let mut stmt = c.prepare_cached(
        "select kind, agent, coalesce(json_extract(body, '$.text'), '') from thread_items
         where thread = ?1 and seq < ?2 and kind in ('owner','reply','answer','card')
         order by seq desc limit ?3",
    )?;
    let rows = stmt.query_map(params![thread, before, limit], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The most notes of other conversations that one message carries.
const NOTES_MAX: u32 = 20;

/// Copies into `thread` the notes on the data of the project that came to another conversation
/// after the last owner message of this one. So each conversation hears of a change once, at
/// its next message, and a change writes one row.
pub fn gather_notes(c: &Connection, thread: &str) -> Result<Vec<i64>> {
    let mut stmt = c.prepare_cached(
        "select distinct i.at, i.body from thread_items i
           join threads o on o.id = i.thread
           join threads t on t.id = ?1 and t.product = o.product and t.id <> o.id
         where i.kind = 'note' and coalesce(json_extract(i.body, '$.only_here'), 0) = 0
           and i.at > (select max(at) from thread_items where thread = ?1 and kind = 'owner')
           and not exists (select 1 from thread_items x
             where x.thread = ?1 and x.kind = 'note' and x.at = i.at and x.body = i.body)
         order by i.at desc limit ?2",
    )?;
    let mut found: Vec<(String, String)> = stmt
        .query_map(params![thread, NOTES_MAX], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    found.reverse();
    let mut seqs = Vec::new();
    for (at, body) in found {
        let note = NewItem {
            kind: "note".into(),
            body,
            at,
            ..NewItem::default()
        };
        seqs.extend(add_item(c, thread, &note)?);
    }
    Ok(seqs)
}

/// What the agent has not heard of, oldest first: the notes, the links to other conversations,
/// and what a meeting said, which is in its output and comes as a note.
pub fn unsent(c: &Connection, thread: &str) -> Result<Vec<(i64, String)>> {
    let mut stmt = c.prepare_cached(
        "select seq, case kind when 'meeting' then json_object('kind', 'note', 'text', output)
             else body end
         from thread_items
         where thread = ?1 and sent = 0
           and (kind in ('note','link') or (kind = 'meeting' and output is not null))
         order by seq",
    )?;
    let rows = stmt.query_map([thread], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Marks items sent, after their owner message reached the agent.
pub fn mark_sent(c: &Connection, thread: &str, seqs: &[i64]) -> Result<()> {
    let mut stmt =
        c.prepare_cached("update thread_items set sent = 1 where thread = ?1 and seq = ?2")?;
    for seq in seqs {
        stmt.execute(params![thread, seq])?;
    }
    Ok(())
}

// ---- The queue ------------------------------------------------------------------------------

/// A message that waits. The body is the JSON of the text and the attachments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Queued {
    pub id: i64,
    pub body: String,
    pub at: String,
}

/// The queue, the next one first.
pub fn queue(c: &Connection, thread: &str) -> Result<Vec<Queued>> {
    let mut stmt = c.prepare_cached(
        "select id, body, at from thread_queue where thread = ?1 order by position, id",
    )?;
    let rows = stmt.query_map([thread], |r| {
        Ok(Queued {
            id: r.get(0)?,
            body: r.get(1)?,
            at: r.get(2)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Adds a message at the end of the queue.
pub fn enqueue(c: &Connection, thread: &str, body: &str, at: &str) -> Result<i64> {
    c.execute(
        "insert into thread_queue (thread, position, body, at) values (?1,
           (select coalesce(max(position), 0) + 1 from thread_queue where thread = ?1), ?2, ?3)",
        params![thread, body, at],
    )?;
    Ok(c.last_insert_rowid())
}

/// Replaces a message that waits. False when it does not wait any more.
pub fn edit_queued(c: &Connection, thread: &str, id: i64, body: &str) -> Result<bool> {
    let n = c.execute(
        "update thread_queue set body = ?3 where thread = ?1 and id = ?2",
        params![thread, id, body],
    )?;
    Ok(n == 1)
}

/// Takes a message out of the queue. With `body`, only while it still says that.
pub fn dequeue(c: &Connection, thread: &str, id: i64, body: Option<&str>) -> Result<bool> {
    let n = c.execute(
        "delete from thread_queue where thread = ?1 and id = ?2 and (?3 is null or body = ?3)",
        params![thread, id, body],
    )?;
    Ok(n == 1)
}

/// Puts the messages `ids` first, in this order. The others follow in the order they had.
pub fn order_queue(c: &Connection, thread: &str, ids: &[i64]) -> Result<()> {
    let old = queue(c, thread)?.into_iter().map(|q| q.id);
    let rest: Vec<i64> = old.filter(|id| !ids.contains(id)).collect();
    let mut stmt =
        c.prepare_cached("update thread_queue set position = ?3 where thread = ?1 and id = ?2")?;
    for (position, id) in (1i64..).zip(ids.iter().chain(&rest)) {
        stmt.execute(params![thread, id, position])?;
    }
    Ok(())
}

pub fn clear_queue(c: &Connection, thread: &str) -> Result<usize> {
    Ok(c.execute("delete from thread_queue where thread = ?1", [thread])?)
}

// ---- Images ---------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub id: String,
    pub name: String,
    pub mime: String,
    pub bytes: Vec<u8>,
}

/// How long an image stays that no message, no draft and no queue names. A composer adds the
/// image first and saves its draft a moment later.
const LOOSE_IMAGE: &str = "-1 day";

/// Stores an image, and drops the old ones of this conversation that nothing names.
pub fn add_image(c: &Connection, thread: &str, image: &Image, at: &str) -> Result<()> {
    c.execute(
        "delete from thread_images where thread = ?1 and julianday(at) < julianday(?2, ?3)
           and not exists (select 1 from threads
             where id = ?1 and instr(draft, thread_images.id) > 0)
           and not exists (select 1 from thread_queue
             where thread = ?1 and instr(body, thread_images.id) > 0)
           and not exists (select 1 from thread_items
             where thread = ?1 and kind = 'owner' and instr(body, thread_images.id) > 0)",
        params![thread, at, LOOSE_IMAGE],
    )?;
    c.execute(
        "insert into thread_images (id, thread, name, mime, bytes, at)
         values (?1, ?2, ?3, ?4, ?5, ?6)",
        params![image.id, thread, image.name, image.mime, image.bytes, at],
    )?;
    Ok(())
}

pub fn image(c: &Connection, thread: &str, id: &str) -> Result<Option<Image>> {
    Ok(c.query_row(
        "select id, name, mime, bytes from thread_images where thread = ?1 and id = ?2",
        [thread, id],
        |r| {
            Ok(Image {
                id: r.get(0)?,
                name: r.get(1)?,
                mime: r.get(2)?,
                bytes: r.get(3)?,
            })
        },
    )
    .optional()?)
}

// ---- Search ---------------------------------------------------------------------------------

/// The messages of one conversation that a result shows.
const HITS_MAX: usize = 3;

/// The marks around a found word in [`Hit::snippet`].
pub const HIT_START: char = '\u{2}';
pub const HIT_END: char = '\u{3}';

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub seq: i64,
    pub kind: String,
    pub at: String,
    /// The words around, with [`HIT_START`] and [`HIT_END`] around each found one.
    pub snippet: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub thread: Thread,
    /// The title has the words.
    pub in_title: bool,
    /// The newest messages that have them.
    pub hits: Vec<Hit>,
}

/// Each word must be there, and the last one can be the start of a word.
fn match_text(query: &str) -> Option<String> {
    let words: Vec<String> = query
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| format!("\"{w}\""))
        .collect();
    (!words.is_empty()).then(|| format!("{}*", words.join(" ")))
}

/// The conversations with the words of `query` in the title or in one message, of one project or
/// of all, also the archived ones. First the titles, then the newest message.
pub fn search(
    c: &Connection,
    query: &str,
    product: Option<&str>,
    limit: usize,
) -> Result<Vec<Found>> {
    let Some(words) = match_text(query) else {
        return Ok(Vec::new());
    };
    let mut found: Vec<(String, bool, Vec<i64>)> = c
        .prepare_cached(
            "select t.id from threads_fts f join threads t on t.n = f.rowid
             where threads_fts match ?1 and (?2 is null or t.product = ?2)
             order by t.updated_at desc, t.n desc limit ?3",
        )?
        .query_map(params![words, product, limit as i64], |r| {
            Ok((r.get(0)?, true, Vec::new()))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut stmt = c.prepare_cached(
        "select i.id, i.thread from thread_messages_fts f
           join thread_items i on i.id = f.rowid
         where thread_messages_fts match ?1
           and (?2 is null or i.thread in (select id from threads where product = ?2))
         order by f.rowid desc",
    )?;
    let matches = stmt.query_map(params![words, product], |r| {
        Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
    })?;
    for m in matches {
        let (id, thread) = m?;
        match found.iter().position(|f| f.0 == thread) {
            Some(i) if found[i].2.len() < HITS_MAX => found[i].2.push(id),
            None if found.len() < limit => found.push((thread, false, vec![id])),
            _ => {}
        }
        // Until then an older conversation can still have the words.
        if found.len() >= limit && found.iter().all(|f| f.2.len() >= HITS_MAX) {
            break;
        }
    }
    let mut hit = c.prepare_cached(
        "select i.seq, i.kind, i.at, snippet(thread_messages_fts, 0, ?3, ?4, '…', 16)
         from thread_messages_fts f join thread_items i on i.id = f.rowid
         where thread_messages_fts match ?1 and f.rowid = ?2",
    )?;
    let mut out = Vec::new();
    for (id, in_title, ids) in found {
        let Some(thread) = get(c, &id)? else {
            continue;
        };
        let hits = ids
            .into_iter()
            .map(|id| {
                hit.query_row(
                    params![words, id, HIT_START.to_string(), HIT_END.to_string()],
                    |r| {
                        Ok(Hit {
                            seq: r.get(0)?,
                            kind: r.get(1)?,
                            at: r.get(2)?,
                            snippet: r.get(3)?,
                        })
                    },
                )
            })
            .collect::<rusqlite::Result<_>>()?;
        out.push(Found {
            thread,
            in_title,
            hits,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
