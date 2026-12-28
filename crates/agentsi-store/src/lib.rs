//! SQLite schema, migrations, stores.
//! Spec: `docs/specs/agentsi-desktop-data.md`. ADR 0006.

pub mod activity;
pub mod backup;
pub mod calls;
pub mod clear;
pub mod db;

pub mod error;
pub mod folders;
pub mod learning;
pub mod meeting;
pub mod paths;
pub mod permissions;
pub mod rank;
pub mod read;
pub mod reflection;
pub mod relocate;
pub mod schema;
pub mod search;
pub mod settings;
pub mod stories;
pub mod threads;
pub mod triggers;
pub mod upgrade;

pub use db::Store;
pub use error::{Error, Result};
