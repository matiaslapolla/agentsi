//! The code graph: the reindex of a repo. The graph comes from the program
//! `codebase-memory-mcp`, which is not part of AgentSI.

use super::exec;
use serde_json::Value;
use std::path::Path;
use std::time::Duration;

const BINARY: &str = "codebase-memory-mcp";
pub const CODE_GRAPH_SERVER: &str = "codegraph";
const REINDEX_TIMEOUT: Duration = Duration::from_secs(5 * 60);

fn project_name(stdout: &str) -> Option<String> {
    let value: Value = serde_json::from_str(stdout).ok()?;
    value
        .get("project")
        .and_then(Value::as_str)
        .filter(|p| !p.is_empty())
        .map(String::from)
}

/// Reindexes one repo. Returns its code graph project name, or `None` after one
/// log line when the binary is missing or fails.
pub fn reindex(repo: &Path, log: &mut dyn FnMut(&str)) -> Option<String> {
    reindex_with(BINARY, repo, log)
}

fn reindex_with(program: &str, repo: &Path, log: &mut dyn FnMut(&str)) -> Option<String> {
    let repo_path = repo.to_string_lossy();
    let res = exec::run(
        program,
        &[
            "cli",
            "--quiet",
            "index_repository",
            "--repo-path",
            &repo_path,
        ],
        repo,
        REINDEX_TIMEOUT,
    );
    if res.ok
        && let Some(project) = project_name(&res.stdout)
    {
        return Some(project);
    }
    let text = if res.stderr.trim().is_empty() {
        &res.stdout
    } else {
        &res.stderr
    };
    let first = text.trim().lines().next().unwrap_or("");
    let reason = if first.is_empty() {
        format!("{program} is not on PATH")
    } else {
        first.chars().take(200).collect()
    };
    log(&format!(
        "code graph: no reindex of {}: {reason}",
        repo.display()
    ));
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_binary_logs_one_line_and_gives_no_project() {
        let dir = tempfile::tempdir().unwrap();
        let mut lines = Vec::new();
        let project = reindex_with("agentsi-no-such-program", dir.path(), &mut |l| {
            lines.push(l.to_string())
        });
        assert_eq!(project, None);
        assert_eq!(lines.len(), 1);
        assert!(lines[0].starts_with("code graph: no reindex of "));
        assert!(
            lines[0].contains("No such file") || lines[0].contains("not found"),
            "{}",
            lines[0]
        );
    }

    #[test]
    fn a_project_name_must_be_a_non_empty_string() {
        assert_eq!(
            project_name("{\"project\":\"app\"}").as_deref(),
            Some("app")
        );
        assert_eq!(project_name("{\"project\":\"\"}"), None);
        assert_eq!(project_name("{\"project\":3}"), None);
        assert_eq!(project_name("not json"), None);
    }
}
