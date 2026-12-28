//! The login that an agent needs, before a process starts.

use crate::providers;
use crate::state::{Core, lock};
use agentsi_agency::desk::auth::{self, AUTH_TIMEOUT, Auth};
use agentsi_proto::agents_api::{ProviderId, ProviderState, ProviderStateKind};
use agentsi_proto::desk_session_api::AuthState;
use agentsi_proto::path;

/// Runs `claude auth status --json`, keeps the result and gives it.
pub fn check(core: &Core) -> Auth {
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

/// The state of a provider, with the words of the front desk.
fn auth_of(state: &ProviderState) -> Auth {
    let auth = match state.kind {
        ProviderStateKind::Ready => AuthState::Ready,
        ProviderStateKind::Missing => AuthState::Missing,
        ProviderStateKind::SignedOut => AuthState::SignedOut,
        _ => AuthState::Unknown,
    };
    Auth {
        state: auth,
        message: state.message.clone(),
    }
}

/// The login of `provider`. `recheck` asks the program again. No answer of one provider ever
/// stands for the other one.
pub fn state(core: &Core, provider: ProviderId, recheck: bool) -> Auth {
    match provider {
        ProviderId::Claude => {
            // A `match` on the locked value would hold the lock through the check.
            let known = lock(&core.threads.auth).clone();
            match known.filter(|_| !recheck) {
                Some(known) => known,
                None => check(core),
            }
        }
        other => {
            let known = core.providers.state(other);
            auth_of(&if known.kind == ProviderStateKind::Unknown || recheck {
                providers::check(core, other, true)
            } else {
                known
            })
        }
    }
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
