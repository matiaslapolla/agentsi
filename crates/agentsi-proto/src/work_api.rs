//! The `work` namespace: what the owner must know about a project folder before an agent works
//! on a copy of it. Spec: `docs/specs/redesign-c2-permissions.md`.

use crate::method::{Catalog, Method};
use crate::rpc::ErrorKind;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub fn register(c: &mut Catalog) {
    c.method::<WorkCheck>();
}

/// A manifest with no lockfile. The tests in a work copy may need it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MissingLockfile {
    /// The folder from the root of the repo. Empty: the root.
    pub folder: String,
    /// Such as `package.json`.
    pub manifest: String,
    /// The file that is missing, such as `package-lock.json`.
    pub lockfile: String,
    /// The command that creates it, for that folder. AgentSI does not run it.
    pub command: String,
    /// True: the file is in the project folder but not in git, so a work copy does not have it.
    pub not_in_git: bool,
    /// All of this as one sentence for the owner.
    pub message: String,
}

/// The state of a project folder.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Folder {
    /// Why an agent cannot work on a copy of it, as one sentence. Null: it can.
    pub problem: Option<String>,
    /// The branch, or null for none.
    pub branch: Option<String>,
    /// The files with changes that are not committed. A work copy does not have them.
    pub uncommitted: u32,
    /// The same as one sentence. Null for 0.
    pub message: Option<String>,
    pub missing_lockfiles: Vec<MissingLockfile>,
}

pub struct WorkCheck;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WorkCheckParams {
    pub product: String,
    /// True: the repo of the stories of the project, not its first folder.
    #[serde(default)]
    pub stories: bool,
}

impl Method for WorkCheck {
    const NAME: &'static str = "work.check";
    const DESCRIPTION: &'static str = "Says what a work copy of a project would not have: the \
        changes that are not committed, and the lockfiles that are missing. Call it before a \
        story run. It changes nothing and runs no command of the project.";
    const ERRORS: &'static [ErrorKind] = &[ErrorKind::NotFound, ErrorKind::Unavailable];
    type Params = WorkCheckParams;
    type Result = Folder;
}
