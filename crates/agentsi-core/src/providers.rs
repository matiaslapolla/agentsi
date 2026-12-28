//! What the core knows about the programs that run agents. A check starts the program and takes
//! seconds, so the core keeps the last state, and a run that fails changes it. Nothing here
//! polls.

use crate::state::{Core, lock};
use agentsi_agency::desk::auth::Auth;
use agentsi_agency::provider::{CODEX_TURN_TOKENS, Fault, FaultKind, Health, Provider, Providers};
use agentsi_proto::agents_api::{
    ModelView, ProviderId, ProviderState, ProviderStateKind, ProviderView,
};
use agentsi_proto::desk_session_api::AuthState;
use agentsi_proto::events::{DataChanged, DataChangedParams};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub struct Known {
    states: Mutex<HashMap<ProviderId, ProviderState>>,
    models: Mutex<HashMap<ProviderId, Vec<ModelView>>>,
}

impl Known {
    /// The last state. It asks nobody.
    pub fn state(&self, id: ProviderId) -> ProviderState {
        lock(&self.states)
            .get(&id)
            .cloned()
            .unwrap_or(ProviderState {
                kind: ProviderStateKind::Unknown,
                message: None,
                version: None,
                resets_at: None,
            })
    }
}

fn state_of(id: ProviderId, fault: &Fault) -> Option<ProviderState> {
    let name = id.label();
    let (kind, message) = match fault.kind {
        FaultKind::Missing => (
            ProviderStateKind::Missing,
            format!("{name} is not installed on this machine. Install it, then check again."),
        ),
        FaultKind::SignedOut => (
            ProviderStateKind::SignedOut,
            format!("{name} is not signed in. Sign in to it, then check again."),
        ),
        FaultKind::Outdated => (
            ProviderStateKind::Outdated,
            format!("{} Update it, then check again.", fault.message),
        ),
        FaultKind::UsageLimit => (ProviderStateKind::UsageLimit, fault.message.clone()),
        FaultKind::Unsafe | FaultKind::Protocol | FaultKind::Failed => {
            (ProviderStateKind::Failed, fault.message.clone())
        }
        // These say something about one run, not about the program.
        FaultKind::SpendLimit
        | FaultKind::SessionLost
        | FaultKind::Busy
        | FaultKind::Unsupported
        | FaultKind::Crashed => return None,
    };
    Some(ProviderState {
        kind,
        message: Some(message),
        version: None,
        resets_at: fault.resets_at,
    })
}

/// Keeps a state, and tells the clients when it changed.
fn keep(core: &Core, id: ProviderId, state: ProviderState) {
    let old = lock(&core.providers.states).insert(id, state.clone());
    if old.as_ref() != Some(&state) {
        core.publish::<DataChanged>(&DataChangedParams {
            product: String::new(),
            kind: "providers".into(),
        });
    }
}

/// A run ended with `fault`. Only a fault of the program itself changes the state.
pub fn failed(core: &Core, id: ProviderId, fault: &Fault) {
    // The text of one run says little about the program.
    if !matches!(fault.kind, FaultKind::Failed | FaultKind::Protocol)
        && let Some(state) = state_of(id, fault)
    {
        keep(core, id, state);
    }
}

/// A run ended well, so a limit or a login that failed before is over.
pub fn worked(core: &Core, id: ProviderId) {
    let known = core.providers.state(id);
    if !matches!(
        known.kind,
        ProviderStateKind::Ready | ProviderStateKind::Unknown | ProviderStateKind::Outdated
    ) {
        keep(
            core,
            id,
            ProviderState {
                kind: ProviderStateKind::Ready,
                message: None,
                version: known.version,
                resets_at: None,
            },
        );
    }
}

/// The programs, with the state here in step with how each run of them ends.
pub fn watched(core: &Arc<Core>) -> Providers {
    let core = core.clone();
    Providers {
        seen: Some(Arc::new(move |id, fault| match fault {
            Some(fault) => failed(&core, id, fault),
            None => worked(&core, id),
        })),
        ..Providers::default()
    }
}

/// The result of the login check of the desk.
pub fn claude_auth(core: &Core, auth: &Auth) {
    let kind = match auth.state {
        AuthState::Ready => return worked(core, ProviderId::Claude),
        AuthState::Missing => FaultKind::Missing,
        AuthState::SignedOut | AuthState::NotRead => FaultKind::SignedOut,
        AuthState::Unknown => return,
    };
    failed(core, ProviderId::Claude, &Fault::new(kind, ""));
}

/// Asks the program for its state, unless a check found it ready and `recheck` is false.
/// It blocks for seconds.
pub fn check(core: &Core, id: ProviderId, recheck: bool) -> ProviderState {
    let known = core.providers.state(id);
    if known.kind == ProviderStateKind::Ready && !recheck {
        return known;
    }
    let state = match Providers::default().get(id).health() {
        Health::Ready { version } => ProviderState {
            kind: ProviderStateKind::Ready,
            message: None,
            version: Some(version),
            resets_at: None,
        },
        Health::Fault(fault) => state_of(id, &fault).unwrap_or(ProviderState {
            kind: ProviderStateKind::Failed,
            message: Some(fault.message),
            version: None,
            resets_at: None,
        }),
    };
    keep(core, id, state.clone());
    state
}

/// The state and the models of each provider, asked at the same time. It blocks for seconds.
pub fn all(core: &Core, recheck: bool) -> Vec<ProviderView> {
    std::thread::scope(|scope| {
        let views: Vec<_> = ProviderId::ALL
            .into_iter()
            .map(|id| scope.spawn(move || view(core, id, recheck)))
            .collect();
        views
            .into_iter()
            .map(|v| v.join().expect("a provider check does not panic"))
            .collect()
    })
}

fn view(core: &Core, id: ProviderId, recheck: bool) -> ProviderView {
    let known = core.providers.state(id);
    let state = if known.kind == ProviderStateKind::Unknown || recheck {
        check(core, id, true)
    } else {
        known
    };
    let stored = lock(&core.providers.models).get(&id).cloned();
    let models = match stored.filter(|_| !recheck) {
        Some(models) => models,
        None => {
            let providers = Providers::default();
            let models = models(providers.get(id));
            if !models.is_empty() {
                lock(&core.providers.models).insert(id, models.clone());
            }
            models
        }
    };
    ProviderView {
        provider: id.into(),
        state,
        models,
        turn_tokens: (!id.is_claude()).then_some(CODEX_TURN_TOKENS),
    }
}

fn models(provider: &dyn Provider) -> Vec<ModelView> {
    // Without the program there is nothing to choose.
    if provider.installed().is_err() {
        return Vec::new();
    }
    provider
        .models()
        .unwrap_or_default()
        .into_iter()
        .map(|m| ModelView {
            id: m.id,
            name: m.name,
            description: m.description,
            efforts: m.efforts,
            default: m.default,
        })
        .collect()
}
