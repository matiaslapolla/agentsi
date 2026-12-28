//! The registry: the owner and the products with their folders and rosters, and the lookup of a
//! product by folder. It lives in the database. [`Registry::parse`] reads the form of the old
//! file `agentsi.config.json`, for the import.

use crate::error::{Error, Result};
use agentsi_proto::agency_api::{DataRoot, Owner, ProductIdentity};
use agentsi_store::{folders, settings};
use rusqlite::{Connection, params};
use serde_json::Value;
use std::path::{Component, Path, PathBuf};

/// The old file. Only the import reads it.
pub const FILE: &str = agentsi_store::relocate::REGISTRY_FILE;

#[derive(Debug, Clone, PartialEq)]
pub struct Product {
    pub id: String,
    pub name: String,
    /// Absolute folders, the main one first.
    pub paths: Vec<String>,
    pub status: String,
    /// The agent ids of the roster: a role (`dev`) or a specialist (`dev.backend`).
    pub roles: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Registry {
    pub owner: Owner,
    pub products: Vec<Product>,
}

const DEFAULT_OWNER: (&str, &str) = ("the owner", "English");

fn strings(v: &Value, key: &str) -> Vec<String> {
    v.get(key)
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|s| s.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

/// The owner block with its defaults. It fails on a block that is not an
/// object, and on a key that is not a non-empty string.
fn owner_of(block: Option<&Value>) -> Result<Owner> {
    let mut owner = Owner {
        name: DEFAULT_OWNER.0.into(),
        language: DEFAULT_OWNER.1.into(),
    };
    let Some(block) = block else {
        return Ok(owner);
    };
    let Some(map) = block.as_object() else {
        return Err(Error::Unavailable(
            "The owner block of agentsi.config.json must be an object.".into(),
        ));
    };
    for key in ["name", "language"] {
        let Some(value) = map.get(key) else {
            continue;
        };
        match value.as_str().map(str::trim).filter(|s| !s.is_empty()) {
            Some(text) if key == "name" => owner.name = text.into(),
            Some(text) => owner.language = text.into(),
            None => {
                return Err(Error::Unavailable(format!(
                    "owner.{key} in agentsi.config.json must be a non-empty string."
                )));
            }
        }
    }
    Ok(owner)
}

impl Registry {
    pub fn parse(text: &str) -> Result<Registry> {
        let doc: Value = serde_json::from_str(text)
            .map_err(|e| Error::Unavailable(format!("{FILE} does not parse: {e}")))?;
        let products = doc
            .get("products")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .map(|p| {
                        let id = p.get("id").and_then(Value::as_str).unwrap_or_default();
                        Product {
                            id: id.into(),
                            name: p.get("name").and_then(Value::as_str).unwrap_or(id).into(),
                            paths: strings(p, "paths")
                                .iter()
                                .map(|p| agentsi_store::paths::expand(p).display().to_string())
                                .collect(),
                            status: p
                                .get("status")
                                .and_then(Value::as_str)
                                .unwrap_or("active")
                                .into(),
                            roles: strings(p, "roles"),
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(Registry {
            owner: owner_of(doc.get("owner"))?,
            products,
        })
    }

    /// The registry in the database: each product that has a roster.
    pub fn load(c: &Connection) -> agentsi_store::Result<Registry> {
        let owner = |key: &str, default: &str| -> agentsi_store::Result<String> {
            let value = settings::get(c, key)?;
            let text = value.as_ref().and_then(Value::as_str).map(str::trim);
            Ok(text.filter(|t| !t.is_empty()).unwrap_or(default).into())
        };
        let owner = Owner {
            name: owner("owner.name", DEFAULT_OWNER.0)?,
            language: owner("owner.language", DEFAULT_OWNER.1)?,
        };
        let mut stmt = c.prepare_cached(
            "select id, coalesce(name, id), coalesce(status, 'active'), roster from products
             where roster is not null order by position, id",
        )?;
        let mut products = stmt
            .query_map([], |r| {
                Ok(Product {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    paths: Vec::new(),
                    status: r.get(2)?,
                    roles: serde_json::from_str(&r.get::<_, String>(3)?).unwrap_or_default(),
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for p in &mut products {
            p.paths = folders::of(c, &p.id)?
                .iter()
                .map(|f| f.absolute().display().to_string())
                .collect();
        }
        Ok(Registry { owner, products })
    }

    pub fn product(&self, id: &str) -> Result<&Product> {
        self.products
            .iter()
            .find(|p| p.id == id)
            .ok_or_else(|| Error::NotFound(format!("Unknown product \"{id}\"")))
    }

    /// The product whose folder holds `cwd`. The longest folder wins. A work copy belongs to the
    /// product that it is a copy of.
    pub fn detect(&self, cwd: &Path) -> Option<&Product> {
        let abs = normalize(cwd);
        if let Some(id) = crate::worktrees::product_of(&abs) {
            return self.products.iter().find(|p| p.id == id);
        }
        let mut best: Option<(&Product, usize)> = None;
        for product in &self.products {
            for root in &product.paths {
                let Ok(rel) = abs.strip_prefix(normalize(Path::new(root))) else {
                    continue;
                };
                // The TypeScript test is `!rel.startsWith("..")`, so a folder named `..x` is outside.
                if rel.to_string_lossy().starts_with("..") {
                    continue;
                }
                if best.is_none_or(|(_, len)| root.len() > len) {
                    best = Some((product, root.len()));
                }
            }
        }
        best.map(|(p, _)| p)
    }

    pub fn identity(&self, product: &Product) -> ProductIdentity {
        ProductIdentity {
            product: product.id.clone(),
            name: product.name.clone(),
            scope: None,
            roles: product.roles.clone(),
            paths: product.paths.clone(),
            owner: self.owner.clone(),
        }
    }
}

/// An absolute path with `.` and `..` resolved by text, as `path.resolve` does.
pub fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

/// Puts a product in the registry, after the others. A product that has rows gets its place.
pub fn add(c: &Connection, p: &Product) -> agentsi_store::Result<()> {
    c.execute(
        "insert into products (id, name, status, roster, position)
         values (?1, ?2, ?3, ?4, (select coalesce(max(position), -1) + 1 from products))
         on conflict (id) do update set name = excluded.name, status = excluded.status,
           roster = excluded.roster, position = coalesce(position, excluded.position)",
        params![
            p.id,
            p.name,
            p.status,
            Value::from(p.roles.clone()).to_string()
        ],
    )?;
    set_paths(c, &p.id, &p.paths)
}

pub fn set_paths(c: &Connection, id: &str, paths: &[String]) -> agentsi_store::Result<()> {
    let paths: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
    folders::replace(c, id, &paths)
}

pub fn set_name(c: &Connection, id: &str, name: &str) -> agentsi_store::Result<()> {
    c.execute("update products set name = ?2 where id = ?1", [id, name])?;
    Ok(())
}

pub fn set_roster(c: &Connection, id: &str, roster: &[String]) -> agentsi_store::Result<()> {
    c.execute(
        "update products set roster = ?2 where id = ?1",
        params![id, Value::from(roster.to_vec()).to_string()],
    )?;
    Ok(())
}

/// The stories block of a product, with `repo` as an absolute folder.
pub fn stories(c: &Connection, id: &str) -> agentsi_store::Result<Option<Value>> {
    let mut stmt = c.prepare_cached("select stories from products where id = ?1")?;
    let text: Option<String> = stmt
        .query_map([id], |r| r.get(0))?
        .next()
        .transpose()?
        .flatten();
    let mut block = text.and_then(|t| serde_json::from_str::<Value>(&t).ok());
    if let Some(repo) = block.as_mut().and_then(|b| b.get_mut("repo"))
        && let Some(stored) = repo.as_str().filter(|r| !r.is_empty())
    {
        *repo = folders::absolute(stored).display().to_string().into();
    }
    Ok(block)
}

/// Sets the stories block of a product, or removes it. Its `repo` is stored as a folder is.
pub fn set_stories(c: &Connection, id: &str, block: Option<&Value>) -> agentsi_store::Result<()> {
    let mut block = block.cloned();
    if let Some(repo) = block.as_mut().and_then(|b| b.get_mut("repo"))
        && let Some(path) = repo.as_str().filter(|r| !r.is_empty())
    {
        *repo = folders::stored(&agentsi_store::paths::expand(path)).into();
    }
    c.execute(
        "update products set stories = ?2 where id = ?1",
        params![id, block.map(|b| b.to_string())],
    )?;
    Ok(())
}

/// The data root and how the core chose it.
pub fn data_root() -> Result<DataRoot> {
    let root = agentsi_store::paths::data_root(None)?;
    let from = if std::env::var("AGENTSI_HOME").is_ok_and(|v| !v.trim().is_empty()) {
        "AGENTSI_HOME"
    } else {
        "default"
    };
    Ok(DataRoot {
        root: root.to_string_lossy().into_owned(),
        from: from.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn registry() -> Registry {
        Registry::parse(
            r#"{"owner":{"name":" Ada ","language":"Spanish"},"products":[
                {"id":"a","name":"A","paths":["/src/a"],"status":"active","roles":["pm"]},
                {"id":"b","paths":["/src/a/inner","/other/b"],"roles":[]}]}"#,
        )
        .unwrap()
    }

    #[test]
    fn the_longest_folder_wins_and_a_sibling_prefix_does_not_match() {
        let r = registry();
        assert_eq!(r.detect(Path::new("/src/a/x/../y")).unwrap().id, "a");
        assert_eq!(r.detect(Path::new("/src/a/inner/deep")).unwrap().id, "b");
        assert_eq!(r.detect(Path::new("/src/a")).unwrap().id, "a");
        assert!(r.detect(Path::new("/src/ab")).is_none());
        assert!(r.detect(Path::new("/elsewhere")).is_none());
    }

    #[test]
    fn the_owner_block_has_defaults_and_rejects_bad_values() {
        assert_eq!(registry().owner.name, "Ada");
        let none = Registry::parse(r#"{"products":[]}"#).unwrap();
        assert_eq!(none.owner.language, "English");
        let bad = Registry::parse(r#"{"owner":{"name":3},"products":[]}"#);
        assert!(bad.unwrap_err().to_string().contains("owner.name"));
        let list = Registry::parse(r#"{"owner":[],"products":[]}"#);
        assert!(list.unwrap_err().to_string().contains("must be an object"));
    }

    #[test]
    fn an_unknown_product_is_not_found_by_the_name_the_cli_prints() {
        let err = registry().product("zz").unwrap_err();
        assert_eq!(err.to_string(), "Unknown product \"zz\"");
        assert!(matches!(err, Error::NotFound(_)));
    }

    #[test]
    fn a_product_takes_its_id_as_the_default_name() {
        assert_eq!(registry().product("b").unwrap().name, "b");
    }
}
