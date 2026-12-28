//! Runs one short read-only conversation with the real program and prints its events:
//!
//! `cargo run -p agentsi-agency --example provider_probe -- <claude|codex> <folder>`
//!
//! It needs a login. It has two turns and stops the second one. It changes nothing in the
//! folder. The session of the provider stays in the provider's own history.

use agentsi_agency::provider::claude::Claude;
use agentsi_agency::provider::codex::Codex;
use agentsi_agency::provider::{
    Access, Event, Fault, FaultKind, Health, Limit, Model, Outcome, Provider, Session, Spec,
};
use std::process::ExitCode;
use std::time::{Duration, Instant};

const TURN_LIMIT: Duration = Duration::from_secs(120);

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [name, folder] = &args[..] else {
        eprintln!("usage: provider_probe <claude|codex> <folder>");
        return ExitCode::from(2);
    };
    let (provider, limit): (Box<dyn Provider>, Limit) = match name.as_str() {
        "claude" => (Box::new(Claude::installed()), Limit::Usd(0.05)),
        "codex" => (Box::new(Codex::installed()), Limit::TurnTokens(60_000)),
        other => {
            eprintln!("unknown provider: {other}");
            return ExitCode::from(2);
        }
    };
    match probe(provider.as_ref(), folder, limit) {
        Ok(()) => {
            println!("PASS");
            ExitCode::SUCCESS
        }
        Err(fault) => {
            println!("FAIL {:?}: {fault}", fault.kind);
            ExitCode::FAILURE
        }
    }
}

fn probe(provider: &dyn Provider, folder: &str, limit: Limit) -> Result<(), Fault> {
    println!("provider: {}", provider.label());
    match provider.health() {
        Health::Ready { version } => println!("ready, version {version}"),
        Health::Fault(fault) => return Err(fault),
    }
    let model = cheapest(&provider.models()?);
    println!("model: {}", model.as_deref().unwrap_or("the default"));
    let mut session = provider.open(&Spec {
        cwd: folder.into(),
        model,
        effort: Some("low".into()),
        instructions: "You are a probe. Do only what the message says, in as few words as \
            possible."
            .into(),
        resume: None,
        new_id: None,
        keep: true,
        protected: Vec::new(),
        hidden: Default::default(),
        access: Access::Read,
        mcp: None,
        schema: None,
        limit: Some(limit),
    })?;

    println!("--- turn 1: a file list and one line");
    session.send("List the files of this folder with one tool call. Then answer only: ready.")?;
    let first = turn(session.as_mut(), false)?;
    println!("--- turn 2: stopped at its first text");
    session.send("Count from 1 to 200 in words, one number on each line. Use no tool.")?;
    let second = turn(session.as_mut(), true)?;
    match (first, second) {
        (Outcome::Done, Outcome::Interrupted) => Ok(()),
        (Outcome::Failed(fault), _) | (_, Outcome::Failed(fault)) => Err(fault),
        (first, second) => Err(Fault::new(
            FaultKind::Failed,
            format!("the turns ended with {first:?} and {second:?}"),
        )),
    }
}

/// The small models of both providers. Without one, the provider takes its default.
fn cheapest(models: &[Model]) -> Option<String> {
    ["haiku", "luna"].iter().find_map(|small| {
        let model = models.iter().find(|m| m.id.contains(small))?;
        Some(model.id.clone())
    })
}

/// Prints the events of one turn. `stop` interrupts it at its first text.
fn turn(session: &mut dyn Session, stop: bool) -> Result<Outcome, Fault> {
    let started = Instant::now();
    let mut stopped = false;
    while let Some(left) = TURN_LIMIT.checked_sub(started.elapsed()) {
        let Some(event) = session.next(left) else {
            continue;
        };
        println!("{:>6} ms  {event:?}", started.elapsed().as_millis());
        match event {
            Event::Delta(_) if stop && !stopped => {
                stopped = true;
                println!("{:>6} ms  -> interrupt", started.elapsed().as_millis());
                session.interrupt()?;
            }
            Event::TurnEnd(end) => return Ok(end.outcome),
            Event::Closed(fault) => return Err(fault),
            _ => {}
        }
    }
    Err(Fault::new(
        FaultKind::Failed,
        format!("the turn took more than {} s", TURN_LIMIT.as_secs()),
    ))
}
