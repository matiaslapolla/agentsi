//! The skills for `/`: the folders with a `SKILL.md` of the project and of the owner. The agent
//! gets the instructions as text, so a skill works the same way with each provider.

use super::secret::is_secret;
use crate::files::{self, Root};
use crate::roster::parse_agent_file;
use agentsi_proto::threads_api::SkillFrom;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The most bytes of the instructions of a skill.
const BODY_MAX: u64 = 256 * 1024;
const FILE: &str = "SKILL.md";
/// Where a project keeps its skills. The first folder with a name wins.
const PROJECT: [&str; 3] = [".claude/skills", ".agents/skills", ".codex/skills"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub from: SkillFrom,
    /// The folder of the skill.
    pub folder: PathBuf,
}

/// The folders where the owner keeps skills for all projects.
pub fn owner_folders() -> Vec<PathBuf> {
    let var = |name| std::env::var_os(name).filter(|v| !v.is_empty());
    let home = PathBuf::from(var("HOME").unwrap_or_default());
    let or_home = |name, folder| var(name).map_or_else(|| home.join(folder), PathBuf::from);
    vec![
        or_home("CLAUDE_CONFIG_DIR", ".claude").join("skills"),
        home.join(".agents/skills"),
        or_home("CODEX_HOME", ".codex").join("skills"),
    ]
}

/// The skills by name. One of the project hides one of the owner with the same name.
pub fn list(root: &Root, owner: &[PathBuf]) -> Vec<Skill> {
    let mut all = BTreeMap::new();
    let project = PROJECT
        .iter()
        .map(|p| (root.dir().join(p), SkillFrom::Project));
    let owner = owner.iter().map(|p| (p.clone(), SkillFrom::Owner));
    for (folder, from) in project.chain(owner) {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || all.contains_key(&name) {
                continue;
            }
            let folder = entry.path();
            let Ok(text) = text(root, &folder, from) else {
                continue;
            };
            let (keys, _) = parse_agent_file(&text);
            if keys.get("user-invocable").is_some_and(|v| v == "false") {
                continue;
            }
            // A text of several lines starts with a mark of YAML. The first line says enough.
            let description = keys
                .get("description")
                .map(|d| d.trim_matches('"').to_string())
                .filter(|d| !d.starts_with(['>', '|']))
                .unwrap_or_default();
            let skill = Skill {
                name: name.clone(),
                description,
                from,
                folder,
            };
            all.insert(name, skill);
        }
    }
    all.into_values().collect()
}

/// The instructions of a skill, with no frontmatter.
pub fn body(root: &Root, skill: &Skill) -> files::Result<String> {
    Ok(parse_agent_file(&text(root, &skill.folder, skill.from)?).1)
}

/// The text of a `SKILL.md`. One of the project must be a file of the project, because a repo
/// that someone else wrote can hold a link to a file of the owner.
fn text(root: &Root, folder: &Path, from: SkillFrom) -> files::Result<String> {
    let file = folder.join(FILE);
    let file = match from {
        SkillFrom::Owner => file,
        SkillFrom::Project => {
            let rel = root.relative(&file).unwrap_or_default();
            let file = root.file(&rel)?;
            if root.relative(&file).is_none_or(|real| is_secret(&real)) {
                return Err(files::Error::Invalid(format!(
                    "{rel} leads to a secret file."
                )));
            }
            file
        }
    };
    let failed = |e: std::io::Error| files::Error::Io(format!("{}: {e}", file.display()));
    let size = std::fs::metadata(&file).map_err(failed)?.len();
    if size > BODY_MAX {
        return Err(files::Error::Invalid(format!(
            "{} has {size} bytes. The limit is {BODY_MAX}.",
            file.display()
        )));
    }
    std::fs::read_to_string(&file).map_err(failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_project_hides_the_owner_and_a_link_out_of_the_project_is_no_skill() {
        let base = tempfile::tempdir().unwrap();
        let (project, owner) = (base.path().join("p"), base.path().join("o"));
        let put = |path: PathBuf, text: &str| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        put(
            project.join(".claude/skills/review/SKILL.md"),
            "---\nname: review\ndescription: Reads the diff\n---\n\nRead it twice.\n",
        );
        put(
            owner.join("review/SKILL.md"),
            "---\ndescription: Old\n---\nx",
        );
        put(
            owner.join("ship/SKILL.md"),
            "---\ndescription: >\n  Long\n---\nShip it.",
        );
        put(
            owner.join("hidden/SKILL.md"),
            "---\nuser-invocable: false\n---\nx",
        );
        put(owner.join("no-skill/README.md"), "x");
        let leak = project.join(".claude/skills/leak");
        std::fs::create_dir_all(&leak).unwrap();
        put(base.path().join("private.txt"), "private");
        std::os::unix::fs::symlink(base.path().join("private.txt"), leak.join(FILE)).unwrap();

        put(project.join(".env"), "KEY=1");
        let secret = project.join(".claude/skills/secret");
        std::fs::create_dir_all(&secret).unwrap();
        std::os::unix::fs::symlink(project.join(".env"), secret.join(FILE)).unwrap();

        let root = Root::new(&project).unwrap();
        let all = list(&root, &[owner]);
        let seen: Vec<_> = all
            .iter()
            .map(|s| (s.name.as_str(), s.description.as_str(), s.from))
            .collect();
        assert_eq!(
            seen,
            [
                ("review", "Reads the diff", SkillFrom::Project),
                ("ship", "", SkillFrom::Owner)
            ]
        );
        assert_eq!(body(&root, &all[0]).unwrap(), "Read it twice.");
        assert_eq!(body(&root, &all[1]).unwrap(), "Ship it.");
    }
}
