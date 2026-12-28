//! The brief that the first meeting of a project asks for (nav-4). Code makes it from the words
//! of the owner, so it costs nothing and says nothing that the owner did not say.

use super::{Error, Result};
use crate::agents::LEAD;
use crate::registry::Product;
use crate::{agents, clock, setup};
use agentsi_proto::meeting_api::{BriefAnswers, BriefAsk, BriefQuestion, BriefState};
use rusqlite::{Connection, params};
use serde_json::{Map, Value, json};
use std::path::Path;

/// When the first objective ends.
const GOAL_DAYS: i64 = 90;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;
/// The most characters of one answer.
const ANSWER_MAX: usize = 2_000;

pub fn ask() -> BriefAsk {
    let question = |field: &str, text: &str| BriefQuestion {
        field: field.into(),
        text: text.into(),
    };
    BriefAsk {
        state: BriefState::Open,
        text: "This is the first meeting of the project. The agents give better answers when \
               they know what it is for. You can skip this."
            .into(),
        questions: vec![
            question("what", "What is this project?"),
            question("audience", "Who is it for?"),
            question("goal", "What must be true in three months?"),
        ],
    }
}

/// Stores the brief of a project that has none. The roles say why each agent is on.
pub fn store(c: &Connection, product: &Product, answers: &BriefAnswers, now_ms: i64) -> Result<()> {
    let clean = |field: &str, text: &str| -> Result<String> {
        let text = text.trim();
        let n = text.chars().count();
        if n == 0 || n > ANSWER_MAX {
            return Err(Error::Invalid(format!(
                "The answer \"{field}\" has 1 to {ANSWER_MAX} characters. This one has {n}."
            )));
        }
        Ok(text.to_string())
    };
    let what = clean("what", &answers.what)?;
    let audience = clean("audience", &answers.audience)?;
    let goal = clean("goal", &answers.goal)?;
    let mut roles = Map::new();
    for id in &product.roles {
        let why = agents::resolve(c, &product.id, id).map(|a| a.content.purpose);
        let why = why.ok().filter(|w| !w.trim().is_empty());
        let fallback = if id == LEAD {
            "Leads the work"
        } else {
            "On the team"
        };
        roles.insert(id.clone(), json!(why.unwrap_or_else(|| fallback.into())));
    }
    let north_stars: Vec<String> = product
        .paths
        .first()
        .map(|p| setup::north_stars(Path::new(p)))
        .unwrap_or_default();
    let due = clock::iso(now_ms + GOAL_DAYS * DAY_MS)[..10].to_string();
    let brief: Value = json!({
        "product": {"what": what, "audience": audience, "stage": "building"},
        "objectives": [{"id": "o1", "text": goal, "signal": "", "due": due}],
        "north_stars": north_stars,
        "sources_of_truth": [],
        "out_of_scope": [],
        "roles": roles,
    });
    c.execute(
        "insert into briefs (product, data) values (?1, ?2) on conflict (product) do nothing",
        params![product.id, brief.to_string()],
    )
    .map_err(crate::Error::from)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::roster::{read_brief, validate_brief};

    #[test]
    fn the_words_of_the_owner_make_a_brief_that_passes_the_check() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("ROADMAP.md"), "r").unwrap();
        let c = agentsi_store::db::open_writer(&dir.path().join("agentsi.db")).unwrap();
        let product = Product {
            id: "p".into(),
            name: "P".into(),
            paths: vec![dir.path().to_string_lossy().into_owned()],
            status: "active".into(),
            roles: vec!["pm".into(), "dev".into()],
        };
        let answers = BriefAnswers {
            what: " A mail client ".into(),
            audience: "People with much mail".into(),
            goal: "Ten people use it each day".into(),
        };
        let empty = BriefAnswers {
            goal: " ".into(),
            ..answers.clone()
        };
        assert!(store(&c, &product, &empty, 0).is_err());
        store(&c, &product, &answers, 0).unwrap();
        let brief = read_brief(&c, "p").unwrap().unwrap();
        assert_eq!(
            validate_brief(&brief, &product, &product.roles),
            Vec::<String>::new()
        );
        assert_eq!(brief.product["what"], "A mail client");
        assert_eq!(brief.north_stars, json!(["ROADMAP.md"]));

        // A brief that came meanwhile stays.
        let other = BriefAnswers {
            what: "Another".into(),
            ..answers
        };
        store(&c, &product, &other, 0).unwrap();
        assert_eq!(
            read_brief(&c, "p").unwrap().unwrap().product["what"],
            "A mail client"
        );
    }
}
