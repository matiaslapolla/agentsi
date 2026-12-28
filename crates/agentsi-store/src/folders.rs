//! The folders of the products. The table holds a path relative to `$HOME`, so the data stays
//! right after a new user name. A folder outside `$HOME` keeps its absolute path.

use crate::error::Result;
use crate::paths::home;
use rusqlite::{Connection, params};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folder {
    pub position: u32,
    /// As the table holds it. [`Folder::absolute`] is the place on the disk.
    pub path: String,
    /// The git remote `origin`, with no user and no password.
    pub remote: Option<String>,
    /// The first commit of the repo.
    pub root_commit: Option<String>,
    /// The place of the folder in its repo. `None` or empty: it is the repo.
    pub inside: Option<String>,
}

impl Folder {
    pub fn absolute(&self) -> PathBuf {
        absolute(&self.path)
    }
}

/// The place on the disk of a stored path.
pub fn absolute(stored: &str) -> PathBuf {
    match (stored, home()) {
        (".", Some(home)) => home,
        (_, Some(home)) => home.join(stored),
        (_, None) => PathBuf::from(stored),
    }
}

/// The form of `path` in the table: relative to `$HOME` when it lies in it.
pub fn stored(path: &Path) -> String {
    let Some(home) = home() else {
        return path.display().to_string();
    };
    // $HOME can be a link, and a path can name what it points to.
    let real = std::fs::canonicalize(&home).unwrap_or_else(|_| home.clone());
    match path
        .strip_prefix(&home)
        .or_else(|_| path.strip_prefix(&real))
    {
        Ok(rest) if rest.as_os_str().is_empty() => ".".into(),
        Ok(rest) => rest.display().to_string(),
        Err(_) => path.display().to_string(),
    }
}

/// The folders of `product`, the main one first.
pub fn of(c: &Connection, product: &str) -> Result<Vec<Folder>> {
    let mut stmt = c.prepare_cached(
        "select position, path, remote, root_commit, inside from product_folders
         where product = ?1 order by position",
    )?;
    let rows = stmt.query_map([product], |r| {
        Ok(Folder {
            position: r.get(0)?,
            path: r.get(1)?,
            remote: r.get(2)?,
            root_commit: r.get(3)?,
            inside: r.get(4)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Gives `product` these folders, in this order. A folder that it had keeps its fingerprint.
pub fn replace(c: &Connection, product: &str, paths: &[PathBuf]) -> Result<()> {
    let old = of(c, product)?;
    c.execute("delete from product_folders where product = ?1", [product])?;
    for (position, path) in (0u32..).zip(paths) {
        let path = stored(path);
        let known = old.iter().find(|f| f.path == path);
        c.execute(
            "insert into product_folders (product, position, path, remote, root_commit, inside)
             values (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                product,
                position,
                path,
                known.and_then(|f| f.remote.as_ref()),
                known.and_then(|f| f.root_commit.as_ref()),
                known.and_then(|f| f.inside.as_ref())
            ],
        )?;
    }
    Ok(())
}
