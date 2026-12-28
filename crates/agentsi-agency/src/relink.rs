//! How a product folder is found again after its repo moved: the git remote and the first
//! commit of the repo. The search only gives candidates, and the owner picks one, because two
//! clones can match.

use crate::error::{Error, Result};
use agentsi_store::folders::{self, Folder};
use agentsi_store::{Store, paths};
use rusqlite::{Connection, params};
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// How deep below the home folder the search looks.
const DEPTH: usize = 8;
/// Folders that hold no repo of the owner and take long to read. Hidden folders are out too.
const SKIP: [&str; 4] = ["node_modules", "target", "Library", "snap"];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Fingerprint {
    pub remote: Option<String>,
    pub root_commit: Option<String>,
    pub inside: Option<String>,
}

/// One line of git, or `None` when it fails. No config of the owner takes part.
fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())?;
    let text = String::from_utf8_lossy(&out.stdout);
    Some(text.lines().next().unwrap_or("").trim().to_string())
}

/// The fingerprint of the repo that holds `dir`. Empty when it is no repo.
pub fn fingerprint(dir: &Path) -> Fingerprint {
    let Some(inside) = git(dir, &["rev-parse", "--show-prefix"]) else {
        return Fingerprint::default();
    };
    // The first commit of a shallow clone is only where the clone ends.
    let whole = git(dir, &["rev-parse", "--is-shallow-repository"]).as_deref() == Some("false");
    Fingerprint {
        remote: remote(dir),
        root_commit: whole
            .then(|| {
                git(
                    dir,
                    &["rev-list", "--max-parents=0", "--first-parent", "HEAD"],
                )
            })
            .flatten()
            .filter(|c| !c.is_empty()),
        inside: Some(inside.trim_end_matches('/').to_string()).filter(|i| !i.is_empty()),
    }
}

fn remote(dir: &Path) -> Option<String> {
    git(dir, &["config", "--get", "remote.origin.url"])
        .map(|url| without_secret(&url))
        .filter(|url| !url.is_empty())
}

/// `url` with no password, and with no user in a web address: a token works as the user name.
fn without_secret(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.into();
    };
    let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    // A query can hold a token too, and no address of a repo needs one.
    let path = path.split(['?', '#']).next().unwrap_or_default();
    let host = match host.rsplit_once('@') {
        Some((_, host)) if scheme.starts_with("http") => host.to_string(),
        Some((user, host)) => {
            let name = user.split(':').next().unwrap_or(user);
            format!("{name}@{host}")
        }
        None => host.to_string(),
    };
    format!("{scheme}://{host}{path}")
}

/// `host/path` of a remote, so the ssh and the https address of one repo are equal.
fn address(remote: &str) -> String {
    let (host, path) = match remote.split_once("://") {
        Some((_, rest)) => rest.split_once('/').unwrap_or((rest, "")),
        None => match remote.split_once(':') {
            Some((host, path)) if !host.contains('/') => (host, path),
            _ => return remote.trim_end_matches('/').to_string(),
        },
    };
    let host = host.rsplit('@').next().unwrap_or(host).to_ascii_lowercase();
    let path = path.trim_matches('/');
    format!("{host}/{}", path.strip_suffix(".git").unwrap_or(path))
}

/// True when `found` is the repo of `folder`: the same first commit and the same remote. With
/// one of the two unknown for the folder, the other one decides.
fn matches(folder: &Folder, found: &Fingerprint) -> bool {
    let commit = folder
        .root_commit
        .as_ref()
        .map(|c| found.root_commit.as_ref() == Some(c));
    let remote = folder.remote.as_ref().map(|r| {
        found
            .remote
            .as_ref()
            .is_some_and(|f| address(f) == address(r))
    });
    match (commit, remote) {
        (None, None) => false,
        (commit, remote) => commit.unwrap_or(true) && remote.unwrap_or(true),
    }
}

/// Reads the fingerprint of each folder that has none, and a remote that changed. It runs git,
/// so call it off the event loop, and after the start.
pub fn refresh(store: &Store) -> agentsi_store::Result<()> {
    let folders = store.read(|c| {
        let mut stmt = c.prepare("select distinct product from product_folders")?;
        let ids = stmt
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut all = Vec::new();
        for id in ids {
            all.extend(folders::of(c, &id)?.into_iter().map(|f| (id.clone(), f)));
        }
        Ok(all)
    })?;
    for (product, folder) in folders {
        let dir = folder.absolute();
        if !dir.is_dir() {
            continue;
        }
        let now = match &folder.root_commit {
            None => fingerprint(&dir),
            // Another repo can lie at the path now. It does not take the place of the old one.
            Some(root) if git(&dir, &["cat-file", "-e", root]).is_none() => continue,
            Some(root) => Fingerprint {
                remote: remote(&dir),
                root_commit: Some(root.clone()),
                inside: folder.inside.clone(),
            },
        };
        let known = Fingerprint {
            remote: folder.remote.clone(),
            root_commit: folder.root_commit.clone(),
            inside: folder.inside.clone(),
        };
        if now == known || now == Fingerprint::default() {
            continue;
        }
        store.write(move |tx| {
            // The path is in the condition: the owner can change the folder meanwhile.
            tx.execute(
                "update product_folders set remote = ?4, root_commit = ?5, inside = ?6
                 where product = ?1 and position = ?2 and path = ?3",
                params![
                    product,
                    folder.position,
                    folder.path,
                    now.remote,
                    now.root_commit,
                    now.inside
                ],
            )?;
            Ok(())
        })?;
    }
    Ok(())
}

pub fn folder(c: &Connection, product: &str, position: u32) -> Result<Folder> {
    folders::of(c, product)?
        .into_iter()
        .find(|f| f.position == position)
        .ok_or_else(|| Error::NotFound(format!("Product \"{product}\" has no folder {position}.")))
}

/// Each folder that a product has, as an absolute path.
pub fn taken(c: &Connection) -> agentsi_store::Result<BTreeSet<PathBuf>> {
    let mut stmt = c.prepare("select path from product_folders")?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    Ok(rows
        .map(|p| p.map(|p| folders::absolute(&p)))
        .collect::<rusqlite::Result<_>>()?)
}

/// The repos below the home folder that match `folder`, the nearest to its old place first,
/// and false when `limit` ended the search. A folder outside the home folder is also looked
/// for near its old place.
pub fn candidates(
    folder: &Folder,
    taken: &BTreeSet<PathBuf>,
    limit: Duration,
) -> (Vec<PathBuf>, bool) {
    let deadline = Instant::now() + limit;
    let old = folder.absolute();
    let mut roots: Vec<PathBuf> = paths::home().into_iter().collect();
    if folder.remote.is_none() && folder.root_commit.is_none() {
        return (Vec::new(), true);
    }
    if !roots.iter().any(|h| old.starts_with(h))
        && let Some(near) = old.ancestors().skip(1).find(|a| a.is_dir())
        && near.parent().is_some()
    {
        roots.push(near.to_path_buf());
    }
    let mut queue: std::collections::VecDeque<(PathBuf, usize)> =
        roots.iter().map(|r| (r.clone(), 0)).collect();
    let mut seen = BTreeSet::new();
    let mut found = Vec::new();
    let mut complete = true;
    while let Some((dir, depth)) = queue.pop_front() {
        if Instant::now() > deadline {
            complete = false;
            break;
        }
        if !seen.insert(dir.clone()) {
            continue;
        }
        // A worktree and a submodule have a file `.git`: they are not the repo that moved.
        if dir.join(".git").is_dir() {
            let place = match &folder.inside {
                Some(inside) => dir.join(inside),
                None => dir.clone(),
            };
            if place.is_dir() && !taken.contains(&place) && matches(folder, &fingerprint(&dir)) {
                found.push(place);
            }
            // The home folder itself can be a repo.
            if depth > 0 {
                continue;
            }
        }
        if depth == DEPTH {
            continue;
        }
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            // `file_type` does not follow a link, so the walk ends.
            if entry.file_type().is_ok_and(|t| t.is_dir())
                && !name.starts_with('.')
                && !SKIP.contains(&&*name)
            {
                queue.push_back((entry.path(), depth + 1));
            }
        }
    }
    let shared = |p: &Path| {
        p.components()
            .zip(old.components())
            .take_while(|(a, b)| a == b)
            .count()
    };
    let same_name = |p: &Path| p.file_name() == old.file_name();
    found.sort_by_key(|p| (!same_name(p), std::cmp::Reverse(shared(p)), p.clone()));
    (found, complete)
}

/// Why `path` cannot take the place of `folder`. A folder with no fingerprint takes any place.
pub fn refusal(folder: &Folder, now: &Fingerprint) -> Option<String> {
    let known = folder.remote.is_some() || folder.root_commit.is_some();
    (known && !matches(folder, now))
        .then(|| "It is not the same repo: the git remote or the first commit is different.".into())
}

/// Gives the folder its new place. The search index and the stories repo follow.
pub fn relink(
    c: &Connection,
    product: &str,
    folder: &Folder,
    path: &Path,
    now: &Fingerprint,
) -> agentsi_store::Result<()> {
    let stored = folders::stored(path);
    c.execute(
        "update product_folders set path = ?3, remote = coalesce(?4, remote),
           root_commit = coalesce(?5, root_commit), inside = coalesce(?6, inside)
         where product = ?1 and position = ?2",
        params![
            product,
            folder.position,
            stored,
            now.remote,
            now.root_commit,
            now.inside
        ],
    )?;
    c.execute(
        "update or replace index_state set path = ?3 where product = ?1 and path = ?2",
        params![
            product,
            folder.absolute().display().to_string(),
            path.display().to_string()
        ],
    )?;
    if let Some(mut block) = crate::registry::stories(c, product)?
        && let Some(repo) = block.get_mut("repo")
        && repo.as_str().map(Path::new) == Some(&folder.absolute())
    {
        *repo = Value::from(path.display().to_string());
        crate::registry::set_stories(c, product, Some(&block))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_remote_keeps_no_password_and_no_token() {
        for (url, want) in [
            (
                "https://ghp_x@github.com/a/b.git",
                "https://github.com/a/b.git",
            ),
            ("https://me:pw@host:8443/a", "https://host:8443/a"),
            ("ssh://git:pw@host/a", "ssh://git@host/a"),
            ("git@github.com:a/b.git", "git@github.com:a/b.git"),
            ("/srv/git/a@b", "/srv/git/a@b"),
            ("https://host/a@b/c", "https://host/a@b/c"),
            ("https://host/a.git?private_token=x#y", "https://host/a.git"),
        ] {
            assert_eq!(without_secret(url), want);
        }
    }

    #[test]
    fn the_ssh_and_the_https_address_of_one_repo_are_equal() {
        let one = address("https://github.com/a/b");
        for same in [
            "git@GitHub.com:a/b.git",
            "ssh://git@github.com/a/b.git",
            "https://github.com/a/b/",
        ] {
            assert_eq!(address(same), one, "{same}");
        }
        assert_ne!(address("git@github.com:a/c.git"), one);
        assert_ne!(address("/srv/a"), address("/srv/b"));
    }

    #[test]
    fn the_first_commit_and_the_remote_must_both_agree() {
        let folder = |remote: Option<&str>, root: Option<&str>| Folder {
            position: 0,
            path: "x".into(),
            remote: remote.map(Into::into),
            root_commit: root.map(Into::into),
            inside: None,
        };
        let found = |remote: Option<&str>, root: Option<&str>| Fingerprint {
            remote: remote.map(Into::into),
            root_commit: root.map(Into::into),
            inside: None,
        };
        let (r, c) = (Some("https://h/a"), Some("abc"));
        assert!(matches(&folder(r, c), &found(r, c)));
        assert!(!matches(&folder(r, c), &found(Some("https://h/fork"), c)));
        assert!(!matches(&folder(r, c), &found(r, Some("def"))));
        assert!(!matches(&folder(r, c), &found(r, None)), "a shallow clone");
        assert!(matches(&folder(None, c), &found(r, c)));
        assert!(matches(&folder(r, None), &found(r, c)));
        assert!(!matches(&folder(None, None), &found(None, None)));
    }
}
