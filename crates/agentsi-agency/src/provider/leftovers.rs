//! The empty folders that the sandbox of a provider leaves in a project. It makes a folder such
//! as `.codex` to protect the name, and a program that dies does not take it away.
//!
//! AgentSI removes only a folder that was not there before the session and that is empty. A note
//! in the state folder keeps the names, so the next session also cleans up after a core that
//! died.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

/// The names, each one after the folders in it.
pub const CODEX: [&str; 2] = [".codex", ".agents"];
pub const CLAUDE: [&str; 2] = [".claude/.cc-writes", ".claude"];

pub struct Leftovers {
    made: Vec<PathBuf>,
    note: Option<PathBuf>,
}

impl Leftovers {
    /// Looks at the folders before the program starts. Drop it after the program ended.
    pub fn watch(dirs: &[&Path], names: &[&str]) -> Leftovers {
        let notes = crate::worktrees::state_dir().map(|d| d.join("made"));
        if let Some(notes) = &notes {
            sweep(notes);
        }
        let made: Vec<PathBuf> = dirs
            .iter()
            .flat_map(|d| names.iter().map(|n| d.join(n)))
            .filter(|p| p.symlink_metadata().is_err())
            .collect();
        let note = notes
            .filter(|_| !made.is_empty())
            .and_then(|notes| write_note(&notes, &made));
        Leftovers { made, note }
    }
}

impl Drop for Leftovers {
    fn drop(&mut self) {
        remove(&self.made);
        if let Some(note) = &self.note {
            let _ = std::fs::remove_file(note);
        }
    }
}

/// `remove_dir` fails on a folder with something in it, on a file and on a link.
fn remove(made: &[PathBuf]) {
    for dir in made {
        let _ = std::fs::remove_dir(dir);
    }
}

fn write_note(notes: &Path, made: &[PathBuf]) -> Option<PathBuf> {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    std::fs::create_dir_all(notes).ok()?;
    let n = COUNT.fetch_add(1, Ordering::Relaxed);
    let note = notes.join(format!("{}-{n}.json", std::process::id()));
    std::fs::write(&note, serde_json::to_vec(made).ok()?).ok()?;
    Some(note)
}

/// Cleans up after the cores that died.
fn sweep(notes: &Path) {
    for entry in std::fs::read_dir(notes).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(pid) = name.split('-').next().and_then(|p| p.parse::<i64>().ok()) else {
            continue;
        };
        if crate::story::lifecycle::alive(pid) {
            continue;
        }
        if let Ok(text) = std::fs::read(entry.path())
            && let Ok(made) = serde_json::from_slice::<Vec<PathBuf>>(&text)
        {
            remove(&made);
        }
        let _ = std::fs::remove_file(entry.path());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_empty_folders_that_were_not_there_go() {
        let dir = tempfile::tempdir().unwrap();
        let (own, project) = (dir.path().join("own"), dir.path().join("project"));
        for d in [own.join(".codex"), project.clone()] {
            std::fs::create_dir_all(d).unwrap();
        }
        let watch = Leftovers::watch(
            &[&own, &project],
            &[".codex", ".agents", ".claude/w", ".claude"],
        );
        for d in [".codex", ".agents", ".claude/w"] {
            std::fs::create_dir_all(own.join(d)).unwrap();
            std::fs::create_dir_all(project.join(d)).unwrap();
        }
        std::fs::write(project.join(".agents/a.md"), "x").unwrap();
        drop(watch);
        assert!(own.join(".codex").exists(), "it was there before");
        assert!(!own.join(".agents").exists() && !own.join(".claude").exists());
        assert!(!project.join(".codex").exists());
        assert!(project.join(".agents/a.md").exists());
    }

    #[test]
    fn the_note_of_a_dead_core_cleans_up_and_the_one_of_a_live_core_stays() {
        let dir = tempfile::tempdir().unwrap();
        let left = |name: &str| {
            let d = dir.path().join(name);
            std::fs::create_dir(&d).unwrap();
            d
        };
        let (dead, live) = (left("dead"), left("live"));
        let notes = dir.path().join("made");
        std::fs::create_dir(&notes).unwrap();
        // A pid above the most that Linux gives.
        let put = |pid: i64, d: &Path| {
            let text = serde_json::to_vec(&vec![d]).unwrap();
            std::fs::write(notes.join(format!("{pid}-0.json")), text).unwrap();
        };
        put(2_000_000_000, &dead);
        put(std::process::id().into(), &live);
        sweep(&notes);
        assert!(!dead.exists() && live.exists());
        assert_eq!(std::fs::read_dir(&notes).unwrap().count(), 1);
    }
}
