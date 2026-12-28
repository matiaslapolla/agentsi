//! `search.find`: the minutes, the stories and the tickets. The logic is in `agentsi-agency::find`.

use super::{Ctx, Router};
use crate::threads::{open_store, rpc_store};
use agentsi_agency::find;
use agentsi_proto::RpcError;
use agentsi_proto::search_api::{FOUND, FOUND_MAX, SearchFind, SearchFindParams, SearchFindResult};

pub fn register(r: Router) -> Router {
    r.add(SearchFind, search)
}

async fn search(ctx: Ctx, p: SearchFindParams) -> Result<SearchFindResult, RpcError> {
    crate::blocking::spawn(move || {
        let limit = p.limit.unwrap_or(FOUND).clamp(1, FOUND_MAX) as usize;
        let hits = open_store(&ctx.core)?
            .read(|c| find::find(c, p.kind, &p.query, p.product.as_deref(), limit))
            .map_err(rpc_store)?;
        Ok(SearchFindResult { hits })
    })
    .await
    .map_err(|e| RpcError::internal(e.to_string()))?
}
