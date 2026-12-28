//! The `search` namespace: the minutes, the stories and the tickets for the Search of the app.
//! `threads.search` finds the conversations and `files.find` the files, so each kind answers
//! alone and a slow one holds up no other. Spec: `docs/specs/redesign-u3-project.md`.

use crate::method::{Catalog, Method};
use crate::rpc::ErrorKind;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub fn register(c: &mut Catalog) {
    c.method::<SearchFind>();
}

/// The things of an answer when the request gives no limit, and the most.
pub const FOUND: u32 = 20;
pub const FOUND_MAX: u32 = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SearchKind {
    Minutes,
    Story,
    Ticket,
}

impl SearchKind {
    pub const ALL: [SearchKind; 3] = [SearchKind::Minutes, SearchKind::Story, SearchKind::Ticket];
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SearchFindParams {
    pub kind: SearchKind,
    /// Words. Each one must be in the thing, also as a part of a word. The case and the accents
    /// do not count.
    pub query: String,
    /// Null: all products that are not in the archive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product: Option<String>,
    /// 20 without it, at most 100.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SearchHit {
    pub product: String,
    pub id: String,
    pub title: String,
    /// The words around the first found one, when the title does not have them all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snippet: Option<String>,
    /// The last change. ISO 8601 UTC.
    pub at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SearchFindResult {
    /// The ones with an equal id first, then the found titles, then the others. Newest first.
    pub hits: Vec<SearchHit>,
}

pub struct SearchFind;

impl Method for SearchFind {
    const NAME: &'static str = "search.find";
    const DESCRIPTION: &'static str = "Finds minutes, stories or tickets by their words or their \
        id. What is in the archive is not there. It only reads.";
    const ERRORS: &'static [ErrorKind] = &[ErrorKind::Unavailable];
    type Params = SearchFindParams;
    type Result = SearchFindResult;
}
