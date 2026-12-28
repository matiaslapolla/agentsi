//! The files of a project for `@`. A walk of a large repo takes seconds, so the caller keeps
//! the list and asks it at each key.

use super::secret::is_secret;
use crate::files::{Root, walker};
use std::sync::Mutex;

/// The most files of a list, so a huge folder cannot fill the memory.
const FILES_MAX: usize = 300_000;

/// The paths of a project at one moment, from the project folder.
#[derive(Debug, Default)]
pub struct FileList {
    /// The path, and its lowercase form when that is another text.
    paths: Vec<(String, Option<String>)>,
}

impl FileList {
    /// Reads the files that git does not ignore, with no secret one. It follows no link.
    pub fn read(root: &Root) -> FileList {
        let found = Mutex::new(Vec::new());
        walker(root.dir())
            .require_git(false)
            .filter_entry(|e| e.depth() == 0 || !e.file_name().eq_ignore_ascii_case(".git"))
            .build_parallel()
            .run(|| {
                Box::new(|entry| {
                    let Ok(entry) = entry else {
                        return ignore::WalkState::Continue;
                    };
                    if entry.file_type().is_some_and(|t| t.is_file())
                        && let Some(path) = root.relative(entry.path())
                        && !is_secret(&path)
                    {
                        let mut found = found.lock().unwrap_or_else(|p| p.into_inner());
                        if found.len() >= FILES_MAX {
                            return ignore::WalkState::Quit;
                        }
                        found.push(path);
                    }
                    ignore::WalkState::Continue
                })
            });
        let mut paths = found.into_inner().unwrap_or_else(|p| p.into_inner());
        // A file near the root comes first in an empty search.
        paths.sort_by_cached_key(|p: &String| (p.matches('/').count(), p.to_lowercase()));
        FileList {
            paths: paths
                .into_iter()
                .map(|p| {
                    let lower = p.to_lowercase();
                    let lower = (lower != p).then_some(lower);
                    (p, lower)
                })
                .collect(),
        }
    }

    /// The paths that fit `query`, best first: the name, the start of the name, a part of the
    /// name, a part of the path, then the letters in their order.
    pub fn find(&self, query: &str, limit: usize) -> Vec<String> {
        let query = query.trim().trim_start_matches("./").to_lowercase();
        if query.is_empty() {
            return self.paths.iter().take(limit).map(|p| p.0.clone()).collect();
        }
        let mut found: Vec<(u8, usize, usize)> = Vec::new();
        for (i, (path, lower)) in self.paths.iter().enumerate() {
            let lower = lower.as_ref().unwrap_or(path);
            let name = lower.rsplit('/').next().unwrap_or(lower);
            let stem = name.split('.').next().unwrap_or(name);
            let rank = if name == query || stem == query || *lower == query {
                0
            } else if name.starts_with(&query) {
                1
            } else if name.contains(&query) {
                2
            } else if lower.contains(&query) {
                3
            } else if in_order(lower, &query) {
                4
            } else {
                continue;
            };
            found.push((rank, path.len(), i));
        }
        found.sort_unstable();
        found.truncate(limit);
        found
            .into_iter()
            .map(|(_, _, i)| self.paths[i].0.clone())
            .collect()
    }
}

/// The letters of `query` are in `text`, in their order.
fn in_order(text: &str, query: &str) -> bool {
    let mut chars = text.chars();
    query.chars().all(|q| chars.any(|c| c == q))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn root(files: &[&str]) -> (tempfile::TempDir, Root) {
        let dir = tempfile::tempdir().unwrap();
        for f in files {
            let path = dir.path().join(f);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "x").unwrap();
        }
        let root = Root::new(dir.path()).unwrap();
        (dir, root)
    }

    #[test]
    fn the_best_name_comes_first_and_no_ignored_or_secret_file_comes() {
        let (dir, root) = root(&[
            "src/retry.rs",
            "src/retry_rule.rs",
            "docs/how-to-retry.md",
            "retry/mod.rs",
            "src/reset_try.rs",
            "README.md",
            ".env",
            "target/retry.rs",
            ".git/retry",
        ]);
        std::fs::write(dir.path().join(".gitignore"), "target/\n").unwrap();
        let list = FileList::read(&root);
        assert_eq!(
            list.find("Retry", 9),
            [
                "src/retry.rs",
                "src/retry_rule.rs",
                "docs/how-to-retry.md",
                "retry/mod.rs",
                "src/reset_try.rs"
            ]
        );
        assert_eq!(list.find("retry", 2).len(), 2);
        assert_eq!(list.find("src/retry.rs", 1), ["src/retry.rs"]);
        assert_eq!(list.find("readme", 9), ["README.md"]);
        assert!(list.find("env", 9).is_empty());
        assert_eq!(list.find("", 2), [".gitignore", "README.md"]);
    }

    #[test]
    fn a_key_in_a_repo_with_a_hundred_thousand_files_is_fast() {
        let paths = (0..100_000)
            .map(|n| (format!("src/module_{}/part_{n}.rs", n % 500), None))
            .collect();
        let list = FileList { paths };
        for query in ["part_99999", "module_4", "zzz", "spr"] {
            let start = Instant::now();
            list.find(query, 20);
            // About 60 ms in a debug build and 5 ms in a release.
            assert!(start.elapsed() < Duration::from_millis(1_000), "{query}");
        }
    }
}
