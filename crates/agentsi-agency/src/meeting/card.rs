//! The card of a meeting: a summary, the decisions, and who disagrees with whom. It is made from
//! the stored minutes, so old minutes have one too. Spec: `docs/specs/redesign-m1-meetings.md`.

use crate::agents::{self, ALL};
use crate::marks::decide;
use agentsi_proto::meeting_api::{
    CardAgent, CardDecision, CardDisagreement, CardMissing, CardPosition, Claim, ClaimSource,
    MeetingCard,
};
use agentsi_store::{Result, read};
use rusqlite::Connection;
use serde_json::Value;

fn text(v: &Value, key: &str) -> String {
    let found = v.get(key).and_then(Value::as_str);
    found.unwrap_or_default().trim().to_string()
}

fn list<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v.get(key)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

/// The sources of `v`, each with its `valid` when someone checked it.
fn sources(v: &Value) -> Vec<ClaimSource> {
    list(v, "sources")
        .iter()
        .map(|s| ClaimSource {
            kind: text(s, "type"),
            reference: text(s, "ref"),
            valid: s.get("valid").and_then(Value::as_bool),
        })
        .collect()
}

fn unsourced(sources: &[ClaimSource]) -> bool {
    sources.iter().all(|s| s.valid == Some(false))
}

/// What an agent says must happen. `answer` has the result of the check in its sources.
pub fn claims(answer: &Value) -> Vec<Claim> {
    list(answer, "priorities")
        .iter()
        .map(|p| {
            let sources = sources(p);
            Claim {
                title: text(p, "title"),
                why: text(p, "why"),
                unsourced: unsourced(&sources),
                sources,
            }
        })
        .collect()
}

/// The name of an agent, also of one that is archived. The id when it is gone.
pub fn name_of(c: &Connection, product: &str, id: &str) -> String {
    [product, ALL]
        .iter()
        .find_map(|p| agents::find(c, p, id).ok().flatten())
        .map_or_else(|| id.to_string(), |a| a.content.name)
}

fn agent(c: &Connection, product: &str, id: &str) -> CardAgent {
    CardAgent {
        agent: id.to_string(),
        name: name_of(c, product, id),
    }
}

/// Puts what the owner decided up to now into a decision.
fn status_of(c: &Connection, decision: &mut CardDecision) -> Result<()> {
    let Some(id) = decision.id else {
        return Ok(());
    };
    match read::decision_by_id(c, id)? {
        Some(row) => {
            decision.status = row.status.unwrap_or_else(|| "pending".into());
            decision.reason = row.reason;
            decision.decided_at = row.decided_at.filter(|_| decision.status != "pending");
            decision.waiting = decide::waiting(c, id)?;
        }
        // The owner cleared the minutes.
        None => decision.id = None,
    }
    Ok(())
}

/// Puts what the owner decided up to now into a stored card.
pub fn refresh(c: &Connection, card: &mut MeetingCard) -> Result<()> {
    card.decisions.iter_mut().try_for_each(|d| status_of(c, d))
}

/// The card of minutes, with at most `limit` decisions. `None`: there are no such minutes.
pub fn card(c: &Connection, id: &str, limit: usize) -> Result<Option<MeetingCard>> {
    let Some(m) = read::minutes(c, id)? else {
        return Ok(None);
    };
    let product = text(&m, "product");
    let rows = read::decisions_of_minutes(c, id)?;
    let priorities = list(&m, "priorities");
    let all = list(&m, "decisions");
    let mut decisions = Vec::new();
    // A decision has the position of its row.
    for (i, d) in all.iter().enumerate().take(limit) {
        let row = rows.get(i);
        let mut sources = sources(d);
        if d.get("sources").is_none() {
            // Old minutes: a decision has the sources of the priorities that it covers.
            for p in list(d, "priorities") {
                let linked = p.as_u64().and_then(|p| priorities.get(p as usize));
                for s in linked.map(self::sources).unwrap_or_default() {
                    if !sources.contains(&s) {
                        sources.push(s);
                    }
                }
            }
        }
        let by = row.and_then(|r| r.agent.as_deref());
        let mut decision = CardDecision {
            id: row.map(|r| r.id),
            text: text(d, "text"),
            why: text(d, "why"),
            action: Some(text(d, "action")).filter(|a| !a.is_empty()),
            by: by.map(|id| agent(c, &product, id)),
            unsourced: unsourced(&sources),
            sources,
            status: "pending".into(),
            reason: None,
            decided_at: None,
            waiting: None,
        };
        status_of(c, &mut decision)?;
        decisions.push(decision);
    }
    let disagreements = list(&m, "disagreements")
        .iter()
        .map(|d| CardDisagreement {
            topic: text(d, "topic"),
            positions: list(d, "positions")
                .iter()
                .map(|p| CardPosition {
                    by: agent(c, &product, &text(p, "role")),
                    view: text(p, "view"),
                })
                .collect(),
        })
        .collect();
    let missing = list(&m, "missing")
        .iter()
        .map(|x| CardMissing {
            by: agent(c, &product, &text(x, "agent")),
            reason: text(x, "reason"),
        })
        .collect();
    let failures = list(m.get("check").unwrap_or(&Value::Null), "failures");
    let usage = read::usage(c, id)?;
    // A provider that gives no cost has none in its row.
    let tokens: i64 = usage
        .iter()
        .filter(|u| u.cost_usd.is_none())
        .map(|u| {
            [u.input_tokens, u.output_tokens, u.cache_read, u.cache_write]
                .into_iter()
                .flatten()
                .sum::<i64>()
        })
        .sum();
    Ok(Some(MeetingCard {
        minutes: id.to_string(),
        question: text(&m, "question"),
        summary: text(&m, "summary"),
        decisions,
        decisions_total: all.len() as u32,
        disagreements,
        missing,
        failures: failures
            .iter()
            .filter_map(|f| f.as_str().map(String::from))
            .collect(),
        cost_usd: usage.iter().filter_map(|u| u.cost_usd).sum(),
        tokens: (tokens > 0).then_some(tokens as u64),
    }))
}

/// The card as plain sentences. It has no words of its own, because it is in the language of the
/// owner.
pub fn spoken(card: &MeetingCard) -> String {
    let mut parts = vec![card.summary.clone()];
    parts.extend(card.decisions.iter().enumerate().map(|(i, d)| {
        let why = Some(&d.why).filter(|w| !w.is_empty());
        let why = why.map(|w| format!(" {w}")).unwrap_or_default();
        format!("{}. {}{why}", i + 1, sentence(&d.text))
    }));
    parts.extend(card.disagreements.iter().map(|d| {
        let views: Vec<String> = d
            .positions
            .iter()
            .map(|p| format!("{}: {}", p.by.name, sentence(&p.view)))
            .collect();
        format!("{} {}", sentence(&d.topic), views.join(" "))
    }));
    parts.retain(|p| !p.trim().is_empty());
    parts.join("\n\n")
}

/// The text with a mark at its end, so a voice makes a pause.
fn sentence(text: &str) -> String {
    let text = text.trim();
    if text.is_empty() || text.ends_with(['.', '!', '?', ':', '…']) {
        text.to_string()
    } else {
        format!("{text}.")
    }
}

/// What the agent in charge gets with the next message: the question, each answer and the card.
pub struct Told<'a> {
    pub question: &'a str,
    /// The name and the id of each agent, its text and what it says beside it.
    pub answers: &'a [(CardAgent, String, Vec<Claim>, Vec<String>)],
    /// All the decisions.
    pub card: Option<&'a MeetingCard>,
    /// Why there is no card.
    pub no_card: Option<&'a str>,
}

fn told_sources(sources: &[ClaimSource]) -> String {
    let all: Vec<String> = sources
        .iter()
        .map(|s| {
            let missing = if s.valid == Some(false) {
                " (not found)"
            } else {
                ""
            };
            format!("{} {}{missing}", s.kind, s.reference)
        })
        .collect();
    if all.is_empty() {
        "no source".into()
    } else {
        all.join(", ")
    }
}

pub fn told(t: &Told) -> String {
    let mut out = vec![format!(
        "The owner asked all the agents of the project in this conversation: \"{}\". This is the \
         meeting. The owner saw it. The owner talks to you about it now.",
        t.question
    )];
    for (who, text, claims, concerns) in t.answers {
        out.push(format!(
            "<answer from=\"{}\" name=\"{}\">",
            who.agent, who.name
        ));
        out.push(text.clone());
        out.extend(claims.iter().map(|c| {
            format!(
                "- {}: {} (sources: {})",
                c.title,
                c.why,
                told_sources(&c.sources)
            )
        }));
        out.extend(concerns.iter().map(|c| format!("- Risk: {c}")));
        out.push("</answer>".into());
    }
    if let Some(card) = t.card {
        out.push(format!("<card minutes=\"{}\">", card.minutes));
        out.push(format!("Summary: {}", card.summary));
        for d in &card.decisions {
            let id = d.id.map(|id| format!(" {id}")).unwrap_or_default();
            let by = d.by.as_ref().map(|b| format!(", proposed by {}", b.agent));
            out.push(format!(
                "- Decision{id} ({}{}): {} Why: {} (sources: {})",
                d.status,
                by.unwrap_or_default(),
                sentence(&d.text),
                sentence(&d.why),
                told_sources(&d.sources)
            ));
        }
        for d in &card.disagreements {
            let views: Vec<String> = d
                .positions
                .iter()
                .map(|p| format!("{}: {}", p.by.agent, p.view))
                .collect();
            out.push(format!("- Disagreement, {}: {}", d.topic, views.join("; ")));
        }
        out.extend(
            card.missing
                .iter()
                .map(|m| format!("- {} did not answer: {}", m.by.agent, m.reason)),
        );
        out.push("</card>".into());
    }
    if let Some(why) = t.no_card {
        out.push(format!("The meeting has no card: {why}"));
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn db() -> (tempfile::TempDir, Connection) {
        let dir = tempfile::tempdir().unwrap();
        let conn = agentsi_store::db::open_writer(&dir.path().join("agentsi.db")).unwrap();
        (dir, conn)
    }

    #[test]
    fn old_minutes_give_a_card_with_the_sources_of_their_priorities() {
        let (_dir, c) = db();
        let m = json!({
            "id": "m", "product": "p", "question": "What now?",
            "priorities": [{"title": "T", "sources": [{"type": "path", "ref": "a.md"}]},
                           {"title": "U", "sources": [{"type": "path", "ref": "a.md"}]}],
            "decisions": [{"text": "Do T", "why": "W", "priorities": [0, 1, 7]}, {"text": "Do U", "why": ""}],
            "script": [{"role": "pm", "text": "Hello"}],
        });
        c.execute(
            "insert into minutes (id, product, data) values ('m', 'p', ?1)",
            [m.to_string()],
        )
        .unwrap();
        c.execute_batch(
            "insert into decisions (product, minutes_id, text, status, decided_at, reason, agent) values
               ('p', 'm', 'Do T', 'rejected', 't', 'Too early', 'dev'), ('p', 'm', 'Do U', 'pending', 'undone', null, null);",
        )
        .unwrap();
        let one = card(&c, "m", 1).unwrap().unwrap();
        assert_eq!((one.decisions.len(), one.decisions_total), (1, 2));
        let d = &one.decisions[0];
        assert_eq!((d.sources.len(), d.unsourced), (1, false));
        assert_eq!(
            (d.status.as_str(), d.reason.as_deref()),
            ("rejected", Some("Too early"))
        );
        assert_eq!(d.by.as_ref().unwrap().agent, "dev");
        let all = card(&c, "m", usize::MAX).unwrap().unwrap();
        assert!(all.decisions[1].unsourced && all.decisions[1].decided_at.is_none());
        assert!(card(&c, "none", 3).unwrap().is_none());

        // A decision that was cleared stays readable in a stored card.
        let mut kept = all.clone();
        c.execute("delete from decisions", []).unwrap();
        refresh(&c, &mut kept).unwrap();
        assert_eq!(
            (kept.decisions[0].id, kept.decisions[0].text.as_str()),
            (None, "Do T")
        );
    }

    #[test]
    fn a_claim_is_unsourced_when_none_of_its_sources_is_there() {
        let answer = json!({"priorities": [
            {"title": "a", "sources": [{"type": "path", "ref": "x", "valid": false}]},
            {"title": "b", "sources": [{"type": "path", "ref": "x", "valid": false}, {"type": "path", "ref": "y", "valid": true}]},
            {"title": "c", "sources": []}]});
        let marked: Vec<bool> = claims(&answer).iter().map(|c| c.unsourced).collect();
        assert_eq!(marked, [true, false, true]);
    }
}
