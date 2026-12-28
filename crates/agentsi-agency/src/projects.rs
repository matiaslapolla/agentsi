//! A new project: a folder is all that it needs. [`suggest`] finds the repos in the usual places
//! of the owner, and [`add`] puts one folder in the registry with its first agents. The brief
//! comes later, or never.

use crate::agents::{self, LEAD};
use crate::archive;
use crate::marks;
use crate::registry::{self, Product, Registry};
use crate::roles::{Error, Result};
use agentsi_proto::marks_api::ArchiveKind;
use agentsi_store::paths;
use rusqlite::Transaction;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// The folders of the home folder where people keep their repos.
const PLACES: [&str; 22] = [
    "code",
    "Code",
    "src",
    "dev",
    "Dev",
    "develop",
    "development",
    "Developer",
    "projects",
    "Projects",
    "proyectos",
    "Proyectos",
    "repos",
    "Repos",
    "git",
    "github",
    "GitHub",
    "work",
    "workspace",
    "workspaces",
    "sites",
    "Sites",
];
/// On macOS a read of these asks the owner for a permission, and nobody asked for that.
#[cfg(not(target_os = "macos"))]
const MORE_PLACES: [&str; 3] = ["Documents", "Desktop", "Documents/GitHub"];
#[cfg(target_os = "macos")]
const MORE_PLACES: [&str; 0] = [];

/// How deep below a place the search looks: `code/<client>/<repo>` and one more.
const DEPTH: usize = 3;
/// The most folders that one search opens.
const FOLDERS_MAX: usize = 5_000;
/// The most repos of an answer.
const SHOWN: usize = 50;
/// Folders that hold no repo of the owner and take long to read. Hidden folders are out too.
const SKIP: [&str; 5] = ["node_modules", "target", "vendor", "Library", "snap"];

/// The agents of a new project. The lead is the first.
const FIRST_AGENTS: [&str; 3] = [LEAD, "dev", "qa"];

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Suggested {
    /// The repo that changed last comes first.
    pub folders: Vec<PathBuf>,
    /// False: the search stopped at a limit, so a repo can be missing.
    pub complete: bool,
}

/// The places to search: the usual ones, and the folders that hold the present projects.
fn places(home: &Path, taken: &BTreeSet<PathBuf>) -> Vec<(PathBuf, usize)> {
    let mut out: Vec<(PathBuf, usize)> = Vec::new();
    let mut add = |place: PathBuf, depth: usize| {
        // A disk that ignores case has `code` and `Code` as one folder.
        let real = place.canonicalize().unwrap_or_else(|_| place.clone());
        let known = |p: &PathBuf| p.canonicalize().is_ok_and(|p| p == real);
        if place.is_dir() && !out.iter().any(|(p, _)| known(p)) {
            out.push((place, depth));
        }
    };
    for name in PLACES.iter().chain(MORE_PLACES.iter()) {
        add(home.join(name), DEPTH);
    }
    for parent in taken.iter().filter_map(|p| p.parent()) {
        if parent != home && parent.parent().is_some() {
            add(parent.to_path_buf(), 1);
        }
    }
    // A repo directly in the home folder.
    add(home.to_path_buf(), 1);
    out
}

/// When the owner last worked in the repo, as far as one look tells.
fn used(repo: &Path) -> SystemTime {
    ["index", "HEAD", "logs/HEAD"]
        .iter()
        .filter_map(|f| {
            let meta = repo.join(".git").join(f).symlink_metadata().ok()?;
            meta.modified().ok()
        })
        .max()
        .unwrap_or(SystemTime::UNIX_EPOCH)
}

/// The repos in the usual places below `home` that no project has. It follows no link below a
/// place, starts no program, and stops after `limit`.
pub fn suggest(home: &Path, taken: &BTreeSet<PathBuf>, limit: Duration) -> Suggested {
    let deadline = Instant::now() + limit;
    let mut queue: std::collections::VecDeque<(PathBuf, usize)> = places(home, taken).into();
    let taken: BTreeSet<PathBuf> = taken
        .iter()
        .map(|p| p.canonicalize().unwrap_or_else(|_| p.clone()))
        .collect();
    let mut seen = BTreeSet::new();
    let mut found: Vec<(SystemTime, PathBuf)> = Vec::new();
    let mut complete = true;
    while let Some((dir, depth)) = queue.pop_front() {
        if Instant::now() > deadline || seen.len() >= FOLDERS_MAX {
            complete = false;
            break;
        }
        let real = dir.canonicalize().unwrap_or_else(|_| dir.clone());
        if !seen.insert((real.clone(), depth)) {
            continue;
        }
        // A worktree and a submodule have a file `.git`: their repo is the one to add.
        let git = dir.join(".git").symlink_metadata();
        if dir != home && git.is_ok_and(|m| m.is_dir()) {
            if !taken.contains(&real) && !found.iter().any(|(_, p)| *p == dir) {
                found.push((used(&dir), dir));
            }
            continue;
        }
        if depth == 0 {
            continue;
        }
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            // One folder can be huge, or on a slow disk.
            if Instant::now() > deadline || queue.len() >= FOLDERS_MAX {
                complete = false;
                break;
            }
            let name = entry.file_name();
            let name = name.to_string_lossy();
            // `file_type` does not follow a link, so the search stays in its place.
            if entry.file_type().is_ok_and(|t| t.is_dir())
                && !name.starts_with('.')
                && !SKIP.contains(&&*name)
            {
                queue.push_back((entry.path(), depth - 1));
            }
        }
    }
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    if found.len() > SHOWN {
        found.truncate(SHOWN);
        complete = false;
    }
    Suggested {
        folders: found.into_iter().map(|(_, p)| p).collect(),
        complete,
    }
}

/// The home folder of the owner, for [`suggest`].
pub fn home() -> Option<PathBuf> {
    paths::home()
}

/// The id for a project named `name`: lowercase, starting with a letter.
fn id_of(name: &str) -> String {
    let mut id = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            id.push(c);
        } else if !id.is_empty() && !id.ends_with('-') {
            id.push('-');
        }
    }
    let id = id.trim_end_matches('-');
    match id.chars().next() {
        Some(c) if c.is_ascii_lowercase() => id.into(),
        Some(_) => format!("project-{id}"),
        None => "project".into(),
    }
}

/// The product of a folder that the owner added.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Added {
    pub product: String,
    /// False: a project had this folder already.
    pub new: bool,
}

fn from_marks(e: marks::Error) -> Error {
    Error::Invalid(e.to_string())
}

fn from_agents(e: agents::Error) -> Error {
    match e {
        agents::Error::Agency(e) => Error::Agency(e),
        other => Error::Invalid(other.to_string()),
    }
}

/// Puts `folder` in the registry as a project with its first agents. A folder that a project has
/// gives that project, out of the archive when it was there.
pub fn add(tx: &Transaction, folder: &Path) -> Result<Added> {
    let folder = registry::normalize(folder);
    if !folder.is_absolute() || !folder.is_dir() {
        return Err(Error::Invalid(format!(
            "{} is not a folder on this computer.",
            folder.display()
        )));
    }
    let store = |e: agentsi_store::Error| Error::Agency(e.into());
    let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let same = |p: &String| real(Path::new(p)) == real(&folder);
    let known = Registry::load(tx).map_err(store)?;
    if let Some(p) = known.products.iter().find(|p| p.paths.iter().any(same)) {
        let away = agentsi_store::read::archived_products(tx).map_err(store)?;
        if away.contains(&p.id) {
            archive::change(tx, &p.id, ArchiveKind::Product, None, false).map_err(from_marks)?;
        }
        return Ok(Added {
            product: p.id.clone(),
            new: false,
        });
    }
    let name = folder
        .file_name()
        .map_or_else(|| "Project".into(), |n| n.to_string_lossy().into_owned());
    let base = id_of(&name);
    // The rows of a project that left the registry stay, and the new one does not get them.
    let used = |id: &str| -> rusqlite::Result<bool> {
        tx.query_row(
            "select exists(select 1 from products where id = ?1)",
            [id],
            |r| r.get(0),
        )
    };
    let mut id = base.clone();
    let mut n = 1;
    while used(&id).map_err(|e| store(e.into()))? {
        n += 1;
        id = format!("{base}-{n}");
    }
    let product = Product {
        id: id.clone(),
        name,
        paths: vec![folder.display().to_string()],
        status: "active".into(),
        roles: Vec::new(),
    };
    registry::add(tx, &product).map_err(store)?;
    let mut roster = Vec::new();
    for agent in FIRST_AGENTS {
        agents::ensure(tx, agent).map_err(from_agents)?;
        // The owner can have put one of the others in the archive.
        if agent == LEAD || agents::resolve(tx, &id, agent).is_ok() {
            roster.push(agent.to_string());
        }
    }
    agents::roster::write(tx, &id, &roster).map_err(from_agents)?;
    Ok(Added {
        product: id,
        new: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG: Duration = Duration::from_secs(20);

    fn repo(dir: &Path) {
        std::fs::create_dir_all(dir.join(".git")).unwrap();
        std::fs::write(dir.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    }

    fn names(s: &Suggested, home: &Path) -> Vec<String> {
        let mut names: Vec<String> = s
            .folders
            .iter()
            .map(|p| p.strip_prefix(home).unwrap().display().to_string())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn the_repos_of_the_usual_places_come_and_nothing_behind_a_link() {
        let base = tempfile::tempdir().unwrap();
        let home = base.path().join("home");
        for at in [
            "code/lumen",
            "code/client/portal",
            "code/lumen/inner",
            "dotfiles",
            "Music/not-a-place",
            "code/a/b/c/too-deep",
            "code/node_modules/dep",
            "code/.cache/hidden",
            "projects/mine",
        ] {
            repo(&home.join(at));
        }
        // A worktree has a file `.git`.
        std::fs::create_dir_all(home.join("code/worktree")).unwrap();
        std::fs::write(home.join("code/worktree/.git"), "gitdir: /x").unwrap();
        repo(&base.path().join("outside/secret"));
        std::os::unix::fs::symlink(base.path().join("outside"), home.join("code/out")).unwrap();
        // A link that goes round.
        std::os::unix::fs::symlink(&home, home.join("code/round")).unwrap();
        let taken = BTreeSet::from([home.join("projects/mine")]);
        let s = suggest(&home, &taken, LONG);
        assert_eq!(
            names(&s, &home),
            ["code/client/portal", "code/lumen", "dotfiles"]
        );
        assert!(s.complete);
    }

    #[test]
    fn a_folder_beside_a_project_is_a_place_too() {
        let base = tempfile::tempdir().unwrap();
        let (home, disk) = (base.path().join("home"), base.path().join("disk"));
        std::fs::create_dir_all(&home).unwrap();
        repo(&disk.join("one"));
        repo(&disk.join("two"));
        let taken = BTreeSet::from([disk.join("one")]);
        assert_eq!(suggest(&home, &taken, LONG).folders, [disk.join("two")]);
    }

    #[test]
    fn the_repo_that_changed_last_comes_first_and_the_time_ends_the_search() {
        let base = tempfile::tempdir().unwrap();
        for (name, hours) in [("old", 48), ("new", 1), ("older", 90)] {
            let dir = base.path().join("code").join(name);
            repo(&dir);
            let at = SystemTime::now() - Duration::from_secs(hours * 3600);
            let head = std::fs::File::options()
                .write(true)
                .open(dir.join(".git/HEAD"))
                .unwrap();
            head.set_modified(at).unwrap();
        }
        let found = suggest(base.path(), &BTreeSet::new(), LONG);
        let order: Vec<_> = found
            .folders
            .iter()
            .map(|p| p.file_name().unwrap())
            .collect();
        assert_eq!(order, ["new", "old", "older"]);
        let none = suggest(base.path(), &BTreeSet::new(), Duration::ZERO);
        assert!(!none.complete);
    }

    #[test]
    fn a_folder_name_gives_an_id_that_starts_with_a_letter() {
        for (name, id) in [
            ("My App_2", "my-app-2"),
            ("agentsi", "agentsi"),
            ("2048", "project-2048"),
            ("_x_", "x"),
            ("日本", "project"),
        ] {
            assert_eq!(id_of(name), id, "{name}");
        }
    }

    #[test]
    fn one_folder_makes_one_project_with_agents_and_no_brief() {
        let dir = tempfile::tempdir().unwrap();
        let (one, two) = (dir.path().join("a/app"), dir.path().join("b/app"));
        std::fs::create_dir_all(&one).unwrap();
        std::fs::create_dir_all(&two).unwrap();
        let mut c = agentsi_store::db::open_writer(&dir.path().join("t.db")).unwrap();
        let tx = c.transaction().unwrap();
        let first = add(&tx, &one).unwrap();
        assert_eq!((first.product.as_str(), first.new), ("app", true));
        let again = add(&tx, &one.join("../app/.")).unwrap();
        assert_eq!((again.product.as_str(), again.new), ("app", false));
        assert_eq!(add(&tx, &two).unwrap().product, "app-2");
        let r = Registry::load(&tx).unwrap();
        assert_eq!(r.products.len(), 2);
        assert_eq!(r.product("app").unwrap().roles, ["pm", "dev", "qa"]);
        assert!(agentsi_store::read::brief(&tx, "app").unwrap().is_none());
        assert!(
            crate::roster::validate_roster(&tx, r.product("app").unwrap())
                .unwrap()
                .is_empty()
        );
        // An archived project comes back.
        archive::change(&tx, "app", ArchiveKind::Product, None, true).unwrap();
        assert!(!add(&tx, &one).unwrap().new);
        assert!(
            agentsi_store::read::archived_products(&tx)
                .unwrap()
                .is_empty()
        );
        for bad in ["relative", "/no/such/folder"] {
            assert!(matches!(add(&tx, Path::new(bad)), Err(Error::Invalid(_))));
        }
    }
}
