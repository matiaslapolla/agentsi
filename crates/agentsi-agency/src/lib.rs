//! The agency: a port of `packages/core` of the TypeScript code, on the SQLite
//! store of `agentsi-store`. U16 ports the registry, `whoami`, `status`,
//! `snapshot` and `audit`. Each function takes the connection that it reads
//! from and the registry, so a test can run it on a fixed database.

pub mod activity;
pub mod agents;
pub mod archive;
pub mod audit;
pub mod call;
pub mod clock;
pub mod compose;
pub mod desk;
pub mod error;
pub mod files;
pub mod find;
pub mod git_env;
pub mod gitpanel;
pub mod import;
pub mod knowledge;
pub mod local_sessions;
pub mod lockfiles;
pub mod marks;
pub mod meeting;
pub mod permit;
pub mod projects;
pub mod prompt_inputs;
pub mod provider;
pub mod reflect;
pub mod registry;
pub mod relink;
pub mod roles;
pub mod roster;
pub mod sandbox;
pub mod setup;
pub mod snapshot;
pub mod status;
pub mod story;
pub mod tickets;
pub mod triggers;
pub mod worktrees;

pub use error::{Error, Result};
