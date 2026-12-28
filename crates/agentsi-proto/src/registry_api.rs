//! The `registry` namespace: the owner, the products and their folders. The data is in
//! `agentsi.db`. A folder that moved is found again with `registry.candidates`, and
//! `registry.relink` gives it to the product. Nothing relinks a folder alone. A new product needs
//! one folder: `registry.suggest` finds repos, and `registry.add` takes any folder.

use crate::agency_api::Owner;
use crate::method::{Catalog, Method};
use crate::rpc::ErrorKind;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub fn register(c: &mut Catalog) {
    c.method::<RegistryGet>()
        .method::<RegistryUpdate>()
        .method::<RegistryCandidates>()
        .method::<RegistryRelink>()
        .method::<RegistrySuggest>()
        .method::<RegistryAdd>();
}

/// A product of the registry. The roster and the stories block have their own methods.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RegistryProduct {
    pub id: String,
    pub name: String,
    /// Absolute folders. The first one is the main folder.
    pub paths: Vec<String>,
    pub status: String,
    /// The state of each folder of `paths`, in the same order.
    #[serde(default)]
    pub folders: Vec<RegistryFolder>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RegistryFolder {
    /// The absolute folder.
    pub path: String,
    pub state: FolderState,
    /// The git remote `origin`, with no user and no password.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<String>,
    /// The first commit of the repo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_commit: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FolderState {
    Found,
    /// There is no folder at the path: the repo moved, or its disk is not connected.
    NotFound,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RegistryResult {
    /// The owner block with its defaults.
    pub owner: Owner,
    /// The products in registry order.
    pub products: Vec<RegistryProduct>,
}

pub struct RegistryGet;

impl Method for RegistryGet {
    const NAME: &'static str = "registry.get";
    const DESCRIPTION: &'static str =
        "Gives the owner, and the products with the state of each folder. It only reads.";
    const ERRORS: &'static [ErrorKind] = &[ErrorKind::Unavailable];
    type Params = crate::core_api::Empty;
    type Result = RegistryResult;
}

/// The owner fields to change. An absent field stays.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OwnerChange {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
}

/// The product fields to change. An absent field stays.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProductChange {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Existing absolute folders, one at least.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paths: Option<Vec<String>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RegistryUpdateParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<OwnerChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product: Option<ProductChange>,
}

pub struct RegistryUpdate;

impl Method for RegistryUpdate {
    const NAME: &'static str = "registry.update";
    const DESCRIPTION: &'static str = "Changes the owner, or the name and the folders of \
        one product, in one step. A product change sends `data.changed` of kind `product`.";
    const ERRORS: &'static [ErrorKind] = &[
        ErrorKind::NotFound,
        ErrorKind::Invalid,
        ErrorKind::Unavailable,
    ];
    type Params = RegistryUpdateParams;
    type Result = RegistryResult;
}

/// One folder of a product: its id, and the place in `paths`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FolderParams {
    pub product: String,
    /// The place of the folder in `paths`. The default is the first one.
    #[serde(default)]
    pub position: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CandidatesResult {
    /// The absolute folders of the repos that match, the nearest to the old place first.
    pub paths: Vec<String>,
    /// False when the search stopped at its limit of time, so a match can be missing.
    pub complete: bool,
}

pub struct RegistryCandidates;

impl Method for RegistryCandidates {
    const NAME: &'static str = "registry.candidates";
    const DESCRIPTION: &'static str = "Searches the home folder for a repo with the same git \
        remote and the same first commit as a folder of a product. A folder that a product \
        has is not in the list. It only reads, and it can take some seconds. A folder with no \
        fingerprint has no candidates: the owner picks its new place.";
    const ERRORS: &'static [ErrorKind] = &[ErrorKind::NotFound, ErrorKind::Unavailable];
    type Params = FolderParams;
    type Result = CandidatesResult;
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RelinkParams {
    pub product: String,
    /// The place of the folder in `paths`. The default is the first one.
    #[serde(default)]
    pub position: u32,
    /// The new place: an existing absolute folder.
    pub path: String,
}

pub struct RegistryRelink;

impl Method for RegistryRelink {
    const NAME: &'static str = "registry.relink";
    const DESCRIPTION: &'static str = "Gives a folder of a product its new place. A repo with \
        another first commit or another remote is `invalid`: `registry.update` sets a different \
        repo. It sends `data.changed` of kind `product`.";
    const ERRORS: &'static [ErrorKind] = &[
        ErrorKind::NotFound,
        ErrorKind::Invalid,
        ErrorKind::Unavailable,
    ];
    type Params = RelinkParams;
    type Result = RegistryResult;
}

/// A repo that no product has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SuggestedFolder {
    /// The absolute folder.
    pub path: String,
    /// The name of the folder.
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SuggestResult {
    /// The repo that changed last comes first. At most 50.
    pub folders: Vec<SuggestedFolder>,
    /// False when the search stopped at a limit, so a repo can be missing.
    pub complete: bool,
}

pub struct RegistrySuggest;

impl Method for RegistrySuggest {
    const NAME: &'static str = "registry.suggest";
    const DESCRIPTION: &'static str = "Finds the git repos in the usual places of the home folder \
        that no product has. It looks at most 3 folders deep and 2 seconds long, follows no link \
        below a place and starts no program. It only reads.";
    const ERRORS: &'static [ErrorKind] = &[ErrorKind::Unavailable];
    type Params = crate::core_api::Empty;
    type Result = SuggestResult;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AddParams {
    /// An existing absolute folder. It does not need to be a repo.
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AddResult {
    /// The id of the product of the folder.
    pub product: String,
    /// False: a product had the folder already. It comes out of the archive when it was there.
    pub added: bool,
}

pub struct RegistryAdd;

impl Method for RegistryAdd {
    const NAME: &'static str = "registry.add";
    const DESCRIPTION: &'static str = "Makes a product from one folder, with the agents pm, dev \
        and qa and with no brief. It writes nothing in the folder. It sends `data.changed` of \
        kind `product`.";
    const ERRORS: &'static [ErrorKind] = &[ErrorKind::Invalid, ErrorKind::Unavailable];
    type Params = AddParams;
    type Result = AddResult;
}
