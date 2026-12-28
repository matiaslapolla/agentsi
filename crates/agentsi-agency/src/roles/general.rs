//! The calls of the present Roles screen for the agents for all projects that are not a
//! template: `role.general.*`. Unit U2 of the redesign replaces the screen, and these go with it.
//! Spec: `docs/specs/redesign-a1-agents.md`.

use super::{Error, Result, invalid};
use crate::agents::{self, ALL, Agent, New, check, templates};
use crate::registry::{Product, Registry};
use crate::roster::is_role_id;
use agentsi_proto::agents_api::{Access, AgentContent, Author};
use agentsi_proto::roles_api::GeneralRole;
use rusqlite::Connection;

fn checked(role: &GeneralRole, base: AgentContent) -> Result<AgentContent> {
    if !is_role_id(&role.id) {
        return invalid(format!(
            "\"{}\" is not a role id: use lowercase words joined by single hyphens, such as \
             designer or growth-lead.",
            role.id
        ));
    }
    if templates::is_template(&role.id) {
        return invalid(format!(
            "\"{}\" is a builtin role. A product overlay (extends: {}) changes it.",
            role.id, role.id
        ));
    }
    let name = match role.name.trim() {
        "" => role.id.clone(),
        name => name.to_string(),
    };
    Ok(check::content(&AgentContent {
        name,
        purpose: role.description.clone(),
        prompt: role.body.clone(),
        ..base
    })?)
}

fn view(agent: &Agent) -> GeneralRole {
    GeneralRole {
        id: agent.id.clone(),
        name: agent.content.name.clone(),
        description: agent.content.purpose.clone(),
        body: agent.content.prompt.clone(),
    }
}

fn not_found(id: &str) -> Error {
    Error::Agency(crate::error::Error::NotFound(format!(
        "There is no general role \"{id}\"."
    )))
}

/// The live agent for all with this id.
fn live(c: &Connection, id: &str) -> Result<Agent> {
    agents::find(c, ALL, id)?
        .filter(|a| a.archived_at.is_none())
        .ok_or_else(|| not_found(id))
}

/// The general roles, by id.
pub fn list(c: &Connection) -> Result<Vec<GeneralRole>> {
    Ok(agents::of(c, ALL)?
        .iter()
        .filter(|a| a.archived_at.is_none() && !templates::is_template(&a.id))
        .map(view)
        .collect())
}

pub fn create(c: &Connection, role: &GeneralRole) -> Result<GeneralRole> {
    let base = AgentContent {
        effort: Some("medium".into()),
        access: Access::Work,
        ..AgentContent::default()
    };
    let content = checked(role, base)?;
    let new = New {
        product: ALL,
        id: &role.id,
        template: None,
        author: Author::Owner,
        note: None,
    };
    Ok(view(&agents::add(c, &new, &content)?))
}

pub fn update(c: &Connection, role: &GeneralRole) -> Result<GeneralRole> {
    checked(role, AgentContent::default())?;
    let agent = live(c, &role.id)?;
    let content = checked(role, agent.content.clone())?;
    Ok(view(&agents::save(
        c,
        &agent,
        &content,
        Author::Owner,
        None,
    )?))
}

/// The products whose roster has an agent that plays role `id`, in registry order.
pub fn used_by(c: &Connection, products: &[Product], id: &str) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for p in products {
        let plays = |agent: &String| {
            agents::resolve(c, &p.id, agent).is_ok_and(|a| {
                if a.is_shared() {
                    a.id == id
                } else {
                    a.template.as_deref() == Some(id)
                }
            })
        };
        if p.roles.iter().any(plays) {
            out.push(p.id.clone());
        }
    }
    Ok(out)
}

/// Archives a general role that no roster uses.
pub fn delete(c: &Connection, registry: &Registry, id: &str) -> Result<()> {
    if templates::is_template(id) {
        return invalid(format!("\"{id}\" is a builtin role. It cannot be deleted."));
    }
    let agent = live(c, id)?;
    let users = used_by(c, &registry.products, id)?;
    if !users.is_empty() {
        return invalid(format!(
            "The roster of {} uses \"{id}\". Take it out of the roster first.",
            users.join(", ")
        ));
    }
    agents::roster::archive(c, &agent)?;
    Ok(())
}

/// Moves the custom role `agent` of `product` to a general role, with its versions.
pub fn promote(tx: &rusqlite::Transaction, product: &Product, id: &str) -> Result<GeneralRole> {
    let agent = agents::find(tx, &product.id, id)?
        .filter(|a| a.archived_at.is_none())
        .ok_or_else(|| {
            Error::Agency(crate::error::Error::NotFound(format!(
                "{} has no custom role \"{id}\".",
                product.id
            )))
        })?;
    if agent.template.is_some() {
        return invalid(format!(
            "\"{id}\" extends a global role: it is an overlay, not a custom role."
        ));
    }
    if !is_role_id(id) {
        return invalid(format!(
            "\"{id}\" is a specialist. Only a custom role with no specialty can be general."
        ));
    }
    if templates::is_template(id) || agents::find(tx, ALL, id)?.is_some() {
        return invalid(format!("A global role \"{id}\" exists already."));
    }
    tx.execute(
        "update agents set product = '' where product = ?1 and id = ?2",
        [&product.id, id],
    )?;
    tx.execute(
        "update agent_versions set product = '' where product = ?1 and agent = ?2",
        [&product.id, id],
    )?;
    Ok(view(&live(tx, id)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use agentsi_proto::roles_api::RoleSource;

    fn role(id: &str) -> GeneralRole {
        GeneralRole {
            id: id.into(),
            name: "Designer".into(),
            description: "Reads the screens.".into(),
            body: "You are the designer.".into(),
        }
    }

    /// A database from before the agents.
    fn old_db() -> (tempfile::TempDir, Connection) {
        let dir = tempfile::tempdir().unwrap();
        let conn = agentsi_store::db::open_writer(&dir.path().join("t.db")).unwrap();
        (dir, conn)
    }

    fn db() -> (tempfile::TempDir, Connection) {
        let dir = tempfile::tempdir().unwrap();
        let conn = agentsi_store::db::open_writer(&dir.path().join("t.db")).unwrap();
        agents::bring::run(&conn).unwrap();
        (dir, conn)
    }

    fn message(r: Result<impl std::fmt::Debug>) -> String {
        match r.unwrap_err() {
            Error::Invalid(m) => m,
            Error::Agency(e) => format!("agency: {e}"),
        }
    }

    fn product(id: &str, roles: &[&str]) -> Product {
        Product {
            id: id.into(),
            name: id.into(),
            paths: vec![],
            status: "active".into(),
            roles: roles.iter().map(|r| r.to_string()).collect(),
        }
    }

    fn overlay(c: &Connection, product: &str, id: &str, text: &str) {
        c.execute(
            "insert into agent_overlays (product, agent, body) values (?1, ?2, ?3)",
            [product, id, text],
        )
        .unwrap();
    }

    #[test]
    fn a_new_role_is_stored_and_the_builtin_roles_still_load() {
        let (_dir, conn) = db();
        let made = create(&conn, &role("designer")).unwrap();
        assert_eq!(made, role("designer"));
        assert_eq!(
            crate::roles::globals(&conn).unwrap(),
            ["pm", "social", "dev", "qa", "scout", "designer"]
        );
        for product in ["a", "b"] {
            let def = agents::load(&conn, product, "designer").unwrap();
            assert_eq!(def.source, RoleSource::Global);
            assert_eq!(def.body, "You are the designer.");
            assert_eq!(
                (def.model.as_str(), def.effort.as_deref()),
                ("sonnet", Some("medium"))
            );
        }
        let pm = agents::load(&conn, "a", "pm").unwrap();
        assert_eq!(pm.body, templates::get("pm").unwrap().prompt);
        assert_eq!(list(&conn).unwrap(), [role("designer")]);
    }

    #[test]
    fn a_builtin_a_taken_or_a_bad_id_is_invalid() {
        let (_dir, conn) = db();
        assert!(message(create(&conn, &role("dev"))).contains("builtin role"));
        assert_eq!(agents::all(&conn).unwrap().len(), 5);
        for bad in ["Designer", "ux.lead", "ux--lead", ""] {
            assert!(
                message(create(&conn, &role(bad))).contains("not a role id"),
                "{bad}"
            );
        }
        create(&conn, &role("designer")).unwrap();
        assert!(message(create(&conn, &role("designer"))).contains("exists already"));
        let mut empty = role("ux");
        empty.body = "  ".into();
        assert!(message(create(&conn, &empty)).contains("cannot be empty"));
        let mut two = role("ux");
        two.description = "a\nb".into();
        assert!(message(create(&conn, &two)).contains("one line"));
    }

    #[test]
    fn an_update_keeps_the_model_and_makes_a_version() {
        let (_dir, conn) = db();
        conn.execute(
            "insert into role_files values ('seo', ?1, 'x')",
            ["---\nname: seo\ndescription: old\nmodel: haiku\n---\nOld body.\n"],
        )
        .unwrap();
        agents::bring::run(&conn).unwrap();
        let mut next = role("seo");
        next.name = "SEO".into();
        update(&conn, &next).unwrap();
        let agent = agents::get(&conn, ALL, "seo").unwrap();
        assert_eq!(agent.version, 2);
        assert_eq!(agent.content.name, "SEO");
        assert_eq!(agent.content.purpose, "Reads the screens.");
        assert_eq!(agent.content.model.as_deref(), Some("haiku"));
        assert_eq!(agent.content.prompt, "You are the designer.");
        assert!(message(update(&conn, &role("ghost"))).starts_with("agency: There is no"));
        assert!(message(update(&conn, &role("qa"))).contains("builtin"));
    }

    #[test]
    fn a_role_that_a_roster_uses_is_not_deleted() {
        let (_dir, conn) = old_db();
        for (id, text) in templates::all().iter().map(|(id, c)| (*id, &c.prompt)) {
            conn.execute("insert into role_files values (?1, ?2, 'x')", [id, text])
                .unwrap();
        }
        conn.execute(
            "insert into role_files values ('designer', 'You are the designer.', 'x')",
            [],
        )
        .unwrap();
        overlay(&conn, "c", "ux", "---\nextends: designer\n---\nx");
        overlay(&conn, "b", "designer.web", "---\nextends: designer\n---\nx");
        overlay(&conn, "e", "designer", "Own.");
        agents::bring::run(&conn).unwrap();
        let registry = |products: Vec<Product>| Registry {
            owner: Registry::parse("{}").unwrap().owner,
            products,
        };
        let users = registry(vec![
            product("a", &["pm", "designer"]),
            product("b", &["pm", "designer.web"]),
            product("c", &["ux"]),
            product("d", &["pm"]),
            product("e", &["designer"]),
        ]);
        assert_eq!(
            message(delete(&conn, &users, "designer")),
            "The roster of a, b, c uses \"designer\". Take it out of the roster first."
        );
        assert!(message(delete(&conn, &users, "dev")).contains("builtin"));
        assert!(message(delete(&conn, &users, "ghost")).contains("no general role"));
        delete(&conn, &registry(vec![product("d", &["pm"])]), "designer").unwrap();
        assert!(list(&conn).unwrap().is_empty());
        let kept = agents::get(&conn, ALL, "designer").unwrap();
        assert!(kept.archived_at.is_some(), "its text stays");
    }

    #[test]
    fn a_custom_role_moves_to_a_general_role_and_the_roster_keeps_it() {
        let (_dir, mut conn) = old_db();
        overlay(
            &conn,
            "a",
            "seo",
            "---\nmodel: haiku\ndescription: Search\n---\nYou rank pages.",
        );
        overlay(&conn, "a", "dev", "---\nextends: dev\n---\nUse Go.");
        overlay(&conn, "a", "growth.data", "Count users.");
        agents::bring::run(&conn).unwrap();
        let a = product("a", &["pm", "seo", "dev", "growth.data"]);
        let tx = conn.transaction().unwrap();
        assert!(message(promote(&tx, &a, "dev")).contains("not a custom role"));
        assert!(message(promote(&tx, &a, "growth.data")).contains("specialist"));
        assert!(message(promote(&tx, &a, "ghost")).contains("no custom role"));
        let made = promote(&tx, &a, "seo").unwrap();
        tx.commit().unwrap();
        assert_eq!(
            (made.name.as_str(), made.description.as_str()),
            ("Seo", "Search")
        );
        assert!(agents::find(&conn, "a", "seo").unwrap().is_none());
        assert_eq!(agents::versions(&conn, ALL, "seo").unwrap().len(), 1);
        let def = agents::load(&conn, "a", "seo").unwrap();
        assert_eq!(
            (def.source, def.model.as_str(), def.body.as_str()),
            (RoleSource::Global, "haiku", "You rank pages.")
        );
        assert_eq!(list(&conn).unwrap()[0].id, "seo");
    }
}
