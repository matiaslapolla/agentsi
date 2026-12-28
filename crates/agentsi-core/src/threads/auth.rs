//! The login that an agent needs, before a process starts.

use crate::providers;
use crate::state::{Core, lock};
use agentsi_agency::desk::auth::{self, AUTH_TIMEOUT, Auth, AuthState};
use agentsi_proto::agents_api::{ProviderId, ProviderStateKind};
use agentsi_proto::path;

/// Runs `claude auth status --json`, keeps the result and gives it.
pub(super) fn check(core: &Core) -> Auth {
    let result = match path::claude() {
        Ok(program) => auth::check(&program.to_string_lossy(), AUTH_TIMEOUT),
        Err(message) => Auth {
            state: AuthState::Missing,
            message: Some(message),
        },
    };
    keep(core, result.clone());
    result
}

pub(super) fn keep(core: &Core, result: Auth) {
    providers::claude_auth(core, &result);
    *lock(&core.threads.auth) = Some(result);
}

/// The login must be `ready`. A state that is not `ready` is checked again first. The error is
/// what the owner must do.
pub(super) fn require(core: &Core, provider: ProviderId) -> Result<(), String> {
    if provider.is_claude() {
        let known = lock(&core.threads.auth).clone();
        let result = match known {
            Some(a) if a.state == AuthState::Ready => a,
            _ => check(core),
        };
        return match result.state {
            AuthState::Ready => Ok(()),
            _ => Err(result
                .message
                .unwrap_or_else(|| "The login of Claude Code is not usable.".into())),
        };
    }
    let state = providers::check(core, provider, false);
    match state.kind {
        ProviderStateKind::Ready => Ok(()),
        _ => Err(state
            .message
            .unwrap_or_else(|| format!("{} cannot run now.", provider.label()))),
    }
}
