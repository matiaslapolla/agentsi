//! The old files of the versions before 0.3.0, read once into the database. Spec:
//! `docs/specs/redesign-s1-data.md`.
//!
//! Each file goes in by one transaction, with its row in `imports`, so a stop leaves each file
//! either done or not begun. The values are read back and compared before the commit. No file
//! changes. A file that does not parse stops nothing: its row says why, the program uses the
//! defaults, and the next start tries again.

use crate::registry::{self, FILE, Product, Registry};
use agentsi_proto::settings::{
    CONFIG_SECTIONS, DATA_SECTIONS, Values, check_elevenlabs, git_secret,
};
use agentsi_proto::settings_toml;
use agentsi_store::{Error, Result, Store, folders, settings};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde_json::{Map, Value};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// The sources that are not a file of settings.
const FOLDERS: &str = "folders";
const REGISTRY: &str = "registry";
const ROLES: &str = "roles";
const AGENTS: &str = "agents";
const TRANSCRIPTS: &str = "transcripts";

/// Where the old files are.
#[derive(Debug, Clone, Default)]
pub struct Sources {
    /// `<config>/agentsi`.
    pub config: Option<PathBuf>,
    /// The data folder that the versions before 0.3.0 used.
    pub data: PathBuf,
}

/// How the read of one source ended.
enum Read {
    /// With a line for the owner when a part was left out on purpose.
    Done(Option<String>),
    Absent,
    /// A line for the owner. The next start tries again.
    Failed(String),
    /// It waits for another source, which has the line for the owner.
    Waits,
}

/// Reads each old file that no start has read yet. Returns the lines for the owner.
pub fn run(store: &Store, from: &Sources) -> Result<Vec<String>> {
    let mut notes = Vec::new();
    let mut one = |source: &str, path: &Path, f: fn(&Connection, &str, &Path) -> Result<Read>| {
        let (source, path) = (source.to_string(), path.to_path_buf());
        if store.read(|c| settled(c, &source))? {
            return Ok(());
        }
        let note = store.with_writer(move |conn| {
            // The write lock first: a read that turns into a write does not wait for another one.
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let (tx, read) = match f(&tx, &source, &path) {
                Ok(read) => (tx, read),
                // One source that does not copy right must not stop the others.
                Err(Error::Other(why)) => {
                    tx.rollback()?;
                    let note = format!("AgentSI did not take {}: {why}. The file did not change. The next start tries again.", path.display());
                    (
                        conn.transaction_with_behavior(TransactionBehavior::Immediate)?,
                        Read::Failed(note),
                    )
                }
                Err(e) => return Err(e),
            };
            let (state, note) = match read {
                Read::Done(note) => ("done", note),
                Read::Absent => ("absent", None),
                Read::Failed(note) => ("failed", Some(note)),
                Read::Waits => ("failed", None),
            };
            tx.execute(
                "insert into imports (source, path, state, note, at)
                 values (?1, ?2, ?3, ?4, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
                 on conflict (source) do update set path = excluded.path, state = excluded.state,
                   note = excluded.note, at = excluded.at",
                params![source, path.display().to_string(), state, note],
            )?;
            tx.commit()?;
            Ok(note)
        })?;
        notes.extend(note);
        Ok::<(), Error>(())
    };
    if let Some(config) = &from.config {
        for section in CONFIG_SECTIONS {
            let end = if section == "layout" { "json" } else { "toml" };
            one(
                section,
                &config.join(format!("{section}.{end}")),
                settings_file,
            )?;
        }
    }
    for section in DATA_SECTIONS {
        one(
            section,
            &from.data.join(format!("{section}.toml")),
            settings_file,
        )?;
    }
    one(FOLDERS, &from.data, old_folders)?;
    one(REGISTRY, &from.data.join(FILE), registry_file)?;
    one(ROLES, &from.data.join("plugin/agents"), role_files)?;
    one(AGENTS, &from.data, agents)?;
    one(
        TRANSCRIPTS,
        &from.data.join("voice/transcripts"),
        transcripts,
    )?;
    Ok(notes)
}

/// True for a source that a start has read, or that had no file then.
fn settled(c: &Connection, source: &str) -> Result<bool> {
    Ok(c.query_row(
        "select state <> 'failed' from imports where source = ?1",
        [source],
        |r| r.get(0),
    )
    .optional()?
    .unwrap_or(false))
}

pub fn failed(c: &Connection, source: &str) -> Result<bool> {
    Ok(c.query_row(
        "select count(*) from imports where source = ?1 and state = 'failed'",
        [source],
        |r| r.get::<_, i64>(0),
    )? > 0)
}

/// The lines about the old files that could not be read.
pub fn problems(c: &Connection) -> Result<Vec<String>> {
    let mut stmt = c.prepare(
        "select note from imports where state = 'failed' and note is not null order by source",
    )?;
    let rows = stmt.query_map([], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The text of an old file. `Err` holds how the read ended.
fn text(path: &Path) -> std::result::Result<String, Read> {
    std::fs::read_to_string(path).map_err(|e| match e.kind() {
        ErrorKind::NotFound => Read::Absent,
        _ => Read::Failed(format!(
            "The file {} cannot be read: {e}. AgentSI uses the defaults in its place. Make the file readable, then restart the core.",
            path.display()
        )),
    })
}

fn broken(path: &Path, why: &str, instead: &str) -> Read {
    Read::Failed(format!(
        "The file {} does not parse: {why}. {instead}",
        path.display()
    ))
}

fn differs(path: &Path) -> Error {
    Error::Other(format!(
        "the data of {} is not the same after the copy",
        path.display()
    ))
}

fn settings_file(c: &Connection, section: &str, path: &Path) -> Result<Read> {
    // The owner chose settings after a failed read. They win over the old file.
    if !settings::section(c, section)?.is_empty() {
        return Ok(Read::Done(None));
    }
    let text = match text(path) {
        Ok(t) => t,
        Err(end) => return Ok(end),
    };
    let parsed = if section == "layout" {
        serde_json::from_str::<Map<String, Value>>(&text)
            .map(|map| {
                map.into_iter()
                    .map(|(k, v)| (format!("{section}.{k}"), v))
                    .collect()
            })
            .map_err(|e| e.to_string())
    } else {
        settings_toml::values(section, &text)
    };
    let mut values: Values = match parsed {
        Ok(v) => v,
        Err(e) => {
            return Ok(broken(
                path,
                &e,
                "AgentSI uses the defaults in its place. Choose the settings again, or correct the file and restart the core.",
            ));
        }
    };
    // The file replaced each voice of the build, also with no table of roles.
    if section == "voices" {
        values
            .entry("voices.roles")
            .or_insert_with(|| Value::Object(Map::new()));
    }
    if section == "voice"
        && let Some(v) = values.get("voice.elevenlabs")
        && let Err(why) = check_elevenlabs(v)
    {
        // The value stays out of the message, because it can be a key.
        return Ok(broken(
            path,
            &why,
            "ElevenLabs is off. Choose the settings again.",
        ));
    }
    let left_out = if section == "git" {
        take_secrets(&mut values)
    } else {
        Vec::new()
    };
    for (key, value) in values.iter().filter(|(k, _)| !k.ends_with('.')) {
        settings::put(c, key, Some(value))?;
        if settings::get(c, key)?.as_ref() != Some(value) {
            return Err(differs(path));
        }
    }
    Ok(Read::Done((!left_out.is_empty()).then(|| {
        format!(
            "{} holds a password or a token in {}. AgentSI did not copy it, and does not use it. Use the credential helper of git.",
            path.display(),
            left_out.join(", ")
        )
    })))
}

/// Takes the git entries with a secret out, and gives their keys. A key can hold the secret
/// too, so only its first part is told.
fn take_secrets(values: &mut Values) -> Vec<String> {
    let mut out = Vec::new();
    // Version 0.2.0 read only text below `shared` and `product.<id>`. The rest had no effect, and
    // it can hold a secret at any depth.
    values.retain(|k, v| (k == "git.shared" || k == "git.product") && v.is_object());
    let mut clean = |entries: &mut Value| {
        if let Some(map) = entries.as_object_mut() {
            map.retain(|_, v| v.is_string());
            map.retain(|k, v| {
                let secret = git_secret(k, v.as_str().unwrap_or_default());
                if secret {
                    let first = k.split('.').next().unwrap_or_default();
                    let last = k.rsplit('.').next().unwrap_or_default();
                    out.push(format!("{first}.{last}"));
                }
                !secret
            });
        }
    };
    if let Some(shared) = values.get_mut("git.shared") {
        clean(shared);
    }
    if let Some(products) = values.get_mut("git.product").and_then(Value::as_object_mut) {
        products.retain(|_, v| v.is_object());
        products.values_mut().for_each(clean);
    }
    out
}

/// The folders of schema 4 are absolute. The ones in the home folder become relative.
fn old_folders(c: &Connection, _: &str, _: &Path) -> Result<Read> {
    let mut stmt = c.prepare("select distinct product from product_folders")?;
    let products = stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for product in products {
        let paths: Vec<PathBuf> = folders::of(c, &product)?
            .iter()
            .map(|f| f.absolute())
            .collect();
        folders::replace(c, &product, &paths)?;
    }
    Ok(Read::Done(None))
}

/// The registry wins over the rows of `products`, as it did before 0.3.0.
fn registry_file(c: &Connection, _: &str, path: &Path) -> Result<Read> {
    let text = match text(path) {
        Ok(t) => t,
        Err(end) => return Ok(end),
    };
    let doc = match serde_json::from_str::<Value>(&text) {
        Ok(Value::Object(doc)) => doc,
        other => {
            let why = other.map_or_else(|e| e.to_string(), |_| "it is not an object".into());
            return Ok(broken(
                path,
                &why,
                "Its products are not in AgentSI until then. Correct the file, then restart the core.",
            ));
        }
    };
    let mut skipped = Vec::new();
    match doc.get("owner") {
        None => {}
        Some(Value::Object(owner)) => {
            for (key, value) in owner {
                let named = key == "name" || key == "language";
                if named && value.as_str().is_none_or(|v| v.trim().is_empty()) {
                    skipped.push(format!("owner.{key} is not text"));
                    continue;
                }
                let key = format!("owner.{key}");
                if settings::get(c, &key)?.is_none() {
                    settings::put(c, &key, Some(value))?;
                }
            }
        }
        Some(_) => skipped.push("owner is not an object".into()),
    }
    for (key, value) in &doc {
        if !["owner", "products"].contains(&key.as_str()) && !key.is_empty() {
            settings::put(c, &format!("registry.{key}"), Some(value))?;
        }
    }
    if doc.get("products").is_some_and(|p| !p.is_array()) {
        return Ok(broken(
            path,
            "products is not a list",
            "Its products are not in AgentSI until then. Correct the file, then restart the core.",
        ));
    }
    let known: Vec<String> = Registry::load(c)?
        .products
        .into_iter()
        .map(|p| p.id)
        .collect();
    // The owner is checked above, so a bad one does not stop the products.
    let products = Registry::parse(
        &serde_json::json!({"products": doc.get("products").unwrap_or(&Value::Null)}).to_string(),
    )
    .map_err(|e| Error::Other(e.to_string()))?
    .products;
    let raw = doc.get("products").and_then(Value::as_array);
    let mut done: Vec<&str> = Vec::new();
    for (product, entry) in products.iter().zip(raw.into_iter().flatten()) {
        if product.id.is_empty() {
            skipped.push("a product has no id".into());
            continue;
        }
        // The first one with an id counts, and a product that the owner added since a failed
        // read stays.
        if known.contains(&product.id) || done.contains(&product.id.as_str()) {
            continue;
        }
        put_product(c, product, entry)?;
        if !product_is(c, product, entry)? {
            return Err(differs(path));
        }
        done.push(&product.id);
    }
    Ok(Read::Done((!skipped.is_empty()).then(|| {
        format!(
            "AgentSI did not take a part of {}: {}.",
            path.display(),
            skipped.join(", ")
        )
    })))
}

const KNOWN_KEYS: [&str; 6] = ["id", "name", "paths", "status", "roles", "stories"];

fn put_product(c: &Connection, product: &Product, entry: &Value) -> Result<()> {
    registry::add(c, product)?;
    let stories = entry.get("stories").filter(|s| !s.is_null());
    registry::set_stories(c, &product.id, stories)?;
    let extra: Map<String, Value> = entry
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(k, _)| !KNOWN_KEYS.contains(&k.as_str()))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let extra = (!extra.is_empty()).then(|| Value::Object(extra).to_string());
    c.execute(
        "update products set extra = ?2 where id = ?1",
        params![product.id, extra],
    )?;
    Ok(())
}

/// True when the database gives the product of the file.
fn product_is(c: &Connection, want: &Product, entry: &Value) -> Result<bool> {
    // A path in the file can name what $HOME links to, and comes back below $HOME.
    let paths = |p: &[String]| {
        p.iter()
            .map(|p| folders::stored(Path::new(p)))
            .collect::<Vec<_>>()
    };
    let same = Registry::load(c)?.products.iter().any(|p| {
        p.id == want.id
            && p.name == want.name
            && p.status == want.status
            && p.roles == want.roles
            && paths(&p.paths) == paths(&want.paths)
    });
    let without_repo = |block: Option<&Value>| {
        let mut block = block.filter(|b| !b.is_null()).cloned();
        if let Some(map) = block.as_mut().and_then(Value::as_object_mut) {
            map.shift_remove("repo");
        }
        block
    };
    let stories = registry::stories(c, &want.id)?;
    Ok(same && without_repo(stories.as_ref()) == without_repo(entry.get("stories")))
}

/// Reads each file of the folder `path` with the ending `end` and gives its name without it.
fn each_file(
    path: &Path,
    end: &str,
    mut take: impl FnMut(&str, &str, i64) -> Result<bool>,
) -> Result<Read> {
    let entries = match std::fs::read_dir(path) {
        Ok(e) => e,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Read::Absent),
        Err(e) => {
            return Ok(Read::Failed(format!(
                "The folder {} cannot be read: {e}. Make it readable, then restart the core.",
                path.display()
            )));
        }
    };
    let mut bad = Vec::new();
    for entry in entries {
        let file = entry?.path();
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        let Some(name) = name.strip_suffix(end).filter(|n| !n.is_empty()) else {
            continue;
        };
        if !file.is_file() {
            continue;
        }
        let secs = file
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs() as i64);
        match std::fs::read_to_string(&file) {
            Ok(text) => {
                if !take(name, &text, secs)? {
                    return Err(differs(&file));
                }
            }
            Err(e) => bad.push(format!("{} ({e})", file.display())),
        }
    }
    Ok(if bad.is_empty() {
        Read::Done(None)
    } else {
        Read::Failed(format!(
            "AgentSI could not read {}. The others are in AgentSI. Correct the file, then restart the core.",
            bad.join(", ")
        ))
    })
}

fn role_files(c: &Connection, _: &str, path: &Path) -> Result<Read> {
    each_file(path, ".md", |name, text, _| {
        c.execute(
            "insert into role_files (name, body, updated_at)
             values (?1, ?2, strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) on conflict (name) do nothing",
            [name, text],
        )?;
        Ok(c.changes() == 0
            || c.query_row(
                "select body = ?2 from role_files where name = ?1",
                [name, text],
                |r| r.get(0),
            )?)
    })
}

/// The roles become agents. Their files and the registry are in the database now.
fn agents(c: &Connection, _: &str, _: &Path) -> Result<Read> {
    let notes = crate::agents::bring::run(c).map_err(|e| Error::Other(e.to_string()))?;
    let missing: i64 = c.query_row(
        "select count(*) from imports where source in (?1, ?2) and state = 'failed'",
        [ROLES, REGISTRY],
        |r| r.get(0),
    )?;
    Ok(if missing > 0 {
        Read::Waits
    } else {
        Read::Done((!notes.is_empty()).then(|| notes.join(" ")))
    })
}

fn transcripts(c: &Connection, _: &str, path: &Path) -> Result<Read> {
    each_file(path, ".md", |name, text, secs| {
        c.execute(
            "insert into voice_transcripts (session, body, updated_at) values (?1, ?2, ?3)
             on conflict (session) do nothing",
            params![name, text, secs],
        )?;
        Ok(c.changes() == 0
            || c.query_row(
                "select body = ?2 from voice_transcripts where session = ?1",
                [name, text],
                |r| r.get(0),
            )?)
    })
}
