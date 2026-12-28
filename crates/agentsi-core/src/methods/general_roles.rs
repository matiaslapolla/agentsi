//! `roles.roster` and `role.general.*`: the writes of the roles screen. Spec:
//! `docs/specs/agentsi-desktop-global-roles.md`. The logic is in
//! `agentsi-agency::roles::{general, picker}`. Each write sends `data.changed` of kind
//! `roles`: with the product for a roster or a promote, and with no product for a general
//! role, which every product can use.

use super::roles::{blocking, read, write};
use super::{Ctx, Router};
use agentsi_agency::agents;
use agentsi_agency::roles::general;
use agentsi_proto::RpcError;
use agentsi_proto::events::{DataChanged, DataChangedParams};
use agentsi_proto::roles_api::{
    GeneralCreate, GeneralDelete, GeneralDeleteParams, GeneralDeleteResult, GeneralEntry,
    GeneralList, GeneralListParams, GeneralListResult, GeneralPromote, GeneralPromoteParams,
    GeneralRole, GeneralUpdate, GeneralWriteResult, RolesRoster, RolesRosterParams,
    RolesRosterResult,
};

pub fn register(r: Router) -> Router {
    r.add(RolesRoster, roles_roster)
        .add(GeneralList, general_list)
        .add(GeneralCreate, general_create)
        .add(GeneralUpdate, general_update)
        .add(GeneralDelete, general_delete)
        .add(GeneralPromote, general_promote)
}

const KIND: &str = "roles";

fn changed(ctx: &Ctx, product: &str) {
    ctx.core.publish::<DataChanged>(&DataChangedParams {
        product: product.into(),
        kind: KIND.into(),
    });
}

async fn roles_roster(ctx: Ctx, p: RolesRosterParams) -> Result<RolesRosterResult, RpcError> {
    let done = blocking(&ctx, move |w| {
        let product = w.registry.product(&p.product)?.clone();
        let roster = p.roles.clone();
        let target = product.clone();
        write(&w.store, move |tx| {
            Ok(agents::roster::write(tx, &target.id, &roster)?)
        })?;
        Ok(RolesRosterResult {
            product: product.id,
            roster: p.roles,
        })
    })
    .await?;
    // A process holds the brief of its start, and the brief follows the roster.
    crate::threads::refresh(&ctx.core, Some(&done.product), None);
    changed(&ctx, &done.product);
    Ok(done)
}

async fn general_list(ctx: Ctx, _: GeneralListParams) -> Result<GeneralListResult, RpcError> {
    blocking(&ctx, |w| {
        let roles = read(&w.store, |c| {
            general::list(c)?
                .into_iter()
                .map(|role| {
                    let used_by = general::used_by(c, &w.registry.products, &role.id)?;
                    Ok(GeneralEntry { role, used_by })
                })
                .collect()
        })?;
        Ok(GeneralListResult {
            roles,
            builtin: agents::templates::IDS
                .iter()
                .map(|r| r.to_string())
                .collect(),
        })
    })
    .await
}

async fn general_create(ctx: Ctx, p: GeneralRole) -> Result<GeneralWriteResult, RpcError> {
    let done = blocking(&ctx, move |w| {
        let role = write(&w.store, move |tx| general::create(tx, &p))?;
        Ok(GeneralWriteResult { role })
    })
    .await?;
    changed(&ctx, "");
    Ok(done)
}

async fn general_update(ctx: Ctx, p: GeneralRole) -> Result<GeneralWriteResult, RpcError> {
    let done = blocking(&ctx, move |w| {
        let role = write(&w.store, move |tx| general::update(tx, &p))?;
        let users = read(&w.store, |c| {
            general::used_by(c, &w.registry.products, &role.id)
        })?;
        Ok((GeneralWriteResult { role }, users))
    })
    .await?;
    let (done, users) = done;
    // A process holds the roles of its start.
    for product in &users {
        crate::threads::refresh(&ctx.core, Some(product), None);
    }
    changed(&ctx, "");
    Ok(done)
}

async fn general_delete(ctx: Ctx, p: GeneralDeleteParams) -> Result<GeneralDeleteResult, RpcError> {
    let done = blocking(&ctx, move |w| {
        let (registry, id) = (w.registry, p.id.clone());
        write(&w.store, move |tx| general::delete(tx, &registry, &id))?;
        Ok(GeneralDeleteResult { id: p.id })
    })
    .await?;
    changed(&ctx, "");
    Ok(done)
}

async fn general_promote(
    ctx: Ctx,
    p: GeneralPromoteParams,
) -> Result<GeneralWriteResult, RpcError> {
    let product = p.product.clone();
    let done = blocking(&ctx, move |w| {
        let target = w.registry.product(&p.product)?.clone();
        let agent = p.agent.clone();
        let role = write(&w.store, move |tx| general::promote(tx, &target, &agent))?;
        Ok(GeneralWriteResult { role })
    })
    .await?;
    crate::threads::refresh(&ctx.core, Some(&product), None);
    changed(&ctx, &product);
    Ok(done)
}
