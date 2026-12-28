//! The item operations of `memory.ts`, and the reads and the retire of the Memory
//! screen. The web page sorts the items as `newest_first` does.

use super::{Error, Result};
use agentsi_proto::learning_api::ITEM_MAX;
use agentsi_store::learning::{self, Change};
use agentsi_store::meeting::{new_item_id, normalize_text};
use agentsi_store::read::{self, MemoryItem};
use agentsi_store::reflection::write_memory;
use rusqlite::Transaction;
use std::collections::BTreeSet;

pub fn active(items: &[MemoryItem]) -> Vec<&MemoryItem> {
    items.iter().filter(|i| i.retired_at.is_none()).collect()
}

/// A new lesson with a free id. `items` gives the ids that are taken.
pub fn make_lesson(
    text: &str,
    source: &str,
    created_at: &str,
    items: &[MemoryItem],
) -> Result<MemoryItem> {
    let taken: BTreeSet<String> = items.iter().map(|i| i.id.clone()).collect();
    Ok(MemoryItem {
        id: new_item_id(&taken)?,
        text: normalize_text(text),
        kind: "lesson".into(),
        helpful: 0,
        harmful: 0,
        source: source.into(),
        created_at: created_at.into(),
        retired_at: None,
        retired_why: None,
    })
}

pub fn retire(items: &mut [MemoryItem], id: &str, why: &str, at: &str) {
    if let Some(item) = items.iter_mut().find(|i| i.id == id) {
        item.retired_at = Some(at.into());
        item.retired_why = Some(why.into());
    }
}

/// Who changes an item. Only the owner does today.
const OWNER: &str = "owner";

/// `learning.delete`: retires one active item, with a reason. The text does
/// not come back from a later reflection.
pub fn retire_item(
    tx: &Transaction,
    product: &str,
    agent: &str,
    id: &str,
    why: &str,
    at: &str,
) -> Result<MemoryItem> {
    let why = normalize_text(why);
    if why.is_empty() {
        return Err(Error::Conflict(format!("Item {id} needs a reason.")));
    }
    let mut items = read::memory(tx, product, agent)?;
    let Some(found) = items.iter().find(|i| i.id == id) else {
        return Err(Error::NotFound(format!(
            "No memory item \"{id}\" of {agent} in {product}."
        )));
    };
    if found.retired_at.is_some() {
        return Err(Error::Conflict(format!("Item {id} is already retired.")));
    }
    let change = Change {
        item: id.into(),
        action: "deleted".into(),
        before: found.text.clone(),
        after: None,
        source: found.source.clone(),
        author: OWNER.into(),
        at: at.into(),
    };
    learning::add_change(tx, product, agent, &change)?;
    retire(&mut items, id, &why, at);
    write_memory(tx, product, agent, &items)?;
    Ok(items
        .into_iter()
        .find(|i| i.id == id)
        .expect("the item was found above"))
}

/// `learning.edit`: gives one active item another text. It keeps its id, its date and its
/// source.
pub fn edit_item(
    tx: &Transaction,
    product: &str,
    agent: &str,
    id: &str,
    new: &str,
    at: &str,
) -> Result<()> {
    let new = normalize_text(new);
    let n = new.chars().count();
    if n == 0 || n > ITEM_MAX {
        return Err(Error::Invalid(format!(
            "An item has 1 to {ITEM_MAX} characters. This one has {n}."
        )));
    }
    let mut items = read::memory(tx, product, agent)?;
    let same = |i: &MemoryItem| i.id != id && i.retired_at.is_none() && i.text == new;
    if items.iter().any(same) {
        return Err(Error::Conflict("Another item says this already.".into()));
    }
    let Some(item) = items
        .iter_mut()
        .find(|i| i.id == id && i.retired_at.is_none())
    else {
        return Err(Error::NotFound("This item is not there any more.".into()));
    };
    if item.text == new {
        return Ok(());
    }
    let change = Change {
        item: id.into(),
        action: "edited".into(),
        before: std::mem::replace(&mut item.text, new.clone()),
        after: Some(new),
        source: item.source.clone(),
        author: OWNER.into(),
        at: at.into(),
    };
    learning::add_change(tx, product, agent, &change)?;
    write_memory(tx, product, agent, &items)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use agentsi_store::db::open_writer;

    fn item(id: &str, at: &str) -> MemoryItem {
        MemoryItem {
            id: id.into(),
            text: format!("text {id}"),
            kind: "fact".into(),
            helpful: 0,
            harmful: 0,
            source: "m1".into(),
            created_at: at.into(),
            retired_at: None,
            retired_why: None,
        }
    }

    #[test]
    fn retire_needs_an_active_item_and_a_reason() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = open_writer(&dir.path().join("agentsi.db")).unwrap();
        let tx = c.transaction().unwrap();
        write_memory(&tx, "p", "dev", &[item("m-1", "t1")]).unwrap();
        assert!(matches!(
            retire_item(&tx, "p", "dev", "m-9", "old", "t2"),
            Err(Error::NotFound(_))
        ));
        assert!(matches!(
            retire_item(&tx, "p", "dev", "m-1", "  ", "t2"),
            Err(Error::Conflict(_))
        ));
        let done = retire_item(&tx, "p", "dev", "m-1", " old  note ", "t2").unwrap();
        assert_eq!(done.retired_why.as_deref(), Some("old note"));
        assert_eq!(done.retired_at.as_deref(), Some("t2"));
        assert!(matches!(
            retire_item(&tx, "p", "dev", "m-1", "again", "t3"),
            Err(Error::Conflict(_))
        ));
    }
}
