//! The words of the agent screens, and the difference between two versions. Plain functions, so
//! a test reads each one.

use agentsi_proto::agents_api::{
    Access, AgentContent, AgentView, CiResult, ProviderId, Trigger, Weekday,
};
use agentsi_proto::marks_api::DecisionShare;
use agentsi_proto::triggers_api::{Mark, RunState, TriggerRun};

/// Fewer verdicts than this say nothing about an agent.
pub const ENOUGH_VERDICTS: u64 = 5;

pub const DAYS: [(Weekday, &str); 7] = [
    (Weekday::Mon, "Mon"),
    (Weekday::Tue, "Tue"),
    (Weekday::Wed, "Wed"),
    (Weekday::Thu, "Thu"),
    (Weekday::Fri, "Fri"),
    (Weekday::Sat, "Sat"),
    (Weekday::Sun, "Sun"),
];

pub const ACCESS_READ: &str = "Read: it reads the files of the project. It changes nothing.";
pub const ACCESS_WORK: &str = "Work: it reads, and it can also write in a separate copy of the \
project: in a story that you approved, and in a chat in Ask or Auto-edit.";

pub fn access(a: Access) -> &'static str {
    match a {
        Access::Read => "Read",
        Access::Work => "Work",
    }
}

/// The words of a trigger, also of one that is not saved.
pub fn trigger(t: &Trigger) -> String {
    match t {
        Trigger::Schedule { days, at } => {
            let days = if days.is_empty() || days.len() == DAYS.len() {
                "Each day".to_string()
            } else {
                let names: Vec<&str> = DAYS
                    .iter()
                    .filter(|(d, _)| days.contains(d))
                    .map(|(_, n)| *n)
                    .collect();
                names.join(", ")
            };
            format!("{days} at {at}")
        }
        Trigger::Commit { branch: None } => "A commit on the main branch".into(),
        Trigger::Commit { branch: Some(b) } => format!("A commit on {b}"),
        Trigger::Ci { result } => match result {
            CiResult::Failed => "A check that fails",
            CiResult::Passed => "A check that passes",
            CiResult::Any => "A check that ends",
        }
        .into(),
        Trigger::Ticket {} => "A ticket that opens".into(),
    }
}

/// `09:00` and `9:00` are times. `25:00` is not.
pub fn is_time(at: &str) -> bool {
    at.split_once(':').is_some_and(|(h, m)| {
        let number = |s: &str| {
            (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
                .then(|| s.parse::<u32>().ok())
                .flatten()
        };
        h.len() <= 2
            && m.len() == 2
            && number(h).is_some_and(|h| h < 24)
            && number(m).is_some_and(|m| m < 60)
    })
}

/// Why the content cannot be saved.
pub fn problem(c: &AgentContent) -> Option<&'static str> {
    if c.name.trim().is_empty() {
        Some("Give the agent a name.")
    } else if c.prompt.trim().is_empty() {
        Some("Write the prompt of the agent.")
    } else if c
        .triggers
        .iter()
        .any(|t| matches!(t, Trigger::Schedule { at, .. } if !is_time(at)))
    {
        Some("A time of a schedule looks like 09:00.")
    } else if c
        .turn_tokens
        .is_some_and(|n| !(20_000..=10_000_000).contains(&n))
    {
        Some("The token limit is from 20,000 to 10,000,000.")
    } else {
        None
    }
}

/// The content of a saved agent, as its form edits it.
pub fn content(a: &AgentView, prompt: &str) -> AgentContent {
    AgentContent {
        name: a.name.clone(),
        purpose: a.purpose.clone(),
        provider: a.provider.id,
        model: a.model.clone(),
        effort: a.effort.clone(),
        access: a.access,
        tools: a.tools.clone(),
        turn_tokens: a.turn_tokens,
        triggers: a.triggers.clone(),
        prompt: prompt.into(),
    }
}

/// `made`, with each field that `now` changed since `then`.
pub fn keep_changes(
    mut made: AgentContent,
    then: &AgentContent,
    now: &AgentContent,
) -> AgentContent {
    macro_rules! keep {
        ($($field:ident),*) => {$(
            if now.$field != then.$field {
                made.$field = now.$field.clone();
            }
        )*};
    }
    keep!(
        name,
        purpose,
        provider,
        model,
        effort,
        access,
        tools,
        turn_tokens,
        triggers,
        prompt
    );
    made
}

/// `Claude · opus · Read`.
pub fn facts(a: &AgentView) -> String {
    format!(
        "{} · {} · {}",
        a.provider.name,
        a.model.as_deref().unwrap_or("default model"),
        access(a.access)
    )
}

pub fn run_state(s: RunState) -> &'static str {
    match s {
        RunState::Running => "Running",
        RunState::Done => "Answered",
        RunState::Nothing => "Nothing to say",
        RunState::Failed => "Failed",
        RunState::CostLimit => "Reached its cost limit",
        RunState::TimeLimit => "Reached its time limit",
        RunState::Stopped => "Stopped",
    }
}

pub fn mark(m: Mark) -> &'static str {
    match m {
        Mark::Seen => "Seen",
        Mark::Approved => "Approved",
        Mark::Rejected => "Rejected",
    }
}

/// `0.12 USD`, or the tokens of a provider that gives no cost.
pub fn cost(usd: Option<f64>, tokens: u64) -> String {
    match usd {
        Some(usd) => format!("{usd:.2} USD"),
        None => format!("{} tokens, no cost given", crate::format::compact(tokens)),
    }
}

/// The last run in one line.
pub fn last_run(run: Option<&TriggerRun>) -> String {
    match run {
        None => "No run yet".into(),
        Some(r) => format!(
            "Last run: {}, {}",
            run_state(r.state).to_lowercase(),
            crate::format::date_of(&r.started_at)
        ),
    }
}

/// The share of the decisions of an agent that the owner approved.
pub fn share(d: &DecisionShare) -> String {
    let of = d.approved + d.rejected;
    if of == 0 {
        return "You have no verdict on a decision of this agent yet. That is too few to tell \
                how good they are."
            .into();
    }
    let counts = format!("You approved {} of {of} of its decisions", d.approved);
    if of < ENOUGH_VERDICTS {
        format!("{counts}. That is too few to tell how good they are.")
    } else {
        let percent = (d.approved as f64 * 100.0 / of as f64).round();
        format!("{counts} ({percent}%).")
    }
}

/// A version as lines of text, to compare.
pub fn sheet(c: &AgentContent) -> String {
    let mut out = format!(
        "Name: {}\nPurpose: {}\nProvider: {}\nModel: {}\n",
        c.name,
        c.purpose,
        c.provider.label(),
        c.model.as_deref().unwrap_or("default"),
    );
    if let Some(effort) = &c.effort {
        out.push_str(&format!("Effort: {effort}\n"));
    }
    out.push_str(&format!("Permission: {}\n", access(c.access)));
    if let Some(tools) = &c.tools {
        out.push_str(&format!("Tools: {}\n", tools.join(", ")));
    }
    if c.provider == ProviderId::Codex
        && let Some(n) = c.turn_tokens
    {
        out.push_str(&format!("Token limit: {n}\n"));
    }
    for t in &c.triggers {
        out.push_str(&format!("Starts on: {}\n", trigger(t)));
    }
    out.push_str("Prompt:\n");
    out.push_str(&c.prompt);
    out
}

/// The change from `old` to `new`, line by line: `-` went away, `+` came. `None` when they are
/// the same.
pub fn diff(old: &str, new: &str) -> Option<String> {
    if old == new {
        return None;
    }
    let (a, b): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    // The length of the longest common run of lines from each pair of places on.
    let mut common = vec![vec![0u32; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            common[i][j] = if a[i] == b[j] {
                common[i + 1][j + 1] + 1
            } else {
                common[i + 1][j].max(common[i][j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::new();
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            out.push(format!("  {}", a[i]));
            (i, j) = (i + 1, j + 1);
        } else if i < a.len() && (j == b.len() || common[i + 1][j] >= common[i][j + 1]) {
            out.push(format!("- {}", a[i]));
            i += 1;
        } else {
            out.push(format!("+ {}", b[j]));
            j += 1;
        }
    }
    Some(out.join("\n"))
}

#[cfg(test)]
mod tests {
    use agentsi_proto::agents_api::{AgentContent, Trigger, Weekday};
    use agentsi_proto::marks_api::DecisionShare;

    use super::*;

    #[test]
    fn a_trigger_says_when_it_starts() {
        let at = |days: Vec<Weekday>| {
            trigger(&Trigger::Schedule {
                days,
                at: "09:00".into(),
            })
        };
        assert_eq!(at(vec![]), "Each day at 09:00");
        assert_eq!(at(vec![Weekday::Fri, Weekday::Mon]), "Mon, Fri at 09:00");
        assert_eq!(
            trigger(&Trigger::Commit {
                branch: Some("release".into())
            }),
            "A commit on release"
        );
    }

    #[test]
    fn a_time_is_an_hour_and_two_digits_of_minutes() {
        for good in ["0:00", "09:30", "23:59"] {
            assert!(is_time(good), "{good}");
        }
        for bad in ["24:00", "9:5", "09:60", "nine", "+9:00", "009:00", ""] {
            assert!(!is_time(bad), "{bad}");
        }
    }

    #[test]
    fn a_content_with_no_name_no_prompt_or_a_bad_time_cannot_be_saved() {
        let mut c = AgentContent {
            name: "QA".into(),
            prompt: "Test.".into(),
            ..AgentContent::default()
        };
        assert_eq!(problem(&c), None);
        c.triggers = vec![Trigger::Schedule {
            days: vec![],
            at: "9".into(),
        }];
        assert!(problem(&c).is_some());
        c.triggers.clear();
        c.turn_tokens = Some(5);
        assert!(problem(&c).is_some());
        c.turn_tokens = None;
        c.name = " ".into();
        assert!(problem(&c).is_some());
    }

    #[test]
    fn a_share_of_few_verdicts_gives_the_counts_and_no_percent() {
        let of = |approved, rejected| {
            share(&DecisionShare {
                approved,
                rejected,
                ..DecisionShare::default()
            })
        };
        assert!(of(0, 0).contains("too few"));
        assert!(of(3, 1).starts_with("You approved 3 of 4"));
        assert!(of(3, 1).contains("too few") && !of(3, 1).contains('%'));
        assert_eq!(of(4, 2), "You approved 4 of 6 of its decisions (67%).");
    }

    #[test]
    fn a_difference_marks_the_lines_that_went_and_came() {
        assert_eq!(diff("a\nb", "a\nb"), None);
        assert_eq!(diff("a\nb\nc", "a\nx\nc").unwrap(), "  a\n- b\n+ x\n  c");
        assert_eq!(diff("a", "a\nb").unwrap(), "  a\n+ b");
    }
}
