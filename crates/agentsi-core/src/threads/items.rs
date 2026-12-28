//! The items of a conversation: how they are stored, and how a client gets them.

use super::{Inner, ThreadState, gone, is_newest, open_store, rpc_store};
use crate::state::{Core, lock};
use agentsi_agency::agents;
use agentsi_proto::agents_api::ProviderId;
use agentsi_proto::desk_session_api::{DeskItemEvent, DeskItemParams, View};
use agentsi_proto::rpc::RpcError;
use agentsi_proto::threads_api::{
    ThreadEntry, ThreadItem, ThreadsItemEvent, ThreadsItemEventParams, WrittenBy,
};
use agentsi_store::threads::{self as rows, By, NewItem};
use rusqlite::Connection;
use std::collections::HashMap;

/// The names of the agents of one project, each one read once.
pub struct Names<'a> {
    c: &'a Connection,
    product: &'a str,
    known: HashMap<String, String>,
}

impl<'a> Names<'a> {
    pub fn new(c: &'a Connection, product: &'a str) -> Names<'a> {
        Names {
            c,
            product,
            known: HashMap::new(),
        }
    }

    fn of(&mut self, id: &str) -> String {
        if let Some(name) = self.known.get(id) {
            return name.clone();
        }
        let name = [self.product, agents::ALL]
            .iter()
            .find_map(|p| agents::find(self.c, p, id).ok().flatten())
            .map_or_else(|| id.to_string(), |a| a.content.name);
        self.known.insert(id.to_string(), name.clone());
        name
    }

    pub fn written_by(&mut self, by: &By) -> WrittenBy {
        WrittenBy {
            agent: by.agent.clone(),
            name: self.of(&by.agent),
            provider: by
                .provider
                .as_deref()
                .and_then(ProviderId::parse)
                .map(Into::into),
            model: by.model.clone(),
        }
    }
}

/// The item of a row as a page of the history gives it: a web page has its length in place of
/// its HTML.
pub fn entry_of(names: &mut Names, row: &rows::Item) -> ThreadEntry {
    let entry = whole_entry_of(names, row);
    ThreadEntry {
        item: short(entry.item),
        ..entry
    }
}

pub(super) fn whole_entry_of(names: &mut Names, row: &rows::Item) -> ThreadEntry {
    ThreadEntry {
        seq: row.seq,
        turn: row.turn,
        at: row.at.clone(),
        by: row.by.as_ref().map(|by| names.written_by(by)),
        item: now(names.c, ThreadItem::read(&row.body)),
    }
}

/// A card with what the owner decided up to now. Each other item is as it was stored.
fn now(c: &Connection, mut item: ThreadItem) -> ThreadItem {
    if let ThreadItem::Card { card, .. } = &mut item
        && let Err(e) = agentsi_agency::meeting::card::refresh(c, card)
    {
        eprintln!("core: the decisions of a card were not read: {e}");
    }
    item
}

fn short(item: ThreadItem) -> ThreadItem {
    match item {
        ThreadItem::View {
            view: View::Page { title, html },
            checked,
            ..
        } => ThreadItem::View {
            html_len: Some(html.chars().count() as u64),
            view: View::Page {
                title,
                html: String::new(),
            },
            checked,
        },
        other => other,
    }
}

/// Publishes the stored items `seqs`. `fresh`: the present front desk gets them too. It knows
/// no item that changes.
pub(super) fn publish(core: &Core, id: &str, seqs: &[i64], fresh: bool) {
    let Ok(Some(store)) = core.store() else {
        return;
    };
    let read = store.read(|c| {
        let Some(row) = rows::get(c, id)? else {
            return Ok(None);
        };
        let mut names = Names::new(c, &row.product);
        let mut entries = Vec::new();
        for seq in seqs {
            if let Some((item, _)) = rows::item(c, id, *seq)? {
                entries.push(entry_of(&mut names, &item));
            }
        }
        Ok(Some((row.product, entries)))
    });
    let (product, entries) = match read {
        Ok(Some(found)) => found,
        Ok(None) => return,
        Err(e) => {
            eprintln!("core: items of the conversation {id} were not sent: {e}");
            return;
        }
    };
    let desk = fresh && is_newest(core, &product, id);
    for entry in entries {
        if desk && let Some(item) = crate::desk::item_of(&entry.item) {
            core.publish::<DeskItemEvent>(&DeskItemParams {
                product: product.clone(),
                seq: entry.seq,
                at: entry.at.clone(),
                item,
            });
        }
        core.publish::<ThreadsItemEvent>(&ThreadsItemEventParams {
            product: product.clone(),
            thread: id.to_string(),
            entry,
        });
    }
}

/// An item with who wrote it.
#[derive(Default)]
pub(super) struct Put {
    pub turn: Option<i64>,
    pub by: Option<By>,
    pub output: Option<String>,
}

fn body(item: &ThreadItem) -> Result<String, RpcError> {
    serde_json::to_string(item).map_err(|e| RpcError::internal(e.to_string()))
}

/// The row of a new item at this moment.
pub(super) fn new_item(item: &ThreadItem, put: Put) -> Result<NewItem, RpcError> {
    Ok(NewItem {
        turn: put.turn,
        kind: item.kind().into(),
        by: put.by,
        body: body(item)?,
        output: put.output,
        sent: false,
        at: crate::clock::iso_now(),
    })
}

/// Stores an item and publishes it. A complete message ends the one that streams.
pub(super) fn add(
    core: &Core,
    inner: &mut Inner,
    id: &str,
    item: &ThreadItem,
    put: Put,
) -> Result<i64, RpcError> {
    let row = new_item(item, put)?;
    let thread = id.to_string();
    let seq = open_store(core)?
        .write(move |tx| rows::add_item(tx, &thread, &row))
        .map_err(rpc_store)?
        .ok_or_else(|| gone(id))?;
    if matches!(item, ThreadItem::Reply { .. })
        && let Some(slot) = inner.slots.get_mut(id)
    {
        slot.live = None;
    }
    publish(core, id, &[seq], true);
    Ok(seq)
}

/// Replaces an item and publishes it.
pub(super) fn replace(
    core: &Core,
    id: &str,
    seq: i64,
    item: &ThreadItem,
    output: Option<String>,
) -> Result<(), RpcError> {
    let (thread, body) = (id.to_string(), body(item)?);
    open_store(core)?
        .write(move |tx| rows::set_item(tx, &thread, seq, &body, output.as_deref()))
        .map_err(rpc_store)?;
    publish(core, id, &[seq], false);
    Ok(())
}

/// Stores an item that no run writes, and gives its `seq`.
fn outside_run(core: &Core, id: &str, item: &ThreadItem, by: Option<By>) -> Result<i64, RpcError> {
    let mut inner = lock(&core.threads.inner);
    let turn = open_store(core)?
        .read(|c| {
            Ok(rows::items(c, id, None, None, 1)?
                .pop()
                .and_then(|i| i.turn))
        })
        .map_err(rpc_store)?;
    let put = Put {
        turn,
        by,
        output: None,
    };
    add(core, &mut inner, id, item, put)
}

/// Stores a view that the agent of a session of `agentsi mcp` shows.
pub fn show(core: &Core, member: &rows::Member, view: View) -> Result<i64, RpcError> {
    let item = ThreadItem::View {
        view,
        checked: Vec::new(),
        html_len: None,
    };
    let by = By {
        agent: member.agent.clone(),
        provider: Some(member.provider.clone()),
        model: None,
    };
    outside_run(core, &member.thread, &item, Some(by))
}

/// Stores one line about a write of data of a project. It goes into the newest conversation
/// where the owner wrote something, and each other one takes it at its next message. A failure
/// is only logged, so a note never fails the write of the owner.
pub fn note(core: &Core, product: &str, text: &str) {
    let Ok(Some(store)) = core.store() else {
        return;
    };
    match store.read(|c| rows::newest_with_owner(c, product)) {
        Ok(Some(id)) => stored(core, &id, text, false),
        Ok(None) => {}
        Err(e) => eprintln!("core: a note of {product} was not stored: {e}"),
    }
}

/// Stores a note that says something only for one conversation.
pub fn note_here(core: &Core, id: &str, text: &str) {
    stored(core, id, text, true);
}

fn stored(core: &Core, id: &str, text: &str, only_here: bool) {
    let item = ThreadItem::Note {
        text: text.to_string(),
        only_here,
    };
    if let Err(e) = outside_run(core, id, &item, None) {
        eprintln!("core: a note of the conversation {id} was not stored: {e}");
    }
}

/// Stores the checked items of a checklist, and a note that the next message carries.
pub fn store_checked(core: &Core, id: &str, seq: i64, checked: Vec<u32>) -> Result<(), RpcError> {
    let found = super::item(core, id, seq)?;
    let ThreadItem::View {
        view: View::Checklist { title, items },
        ..
    } = found.entry.item
    else {
        return Err(RpcError::invalid_params(format!(
            "Item {seq} is not a checklist."
        )));
    };
    let mut checked = checked;
    checked.sort_unstable();
    checked.dedup();
    if let Some(bad) = checked.iter().find(|i| **i as usize >= items.len()) {
        return Err(RpcError::invalid_params(format!(
            "The checklist has {} items. Index {bad} is out of range.",
            items.len()
        )));
    }
    let names: Vec<&str> = checked
        .iter()
        .map(|i| items[*i as usize].as_str())
        .collect();
    let mut text = format!(
        "The owner checked {} of {} items of {title}",
        checked.len(),
        items.len()
    );
    if names.is_empty() {
        text.push('.');
    } else {
        text.push_str(&format!(": {}.", names.join(", ")));
    }
    let item = ThreadItem::View {
        view: View::Checklist { title, items },
        checked,
        html_len: None,
    };
    {
        let _inner = lock(&core.threads.inner);
        replace(core, id, seq, &item, None)?;
    }
    note_here(core, id, &text);
    Ok(())
}

/// True while the conversation could still write an item.
pub(super) fn runs(state: ThreadState) -> bool {
    matches!(
        state,
        ThreadState::Starting | ThreadState::Working | ThreadState::Stopping
    )
}
