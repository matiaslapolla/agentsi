//! Where the data of the program is. The program computes the place: `AGENTSI_HOME` is for tests.

use crate::error::{Error, Result};
use std::path::{Path, PathBuf};

/// The home folder of this user.
pub fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

/// `path` with `~` as the home folder. A relative path starts at the home folder too.
pub fn expand(path: &str) -> PathBuf {
    let home = home().unwrap_or_default();
    match path.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => {
            home.join(rest.trim_start_matches('/'))
        }
        _ => home.join(path),
    }
}

/// The folder of a base directory variable, else `~/<fallback>`. The XDG specification says to
/// ignore a relative path.
fn base(var: &str, fallback: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| home().map(|h| h.join(fallback)))
}

/// `AGENTSI_HOME`, when it is set.
pub fn chosen_root() -> Option<PathBuf> {
    std::env::var("AGENTSI_HOME")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(|s| expand(&s))
}

/// `explicit`, then `AGENTSI_HOME`, then `$XDG_DATA_HOME/agentsi/data`.
pub fn data_root(explicit: Option<&Path>) -> Result<PathBuf> {
    explicit
        .map(Path::to_path_buf)
        .or_else(chosen_root)
        .or_else(|| base("XDG_DATA_HOME", ".local/share").map(|d| d.join("agentsi").join("data")))
        .ok_or_else(|| Error::Other("HOME is not set".into()))
}

/// `$XDG_CONFIG_HOME/agentsi`: the folder of the old settings files.
pub fn config_dir() -> Option<PathBuf> {
    base("XDG_CONFIG_HOME", ".config").map(|d| d.join("agentsi"))
}

/// `$XDG_STATE_HOME/agentsi`: what the program can lose, and the work copies of the projects.
pub fn state_dir() -> Option<PathBuf> {
    base("XDG_STATE_HOME", ".local/state").map(|d| d.join("agentsi"))
}

/// `<data root>/agentsi.db`.
pub fn db_path(root: &Path) -> PathBuf {
    root.join(crate::db::DB_FILE)
}
