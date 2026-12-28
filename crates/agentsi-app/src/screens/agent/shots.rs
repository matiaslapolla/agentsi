//! Images of the agent screens, for a person or an agent to look at. See [`crate::shots`].

use agentsi_proto::agents_api::{AgentFull, AgentVersion, ProviderView};
use gpui_kit::{AnyView, App, AppContext as _, Entity, Window};
use serde_json::{Value, json};

use super::tests::{full, learning, providers, run, state, triggers, view};
use super::{AgentScreen, Ask, NEW, Part};
use crate::screens::agent_list::AgentListScreen;

fn parse<T: serde::de::DeserializeOwned>(v: Value) -> T {
    serde_json::from_value(v).expect("the shape of the protocol")
}

fn versions() -> Vec<AgentVersion> {
    let version = |n: u32, author: &str, prompt: &str| {
        json!({"version": n, "at": "2026-12-28T10:00:00Z", "author": author, "note": null,
            "content": {"name": "Release watcher",
                "purpose": "Tells you if the next release is safe to ship.",
                "provider": "claude", "access": "read", "prompt": prompt}})
    };
    parse(json!([
        version(
            3,
            "owner",
            "You are Release Watcher.\n# Job\nSay if the release is safe.\n# Rules\n- You only read."
        ),
        version(
            2,
            "draft",
            "You are Release Watcher.\n# Job\nWatch CI.\n# Rules\n- You only read."
        ),
    ]))
}

/// A screen of one agent with all its data.
fn agent(
    part: Part,
    change: fn(&mut AgentScreen, &mut Window, &mut gpui_kit::Context<AgentScreen>),
) -> impl Fn(&mut Window, &mut App) -> (AnyView, std::os::unix::net::UnixStream) {
    move |window, cx| {
        let (core, socket) = crate::shots::core(cx);
        let screen = cx.new(|cx| AgentScreen::new("demo".into(), "qa", core, cx));
        screen.update(cx, |s, cx| {
            let saved: AgentFull = parse(full("qa", "Release watcher"));
            s.saved.settle(Ok(Some(saved)));
            s.providers
                .settle(Ok(parse::<Vec<ProviderView>>(providers()["providers"].clone())));
            s.triggers.settle(Ok(parse(triggers(true))));
            s.runs.settle(Ok(parse(json!([
                run(2, "done", Some("RISK: the build of main fails.\n- The test `queue retries` fails.\n- See https://example.com/run/1")),
                run(1, "nothing", Some("NOTHING")),
            ]))));
            s.versions.settle(Ok(versions()));
            s.learning.settle(Ok(parse(learning(true))));
            s.part = part;
            change(s, window, cx);
        });
        (screen.into(), socket)
    }
}

fn list(
    agents: Option<Result<Value, &'static str>>,
    then: fn(&mut AgentListScreen, &mut gpui_kit::Context<AgentListScreen>),
) -> impl Fn(&mut Window, &mut App) -> (AnyView, std::os::unix::net::UnixStream) {
    move |_, cx| {
        let (core, socket) = crate::shots::core(cx);
        let screen: Entity<AgentListScreen> =
            cx.new(|cx| AgentListScreen::new("demo".into(), core, cx));
        screen.update(cx, |s, cx| {
            if let Some(agents) = agents.clone() {
                s.set_data(
                    agents.map(parse).map_err(String::from),
                    Ok(parse(triggers(true))),
                );
            }
            then(s, cx);
            cx.notify();
        });
        (screen.into(), socket)
    }
}

fn some_agents() -> Value {
    let mut codex = view(
        None,
        "scout",
        "Scout of the market and the other apps",
        false,
    );
    codex["provider"] =
        json!({"id": "codex", "name": "OpenAI Codex (Experimental)", "experimental": true});
    codex["state"] = state("signed_out", Some("Sign in to Codex, then check again."));
    let mut gone = view(None, "social", "Social", false);
    gone["archived_at"] = json!("2026-12-01T10:00:00Z");
    json!([
        view(Some("demo"), "qa", "Release watcher", true),
        view(None, "pm", "PM", true),
        codex,
        gone
    ])
}

#[::core::prelude::v1::test]
#[ignore = "writes images"]
fn shots_of_the_agents() {
    use crate::shots::take;
    take("agents", list(Some(Ok(some_agents())), |_, _| {}));
    take("agents-empty", list(Some(Ok(json!([]))), |_, _| {}));
    take("agents-loading", list(None, |_, _| {}));
    take("agents-failed", list(Some(Err("no core")), |_, _| {}));
    take(
        "agents-delete",
        list(Some(Ok(some_agents())), |s, cx| {
            let a = parse(view(None, "pm", "PM", true));
            s.ask_delete(a, cx);
        }),
    );
    take("agent", agent(Part::Definition, |_, _, _| {}));
    take(
        "agent-codex",
        agent(Part::Definition, |s, _, cx| {
            s.edit(cx, |d| {
                d.content.provider = agentsi_proto::agents_api::ProviderId::Codex
            })
        }),
    );
    take("agent-triggers", agent(Part::Triggers, |_, _, _| {}));
    take("agent-learning", agent(Part::Learning, |_, _, _| {}));
    take(
        "agent-learning-off",
        agent(Part::Learning, |s, _, _| {
            s.learning.settle(Ok(parse(learning(false))));
        }),
    );
    take("agent-versions", agent(Part::Versions, |_, _, _| {}));
    take(
        "agent-ask",
        agent(Part::Definition, |s, _, cx| s.set_ask(Some(Ask::Try), cx)),
    );
    take(
        "agent-stale",
        agent(Part::Definition, |s, _, _| {
            s.saved.settle(Err("The core does not answer.".into()));
        }),
    );
    take("agent-new", |_, cx| {
        let (core, socket) = crate::shots::core(cx);
        let screen = cx.new(|cx| AgentScreen::new("demo".into(), NEW, core, cx));
        screen.update(cx, |s, cx| {
            s.providers.settle(Ok(parse::<Vec<ProviderView>>(
                providers()["providers"].clone(),
            )));
            s.templates.settle(Ok(Vec::new()));
            s.edit(cx, |d| d.sentence = "Watch the release.".into());
            cx.notify();
        });
        (screen.into(), socket)
    });
}
