//! The manifests of a repo that have no lockfile. A work copy starts from a commit, so only the
//! files in git count. AgentSI says which file is missing and which command creates it, and never
//! runs that command: it can run programs of other people. Spec:
//! `docs/specs/redesign-c2-permissions.md`.

use crate::story::git::git;
use agentsi_proto::work_api::MissingLockfile;
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::Path;

/// The folders below the root that count, and the most answers. A repo can have thousands of
/// manifests in its test data.
const DEPTH: usize = 3;
const MOST: usize = 10;

/// Folders with the code of other people or with test data.
const SKIP: [&str; 8] = [
    "node_modules",
    "vendor",
    "fixtures",
    "testdata",
    "third_party",
    "templates",
    "examples",
    "dist",
];

/// What a manifest needs: the lockfiles that count, the one to create, and its command.
struct Need {
    any: &'static [&'static str],
    create: &'static str,
    command: &'static str,
}

const NODE: &[&str] = &[
    "package-lock.json",
    "npm-shrinkwrap.json",
    "pnpm-lock.yaml",
    "yarn.lock",
    "bun.lock",
    "bun.lockb",
];
const PYTHON: &[&str] = &[
    "uv.lock",
    "poetry.lock",
    "pdm.lock",
    "pylock.toml",
    "requirements.txt",
];

const MANIFESTS: [&str; 11] = [
    "package.json",
    "Cargo.toml",
    "pyproject.toml",
    "Pipfile",
    "Gemfile",
    "composer.json",
    "go.mod",
    "mix.exs",
    "pubspec.yaml",
    "Package.swift",
    "deno.json",
];

fn need(any: &'static [&'static str], create: &'static str, command: &'static str) -> Option<Need> {
    Some(Need {
        any,
        create,
        command,
    })
}

/// What the text of a manifest needs. `None`: it names no dependency, so no lockfile either.
/// `beside`: the other files of its folder.
fn needs(manifest: &str, text: &str, beside: &dyn Fn(&str) -> bool) -> Option<Need> {
    let has = |words: &[&str]| words.iter().any(|w| text.contains(w));
    match manifest {
        "package.json" => {
            let doc: Value = serde_json::from_str(text).ok()?;
            let some = |key: &str| {
                doc[key].as_object().is_some_and(|o| !o.is_empty())
                    || doc[key].as_array().is_some_and(|a| !a.is_empty())
            };
            if ![
                "dependencies",
                "devDependencies",
                "optionalDependencies",
                "workspaces",
            ]
            .into_iter()
            .any(some)
            {
                return None;
            }
            let manager = doc["packageManager"].as_str().unwrap_or_default();
            if manager.starts_with("pnpm") || beside("pnpm-workspace.yaml") {
                need(NODE, "pnpm-lock.yaml", "pnpm install --lockfile-only")
            } else if manager.starts_with("yarn") || beside(".yarnrc.yml") || beside(".yarnrc") {
                need(NODE, "yarn.lock", "yarn install")
            } else if manager.starts_with("bun") || beside("bunfig.toml") {
                need(NODE, "bun.lock", "bun install --lockfile-only")
            } else {
                need(NODE, "package-lock.json", "npm install --package-lock-only")
            }
        }
        "Cargo.toml" => has(&["dependencies]", "[workspace]", "dependencies."])
            .then(|| need(&["Cargo.lock"], "Cargo.lock", "cargo generate-lockfile"))?,
        "pyproject.toml" if has(&["[tool.poetry"]) => need(PYTHON, "poetry.lock", "poetry lock"),
        "pyproject.toml" if has(&["[tool.pdm"]) => need(PYTHON, "pdm.lock", "pdm lock"),
        "pyproject.toml" => has(&[
            "dependencies = [",
            "dependencies=[",
            "[dependency-groups]",
            "[tool.uv",
        ])
        .then(|| need(PYTHON, "uv.lock", "uv lock"))?,
        "Pipfile" => need(&["Pipfile.lock"], "Pipfile.lock", "pipenv lock"),
        "Gemfile" => has(&["gem ", "gemspec"])
            .then(|| need(&["Gemfile.lock"], "Gemfile.lock", "bundle lock"))?,
        "composer.json" => has(&["\"require\"", "\"require-dev\""]).then(|| {
            need(
                &["composer.lock"],
                "composer.lock",
                "composer update --no-install",
            )
        })?,
        "go.mod" => has(&["require "]).then(|| need(&["go.sum"], "go.sum", "go mod tidy"))?,
        "mix.exs" => has(&["{:"]).then(|| need(&["mix.lock"], "mix.lock", "mix deps.get"))?,
        "pubspec.yaml" => has(&["dependencies:"])
            .then(|| need(&["pubspec.lock"], "pubspec.lock", "dart pub get"))?,
        "Package.swift" => has(&[".package("]).then(|| {
            need(
                &["Package.resolved"],
                "Package.resolved",
                "swift package resolve",
            )
        })?,
        "deno.json" => {
            has(&["\"imports\""]).then(|| need(&["deno.lock"], "deno.lock", "deno install"))?
        }
        _ => None,
    }
}

/// The manifests in the present commit of the repo `top` with no lockfile in their folder or in
/// one above it.
pub fn missing(top: &Path) -> Vec<MissingLockfile> {
    let list = git(top, &["ls-tree", "-r", "-z", "--name-only", "HEAD"]);
    if !list.ok {
        return Vec::new();
    }
    let files: BTreeSet<&str> = list.stdout.split('\0').filter(|f| !f.is_empty()).collect();
    let mut manifests: Vec<(usize, &str, &str)> = files
        .iter()
        .filter_map(|f| {
            let (folder, name) = f.rsplit_once('/').unwrap_or(("", f));
            let depth = folder.split('/').filter(|p| !p.is_empty()).count();
            let skipped = folder.split('/').any(|p| SKIP.contains(&p));
            (MANIFESTS.contains(&name) && depth <= DEPTH && !skipped)
                .then_some((depth, folder, name))
        })
        .collect();
    manifests.sort_unstable();
    let mut out: Vec<MissingLockfile> = Vec::new();
    for (_, folder, name) in manifests {
        if out.len() == MOST {
            break;
        }
        let at = |file: &str| {
            if folder.is_empty() {
                file.to_string()
            } else {
                format!("{folder}/{file}")
            }
        };
        let text = git(top, &["show", &format!("HEAD:{}", at(name))]).stdout;
        let Some(need) = needs(name, &text, &|f| files.contains(at(f).as_str())) else {
            continue;
        };
        // A workspace has one lockfile, at its root.
        let mut above = Some(folder);
        let mut covered = false;
        while let Some(dir) = above {
            let in_dir = |file: &str| {
                if dir.is_empty() {
                    file.to_string()
                } else {
                    format!("{dir}/{file}")
                }
            };
            covered |= need.any.iter().any(|l| files.contains(in_dir(l).as_str()))
                || out.iter().any(|m| m.folder == dir && m.manifest == name);
            above = match dir.rsplit_once('/') {
                Some((parent, _)) => Some(parent),
                None if dir.is_empty() => None,
                None => Some(""),
            };
        }
        if covered {
            continue;
        }
        let here = need.any.iter().find(|l| top.join(at(l)).is_file());
        let lockfile = here.copied().unwrap_or(need.create);
        let place = if folder.is_empty() {
            String::new()
        } else {
            format!(" in {folder}")
        };
        out.push(MissingLockfile {
            folder: folder.into(),
            manifest: name.into(),
            lockfile: lockfile.into(),
            command: need.command.into(),
            not_in_git: here.is_some(),
            message: if here.is_some() {
                format!(
                    "{lockfile}{place} is not in git, so a work copy does not have it and the \
                     tests can fail. Commit it first."
                )
            } else {
                format!(
                    "{name}{place} has no {lockfile}, so the tests in a work copy can fail. This \
                     command creates it: {}. Then commit it.",
                    need.command
                )
            },
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::story::git::git_out;

    fn repo(files: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        git_out(dir.path(), &["init", "-q"]).unwrap();
        for (path, text) in files {
            let path = dir.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        git_out(dir.path(), &["add", "-A"]).unwrap();
        let who = ["-c", "user.name=a", "-c", "user.email=a@b.c"];
        git_out(dir.path(), &[&who[..], &["commit", "-qm", "x"]].concat()).unwrap();
        dir
    }

    const NPM: &str = r#"{"dependencies": {"a": "1"}}"#;

    #[test]
    fn each_common_tool_names_its_file_and_its_command() {
        for (name, text, file, command) in [
            (
                "package.json",
                NPM,
                "package-lock.json",
                "npm install --package-lock-only",
            ),
            (
                "package.json",
                r#"{"packageManager": "pnpm@9", "devDependencies": {"a": "1"}}"#,
                "pnpm-lock.yaml",
                "pnpm install --lockfile-only",
            ),
            (
                "package.json",
                r#"{"packageManager": "yarn@4", "devDependencies": {"a": "1"}}"#,
                "yarn.lock",
                "yarn install",
            ),
            (
                "package.json",
                r#"{"packageManager": "bun@1", "workspaces": ["a"]}"#,
                "bun.lock",
                "bun install --lockfile-only",
            ),
            (
                "Cargo.toml",
                "[dependencies]\na = \"1\"",
                "Cargo.lock",
                "cargo generate-lockfile",
            ),
            (
                "pyproject.toml",
                "[project]\ndependencies = [\"a\"]",
                "uv.lock",
                "uv lock",
            ),
            (
                "pyproject.toml",
                "[tool.poetry]\n",
                "poetry.lock",
                "poetry lock",
            ),
            ("Pipfile", "", "Pipfile.lock", "pipenv lock"),
            ("Gemfile", "gem 'a'", "Gemfile.lock", "bundle lock"),
            (
                "composer.json",
                r#"{"require": {}}"#,
                "composer.lock",
                "composer update --no-install",
            ),
            ("go.mod", "require a v1", "go.sum", "go mod tidy"),
            ("mix.exs", "{:a, \"1\"}", "mix.lock", "mix deps.get"),
            (
                "pubspec.yaml",
                "dependencies:\n",
                "pubspec.lock",
                "dart pub get",
            ),
        ] {
            let dir = repo(&[(name, text)]);
            let found = missing(dir.path());
            assert_eq!(found.len(), 1, "{name}");
            let m = &found[0];
            assert_eq!((m.lockfile.as_str(), m.command.as_str()), (file, command));
            assert!(m.message.contains(command) && m.message.contains(name));
            assert!(!dir.path().join(file).exists(), "it runs nothing");
            let whole = repo(&[(name, text), (file, "x")]);
            assert_eq!(missing(whole.path()), [], "{name} with {file}");
        }
    }

    #[test]
    fn a_manifest_with_no_dependency_and_a_workspace_with_a_lockfile_need_nothing() {
        let dir = repo(&[
            ("package.json", r#"{"name": "a", "dependencies": {}}"#),
            ("Cargo.toml", "[package]\nname = \"a\""),
            ("go.mod", "module a"),
            ("web/package.json", NPM),
            ("web/pnpm-lock.yaml", "x"),
            ("web/apps/one/package.json", NPM),
            ("node_modules/x/package.json", NPM),
            ("a/b/c/d/package.json", NPM),
            ("bad/package.json", "{"),
        ]);
        assert_eq!(missing(dir.path()), []);
    }

    #[test]
    fn a_lockfile_that_git_does_not_have_is_named() {
        let dir = repo(&[("api/package.json", NPM), ("api/x/package.json", NPM)]);
        std::fs::write(dir.path().join("api/yarn.lock"), "x").unwrap();
        let found = missing(dir.path());
        assert_eq!(found.len(), 1, "one for the workspace: {found:?}");
        assert!(found[0].not_in_git);
        assert_eq!(
            (found[0].folder.as_str(), found[0].lockfile.as_str()),
            ("api", "yarn.lock")
        );
        assert!(
            found[0]
                .message
                .starts_with("yarn.lock in api is not in git")
        );
    }
}
