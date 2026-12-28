//! "Needs you": what waits for the owner, in all projects, as one list.
//!
//! The list is a function of what the app knows about the core. So an item leaves when the owner
//! answers it, here or anywhere else, and nothing has to remove it.
//!
//! **To add a source**, keep its data in [`CoreState`] (read it in `model::read_facts`, and take
//! its event in `model::take_event`), write a function that gives its items, and add it to
//! [`SOURCES`]. The sidebar, its count and the palette need no change.

use std::collections::BTreeSet;

use agentsi_proto::events::ProgramState;
use agentsi_proto::threads_api::ThreadState;
use agentsi_proto::triggers_api::RunState;
use agentsi_ui::kit::Work;

use crate::chats;
use crate::model::CoreState;
use crate::pane;
use crate::screens::ScreenSpec;

/// Why something waits for the owner. The list has them in this order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Why {
    /// An agent cannot go on without an answer.
    Blocked,
    Failed,
    /// A decision that an agent proposed.
    Decision,
    /// Work that is ready to review.
    Review,
}

impl Why {
    pub fn word(self) -> &'static str {
        match self {
            Why::Blocked => "Blocked",
            Why::Failed => "Failed",
            Why::Decision => "Decision",
            Why::Review => "Ready to review",
        }
    }

    pub fn work(self) -> Work {
        match self {
            Why::Blocked | Why::Decision => Work::NeedsYou,
            Why::Failed => Work::Failed,
            Why::Review => Work::Done,
        }
    }
}

/// Where the owner answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Go {
    Terminal(String),
    Screen(ScreenSpec),
}

/// One thing that waits for the owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Need {
    /// It names the thing in each draw: `story:lumen:S001`.
    pub id: String,
    pub why: Why,
    /// What it is about, in one line.
    pub title: String,
    pub product: Option<String>,
    pub go: Go,
}

impl Need {
    /// The owner can put it aside. The others need an answer.
    pub fn can_dismiss(&self) -> bool {
        self.why == Why::Failed
    }

    /// Names this event of the thing, so the next failure of it shows again.
    fn event(&self, core: &CoreState) -> String {
        // The title of a terminal changes with no new failure, so its message counts.
        let what = match &self.go {
            Go::Terminal(id) => core.terminals.get(id).and_then(|t| t.msg.as_deref()),
            Go::Screen(_) => Some(self.title.as_str()),
        };
        format!("{}\n{}", self.id, what.unwrap_or_default())
    }
}

/// Each source of the list.
const SOURCES: &[fn(&CoreState) -> Vec<Need>] = &[
    permissions,
    terminals,
    conversations,
    folders,
    decisions,
    stories,
    runs,
];

/// The items that the owner put aside in this run.
#[derive(Default)]
pub struct Dismissed(BTreeSet<String>);

impl Dismissed {
    pub fn add(&mut self, core: &CoreState, need: &Need) {
        self.0.insert(need.event(core));
    }
}

/// What waits for the owner now: by its reason, and then in the order of the projects.
pub fn list(core: &CoreState, dismissed: &Dismissed) -> Vec<Need> {
    let mut all: Vec<Need> = SOURCES
        .iter()
        .flat_map(|source| source(core))
        // An archived project asks for nothing.
        .filter(|n| {
            n.product
                .as_deref()
                .is_none_or(|p| core.product(p).is_some())
        })
        .collect();
    // A thing that no longer fails can fail again with the same words.
    all.retain(|n| !(n.can_dismiss() && dismissed.0.contains(&n.event(core))));
    let place = |p: &Option<String>| core.products.iter().position(|x| Some(&x.id) == p.as_ref());
    all.sort_by_key(|n| (n.why, place(&n.product)));
    all
}

/// A question of an agent. Its run waits for the answer.
fn permissions(core: &CoreState) -> Vec<Need> {
    core.permissions
        .values()
        .map(|p| Need {
            id: format!("permission:{}", p.id),
            why: Why::Blocked,
            title: format!("{}: {}", p.agent_name, p.title),
            product: Some(p.product.clone()),
            go: Go::Screen(ScreenSpec::chat(&p.product, &p.thread)),
        })
        .collect()
}

/// A terminal whose program asks for the owner, or that reported an error.
fn terminals(core: &CoreState) -> Vec<Need> {
    core.terminals
        .values()
        .filter(|t| t.running)
        .filter_map(|t| {
            let (why, text) = match t.state {
                Some(ProgramState::Error) => (Why::Failed, t.msg.clone()),
                _ => (Why::Blocked, Some(t.attention()?)),
            };
            let name = pane::title(core, &t.id);
            Some(Need {
                id: format!("terminal:{}", t.id),
                why,
                title: match text {
                    Some(text) => format!("{name}: {text}"),
                    None => name,
                },
                product: t.product.clone(),
                go: Go::Terminal(t.id.clone()),
            })
        })
        .collect()
}

/// A conversation whose agent cannot run, or whose last run failed.
fn conversations(core: &CoreState) -> Vec<Need> {
    core.chats
        .all()
        .filter(|t| t.archived_at.is_none())
        .filter_map(|t| {
            let why = match t.state {
                ThreadState::Auth => Why::Blocked,
                ThreadState::Failed => Why::Failed,
                _ => return None,
            };
            let name = chats::title(t);
            Some(Need {
                id: format!("chat:{}", t.id),
                why,
                title: match &t.message {
                    Some(m) => format!("{name}: {m}"),
                    None => name,
                },
                product: Some(t.product.clone()),
                go: Go::Screen(ScreenSpec::chat(&t.product, &t.id)),
            })
        })
        .collect()
}

fn decisions(core: &CoreState) -> Vec<Need> {
    let of = |(product, pending): (&String, &Vec<_>)| {
        pending
            .iter()
            .map(|d: &agentsi_proto::desk_api::PendingDecision| Need {
                id: format!("decision:{product}:{}", d.id),
                why: Why::Decision,
                title: d.text.clone(),
                product: Some(product.clone()),
                go: Go::Screen(ScreenSpec::decisions(product)),
            })
            .collect::<Vec<_>>()
    };
    core.decisions.iter().flat_map(of).collect()
}

/// A project whose folder is not at its place. Its agents cannot work, and the terminals open in
/// the home folder.
fn folders(core: &CoreState) -> Vec<Need> {
    core.products
        .iter()
        .filter(|p| core.lost_folder(&p.id).is_some())
        .map(|p| Need {
            id: format!("folder:{}", p.id),
            why: Why::Blocked,
            title: format!("The folder of {} is not there", p.name),
            product: Some(p.id.clone()),
            go: Go::Screen(ScreenSpec::project(&p.id)),
        })
        .collect()
}

/// A story whose work is ready to review, or failed.
fn stories(core: &CoreState) -> Vec<Need> {
    let of = |(product, stories): (&String, &Vec<crate::model::StorySessionItem>)| {
        stories
            .iter()
            .filter_map(|s| {
                let why = match s.state.as_str() {
                    "ready" => Why::Review,
                    "failed" => Why::Failed,
                    _ => return None,
                };
                Some(Need {
                    id: format!("story:{product}:{}", s.id),
                    why,
                    title: format!("{} {}", s.id, s.title),
                    product: Some(product.clone()),
                    go: Go::Screen(ScreenSpec::story(product, &s.id)),
                })
            })
            .collect::<Vec<_>>()
    };
    core.sessions.iter().flat_map(of).collect()
}

/// A result of a triggered run that waits for the owner: an answer, a failure or a limit.
fn runs(core: &CoreState) -> Vec<Need> {
    core.runs
        .iter()
        .filter_map(|r| {
            let why = match r.state {
                RunState::Done => Why::Review,
                RunState::Failed | RunState::CostLimit | RunState::TimeLimit => Why::Failed,
                RunState::Running | RunState::Nothing | RunState::Stopped => return None,
            };
            // The first line of what it said. It is data: it is only shown.
            let said = r.answer.as_deref().or(r.message.as_deref()).unwrap_or("");
            let line = said.lines().map(str::trim).find(|l| !l.is_empty());
            Some(Need {
                id: format!("run:{}", r.id),
                why,
                title: format!("{}: {}", r.name, line.unwrap_or("the run failed")),
                product: Some(r.product.clone()),
                go: Go::Screen(ScreenSpec::agent(
                    &r.product,
                    &format!("{}#triggers", r.agent),
                )),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::json;

    use super::{Dismissed, Go, Why, list};
    use crate::chats::tests::thread;
    use crate::link::Link;
    use crate::model::{CoreState, StorySessionItem};
    use crate::screens::ScreenSpec;

    fn core() -> CoreState {
        let mut s = CoreState::new(Arc::new(Link::off("test")));
        s.products = serde_json::from_value(json!([
            {"id": "b", "name": "B", "path": null}, {"id": "a", "name": "A", "path": null}]))
        .unwrap();
        s
    }

    fn terminal(s: &mut CoreState, id: &str, product: &str, state: &str, kind: Option<&str>) {
        s.put(
            serde_json::from_value(json!({
                "id": id, "argv": ["claude"], "cwd": "/", "product": product, "pid": 1,
                "cols": 80, "rows": 24, "title": "claude", "state": state, "kind": kind,
                "running": true, "code": null}))
            .unwrap(),
        );
    }

    fn titles(s: &CoreState, d: &Dismissed) -> Vec<(Why, String)> {
        list(s, d).into_iter().map(|n| (n.why, n.title)).collect()
    }

    #[test]
    fn the_list_has_each_reason_in_order_and_an_answered_item_leaves() {
        let mut s = core();
        let none = Dismissed::default();
        assert!(list(&s, &none).is_empty());
        terminal(&mut s, "t1", "a", "blocked", Some("permission"));
        terminal(&mut s, "t2", "a", "blocked", Some("rate_limit"));
        terminal(&mut s, "t3", "gone", "error", None);
        s.chats.put(thread("c1", "b", "auth", Some("Plan")));
        s.chats.put(thread("c2", "b", "working", None));
        s.decisions.insert(
            "a".into(),
            serde_json::from_value(json!([{"id": 7, "kind": "product", "minutes_id": null,
                "reflection_id": null, "text": "Ship it?", "why": null, "action": null}]))
            .unwrap(),
        );
        let story = |state: &str| StorySessionItem {
            id: "S1".into(),
            title: "Login".into(),
            state: state.into(),
            owner_role: "dev".into(),
        };
        s.sessions.insert("a".into(), vec![story("ready")]);
        assert_eq!(
            titles(&s, &none),
            [
                (Why::Blocked, "Plan".to_string()),
                (Why::Blocked, "claude: Claude asks for a permission".into()),
                (Why::Decision, "Ship it?".into()),
                (Why::Review, "S1 Login".into()),
            ]
        );
        assert_eq!(
            list(&s, &none)[0].go,
            Go::Screen(ScreenSpec::chat("b", "c1"))
        );
        // An answer in the terminal, a decision in a meeting, a merge: each item leaves.
        terminal(&mut s, "t1", "a", "working", None);
        s.decisions.insert("a".into(), vec![]);
        s.sessions.insert("a".into(), vec![story("work")]);
        s.chats.put(thread("c1", "b", "idle", Some("Plan")));
        assert!(list(&s, &none).is_empty());
    }

    #[test]
    fn a_question_of_an_agent_waits_until_it_has_an_answer() {
        let mut s = core();
        let ask = |state: &str| {
            serde_json::from_value(json!({"id": "q1", "product": "a", "thread": "c1",
                "agent": "dev", "agent_name": "Dev", "at": "", "kind": "command",
                "title": "Run a command", "detail": "cargo test", "state": state}))
            .unwrap()
        };
        assert!(s.put_permission(ask("waiting")));
        let need = list(&s, &Dismissed::default()).remove(0);
        assert_eq!(
            (need.why, need.title.as_str()),
            (Why::Blocked, "Dev: Run a command")
        );
        assert_eq!(need.go, Go::Screen(ScreenSpec::chat("a", "c1")));
        assert!(!need.can_dismiss());
        assert!(s.put_permission(ask("allowed")));
        assert!(list(&s, &Dismissed::default()).is_empty());
        assert!(!s.put_permission(ask("ended")));
    }

    #[test]
    fn a_new_title_of_a_terminal_is_not_a_new_failure() {
        let mut s = core();
        let mut away = Dismissed::default();
        terminal(&mut s, "t1", "a", "error", None);
        let need = list(&s, &away).remove(0);
        away.add(&s, &need);
        s.terminals.get_mut("t1").unwrap().title = "make".into();
        assert!(list(&s, &away).is_empty());
        s.terminals.get_mut("t1").unwrap().msg = Some("No disk space".into());
        assert_eq!(list(&s, &away).len(), 1);
    }

    #[test]
    fn only_a_failure_can_go_aside_and_the_next_one_shows() {
        let mut s = core();
        let mut away = Dismissed::default();
        let failed = |why: &str| {
            let mut t = thread("c1", "a", "failed", Some("Plan"));
            t.message = Some(why.into());
            t
        };
        s.chats.put(failed("No network."));
        let need = list(&s, &away).remove(0);
        assert!(need.can_dismiss());
        away.add(&s, &need);
        assert!(list(&s, &away).is_empty());
        s.chats.put(failed("The key is not valid."));
        assert_eq!(list(&s, &away).len(), 1);
        terminal(&mut s, "t1", "a", "blocked", Some("question"));
        let blocked = list(&s, &away).remove(0);
        assert!(!blocked.can_dismiss());
        away.add(&s, &blocked);
        assert_eq!(list(&s, &away).len(), 2, "a question needs its answer");
    }

    #[test]
    fn an_answer_and_a_failure_of_a_trigger_wait_and_nothing_to_say_does_not() {
        let mut s = core();
        let run = |id: i64, state: &str, answer: Option<&str>| {
            serde_json::from_value(json!({
                "id": id, "product": "a", "agent": "qa", "name": "QA",
                "provider": {"id": "claude", "name": "Claude", "experimental": false},
                "reasons": [], "started_at": "2026-12-28T09:00:00Z", "ended_at": null,
                "state": state, "answer": answer, "message": null, "cost_usd": null,
                "tokens": 0, "duration_ms": 0, "mark": null
            }))
            .unwrap()
        };
        s.runs = vec![
            run(1, "done", Some("\nRISK: the build fails.\nMore.")),
            run(2, "failed", None),
            run(3, "nothing", Some("NOTHING")),
        ];
        assert_eq!(
            titles(&s, &Dismissed::default()),
            [
                (Why::Failed, "QA: the run failed".to_string()),
                (Why::Review, "QA: RISK: the build fails.".into()),
            ]
        );
        assert_eq!(
            list(&s, &Dismissed::default())[1].go,
            Go::Screen(ScreenSpec::agent("a", "qa#triggers"))
        );
    }
}
