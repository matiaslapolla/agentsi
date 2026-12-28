//! The roster picker of the roles screen: it sets the roster of a product to a list of
//! agents that resolve. The brief follows: an agent that leaves loses its entry, and one
//! that joins gets an empty one, so `roles validate` stays clean.

use super::files::RoleFiles;
use super::load::load_role;
use super::{Result, invalid};
use crate::registry::{self, Product};
use crate::roster::read_overlays;
use rusqlite::Transaction;
use serde_json::Value;
use std::collections::BTreeSet;

/// Checks `roster` and writes it in `tx`, with the brief.
pub fn write_roster(tx: &Transaction, product: &Product, roster: &[String]) -> Result<()> {
    if roster.is_empty() {
        return invalid("A roster needs one agent at least.");
    }
    let mut seen = BTreeSet::new();
    if let Some(twice) = roster.iter().find(|id| !seen.insert(id.as_str())) {
        return invalid(format!("Agent \"{twice}\" is repeated in the roster."));
    }
    let files = RoleFiles::load(tx)?;
    let overlays = read_overlays(tx, &product.id)?;
    for id in roster {
        load_role(id, &product.id, &files, &overlays, &mut Vec::new())
            .map_err(super::Error::Invalid)?;
    }

    if let Some(mut brief) = agentsi_store::read::brief(tx, &product.id)?
        && let Some(roles) = brief.get_mut("roles").and_then(Value::as_object_mut)
    {
        let before = roles.len();
        roles.retain(|k, _| roster.contains(k));
        let mut changed = roles.len() != before;
        for id in roster {
            if !roles.contains_key(id) {
                roles.insert(id.clone(), Value::String(String::new()));
                changed = true;
            }
        }
        if changed {
            tx.execute(
                "update briefs set data = ?2 where product = ?1",
                [product.id.as_str(), brief.to_string().as_str()],
            )?;
        }
    }

    Ok(registry::set_roster(tx, &product.id, roster)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::Registry;

    fn env() -> (tempfile::TempDir, rusqlite::Connection, Product) {
        let dir = tempfile::tempdir().unwrap();
        let conn = agentsi_store::db::open_writer(&dir.path().join("t.db")).unwrap();
        let product = Product {
            id: "p".into(),
            name: "P".into(),
            paths: vec!["/x".into()],
            status: "active".into(),
            roles: vec!["pm".into(), "dev".into()],
        };
        registry::add(&conn, &product).unwrap();
        conn.execute(
            "insert into briefs (product, data) values ('p', '{\"roles\":{\"pm\":\"a\",\"dev\":\"b\"}}')",
            [],
        )
        .unwrap();
        conn.execute(
            "insert into agent_overlays (product, agent, body) values ('p', 'seo', 'Rank.')",
            [],
        )
        .unwrap();
        (dir, conn, product)
    }

    fn set(conn: &mut rusqlite::Connection, product: &Product, roster: &[&str]) -> Result<()> {
        let roster: Vec<String> = roster.iter().map(|r| r.to_string()).collect();
        let tx = conn.transaction().unwrap();
        let r = write_roster(&tx, product, &roster);
        if r.is_ok() {
            tx.commit().unwrap();
        }
        r
    }

    #[test]
    fn the_roster_and_the_brief_follow_the_picker() {
        let (_dir, mut conn, product) = env();
        set(&mut conn, &product, &["pm", "qa", "seo"]).unwrap();
        let after = Registry::load(&conn).unwrap();
        assert_eq!(after.products[0].roles, ["pm", "qa", "seo"]);
        assert_eq!(
            agentsi_store::read::brief(&conn, "p")
                .unwrap()
                .unwrap()
                .to_string(),
            r#"{"roles":{"pm":"a","qa":"","seo":""}}"#
        );
    }

    #[test]
    fn a_roster_that_does_not_resolve_writes_nothing() {
        let (_dir, mut conn, product) = env();
        let message = |r: Result<()>| match r.unwrap_err() {
            super::super::Error::Invalid(m) => m,
            other => panic!("{other:?}"),
        };
        assert!(message(set(&mut conn, &product, &[])).contains("one agent"));
        assert!(message(set(&mut conn, &product, &["pm", "pm"])).contains("repeated"));
        assert!(message(set(&mut conn, &product, &["pm", "ghost"])).contains("ghost"));
        assert!(message(set(&mut conn, &product, &["dev.x"])).contains("no overlay"));
        assert_eq!(Registry::load(&conn).unwrap().products, [product]);
    }
}
