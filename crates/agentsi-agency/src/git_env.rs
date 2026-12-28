//! The git config of a product. The setting `git.shared` holds the keys of each product, and
//! `git.product` holds the overrides by product id. The agency gives the result to git through the
//! environment (`GIT_CONFIG_COUNT`, `GIT_CONFIG_KEY_<n>`, `GIT_CONFIG_VALUE_<n>`), so it wins
//! over the repo, global and system files, and AgentSI writes none of them.
//!
//! Each git call of a product, each pane, story session and meeting process of a product
//! takes `env_for_cwd` or `env_for_product`. Spec: `docs/specs/agentsi-desktop-git.md`.

use crate::registry::Registry;
use agentsi_proto::settings::{check_git_key, git_secret};
use agentsi_store::settings;
use rusqlite::Connection;
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::Path;

const SHARED: &str = "git.shared";
const PRODUCT: &str = "git.product";

/// The entries of the two settings, in the order of the owner.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GitConfig {
    pub shared: Vec<(String, String)>,
    pub products: BTreeMap<String, Vec<(String, String)>>,
}

/// One key of the result for a product.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved {
    pub key: String,
    pub value: String,
    pub from_product: bool,
}

fn strings(entries: Option<&Value>) -> Vec<(String, String)> {
    entries
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
        .collect()
}

impl GitConfig {
    pub fn load(c: &Connection) -> agentsi_store::Result<GitConfig> {
        let products = settings::get(c, PRODUCT)?;
        Ok(GitConfig {
            shared: strings(settings::get(c, SHARED)?.as_ref()),
            products: products
                .as_ref()
                .and_then(Value::as_object)
                .into_iter()
                .flatten()
                .map(|(id, entries)| (id.clone(), strings(Some(entries))))
                .collect(),
        })
    }

    pub fn product(&self, id: &str) -> &[(String, String)] {
        self.products.get(id).map_or(&[], Vec::as_slice)
    }

    /// The keys for a product: its own table over `[shared]`. An empty value in the product
    /// table removes the shared key for that product.
    pub fn resolve(&self, product: &str) -> Vec<Resolved> {
        let mut out: Vec<Resolved> = self
            .shared
            .iter()
            .filter(|(_, v)| !v.is_empty())
            .map(|(k, v)| Resolved {
                key: k.clone(),
                value: v.clone(),
                from_product: false,
            })
            .collect();
        for (key, val) in self.product(product) {
            let at = out.iter().position(|r| same_key(&r.key, key));
            match (at, val.is_empty()) {
                (Some(i), true) => {
                    out.remove(i);
                }
                (None, true) => {}
                (Some(i), false) => {
                    out[i] = Resolved {
                        key: key.clone(),
                        value: val.clone(),
                        from_product: true,
                    }
                }
                (None, false) => out.push(Resolved {
                    key: key.clone(),
                    value: val.clone(),
                    from_product: true,
                }),
            }
        }
        out
    }
}

/// Git compares the section and the variable name without case, and the subsection with case.
fn norm(key: &str) -> String {
    match (key.find('.'), key.rfind('.')) {
        (Some(a), Some(b)) if a < b => format!(
            "{}{}{}",
            key[..a].to_ascii_lowercase(),
            &key[a..=b],
            key[b + 1..].to_ascii_lowercase()
        ),
        _ => key.to_ascii_lowercase(),
    }
}

fn same_key(a: &str, b: &str) -> bool {
    norm(a) == norm(b)
}

/// The variables that give `entries` to git. They come after the entries that the
/// environment already holds, so those stay.
pub fn env_pairs(entries: &[(String, String)], inherited: usize) -> Vec<(String, String)> {
    if entries.is_empty() {
        return Vec::new();
    }
    let mut out = vec![(
        "GIT_CONFIG_COUNT".to_string(),
        (inherited + entries.len()).to_string(),
    )];
    for (i, (k, v)) in entries.iter().enumerate() {
        let n = inherited + i;
        out.push((format!("GIT_CONFIG_KEY_{n}"), k.clone()));
        out.push((format!("GIT_CONFIG_VALUE_{n}"), v.clone()));
    }
    out
}

fn inherited_count() -> usize {
    std::env::var("GIT_CONFIG_COUNT")
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(0)
}

fn env_of(config: &GitConfig, product: &str) -> Vec<(String, String)> {
    let entries: Vec<(String, String)> = config
        .resolve(product)
        .into_iter()
        .map(|r| (r.key, r.value))
        .collect();
    env_pairs(&entries, inherited_count())
}

/// The variables for a product, from the database of this process.
pub fn env_for_product(product: &str) -> Vec<(String, String)> {
    agentsi_store::db::peek(|c| Ok(env_of(&GitConfig::load(c)?, product))).unwrap_or_default()
}

/// The variables for the product whose folder holds `cwd`. A folder of no product gives none.
pub fn env_for_cwd(cwd: &Path) -> Vec<(String, String)> {
    agentsi_store::db::peek(|c| {
        let config = GitConfig::load(c)?;
        if config == GitConfig::default() {
            return Ok(Vec::new());
        }
        Ok(match Registry::load(c)?.detect(cwd) {
            Some(p) => env_of(&config, &p.id),
            None => Vec::new(),
        })
    })
    .unwrap_or_default()
}

/// Replaces the shared entries, or the ones of `product`. An empty `entries` removes them.
pub fn set_entries(
    c: &Connection,
    product: Option<&str>,
    entries: &[(String, String)],
) -> Result<(), String> {
    let mut seen: Vec<String> = Vec::new();
    for (k, v) in entries {
        check_git_key(k)?;
        if v.contains('\0') {
            return Err(format!("The value of {k} holds a NUL character."));
        }
        if git_secret(k, v) {
            return Err(format!(
                "{k} holds a password or a token. AgentSI does not store one. Use the credential helper of git."
            ));
        }
        if product.is_none() && v.is_empty() {
            return Err(format!(
                "The shared value of {k} is empty. An empty value works only in the table of a product."
            ));
        }
        let n = norm(k);
        if seen.contains(&n) {
            return Err(format!("{k} is in the table two times."));
        }
        seen.push(n);
    }
    let table = (!entries.is_empty()).then(|| {
        Value::Object(
            entries
                .iter()
                .map(|(k, v)| (k.clone(), v.as_str().into()))
                .collect(),
        )
    });
    let store = |key: &str, value: Option<&Value>| {
        settings::put(c, key, value)
            .map(|_| ())
            .map_err(|e| e.to_string())
    };
    let Some(id) = product else {
        return store(SHARED, table.as_ref());
    };
    let mut products: Map<String, Value> = settings::get(c, PRODUCT)
        .map_err(|e| e.to_string())?
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    match table {
        Some(t) => {
            products.insert(id.into(), t);
        }
        None => {
            products.shift_remove(id);
        }
    }
    let products = (!products.is_empty()).then_some(Value::Object(products));
    store(PRODUCT, products.as_ref())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(v: &[(&str, &str)]) -> Vec<(String, String)> {
        v.iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    fn db() -> (tempfile::TempDir, Connection) {
        let dir = tempfile::tempdir().unwrap();
        let c = agentsi_store::db::open_writer(&dir.path().join("t.db")).unwrap();
        (dir, c)
    }

    /// The shared entries, and the overrides of alpha and beta.
    fn filled() -> (tempfile::TempDir, Connection) {
        let (dir, c) = db();
        for (product, entries) in [
            (
                None,
                vec![("user.name", "Ada"), ("commit.gpgsign", "false")],
            ),
            (
                Some("alpha"),
                vec![("user.email", "a@work.example"), ("commit.gpgsign", "")],
            ),
            (Some("beta"), vec![("user.name", "Bo")]),
        ] {
            set_entries(&c, product, &pairs(&entries)).unwrap();
        }
        (dir, c)
    }

    #[test]
    fn a_product_table_goes_over_the_shared_one() {
        let (_dir, db) = filled();
        let c = GitConfig::load(&db).unwrap();
        let alpha: Vec<_> = c
            .resolve("alpha")
            .into_iter()
            .map(|r| (r.key, r.value, r.from_product))
            .collect();
        // The empty value removed commit.gpgsign for alpha only.
        assert_eq!(
            alpha,
            vec![
                ("user.name".into(), "Ada".into(), false),
                ("user.email".into(), "a@work.example".into(), true)
            ]
        );
        let beta = c.resolve("beta");
        assert_eq!(beta.len(), 2);
        assert!(beta.iter().any(|r| r.key == "commit.gpgsign"));
        assert_eq!(
            beta.iter().find(|r| r.key == "user.name").unwrap().value,
            "Bo"
        );
        assert_eq!(c.resolve("nobody").len(), 2);
    }

    #[test]
    fn the_keys_compare_the_way_git_does() {
        assert!(same_key("User.Email", "user.email"));
        assert!(same_key(
            "url.https://X.example/.insteadOf",
            "url.https://X.example/.insteadof"
        ));
        assert!(!same_key(
            "url.https://X.example/.insteadOf",
            "url.https://x.example/.insteadOf"
        ));
    }

    #[test]
    fn the_variables_follow_the_count_of_the_environment() {
        assert!(env_pairs(&[], 0).is_empty());
        let got = env_pairs(&pairs(&[("user.name", "A"), ("user.email", "e")]), 1);
        assert_eq!(
            got,
            pairs(&[
                ("GIT_CONFIG_COUNT", "3"),
                ("GIT_CONFIG_KEY_1", "user.name"),
                ("GIT_CONFIG_VALUE_1", "A"),
                ("GIT_CONFIG_KEY_2", "user.email"),
                ("GIT_CONFIG_VALUE_2", "e"),
            ])
        );
    }

    #[test]
    fn a_write_replaces_one_table_and_keeps_the_others() {
        let (_dir, db) = filled();
        set_entries(
            &db,
            Some("alpha"),
            &pairs(&[("user.email", "new@work.example")]),
        )
        .unwrap();
        let c = GitConfig::load(&db).unwrap();
        assert_eq!(
            c.product("alpha"),
            pairs(&[("user.email", "new@work.example")])
        );
        assert_eq!(c.product("beta"), pairs(&[("user.name", "Bo")]));
        assert_eq!(c.shared.len(), 2);
        set_entries(&db, Some("alpha"), &[]).unwrap();
        set_entries(&db, Some("beta"), &[]).unwrap();
        let c = GitConfig::load(&db).unwrap();
        assert!(c.products.is_empty());
        assert_eq!(c.shared.len(), 2);
    }

    #[test]
    fn a_bad_key_an_empty_shared_value_or_a_secret_is_refused() {
        let (_dir, db) = db();
        for bad in ["name", "user name.x", ".x", "user.", "a.b c"] {
            assert!(
                set_entries(&db, None, &pairs(&[(bad, "v")])).is_err(),
                "{bad}"
            );
        }
        for bad in [
            vec![("user.name", "")],
            vec![("user.name", "a"), ("User.Name", "b")],
            vec![("http.extraHeader", "Authorization: x")],
        ] {
            assert!(set_entries(&db, None, &pairs(&bad)).is_err(), "{bad:?}");
        }
        assert_eq!(GitConfig::load(&db).unwrap(), GitConfig::default());
        assert!(set_entries(&db, Some("p"), &pairs(&[("user.name", "")])).is_ok());
    }
}
