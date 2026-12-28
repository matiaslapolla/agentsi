//! `registry.*`: the owner, the products and their folders.

use super::{Ctx, Router};
use agentsi_agency::Error as AgencyError;
use agentsi_agency::registry::{self, Registry};
use agentsi_agency::relink;
use agentsi_agency::{projects, roles};
use agentsi_proto::RpcError;
use agentsi_proto::core_api::Empty;
use agentsi_proto::events::{DataChanged, DataChangedParams};
use agentsi_proto::registry_api::{
    AddParams, AddResult, CandidatesResult, FolderParams, FolderState, OwnerChange, ProductChange,
    RegistryAdd, RegistryCandidates, RegistryFolder, RegistryGet, RegistryProduct, RegistryRelink,
    RegistryResult, RegistrySuggest, RegistryUpdate, RegistryUpdateParams, RelinkParams,
    SuggestResult, SuggestedFolder,
};
use agentsi_proto::rpc::ErrorKind;
use agentsi_store::{Store, folders, settings};
use rusqlite::Connection;
use std::path::Path;
use std::time::Duration;

/// The longest search for a folder that moved.
const SEARCH: Duration = Duration::from_secs(10);
/// The longest search for repos to add. The owner waits for this one.
const SUGGEST: Duration = Duration::from_secs(2);

pub fn register(r: Router) -> Router {
    r.add(RegistryGet, get)
        .add(RegistryUpdate, update)
        .add(RegistryCandidates, candidates)
        .add(RegistryRelink, relink)
        .add(RegistrySuggest, suggest)
        .add(RegistryAdd, add)
}

fn agency(e: AgencyError) -> RpcError {
    match e {
        AgencyError::NotFound(m) => RpcError::new(
            ErrorKind::NotFound,
            m,
            "Use registry.get for the products of the registry.",
        ),
        AgencyError::Unavailable(m) => unavailable(m),
    }
}

fn unavailable(m: String) -> RpcError {
    RpcError::new(ErrorKind::Unavailable, m, crate::state::NO_DATA_HINT)
}

fn invalid(m: impl Into<String>) -> RpcError {
    RpcError::new(
        ErrorKind::Invalid,
        m.into(),
        "Fix the fields and try again. Each other key of the registry stays.",
    )
}

fn join(e: tokio::task::JoinError) -> RpcError {
    RpcError::internal(e.to_string())
}

/// The registry with the state of each folder on the disk.
fn result(c: &Connection) -> agentsi_store::Result<RegistryResult> {
    let r = Registry::load(c)?;
    let mut products = Vec::new();
    for p in r.products {
        let folders = folders::of(c, &p.id)?
            .into_iter()
            .map(|f| {
                let path = f.absolute();
                RegistryFolder {
                    state: if path.is_dir() {
                        FolderState::Found
                    } else {
                        FolderState::NotFound
                    },
                    path: path.display().to_string(),
                    remote: f.remote,
                    root_commit: f.root_commit,
                }
            })
            .collect();
        products.push(RegistryProduct {
            id: p.id,
            name: p.name,
            paths: p.paths,
            status: p.status,
            folders,
        });
    }
    Ok(RegistryResult {
        owner: r.owner,
        products,
    })
}

fn internal(e: agentsi_store::Error) -> RpcError {
    RpcError::internal(e.to_string())
}

/// Runs `f` off the event loop with the store.
async fn blocking<T: Send + 'static>(
    ctx: &Ctx,
    f: impl FnOnce(&Store) -> Result<T, RpcError> + Send + 'static,
) -> Result<T, RpcError> {
    let core = ctx.core.clone();
    crate::blocking::spawn(move || f(&*core.store_or_create().map_err(|e| agency(e.into()))?))
        .await
        .map_err(join)?
}

async fn get(ctx: Ctx, _: Empty) -> Result<RegistryResult, RpcError> {
    blocking(&ctx, |store| store.read(result).map_err(internal)).await
}

/// A field that must hold text: trimmed, not empty.
fn text(field: &str, value: &Option<String>) -> Result<Option<String>, RpcError> {
    match value.as_deref().map(str::trim) {
        None => Ok(None),
        Some("") => Err(invalid(format!("{field} must not be empty."))),
        Some(t) => Ok(Some(t.to_string())),
    }
}

/// Checks the change before any write.
fn checked(
    p: RegistryUpdateParams,
) -> Result<(Option<OwnerChange>, Option<ProductChange>), RpcError> {
    if p.owner.is_none() && p.product.is_none() {
        return Err(invalid("Nothing to change. Send owner, product or both."));
    }
    let owner = match p.owner {
        None => None,
        Some(o) => Some(OwnerChange {
            name: text("owner.name", &o.name)?,
            language: text("owner.language", &o.language)?,
        }),
    };
    let product = match p.product {
        None => None,
        Some(c) => {
            if let Some(paths) = &c.paths {
                if paths.is_empty() {
                    return Err(invalid("A product keeps one path at least."));
                }
            }
            Some(ProductChange {
                name: text("product.name", &c.name)?,
                ..c
            })
        }
    };
    Ok((owner, product))
}

fn edit(
    c: &Connection,
    owner: &Option<OwnerChange>,
    product: &Option<ProductChange>,
) -> Result<RegistryResult, RpcError> {
    if let Some(o) = owner {
        for (key, value) in [("owner.name", &o.name), ("owner.language", &o.language)] {
            if let Some(v) = value {
                settings::put(c, key, Some(&v.as_str().into())).map_err(internal)?;
            }
        }
    }
    if let Some(p) = product {
        let known = Registry::load(c).map_err(internal)?;
        let had = &known.product(&p.id).map_err(agency)?.paths;
        // A folder that the product has can be away, and the others can still change.
        for path in p.paths.iter().flatten().filter(|p| !had.contains(p)) {
            let at = Path::new(path);
            if !at.is_absolute() || !at.is_dir() {
                return Err(invalid(format!(
                    "\"{path}\" is not an existing absolute folder."
                )));
            }
        }
        if let Some(name) = &p.name {
            registry::set_name(c, &p.id, name).map_err(internal)?;
        }
        if let Some(paths) = &p.paths {
            registry::set_paths(c, &p.id, paths).map_err(internal)?;
        }
    }
    result(c).map_err(internal)
}

/// Tells the clients that a product changed, and reads the fingerprint of a new folder.
fn changed(ctx: &Ctx, product: String) {
    ctx.core.publish::<DataChanged>(&DataChangedParams {
        product,
        kind: "product".into(),
    });
    ctx.core.git_watch.reload();
    ctx.core.read_fingerprints();
}

async fn update(ctx: Ctx, p: RegistryUpdateParams) -> Result<RegistryResult, RpcError> {
    let (owner, product) = checked(p)?;
    let id = product.as_ref().map(|c| c.id.clone());
    let owner_keys: Vec<String> = owner
        .iter()
        .flat_map(|o| {
            [
                o.name.as_ref().map(|_| "owner.name".to_string()),
                o.language.as_ref().map(|_| "owner.language".to_string()),
            ]
        })
        .flatten()
        .collect();
    let next = blocking(&ctx, move |store| {
        store
            .try_write(move |tx| edit(tx, &owner, &product))
            .map_err(internal)?
    })
    .await?;
    crate::settings::announce(&ctx.core, &owner_keys);
    if let Some(product) = id {
        changed(&ctx, product);
    }
    Ok(next)
}

async fn candidates(ctx: Ctx, p: FolderParams) -> Result<CandidatesResult, RpcError> {
    blocking(&ctx, move |store| {
        let (folder, taken) = store
            .read(|c| Ok((relink::folder(c, &p.product, p.position), relink::taken(c)?)))
            .map_err(internal)?;
        let (paths, complete) = relink::candidates(&folder.map_err(agency)?, &taken, SEARCH);
        Ok(CandidatesResult {
            paths: paths.iter().map(|p| p.display().to_string()).collect(),
            complete,
        })
    })
    .await
}

async fn relink(ctx: Ctx, p: RelinkParams) -> Result<RegistryResult, RpcError> {
    let product = p.product.clone();
    let next = blocking(&ctx, move |store| {
        let path = registry::normalize(Path::new(&p.path));
        if !path.is_absolute() || !path.is_dir() {
            return Err(invalid(format!(
                "\"{}\" is not an existing absolute folder.",
                p.path
            )));
        }
        let folder = store
            .read(|c| Ok(relink::folder(c, &p.product, p.position)))
            .map_err(internal)?
            .map_err(agency)?;
        let now = relink::fingerprint(&path);
        if let Some(why) = relink::refusal(&folder, &now) {
            return Err(invalid(why));
        }
        store
            .write(move |tx| {
                relink::relink(tx, &p.product, &folder, &path, &now)?;
                result(tx)
            })
            .map_err(internal)
    })
    .await?;
    changed(&ctx, product);
    Ok(next)
}

async fn suggest(ctx: Ctx, _: Empty) -> Result<SuggestResult, RpcError> {
    blocking(&ctx, |store| {
        let taken = store.read(relink::taken).map_err(internal)?;
        let Some(home) = projects::home() else {
            return Ok(SuggestResult {
                folders: Vec::new(),
                complete: true,
            });
        };
        let found = projects::suggest(&home, &taken, SUGGEST);
        let folder = |p: &std::path::PathBuf| SuggestedFolder {
            path: p.display().to_string(),
            name: p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
        };
        Ok(SuggestResult {
            folders: found.folders.iter().map(folder).collect(),
            complete: found.complete,
        })
    })
    .await
}

async fn add(ctx: Ctx, p: AddParams) -> Result<AddResult, RpcError> {
    let done = blocking(&ctx, move |store| {
        store
            .try_write(move |tx| projects::add(tx, Path::new(&p.path)))
            .map_err(internal)?
            .map_err(|e| match e {
                roles::Error::Invalid(m) => {
                    RpcError::new(ErrorKind::Invalid, m, "Choose an existing folder.")
                }
                roles::Error::Agency(e) => agency(e),
            })
    })
    .await?;
    changed(&ctx, done.product.clone());
    Ok(AddResult {
        product: done.product,
        added: done.new,
    })
}
