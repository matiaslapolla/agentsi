//! The calls of the present Roles screen, of the setup and of `agentsi reset`, on top of the
//! agents: `apply` writes a stage, `reset` takes an agent of a project away, and `general` has
//! the agents for all projects. Their words stay the ones of before 0.3.0: a "global role" is an
//! agent for all projects, and an "overlay" is an agent of one project.

pub mod apply;
pub mod brief;
pub mod general;
pub mod reset;

use crate::agents;
use crate::error::Error as AgencyError;
use agentsi_proto::roles_api::RosterEntry;
use rusqlite::Connection;

/// Why a roles operation failed. `Invalid` is a message for the user: a bad
/// stage, an unknown agent or a bad option.
#[derive(Debug)]
pub enum Error {
    Invalid(String),
    Agency(AgencyError),
}

pub type Result<T> = std::result::Result<T, Error>;

impl From<AgencyError> for Error {
    fn from(e: AgencyError) -> Error {
        Error::Agency(e)
    }
}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Error {
        Error::Agency(e.into())
    }
}

impl From<agentsi_store::Error> for Error {
    fn from(e: agentsi_store::Error) -> Error {
        Error::Agency(e.into())
    }
}

impl From<agents::Error> for Error {
    fn from(e: agents::Error) -> Error {
        match e {
            agents::Error::Invalid(m) | agents::Error::Conflict(m) => Error::Invalid(m),
            agents::Error::NotFound(m) => Error::Agency(AgencyError::NotFound(m)),
            agents::Error::Agency(e) => Error::Agency(e),
        }
    }
}

pub(crate) fn invalid<T>(text: impl Into<String>) -> Result<T> {
    Err(Error::Invalid(text.into()))
}

/// The ids of the global roles, which are the agents for all projects.
pub fn globals(c: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut ids = overlays(c, agents::ALL)?;
    ids.sort_by(|a, b| agents::templates::rank(a).cmp(&agents::templates::rank(b)));
    Ok(ids)
}

/// The ids of the agents that a project has of its own, sorted.
pub fn overlays(c: &Connection, product: &str) -> rusqlite::Result<Vec<String>> {
    Ok(agents::of(c, product)?
        .into_iter()
        .filter(|a| a.archived_at.is_none())
        .map(|a| a.id)
        .collect())
}

/// One entry for each agent of the roster. An agent that does not resolve carries its error.
pub fn describe_roster(c: &Connection, product: &str, roster: &[String]) -> Vec<RosterEntry> {
    roster
        .iter()
        .map(|id| match agents::load(c, product, id) {
            Ok(def) => RosterEntry {
                id: id.clone(),
                role: Some(def.role),
                source: Some(def.source),
                model: Some(def.model),
                effort: def.effort,
                error: None,
            },
            Err(e) => RosterEntry {
                id: id.clone(),
                role: None,
                source: None,
                model: None,
                effort: None,
                error: Some(e.to_string()),
            },
        })
        .collect()
}
