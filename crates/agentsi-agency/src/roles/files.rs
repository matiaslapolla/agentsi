//! Where the global role files are:
//!
//! 1. the table `role_files`, when it has a row: then it holds all the roles;
//! 2. else `$AGENTSI_PLUGIN_DIR/agents`, when the variable is set;
//! 3. else the role files that the build holds.
//!
//! The build holds the files of `plugin/agents/` of this repo. A program
//! has no checkout to read, so rule 3 needs no setup.

use rusqlite::{Connection, OptionalExtension};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// The role files that the build holds, by role name.
const BUILTIN: [(&str, &str); 5] = [
    ("pm", include_str!("../../../../plugin/agents/pm.md")),
    (
        "social",
        include_str!("../../../../plugin/agents/social.md"),
    ),
    ("dev", include_str!("../../../../plugin/agents/dev.md")),
    ("qa", include_str!("../../../../plugin/agents/qa.md")),
    ("scout", include_str!("../../../../plugin/agents/scout.md")),
];

/// Order of the global roster; any other global role follows alphabetically.
const GLOBAL_ORDER: [&str; 5] = ["pm", "social", "dev", "qa", "scout"];

/// The five roles that come with the build, in roster order. Any other global role is a
/// general role.
pub const BUILTIN_ROLES: [&str; 5] = GLOBAL_ORDER;

pub fn is_builtin(role: &str) -> bool {
    BUILTIN_ROLES.contains(&role)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RoleFiles {
    /// The files of the owner, by role name.
    Stored(BTreeMap<String, String>),
    Dir(PathBuf),
    Builtin,
}

impl RoleFiles {
    pub fn load(c: &Connection) -> agentsi_store::Result<RoleFiles> {
        let mut stmt = c.prepare_cached("select name, body from role_files")?;
        let mut stored = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<BTreeMap<_, _>>>()?;
        if !stored.is_empty() {
            // A file of the owner that could not be read must not take a role of the build away.
            let failed: Option<String> = c
                .query_row(
                    "select note from imports where source = 'roles' and state = 'failed'",
                    [],
                    |r| r.get(0),
                )
                .optional()?;
            for (name, text) in BUILTIN {
                if failed
                    .as_ref()
                    .is_some_and(|note| note.contains(&format!("/{name}.md (")))
                {
                    stored.entry(name.into()).or_insert_with(|| text.into());
                }
            }
            return Ok(RoleFiles::Stored(stored));
        }
        match std::env::var_os("AGENTSI_PLUGIN_DIR").filter(|v| !v.is_empty()) {
            Some(dir) => Ok(RoleFiles::Dir(PathBuf::from(dir).join("agents"))),
            None => Ok(RoleFiles::Builtin),
        }
    }

    /// True when a file `<role>.md` exists.
    pub fn has(&self, role: &str) -> bool {
        match self {
            RoleFiles::Stored(files) => files.contains_key(role),
            RoleFiles::Dir(dir) => dir.join(format!("{role}.md")).exists(),
            RoleFiles::Builtin => BUILTIN.iter().any(|(name, _)| *name == role),
        }
    }

    /// The text of `<role>.md`, or `None` when there is none.
    pub fn read(&self, role: &str) -> Option<String> {
        match self {
            RoleFiles::Stored(files) => files.get(role).cloned(),
            RoleFiles::Dir(dir) => {
                let file = dir.join(format!("{role}.md"));
                file.exists()
                    .then(|| std::fs::read_to_string(file).unwrap_or_default())
            }
            RoleFiles::Builtin => BUILTIN
                .iter()
                .find(|(name, _)| *name == role)
                .map(|(_, text)| (*text).to_string()),
        }
    }

    /// What the message of an unknown role names as the missing file.
    pub fn describe(&self, role: &str) -> String {
        match self {
            RoleFiles::Stored(_) => format!("role file {role}.md"),
            RoleFiles::Dir(dir) => dir.join(format!("{role}.md")).display().to_string(),
            RoleFiles::Builtin => format!("built-in {role}.md"),
        }
    }

    /// The names of the global roles: the files without a leading `_`, in the
    /// order of the roster (pm, social, dev, qa, scout), then the others.
    pub fn names(&self) -> Result<Vec<String>, String> {
        let mut names: Vec<String> = match self {
            RoleFiles::Stored(files) => files
                .keys()
                .filter(|n| !n.starts_with('_'))
                .cloned()
                .collect(),
            RoleFiles::Dir(dir) => std::fs::read_dir(dir)
                .map_err(|e| format!("cannot read {}: {e}", dir.display()))?
                .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
                .filter(|f| f.ends_with(".md") && !f.starts_with('_'))
                .map(|f| f[..f.len() - 3].to_string())
                .collect(),
            RoleFiles::Builtin => BUILTIN.iter().map(|(n, _)| (*n).to_string()).collect(),
        };
        let rank = |n: &str| {
            GLOBAL_ORDER
                .iter()
                .position(|g| *g == n)
                .unwrap_or(GLOBAL_ORDER.len())
        };
        names.sort_by(|a, b| rank(a).cmp(&rank(b)).then_with(|| a.cmp(b)));
        Ok(names)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_role_template_of_the_plugin_parses_as_a_role_file() {
        let text = include_str!("../../../../plugin/templates/role.md");
        let (front, body) = crate::roster::parse_agent_file(text);
        assert_eq!(front["tools"], "Read, Grep, Glob");
        assert!(body.contains("You weigh:"));
        // The prompt of a meeting adds the shared rules, so no role file holds them.
        assert!(!body.contains("## How you work"));
    }

    #[test]
    fn the_build_holds_the_five_roles_of_the_plugin() {
        let files = RoleFiles::Builtin;
        assert_eq!(
            files.names().unwrap(),
            ["pm", "social", "dev", "qa", "scout"]
        );
        assert!(files.read("pm").unwrap().contains("name: pm"));
        assert!(files.read("ghost").is_none());
        assert!(!files.has("ghost"));
    }

    #[test]
    fn the_stored_files_win_and_other_roles_follow_the_roster_order() {
        let dir = tempfile::tempdir().unwrap();
        let c = agentsi_store::db::open_writer(&dir.path().join("t.db")).unwrap();
        for name in ["zed", "dev", "_shared", "pm", "alpha"] {
            c.execute(
                "insert into role_files (name, body, updated_at) values (?1, 'x', 'now')",
                [name],
            )
            .unwrap();
        }
        let files = RoleFiles::load(&c).unwrap();
        assert_eq!(files.names().unwrap(), ["pm", "dev", "alpha", "zed"]);
        assert!(files.has("zed") && !files.has("qa"));
        assert_eq!(files.read("_shared").as_deref(), Some("x"));
        assert_eq!(files.describe("qa"), "role file qa.md");
    }
}
