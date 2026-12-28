//! The definition of an agent, as the prompts of stories mode read it. The other
//! inputs of a prompt are in `prompt_inputs`.

use super::{Error, Result};
use crate::agents;
use crate::registry::Product;
use agentsi_proto::roles_api::RoleDef;
use rusqlite::Connection;

pub use crate::prompt_inputs::{brief_xml, compact_snapshot, memory_for_prompt, objective_ids};

/// The agent that answers to an id in the product.
pub fn role(c: &Connection, product: &str, agent: &str) -> Result<RoleDef> {
    agents::load(c, product, agent).map_err(|e| Error::invalid(e.to_string()))
}

/// The agents of the roster that may write the code of a story. One that does not resolve stays,
/// so its error shows where it runs.
pub fn workers(c: &Connection, product: &Product) -> Vec<String> {
    let may =
        |id: &&String| agents::load(c, &product.id, id).map_or(true, |def| def.access.is_work());
    product.roles.iter().filter(may).cloned().collect()
}
