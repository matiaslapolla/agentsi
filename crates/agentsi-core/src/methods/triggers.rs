//! `triggers.*`: what the owner turns on, the limits, a try and the results. The runs are in
//! [`crate::triggers`].

use super::{Ctx, Router};
use crate::state::Core;
use crate::triggers::{self, Refusal};
use agentsi_agency::agents::{self, Agent};
use agentsi_agency::clock;
use agentsi_agency::registry::Registry;
use agentsi_agency::triggers::clock::{System, next_slot};
use agentsi_agency::triggers::{self as rules};
use agentsi_proto::RpcError;
use agentsi_proto::agents_api::Trigger;
use agentsi_proto::events::{DataChanged, DataChangedParams};
use agentsi_proto::rpc::ErrorKind;
use agentsi_proto::triggers_api::{
    AgentStateKind, AgentTriggerState, AgentTriggers, Mark, RUNS_MAX, Reason, RunState,
    TriggerLimits, TriggerRun, TriggerView, TriggersLimitsParams, TriggersLimitsSet, TriggersList,
    TriggersListParams, TriggersListResult, TriggersMark, TriggersMarkParams, TriggersNeedsYou,
    TriggersRunRef, TriggersRuns, TriggersRunsParams, TriggersRunsResult, TriggersSet,
    TriggersSetParams, TriggersStop, TriggersSwitch, TriggersSwitchParams, TriggersSwitchResult,
    TriggersTry, TriggersTryParams,
};
use agentsi_store::Store;
use agentsi_store::triggers as store;
use rusqlite::Connection;
use serde_json::Value;
use std::sync::Arc;

pub fn register(r: Router) -> Router {
    r.add(TriggersList, list)
        .add(TriggersSet, set)
        .add(TriggersSwitch, switch)
        .add(TriggersLimitsSet, set_limits)
        .add(TriggersTry, try_once)
        .add(TriggersStop, stop)
        .add(TriggersRuns, runs)
        .add(TriggersNeedsYou, needs_you)
        .add(TriggersMark, mark)
}

fn internal(e: impl std::fmt::Display) -> RpcError {
    RpcError::internal(e.to_string())
}

fn unavailable(e: impl std::fmt::Display) -> RpcError {
    RpcError::new(
        ErrorKind::Unavailable,
        e.to_string(),
        crate::state::NO_DATA_HINT,
    )
}

fn invalid(text: impl Into<String>) -> RpcError {
    RpcError::new(ErrorKind::Invalid, text.into(), "Nothing was saved.")
}

fn not_found(text: impl Into<String>) -> RpcError {
    RpcError::new(
        ErrorKind::NotFound,
        text.into(),
        "Use triggers.list and agents.list.",
    )
}

/// Runs `f` off the event loop, with the store.
async fn work<T: Send + 'static>(
    ctx: &Ctx,
    f: impl FnOnce(&Arc<Core>, &Store) -> Result<T, RpcError> + Send + 'static,
) -> Result<T, RpcError> {
    let core = ctx.core.clone();
    crate::blocking::spawn(move || {
        let store = core.store_or_create().map_err(unavailable)?;
        f(&core, &store)
    })
    .await
    .map_err(internal)?
}

/// The project and the agent that it names with this id.
fn agent_in(
    c: &Connection,
    product: &str,
    id: &str,
) -> Result<Result<Agent, RpcError>, agentsi_store::Error> {
    let registry = match Registry::load(c) {
        Ok(r) => r,
        Err(e) => return Ok(Err(unavailable(e))),
    };
    if registry.product(product).is_err() {
        return Ok(Err(not_found(format!("There is no project {product}."))));
    }
    Ok(agents::resolve(c, product, id).map_err(|e| not_found(e.to_string())))
}

fn resolve(store: &Store, product: &str, id: &str) -> Result<Agent, RpcError> {
    store.read(|c| agent_in(c, product, id)).map_err(internal)?
}

fn agent_view(
    core: &Core,
    c: &Connection,
    product: &str,
    agent: &Agent,
) -> agentsi_store::Result<AgentTriggers> {
    let enabled = rules::enabled(c)?;
    let on: Vec<String> = store::on(c)?
        .into_iter()
        .filter(|r| r.product == product && r.agent == agent.id && r.agent_product == agent.product)
        .map(|r| r.trigger)
        .collect();
    let now = clock::now_ms();
    let views: Vec<TriggerView> = agent
        .content
        .triggers
        .iter()
        .map(|t| {
            let is_on = on.contains(&rules::text_of(t));
            let next_at = match t {
                Trigger::Schedule { days, at } if is_on && enabled => {
                    next_slot(&System, days, at, now).map(|s| clock::iso(s.ms))
                }
                _ => None,
            };
            TriggerView {
                trigger: t.clone(),
                text: rules::words(t),
                on: is_on,
                next_at,
            }
        })
        .collect();
    let limits = triggers::limits_of(c, agent)?;
    let starts = triggers::starts_today(c, agent)?;
    let pending = store::pending(c)?
        .iter()
        .any(|e| e.product == product && e.agent == agent.id);
    let any_on = views.iter().any(|v| v.on);
    let usage = triggers::usage_limit(core, agent.content.provider);
    let state = |kind, message: String| AgentTriggerState { kind, message };
    let state = if core.triggers.running(product, &agent.id) {
        state(AgentStateKind::Running, "It runs now.".into())
    } else if !any_on {
        state(AgentStateKind::Off, "No trigger is on.".into())
    } else if !enabled {
        state(AgentStateKind::Paused, "All triggers are off.".into())
    } else if starts >= limits.starts_a_day {
        state(
            AgentStateKind::DailyLimit,
            triggers::daily_limit_message(limits.starts_a_day),
        )
    } else if let Some(why) = usage {
        state(AgentStateKind::UsageLimit, why)
    } else if pending {
        state(AgentStateKind::Starting, "It starts in a moment.".into())
    } else {
        state(AgentStateKind::Waiting, "It waits for its trigger.".into())
    };
    let last_run = store::runs(c, Some(product), Some(&agent.id), 1)?
        .pop()
        .map(triggers::view);
    Ok(AgentTriggers {
        product: product.into(),
        agent: agent.id.clone(),
        name: agent.content.name.clone(),
        provider: agent.content.provider.into(),
        triggers: views,
        limits,
        starts_today: starts,
        state,
        note: rules::note_of(c, product, &agent.id)?,
        last_run,
    })
}

fn listed(
    core: &Core,
    store: &Store,
    product: Option<&str>,
) -> Result<TriggersListResult, RpcError> {
    let registry = store.read(Registry::load).map_err(unavailable)?;
    if let Some(p) = product
        && registry.product(p).is_err()
    {
        return Err(not_found(format!("There is no project {p}.")));
    }
    store
        .read(|c| {
            let all = match agents::all(c) {
                Ok(all) => all,
                Err(e) => return Err(e.into()),
            };
            let mut found = Vec::new();
            for p in &registry.products {
                if product.is_some_and(|only| only != p.id) {
                    continue;
                }
                let mut seen: Vec<&str> = Vec::new();
                // The agent of a project comes first, and hides the one for all.
                let mut here: Vec<&Agent> = all
                    .iter()
                    .filter(|a| a.archived_at.is_none() && (a.product == p.id || a.is_shared()))
                    .collect();
                here.sort_by_key(|a| (a.is_shared(), a.id.clone()));
                for agent in here {
                    if seen.contains(&agent.id.as_str()) {
                        continue;
                    }
                    seen.push(&agent.id);
                    if !agent.content.triggers.is_empty() {
                        found.push(agent_view(core, c, &p.id, agent)?);
                    }
                }
            }
            found.sort_by(|a, b| (&a.product, &a.agent).cmp(&(&b.product, &b.agent)));
            Ok(TriggersListResult {
                enabled: rules::enabled(c)?,
                agents: found,
            })
        })
        .map_err(internal)
}

fn changed(core: &Core, product: &str) {
    triggers::refresh(core);
    core.publish::<DataChanged>(&DataChangedParams {
        product: product.into(),
        kind: "triggers".into(),
    });
}

async fn list(ctx: Ctx, p: TriggersListParams) -> Result<TriggersListResult, RpcError> {
    work(&ctx, move |core, store| {
        listed(core, store, p.product.as_deref())
    })
    .await
}

async fn set(ctx: Ctx, p: TriggersSetParams) -> Result<TriggersListResult, RpcError> {
    work(&ctx, move |core, store| {
        let agent = resolve(store, &p.product, &p.agent)?;
        let chosen: Vec<String> = agent
            .content
            .triggers
            .iter()
            .filter(|t| p.trigger.as_ref().is_none_or(|only| only == *t))
            .map(rules::text_of)
            .collect();
        if p.on && chosen.is_empty() {
            return Err(invalid(format!(
                "{} has no such trigger. Add it to the agent first.",
                agent.content.name
            )));
        }
        let (product, id, of) = (p.product.clone(), agent.id.clone(), agent.product.clone());
        let (on, one) = (p.on, p.trigger.as_ref().map(rules::text_of));
        store
            .write(move |tx| {
                // Heads that nothing watches are old: a trigger must not start on them.
                rules::prune(tx)?;
                if !on {
                    store::turn_off(tx, &product, &id, one.as_deref())?;
                    return rules::prune(tx);
                }
                for trigger in chosen {
                    store::turn_on(
                        tx,
                        &store::On {
                            product: product.clone(),
                            agent: id.clone(),
                            trigger,
                            agent_product: of.clone(),
                            since_ms: clock::now_ms(),
                        },
                    )?;
                }
                // The note of before is about another choice.
                rules::note(tx, &product, &id, None)
            })
            .map_err(internal)?;
        triggers::baseline(core);
        changed(core, &p.product);
        listed(core, store, Some(&p.product))
    })
    .await
}

async fn switch(ctx: Ctx, p: TriggersSwitchParams) -> Result<TriggersSwitchResult, RpcError> {
    work(&ctx, move |core, store| {
        let was = store.read(rules::enabled).map_err(internal)?;
        let Some(on) = p.on.filter(|on| *on != was) else {
            return Ok(TriggersSwitchResult { on: was });
        };
        store
            .write(move |tx| {
                store::set_state(tx, "", "enabled", (!on).then_some("off"))?;
                // Nothing from the pause starts a run.
                store::drop_pending(tx)?;
                if on {
                    store::restart(tx, clock::now_ms())?;
                }
                Ok(())
            })
            .map_err(internal)?;
        if !on {
            core.triggers.end_started();
        }
        triggers::baseline(core);
        changed(core, "");
        Ok(TriggersSwitchResult { on })
    })
    .await
}

async fn set_limits(ctx: Ctx, p: TriggersLimitsParams) -> Result<TriggerLimits, RpcError> {
    work(&ctx, move |core, store| {
        let agent = resolve(store, &p.product, &p.agent)?;
        if p.starts_a_day.is_some_and(|n| n > 100) {
            return Err(invalid("The starts a day must be from 0 to 100."));
        }
        if p.usd.is_some_and(|n| !(0.01..=20.0).contains(&n)) {
            return Err(invalid("The cost limit must be from 0.01 to 20 USD."));
        }
        if p.tokens
            .is_some_and(|n| !(20_000..=10_000_000).contains(&n))
        {
            return Err(invalid("The token limit must be from 20000 to 10000000."));
        }
        if p.minutes.is_some_and(|n| !(1..=60).contains(&n)) {
            return Err(invalid("The time limit must be from 1 to 60 minutes."));
        }
        let a = agent.clone();
        let limits = store
            .write(move |tx| {
                let old = store::limits(tx, &a.product, &a.id)?;
                let new = store::Limits {
                    starts: p.starts_a_day.or(old.starts),
                    usd: p.usd.or(old.usd),
                    tokens: p.tokens.or(old.tokens),
                    minutes: p.minutes.or(old.minutes),
                };
                store::set_limits(tx, &a.product, &a.id, &new)?;
                triggers::limits_of(tx, &a)
            })
            .map_err(internal)?;
        changed(core, &agent.product);
        Ok(limits)
    })
    .await
}

async fn try_once(ctx: Ctx, p: TriggersTryParams) -> Result<TriggerRun, RpcError> {
    work(&ctx, move |core, store| {
        let agent = resolve(store, &p.product, &p.agent)?;
        let reason = Reason::Try {
            text: "You tried it".into(),
        };
        let reasons = vec![(reason, Value::Null)];
        let job = triggers::begin(core, store, &p.product, &agent, reasons, true).map_err(|r| {
            let (kind, hint) = match r {
                Refusal::Busy => (ErrorKind::Conflict, "Wait for its end, or stop it."),
                Refusal::Limit(_) => (ErrorKind::Conflict, "triggers.limits changes the limit."),
                Refusal::Unavailable(_) => (ErrorKind::Unavailable, crate::state::NO_DATA_HINT),
            };
            RpcError::new(kind, r.to_string(), hint)
        })?;
        triggers::execute(core, job).ok_or_else(|| internal("the run was not kept"))
    })
    .await
}

fn run_of(store: &Store, id: i64) -> Result<TriggerRun, RpcError> {
    store
        .read(|c| store::run(c, id))
        .map_err(internal)?
        .map(triggers::view)
        .ok_or_else(|| not_found(format!("There is no run {id}.")))
}

async fn stop(ctx: Ctx, p: TriggersRunRef) -> Result<TriggerRun, RpcError> {
    work(&ctx, move |core, store| {
        let run = run_of(store, p.id)?;
        if !core.triggers.stop(p.id) {
            return Err(RpcError::new(
                ErrorKind::Conflict,
                "This run ended already.",
                "Use triggers.runs.",
            ));
        }
        Ok(run)
    })
    .await
}

async fn runs(ctx: Ctx, p: TriggersRunsParams) -> Result<TriggersRunsResult, RpcError> {
    work(&ctx, move |_, store| {
        let limit = p.limit.unwrap_or(20).clamp(1, RUNS_MAX);
        let runs = store
            .read(|c| store::runs(c, p.product.as_deref(), p.agent.as_deref(), limit))
            .map_err(internal)?;
        Ok(TriggersRunsResult {
            runs: runs.into_iter().map(triggers::view).collect(),
        })
    })
    .await
}

async fn needs_you(ctx: Ctx, p: TriggersListParams) -> Result<TriggersRunsResult, RpcError> {
    work(&ctx, move |_, store| {
        let runs = store
            .read(|c| store::needs_you(c, p.product.as_deref()))
            .map_err(internal)?;
        Ok(TriggersRunsResult {
            runs: runs.into_iter().map(triggers::view).collect(),
        })
    })
    .await
}

async fn mark(ctx: Ctx, p: TriggersMarkParams) -> Result<TriggerRun, RpcError> {
    work(&ctx, move |core, store| {
        let run = run_of(store, p.id)?;
        if run.state == RunState::Running {
            return Err(invalid("This run still runs."));
        }
        if p.mark != Mark::Seen && run.state != RunState::Done {
            return Err(invalid(
                "Only a run with an answer can be approved or rejected.",
            ));
        }
        let word = serde_json::to_value(p.mark).map_err(internal)?;
        store
            .write(move |tx| store::set_mark(tx, p.id, word.as_str().unwrap_or("seen")))
            .map_err(internal)?;
        triggers::publish_run(core, store, p.id).ok_or_else(|| internal("the run is gone"))
    })
    .await
}
