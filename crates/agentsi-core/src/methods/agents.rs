//! `agents.*`: the agents of the projects. The rules are in `agentsi_agency::agents`.

use super::meeting::{Events, blocking as run_blocking, register_meeting};
use super::{Ctx, Router};
use crate::state::Core;
use crate::{providers, voice_config};
use agentsi_agency::Error as AgencyError;
use agentsi_agency::agents::{self, ALL, Agent, Error, LEAD, New, check, draft, roster, templates};
use agentsi_agency::meeting::{self, Cancel, Env};
use agentsi_agency::prompt_inputs::memory_for_prompt;
use agentsi_agency::provider::{Providers, Watch};
use agentsi_agency::registry::{Product, Registry};
use agentsi_proto::RpcError;
use agentsi_proto::agents_api::{
    Access, AgentContent, AgentFull, AgentRef, AgentVersion, AgentView, AgentVoice, AgentsArchive,
    AgentsCreate, AgentsCreateParams, AgentsDraft, AgentsDraftParams, AgentsDraftResult,
    AgentsDuplicate, AgentsDuplicateParams, AgentsEnable, AgentsEnableParams, AgentsGet,
    AgentsList, AgentsListParams, AgentsListResult, AgentsProviders, AgentsProvidersParams,
    AgentsProvidersResult, AgentsRestore, AgentsRevert, AgentsRevertParams, AgentsTemplates,
    AgentsTemplatesResult, AgentsTry, AgentsTryParams, AgentsTryResult, AgentsUpdate,
    AgentsUpdateParams, AgentsVersions, AgentsVersionsResult, Author, MemoryCount, RunCost,
    Template,
};
use agentsi_proto::core_api::Empty;
use agentsi_proto::events::{DataChanged, DataChangedParams};
use agentsi_proto::rpc::ErrorKind;
use agentsi_proto::settings::{self, Values};
use agentsi_proto::story_api::StoryUsage;
use agentsi_store::Store;
use agentsi_voice::voices::builtin_values;
use rusqlite::{Connection, Transaction};
use serde_json::{Map, Value};
use std::sync::Arc;

pub fn register(r: Router) -> Router {
    r.add(AgentsList, list)
        .add(AgentsGet, get)
        .add(AgentsTemplates, all_templates)
        .add(AgentsProviders, all_providers)
        .add(AgentsCreate, create)
        .add(AgentsUpdate, update)
        .add(AgentsDuplicate, duplicate)
        .add(AgentsArchive, archive)
        .add(AgentsRestore, restore)
        .add(AgentsEnable, enable)
        .add(AgentsVersions, versions)
        .add(AgentsRevert, revert)
        .add(AgentsDraft, new_draft)
        .add(AgentsTry, try_out)
}

const VOICES: &str = "voices.roles";

fn rpc(e: Error) -> RpcError {
    match e {
        Error::Invalid(m) => RpcError::new(ErrorKind::Invalid, m, "Nothing was saved."),
        Error::Conflict(m) => RpcError::new(
            ErrorKind::Conflict,
            m,
            "Nothing was saved. Read the agent again with agents.get.",
        ),
        Error::NotFound(m) | Error::Agency(AgencyError::NotFound(m)) => RpcError::new(
            ErrorKind::NotFound,
            m,
            "Use agents.list for the agents, and product.list for the projects.",
        ),
        Error::Agency(AgencyError::Unavailable(m)) => {
            RpcError::new(ErrorKind::Unavailable, m, crate::state::NO_DATA_HINT)
        }
    }
}

fn internal(e: impl std::fmt::Display) -> RpcError {
    RpcError::internal(e.to_string())
}

/// Runs `f` off the event loop, with the store.
async fn work<T: Send + 'static>(
    ctx: &Ctx,
    f: impl FnOnce(&Arc<Core>, &Store) -> Result<T, RpcError> + Send + 'static,
) -> Result<T, RpcError> {
    let core = ctx.core.clone();
    crate::blocking::spawn(move || {
        let store = core
            .store_or_create()
            .map_err(|e| rpc(AgencyError::from(e).into()))?;
        f(&core, &store)
    })
    .await
    .map_err(internal)?
}

fn reading<T>(
    store: &Store,
    f: impl FnOnce(&Connection) -> agents::Result<T>,
) -> Result<T, RpcError> {
    store.read(|c| Ok(f(c))).map_err(internal)?.map_err(rpc)
}

/// Runs `f` in one transaction. An error of `f` rolls it back.
fn writing<T: Send + 'static>(
    store: &Store,
    f: impl FnOnce(&Transaction) -> agents::Result<T> + Send + 'static,
) -> Result<T, RpcError> {
    store.try_write(f).map_err(internal)?.map_err(rpc)
}

/// The place of a reference. A project must exist, so no agent gets lost under a wrong name.
fn place(c: &Connection, product: Option<&str>) -> agents::Result<String> {
    match product {
        None => Ok(ALL.into()),
        Some(p) => Ok(Registry::load(c)?.product(p)?.id.clone()),
    }
}

fn found(c: &Connection, r: &AgentRef) -> agents::Result<Agent> {
    agents::get(c, &place(c, r.product.as_deref())?, &r.id)
}

/// What the views of the agents share.
struct Around {
    registry: Registry,
    settings: Values,
    /// The active items of each project and agent.
    memory: Vec<(String, String, u32)>,
}

impl Around {
    fn read(c: &Connection) -> agents::Result<Around> {
        let memory = c
            .prepare_cached(
                "select product, agent, count(*) from memory where retired_at is null
                 group by product, agent order by product, agent",
            )?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Around {
            registry: Registry::load(c)?,
            settings: agentsi_store::settings::all(c)?,
            memory,
        })
    }

    fn voice(&self, id: &str) -> AgentVoice {
        let local = self
            .settings
            .get(VOICES)
            .or_else(|| builtin_values().get(VOICES));
        AgentVoice {
            local: local
                .and_then(|v| v.get(id))
                .and_then(Value::as_str)
                .map(String::from),
            elevenlabs: self
                .settings
                .get("voice.elevenlabs")
                .and_then(|v| v["agents"][id].as_str())
                .map(String::from),
        }
    }

    fn view(&self, core: &Core, c: &Connection, a: &Agent) -> agents::Result<AgentView> {
        let content = a.content.clone();
        // An agent of a project hides the one for all, and takes its memory there.
        let mine = |product: &str| {
            if a.is_shared() {
                agents::find(c, product, &a.id)
                    .map(|own| own.is_none_or(|own| own.archived_at.is_some()))
            } else {
                Ok(a.product == product)
            }
        };
        let mut memory = Vec::new();
        for (product, agent, items) in &self.memory {
            if *agent == a.id && mine(product)? {
                memory.push(MemoryCount {
                    product: product.clone(),
                    items: *items,
                });
            }
        }
        Ok(AgentView {
            product: (!a.is_shared()).then(|| a.product.clone()),
            id: a.id.clone(),
            name: content.name,
            purpose: content.purpose,
            template: a.template.clone(),
            provider: content.provider.into(),
            state: core.providers.state(content.provider),
            model: content.model,
            effort: content.effort,
            access: content.access,
            tools: content.tools,
            turn_tokens: content.turn_tokens,
            triggers: content.triggers,
            voice: self.voice(&a.id),
            on_in: roster::on_in(c, &self.registry, a)?,
            memory,
            version: a.version,
            updated_at: a.at.clone(),
            updated_by: a.author,
            archived_at: a.archived_at.clone(),
        })
    }
}

fn full(core: &Core, c: &Connection, a: &Agent) -> agents::Result<AgentFull> {
    Ok(AgentFull {
        agent: Around::read(c)?.view(core, c, a)?,
        prompt: a.content.prompt.clone(),
    })
}

/// The agents of one project, or every one.
fn listed(core: &Core, c: &Connection, p: &AgentsListParams) -> agents::Result<AgentsListResult> {
    let around = Around::read(c)?;
    let mut found = agents::all(c)?;
    found.retain(|a| p.archived || a.archived_at.is_none());
    if let Some(id) = &p.product {
        let product = around.registry.product(id)?.clone();
        let own: Vec<String> = found
            .iter()
            .filter(|a| a.product == product.id && a.archived_at.is_none())
            .map(|a| a.id.clone())
            .collect();
        found.retain(|a| a.product == product.id || (a.is_shared() && !own.contains(&a.id)));
        found.sort_by_key(|a| {
            let at = product.roles.iter().position(|r| *r == a.id);
            let live = a.archived_at.is_none();
            let (rank, id) = templates::rank(&a.id);
            (
                !live,
                at.filter(|_| live).unwrap_or(usize::MAX),
                rank,
                id.to_string(),
            )
        });
    }
    let agents = found
        .iter()
        .map(|a| around.view(core, c, a))
        .collect::<agents::Result<_>>()?;
    Ok(AgentsListResult { agents })
}

async fn list(ctx: Ctx, p: AgentsListParams) -> Result<AgentsListResult, RpcError> {
    work(&ctx, move |core, store| {
        reading(store, |c| listed(core, c, &p))
    })
    .await
}

async fn get(ctx: Ctx, p: AgentRef) -> Result<AgentFull, RpcError> {
    work(&ctx, move |core, store| {
        reading(store, |c| full(core, c, &found(c, &p)?))
    })
    .await
}

async fn all_templates(_: Ctx, _: Empty) -> Result<AgentsTemplatesResult, RpcError> {
    Ok(AgentsTemplatesResult {
        templates: templates::all()
            .iter()
            .map(|(id, content)| Template {
                id: (*id).into(),
                content: content.clone(),
            })
            .collect(),
    })
}

async fn all_providers(
    ctx: Ctx,
    p: AgentsProvidersParams,
) -> Result<AgentsProvidersResult, RpcError> {
    let core = ctx.core.clone();
    crate::blocking::spawn(move || AgentsProvidersResult {
        providers: providers::all(&core, p.recheck),
    })
    .await
    .map_err(internal)
}

/// Tells the clients, and ends the idle front desks that run the agent, so their next message
/// uses the new version.
fn changed(core: &Core, store: &Store, agent: &AgentView) {
    if agent.id == LEAD {
        let products = match &agent.product {
            Some(p) => vec![p.clone()],
            None => store
                .read(Registry::load)
                .map(|r| r.products.into_iter().map(|p| p.id).collect())
                .unwrap_or_default(),
        };
        for p in products {
            crate::desk::refresh(core, &p);
        }
    }
    core.publish::<DataChanged>(&DataChangedParams {
        product: agent.product.clone().unwrap_or_default(),
        kind: "roles".into(),
    });
}

/// Writes in one transaction, then gives the agent as it is now and tells the clients.
fn saved(
    core: &Core,
    store: &Store,
    f: impl FnOnce(&Transaction) -> agents::Result<Agent> + Send + 'static,
) -> Result<AgentFull, RpcError> {
    let agent = writing(store, f)?;
    let done = reading(store, |c| full(core, c, &agent))?;
    changed(core, store, &done.agent);
    Ok(done)
}

/// The changes of the settings that give the agent `id` this voice.
fn voice_changes(id: &str, voice: &AgentVoice, now: &AgentVoice) -> Vec<(String, Option<Value>)> {
    if voice.local == now.local {
        return Vec::new();
    }
    vec![(
        format!("{VOICES}.{id}"),
        voice.local.clone().map(Value::String),
    )]
}

/// Checks a voice before anything is saved, so a save never stops halfway.
fn check_voice(voice: Option<&AgentVoice>) -> Result<(), RpcError> {
    if let Some(local) = voice.and_then(|v| v.local.as_ref()) {
        let one = Value::Object(Map::from_iter([("agent".into(), local.clone().into())]));
        settings::change(VOICES, Some(one), |_| None).map_err(|_| {
            rpc(Error::Invalid(format!(
                "\"{local}\" is not a voice. Use one such as kokoro:af_heart."
            )))
        })?;
    }
    Ok(())
}

fn set_voice(core: &Core, store: &Store, id: &str, voice: &AgentVoice) -> Result<(), RpcError> {
    let now = reading(store, |c| Ok(Around::read(c)?.voice(id)))?;
    let changes = voice_changes(id, voice, &now);
    if !changes.is_empty() {
        crate::settings::set(core, changes)?;
    }
    if voice.elevenlabs != now.elevenlabs {
        voice_config::update(core, |config| {
            let agents = &mut config.elevenlabs.agents;
            match &voice.elevenlabs {
                Some(v) => agents.insert(id.into(), v.clone()),
                None => agents.remove(id),
            };
        })
        .map_err(internal)?;
    }
    Ok(())
}

async fn create(ctx: Ctx, p: AgentsCreateParams) -> Result<AgentFull, RpcError> {
    work(&ctx, move |core, store| {
        check_voice(p.voice.as_ref())?;
        let voice = p.voice.clone();
        let done = saved(core, store, move |tx| {
            let product = place(tx, p.product.as_deref())?;
            let content = check::content(&p.content)?;
            let id = match p.id.as_deref().map(str::trim).filter(|i| !i.is_empty()) {
                Some(id) => id.to_string(),
                None => check::free_id(tx, &product, &content.name)?,
            };
            check::id(&id)?;
            if let Some(t) = &p.template
                && !templates::is_template(t)
                && agents::shared(tx, t)?.is_none()
            {
                return Err(Error::Invalid(format!("There is no template \"{t}\".")));
            }
            if product != ALL && p.on_in.iter().any(|on| *on != product) {
                return Err(Error::Invalid(
                    "An agent of one project can be on only there.".into(),
                ));
            }
            let new = New {
                product: &product,
                id: &id,
                template: p.template.as_deref(),
                author: if p.drafted {
                    Author::Draft
                } else {
                    Author::Owner
                },
                note: None,
            };
            let agent = agents::add(tx, &new, &content)?;
            for on in &p.on_in {
                roster::enable(tx, on, &id, true)?;
            }
            Ok(agent)
        })?;
        with_voice(core, store, done, voice.as_ref())
    })
    .await
}

/// Sets the voice after a save. The save stands when this fails, and the error says so.
fn with_voice(
    core: &Core,
    store: &Store,
    mut done: AgentFull,
    voice: Option<&AgentVoice>,
) -> Result<AgentFull, RpcError> {
    if let Some(voice) = voice {
        set_voice(core, store, &done.agent.id, voice).map_err(|e| {
            internal(format!(
                "The agent is saved, but its voice is not: {}",
                e.message
            ))
        })?;
        done.agent.voice = voice.clone();
    }
    Ok(done)
}

fn is_present(agent: &Agent, base: u32) -> agents::Result<()> {
    if agent.archived_at.is_some() {
        return Err(Error::Invalid(format!(
            "The agent {} is archived. Restore it first.",
            agent.content.name
        )));
    }
    if agent.version != base {
        return Err(Error::Conflict(format!(
            "The agent {} changed since you opened it: version {} is the present one.",
            agent.content.name, agent.version
        )));
    }
    Ok(())
}

async fn update(ctx: Ctx, p: AgentsUpdateParams) -> Result<AgentFull, RpcError> {
    work(&ctx, move |core, store| {
        check_voice(p.voice.as_ref())?;
        let voice = p.voice.clone();
        let done = saved(core, store, move |tx| {
            let agent = found(tx, &p.agent)?;
            is_present(&agent, p.base_version)?;
            let content = check::content(&p.content)?;
            agents::save(tx, &agent, &content, Author::Owner, None)
        })?;
        with_voice(core, store, done, voice.as_ref())
    })
    .await
}

async fn duplicate(ctx: Ctx, p: AgentsDuplicateParams) -> Result<AgentFull, RpcError> {
    work(&ctx, move |core, store| {
        let from = p.agent.id.clone();
        let done = saved(core, store, move |tx| {
            let agent = found(tx, &p.agent)?;
            let to = place(tx, p.to_product.as_deref())?;
            let id = match p.new_id {
                Some(id) => id,
                None if agents::find(tx, &to, &agent.id)?.is_none() => agent.id.clone(),
                None => check::free_id(tx, &to, &format!("{} copy", agent.id))?,
            };
            check::id(&id)?;
            let mut content = agent.content.clone();
            if let Some(name) = p.name {
                content.name = name;
            }
            let content = check::content(&content)?;
            let template = match &agent.template {
                Some(t) => Some(t.clone()),
                None => agent.is_shared().then(|| agent.id.clone()),
            };
            let note = format!("Copy of {}", agent.content.name);
            let new = New {
                product: &to,
                id: &id,
                template: template.as_deref().filter(|_| to != ALL),
                author: Author::Owner,
                note: Some(&note),
            };
            agents::add(tx, &new, &content)
        })?;
        if done.agent.id == from {
            return Ok(done);
        }
        let voice = reading(store, |c| Ok(Around::read(c)?.voice(&from)))?;
        with_voice(core, store, done, Some(&voice))
    })
    .await
}

async fn archive(ctx: Ctx, p: AgentRef) -> Result<AgentFull, RpcError> {
    work(&ctx, move |core, store| {
        saved(core, store, move |tx| roster::archive(tx, &found(tx, &p)?))
    })
    .await
}

async fn restore(ctx: Ctx, p: AgentRef) -> Result<AgentFull, RpcError> {
    work(&ctx, move |core, store| {
        saved(core, store, move |tx| roster::restore(tx, &found(tx, &p)?))
    })
    .await
}

async fn enable(ctx: Ctx, p: AgentsEnableParams) -> Result<AgentsListResult, RpcError> {
    work(&ctx, move |core, store| {
        let (product, id, on) = (p.product.clone(), p.id, p.on);
        writing(store, move |tx| {
            let product = place(tx, Some(&product))?;
            roster::enable(tx, &product, &id, on)
        })?;
        // The brief follows the roster, and the desk process holds the brief of its start.
        crate::desk::refresh(core, &p.product);
        core.publish::<DataChanged>(&DataChangedParams {
            product: p.product.clone(),
            kind: "roles".into(),
        });
        let params = AgentsListParams {
            product: Some(p.product),
            archived: false,
        };
        reading(store, |c| listed(core, c, &params))
    })
    .await
}

async fn versions(ctx: Ctx, p: AgentRef) -> Result<AgentsVersionsResult, RpcError> {
    work(&ctx, move |_, store| {
        reading(store, |c| {
            let agent = found(c, &p)?;
            let versions = agents::versions(c, &agent.product, &agent.id)?;
            Ok(AgentsVersionsResult {
                versions: versions
                    .into_iter()
                    .map(|v| AgentVersion {
                        version: v.version,
                        at: v.at,
                        author: v.author,
                        note: v.note,
                        content: v.content,
                    })
                    .collect(),
            })
        })
    })
    .await
}

async fn revert(ctx: Ctx, p: AgentsRevertParams) -> Result<AgentFull, RpcError> {
    work(&ctx, move |core, store| {
        saved(core, store, move |tx| {
            let agent = found(tx, &p.agent)?;
            is_present(&agent, agent.version)?;
            agents::revert(tx, &agent, p.version)
        })
    })
    .await
}

fn cost(usage: StoryUsage) -> RunCost {
    RunCost {
        cost_usd: usage.provider.is_claude().then_some(usage.cost_usd),
        usage,
    }
}

async fn new_draft(ctx: Ctx, p: AgentsDraftParams) -> Result<AgentsDraftResult, RpcError> {
    work(&ctx, move |core, store| {
        let sentence = p.sentence.trim().to_string();
        let n = sentence.chars().count();
        if n == 0 || n > draft::SENTENCE_MAX {
            return Err(rpc(Error::Invalid(format!(
                "Say in one sentence what the agent does, in at most {} characters.",
                draft::SENTENCE_MAX
            ))));
        }
        let providers = Providers::default();
        let provider = providers.get(p.provider);
        let failed = |fault: agentsi_agency::provider::Fault| {
            crate::providers::failed(core, p.provider, &fault);
            let state = core.providers.state(p.provider);
            let known = state.message.filter(|_| {
                !matches!(
                    fault.kind,
                    agentsi_agency::provider::FaultKind::Failed
                        | agentsi_agency::provider::FaultKind::SpendLimit
                )
            });
            RpcError::new(
                ErrorKind::Unavailable,
                known.unwrap_or(fault.message),
                "Nothing was saved. Use agents.providers for the state of the providers.",
            )
        };
        provider.installed().map_err(failed)?;
        let (registry, product, facts) = reading(store, |c| {
            let registry = Registry::load(c)?;
            let product = registry.product(&p.product)?.clone();
            let mut others = agents::of(c, &product.id)?;
            others.extend(agents::of(c, ALL)?);
            others.retain(|a| a.archived_at.is_none());
            let facts = draft::facts(c, &product, &others)?;
            Ok((registry, product, facts))
        })?;
        let cwd = std::env::temp_dir();
        let call = draft::call(
            p.provider,
            &sentence,
            &facts,
            &registry.owner,
            &cwd.to_string_lossy(),
        );
        let watch = Watch {
            on_line: None,
            cancel: &Cancel::default(),
        };
        let mut answer = provider.call(&call, &watch).map_err(failed)?;
        crate::providers::worked(core, p.provider);
        answer.usage.role = "draft".into();
        let content = draft::content(&answer.output, p.provider, &product, &registry.owner)
            .map_err(internal)?;
        let id = reading(store, |c| check::free_id(c, &product.id, &content.name))?;
        Ok(AgentsDraftResult {
            id,
            content,
            provider: p.provider.into(),
            cost: cost(answer.usage),
        })
    })
    .await
}

async fn try_out(ctx: Ctx, p: AgentsTryParams) -> Result<AgentsTryResult, RpcError> {
    if p.question.trim().is_empty() {
        return Err(rpc(Error::Invalid("Write a question first.".into())));
    }
    let content = check::content(&p.content).map_err(rpc)?;
    let provider = content.provider;
    let entry = register_meeting(p.meeting.clone(), &p.product)?;
    let done = run_blocking(&ctx, move |core, w| {
        let product: Product = w.registry.product(&p.product)?.clone();
        let id = p.id.clone().unwrap_or_else(|| "draft".into());
        let agent = tried(&product, &id, content);
        let memory = match &p.id {
            Some(id) => w.store.read(|c| memory_for_prompt(c, &product.id, id))?,
            None => String::new(),
        };
        let events = Events {
            core,
            meeting: entry.name.clone(),
        };
        meeting::ask(
            &Env {
                store: &w.store,
                root: &w.root,
                registry: &w.registry,
                sink: &events,
                cancel: &entry.cancel,
                providers: &providers::watched(&events.core),
            },
            &product,
            None,
            &agent.def(),
            &memory,
            p.question.trim(),
        )
    })
    .await?;
    Ok(AgentsTryResult {
        answer: done.answer,
        provider: provider.into(),
        cost: cost(done.usage),
    })
}

/// An agent that nobody saved. It only reads.
fn tried(product: &Product, id: &str, content: AgentContent) -> Agent {
    Agent {
        product: product.id.clone(),
        id: id.into(),
        template: None,
        version: 0,
        at: String::new(),
        author: Author::Draft,
        archived_at: None,
        content: AgentContent {
            access: Access::Read,
            ..content
        },
    }
}
