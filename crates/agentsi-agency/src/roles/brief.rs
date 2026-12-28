//! An edit of the brief by the owner. What the form does not have stays as it is stored.

use super::{Error, Result};
use crate::registry::Product;
use crate::roster::{Brief, validate_brief};
use crate::{agents, setup};
use agentsi_proto::roles_api::BriefChange;
use agentsi_store::read;
use rusqlite::{Connection, params};
use serde_json::{Map, Value, json};
use std::path::Path;

/// Writes the brief of `product`. A project with no brief gets one, with each agent in it.
pub fn set(c: &Connection, product: &Product, change: &BriefChange) -> Result<()> {
    let store = |e: agentsi_store::Error| Error::Agency(e.into());
    let stored = read::brief(c, &product.id).map_err(store)?;
    let new = stored.is_none();
    let mut brief = match stored {
        Some(Value::Object(map)) => map,
        _ => Map::new(),
    };
    let what = change.what.trim();
    if what.is_empty() {
        return Err(Error::Invalid("Say what the project is.".into()));
    }
    let mut about = match brief.remove("product") {
        Some(Value::Object(map)) => map,
        _ => Map::new(),
    };
    about.insert("what".into(), what.into());
    about.insert("audience".into(), change.audience.trim().into());
    about.insert("stage".into(), change.stage.trim().into());
    brief.insert("product".into(), about.into());
    brief.insert("out_of_scope".into(), lines(&change.out_of_scope));

    // Work names a goal by its id, so a new one never gets the id of one that goes now.
    let mut taken: Vec<String> = change.objectives.iter().map(|o| o.id.clone()).collect();
    let before = brief.get("objectives").and_then(Value::as_array);
    taken.extend(
        before
            .into_iter()
            .flatten()
            .filter_map(|o| o["id"].as_str().map(String::from)),
    );
    let mut n = 0;
    let mut objectives = Vec::new();
    for o in &change.objectives {
        let mut id = o.id.trim().to_string();
        while id.is_empty() {
            n += 1;
            let next = format!("o{n}");
            if !taken.contains(&next) {
                id = next;
            }
        }
        if o.text.trim().is_empty() {
            return Err(Error::Invalid("An objective has no text.".into()));
        }
        objectives.push(
            json!({"id": id, "text": o.text.trim(), "signal": o.signal.trim(),
            "due": o.due.trim()}),
        );
    }
    brief.insert("objectives".into(), objectives.into());
    let stars = if new && change.north_stars.is_empty() {
        let first = product.paths.first();
        first
            .map(|p| setup::north_stars(Path::new(p)))
            .unwrap_or_default()
    } else {
        change.north_stars.clone()
    };
    brief.insert("north_stars".into(), lines(&stars));
    if let Some(sources) = &change.sources_of_truth {
        let sources: Vec<Value> = sources
            .iter()
            .map(|s| json!({"kind": s.kind, "ref": s.reference, "note": s.note}))
            .collect();
        brief.insert("sources_of_truth".into(), sources.into());
    }
    if !brief.get("roles").is_some_and(Value::is_object) {
        let roles: Map<String, Value> = product
            .roles
            .iter()
            .map(|id| {
                let why = agents::resolve(c, &product.id, id).map(|a| a.content.purpose);
                (id.clone(), why.unwrap_or_default().into())
            })
            .collect();
        brief.insert("roles".into(), roles.into());
    }
    let brief = Value::Object(brief);
    let check: Brief = serde_json::from_value(brief.clone()).unwrap_or_default();
    let failures = validate_brief(&check, product, &product.roles);
    if !failures.is_empty() {
        return Err(Error::Invalid(failures.join(" ")));
    }
    c.execute(
        "insert into briefs (product, data) values (?1, ?2)
         on conflict (product) do update set data = excluded.data",
        params![product.id, brief.to_string()],
    )
    .map_err(|e| store(e.into()))?;
    Ok(())
}

fn lines(items: &[String]) -> Value {
    items
        .iter()
        .map(|i| i.trim())
        .filter(|i| !i.is_empty())
        .collect::<Vec<_>>()
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry;
    use agentsi_proto::desk_api::Objective;

    fn objective(id: &str, text: &str, due: &str) -> Objective {
        Objective {
            id: id.into(),
            text: text.into(),
            signal: String::new(),
            due: due.into(),
        }
    }

    #[test]
    fn an_edit_keeps_what_the_form_does_not_have_and_a_bad_one_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("ROADMAP.md"), "r").unwrap();
        let c = agentsi_store::db::open_writer(&dir.path().join("t.db")).unwrap();
        let product = Product {
            id: "p".into(),
            name: "P".into(),
            paths: vec![dir.path().display().to_string()],
            status: "active".into(),
            roles: vec!["pm".into(), "dev".into()],
        };
        registry::add(&c, &product).unwrap();
        let change = BriefChange {
            what: " A mail client ".into(),
            audience: "People".into(),
            stage: "building".into(),
            objectives: vec![objective("", "Ten users", "2027-03-01")],
            ..BriefChange::default()
        };
        set(&c, &product, &change).unwrap();
        let first = read::brief(&c, "p").unwrap().unwrap();
        assert_eq!(first["product"]["what"], "A mail client");
        assert_eq!(first["objectives"][0]["id"], "o1");
        assert_eq!(first["north_stars"], json!(["ROADMAP.md"]));

        let mut stored = first;
        stored["roles"]["pm"] = "Leads".into();
        stored["later"] = json!({"x": 1});
        c.execute("update briefs set data = ?1", [stored.to_string()])
            .unwrap();
        let next = BriefChange {
            objectives: vec![
                objective("", "New", "2027-04-01"),
                objective("o1", "Ten users", "2027-03-01"),
            ],
            north_stars: vec![],
            ..change.clone()
        };
        set(&c, &product, &next).unwrap();
        let second = read::brief(&c, "p").unwrap().unwrap();
        assert_eq!(second["roles"]["pm"], "Leads");
        assert_eq!(second["later"], json!({"x": 1}));
        assert_eq!(second["objectives"][0]["id"], "o2");
        assert_eq!(second["north_stars"], json!([]));

        // The first goals go, and the new one does not take an id of theirs.
        let other = BriefChange {
            objectives: vec![objective("", "Another", "2027-04-01")],
            ..change.clone()
        };
        set(&c, &product, &other).unwrap();
        let second = read::brief(&c, "p").unwrap().unwrap();
        assert_eq!(second["objectives"][0]["id"], "o3");

        for bad in [
            BriefChange {
                what: " ".into(),
                ..change.clone()
            },
            BriefChange {
                objectives: vec![objective("", "x", "soon")],
                ..change.clone()
            },
            BriefChange {
                objectives: vec![],
                ..change.clone()
            },
            BriefChange {
                north_stars: vec!["../secret".into()],
                ..change
            },
        ] {
            assert!(matches!(set(&c, &product, &bad), Err(Error::Invalid(_))));
        }
        assert_eq!(read::brief(&c, "p").unwrap().unwrap(), second);
    }
}
