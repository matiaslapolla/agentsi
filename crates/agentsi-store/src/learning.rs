//! What an agent learned, as the owner sees and changes it: the switch of each agent, the
//! changes of the owner, and what a lesson comes from. Spec:
//! `docs/specs/redesign-m1-meetings.md`.
//!
//! A write of new memory goes through [`crate::meeting::append_facts`] or a reflection, and
//! both ask [`is_off`] and [`removed`] in their own transaction.

use crate::error::Result;
use rusqlite::{Connection, OptionalExtension, Row, params};
use std::collections::BTreeSet;

/// True when the owner turned the learning of this agent off in this project.
pub fn is_off(c: &Connection, product: &str, agent: &str) -> Result<bool> {
    Ok(off_since(c, product, agent)?.is_some())
}

pub fn off_since(c: &Connection, product: &str, agent: &str) -> Result<Option<String>> {
    Ok(
        c.prepare_cached("select at from learning_off where product = ?1 and agent = ?2")?
            .query_row([product, agent], |r| r.get(0))
            .optional()?,
    )
}

/// Turns the learning of an agent on or off. The memory stays as it is.
pub fn set(c: &Connection, product: &str, agent: &str, on: bool, at: &str) -> Result<()> {
    if on {
        c.execute(
            "delete from learning_off where product = ?1 and agent = ?2",
            [product, agent],
        )?;
    } else {
        c.execute(
            "insert into learning_off (product, agent, at) values (?1, ?2, ?3)
             on conflict (product, agent) do nothing",
            [product, agent, at],
        )?;
    }
    Ok(())
}

/// One edit or one delete of an item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub item: String,
    /// `edited` or `deleted`.
    pub action: String,
    pub before: String,
    pub after: Option<String>,
    /// The source of the item.
    pub source: String,
    pub author: String,
    pub at: String,
}

fn change_of(r: &Row) -> rusqlite::Result<Change> {
    Ok(Change {
        item: r.get(0)?,
        action: r.get(1)?,
        before: r.get(2)?,
        after: r.get(3)?,
        source: r.get(4)?,
        author: r.get(5)?,
        at: r.get(6)?,
    })
}

pub fn add_change(c: &Connection, product: &str, agent: &str, change: &Change) -> Result<()> {
    c.execute(
        "insert into memory_changes (product, agent, item, action, before, after, source, author, at)
         values (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            product,
            agent,
            change.item,
            change.action,
            change.before,
            change.after,
            change.source,
            change.author,
            change.at
        ],
    )?;
    Ok(())
}

/// The changes of the owner, oldest first.
pub fn changes(c: &Connection, product: &str, agent: &str) -> Result<Vec<Change>> {
    let mut stmt = c.prepare_cached(
        "select item, action, before, after, source, author, at from memory_changes
         where product = ?1 and agent = ?2 order by id",
    )?;
    let rows = stmt.query_map([product, agent], change_of)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// What one lesson comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Evidence {
    pub reference: String,
    pub kind: String,
    pub detail: String,
    pub decision: Option<i64>,
}

pub fn add_evidence(
    c: &Connection,
    product: &str,
    agent: &str,
    item: &str,
    e: &Evidence,
) -> Result<()> {
    c.execute(
        "insert into memory_evidence (product, agent, item, ref, kind, detail, decision)
         values (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            product,
            agent,
            item,
            e.reference,
            e.kind,
            e.detail,
            e.decision
        ],
    )?;
    Ok(())
}

pub fn evidence(c: &Connection, product: &str, agent: &str, item: &str) -> Result<Vec<Evidence>> {
    let mut stmt = c.prepare_cached(
        "select ref, kind, detail, decision from memory_evidence
         where product = ?1 and agent = ?2 and item = ?3 order by rowid",
    )?;
    let rows = stmt.query_map([product, agent, item], |r| {
        Ok(Evidence {
            reference: r.get(0)?,
            kind: r.get(1)?,
            detail: r.get(2)?,
            decision: r.get(3)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// A text that the owner took away with an edit or a delete.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Removed {
    pub text: String,
    /// The meetings and the reflections that it came from.
    pub sources: BTreeSet<String>,
}

/// The meetings that a reflection read for this agent. A lesson of a version before 0.3.0 has
/// no evidence of its own.
fn signals_of(
    c: &Connection,
    product: &str,
    agent: &str,
    reflection: &str,
) -> Result<BTreeSet<String>> {
    let mut stmt = c.prepare_cached(
        "select distinct json_extract(s.value, '$.ref')
         from reflections r join json_each(r.entry, '$.signals') s
         where r.product = ?1 and r.id = ?2 and s.type = 'object'
           and json_extract(s.value, '$.agent') = ?3
           and json_extract(s.value, '$.ref') is not null",
    )?;
    let rows = stmt.query_map([product, reflection, agent], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The texts that the agent must not learn again.
pub fn removed(c: &Connection, product: &str, agent: &str) -> Result<Vec<Removed>> {
    changes(c, product, agent)?
        .into_iter()
        .map(|change| {
            let mut sources: BTreeSet<String> = evidence(c, product, agent, &change.item)?
                .into_iter()
                .map(|e| e.reference)
                .collect();
            if sources.is_empty() {
                sources = signals_of(c, product, agent, &change.source)?;
            }
            sources.insert(change.source);
            Ok(Removed {
                text: change.before,
                sources,
            })
        })
        .collect()
}

/// Lowercase words with no punctuation.
fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(String::from)
        .collect()
}

impl Removed {
    /// True when `text` is this text again. From the same source, other words for it count too:
    /// most of the longer words are the same.
    pub fn is_again(&self, text: &str, sources: &[String]) -> bool {
        let (old, new) = (words(&self.text), words(text));
        if old == new {
            return true;
        }
        if !sources.iter().any(|s| self.sources.contains(s)) {
            return false;
        }
        let long = |all: Vec<String>| -> BTreeSet<String> {
            all.into_iter().filter(|w| w.chars().count() > 3).collect()
        };
        let (old, new) = (long(old), long(new));
        let same = old.intersection(&new).count();
        let (smaller, larger) = (old.len().min(new.len()), old.len().max(new.len()));
        // Few words in common say something only when they are most of both texts.
        let of = if same >= 3 { smaller } else { larger };
        same > 0 && same * 5 >= of * 3
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_removed_text_is_known_again_also_in_other_words_from_its_source() {
        let removed = Removed {
            text: "Cite the test file, not the folder.".into(),
            sources: ["m1".to_string()].into(),
        };
        let from = |s: &str| vec![s.to_string()];
        assert!(removed.is_again("cite the test file not the FOLDER", &from("m9")));
        assert!(removed.is_again(
            "Always cite the file of the test, never its folder",
            &from("m1")
        ));
        let short = Removed {
            text: "Run the tests".into(),
            ..removed.clone()
        };
        assert!(short.is_again("The tests: run all", &from("m1")));
        assert!(!short.is_again("Name the tests after the bug they catch", &from("m1")));
        let three = Removed {
            text: "Always run cargo tests".into(),
            ..removed.clone()
        };
        assert!(three.is_again("Run cargo tests first", &from("m1")));
        assert!(!removed.is_again(
            "Always cite the file of the test, never its folder",
            &from("m9")
        ));
        assert!(!removed.is_again("Name the owner of each risk", &from("m1")));
        assert!(!removed.is_again("", &from("m1")));
    }

    #[test]
    fn the_switch_keeps_the_time_of_the_first_off() {
        let dir = tempfile::tempdir().unwrap();
        let c = crate::db::open_writer(&dir.path().join("agentsi.db")).unwrap();
        assert!(!is_off(&c, "p", "dev").unwrap());
        set(&c, "p", "dev", false, "t1").unwrap();
        set(&c, "p", "dev", false, "t2").unwrap();
        assert_eq!(off_since(&c, "p", "dev").unwrap().as_deref(), Some("t1"));
        assert!(!is_off(&c, "q", "dev").unwrap());
        set(&c, "p", "dev", true, "t3").unwrap();
        assert!(!is_off(&c, "p", "dev").unwrap());
    }
}
