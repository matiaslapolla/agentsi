//! The Search of the app in the minutes, the stories and the tickets. A project has some hundreds
//! of them, so a read of each one at a key is fast, and needs no index that can be old.

use agentsi_proto::search_api::{SearchHit, SearchKind};
use agentsi_store::Result;
use rusqlite::{Connection, params};
use unicode_normalization::UnicodeNormalization as _;
use unicode_normalization::char::is_combining_mark;

/// The characters of a snippet before the found word, and all of them.
const BEFORE: usize = 30;
const SNIPPET: usize = 120;

/// The products that the owner sees, and the rows of a kind that are not in the archive.
const LIVE: &str = "product in (select id from products where roster is not null)
    and product not in (select product from archive_records where kind = 'product')
    and (?1 is null or product = ?1)";

fn sql(kind: SearchKind) -> String {
    match kind {
        SearchKind::Minutes => format!(
            "select product, id, coalesce(nullif(question, ''), id),
               coalesce((select group_concat(coalesce(title, '') || ' ' || coalesce(why, ''), ' ')
                         from priorities where minutes_id = minutes.id), '')
               || ' ' ||
               coalesce((select group_concat(coalesce(text, ''), ' ')
                         from decisions where minutes_id = minutes.id), ''),
               coalesce(created_at, '')
             from minutes where {LIVE} and data is not null
               and not exists (select 1 from archive_records a where a.product = minutes.product
                               and a.kind = 'minutes' and a.ref = minutes.id)"
        ),
        SearchKind::Story => format!(
            "select product, id, coalesce(json_extract(data, '$.title'), id),
               coalesce(json_extract(data, '$.i_want'), '') || ' ' ||
               coalesce(json_extract(data, '$.so_that'), '') || ' ' ||
               coalesce((select group_concat(json_extract(value, '$.text'), ' ')
                         from json_each(stories.data, '$.criteria')), ''),
               coalesce(json_extract(data, '$.updated_at'), '')
             from stories where {LIVE}
               and not exists (select 1 from archive_records a where a.product = stories.product
                               and a.kind = 'story' and a.ref = stories.id)"
        ),
        SearchKind::Ticket => {
            format!("select product, id, title, body, updated_at from tickets where {LIVE}")
        }
    }
}

/// `text` with no accents and in lowercase, one or more characters for each one of `text`.
fn fold(c: char) -> impl Iterator<Item = char> {
    c.nfd()
        .filter(|c| !is_combining_mark(*c))
        .flat_map(char::to_lowercase)
}

fn folded(text: &str) -> String {
    // Most text, and much faster.
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    text.chars().flat_map(fold).collect()
}

/// The words of `text` around the first place where a word of `words` is.
fn snippet(text: &str, words: &[String]) -> Option<String> {
    let chars: Vec<char> = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .collect();
    // Where each character of the folded text comes from.
    let (mut low, mut from) = (String::new(), Vec::new());
    for (i, c) in chars.iter().enumerate() {
        for f in fold(*c) {
            from.resize(low.len() + f.len_utf8(), i);
            low.push(f);
        }
    }
    let at = words.iter().filter_map(|w| low.find(w.as_str())).min()?;
    let hit = from.get(at).copied()?;
    let mut start = hit.saturating_sub(BEFORE);
    if start > 0 {
        // Not in the middle of a word.
        start = (start..hit)
            .find(|&i| chars[i] == ' ')
            .map_or(hit, |i| i + 1);
    }
    let end = (start + SNIPPET).min(chars.len());
    let mut out: String = chars[start..end].iter().collect();
    if start > 0 {
        out.insert(0, '…');
    }
    if end < chars.len() {
        out.push('…');
    }
    Some(out)
}

/// The things of `kind` that have each word of `query`, or whose id starts with it.
pub fn find(
    c: &Connection,
    kind: SearchKind,
    query: &str,
    product: Option<&str>,
    limit: usize,
) -> Result<Vec<SearchHit>> {
    let words: Vec<String> = query.split_whitespace().map(folded).collect();
    if words.iter().all(String::is_empty) {
        return Ok(Vec::new());
    }
    let mut found: Vec<(u8, SearchHit)> = Vec::new();
    let mut stmt = c.prepare_cached(&sql(kind))?;
    let mut rows = stmt.query(params![product])?;
    while let Some(r) = rows.next()? {
        let (id, title, body): (String, String, String) = (r.get(1)?, r.get(2)?, r.get(3)?);
        let (low_id, low_title) = (folded(&id), folded(&title));
        let in_title = words.iter().all(|w| low_title.contains(w.as_str()));
        let rank = if words.len() == 1 && low_id == words[0] {
            0
        } else if in_title {
            1
        } else if words.len() == 1 && low_id.contains(words[0].as_str()) {
            2
        } else {
            let low_body = folded(&body);
            let has = |w: &String| low_title.contains(w.as_str()) || low_body.contains(w.as_str());
            if !words.iter().all(has) {
                continue;
            }
            3
        };
        let hit = SearchHit {
            product: r.get(0)?,
            snippet: (rank == 3).then(|| snippet(&body, &words)).flatten(),
            id,
            title,
            at: r.get(4)?,
        };
        found.push((rank, hit));
    }
    found.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| b.1.at.cmp(&a.1.at))
            .then_with(|| b.1.id.cmp(&a.1.id))
    });
    found.truncate(limit);
    Ok(found.into_iter().map(|(_, h)| h).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn data() -> (tempfile::TempDir, Connection) {
        let dir = tempfile::tempdir().unwrap();
        let c = agentsi_store::db::open_writer(&dir.path().join("t.db")).unwrap();
        c.execute_batch(
            r#"insert into products (id, name, status, roster) values
                 ('a', 'A', 'active', '["pm"]'), ('b', 'B', 'active', '["pm"]'),
                 ('gone', 'G', 'active', null), ('away', 'W', 'active', '["pm"]');
               insert into archive_records values ('away', 'product', ''), ('a', 'story', 'S002');
               insert into tickets (product, id, kind, state, title, body, author, updated_by,
                   created_at, updated_at)
                 select column1, column2, 'todo', column3, column4, column5, '{}', '{}', 't', column6 from (values
                   ('a', 'C001', 'open', 'Réessayer the queue', '', '2026-01-01'),
                   ('a', 'C002', 'done', 'Text of the mail', 'It says that the queue is late', '2026-01-03'),
                   ('b', 'C001', 'open', 'A queue for the printer', '', '2026-01-02'),
                   ('gone', 'C001', 'open', 'queue', '', '2026-01-02'),
                   ('away', 'C001', 'open', 'queue', '', '2026-01-02'));
               insert into stories values
                 ('a', 'S001', '{"title":"Retry","i_want":"no lost job","so_that":"x","criteria":[{"text":"It waits 100% of 8 s"}],"updated_at":"2026-01-01"}'),
                 ('a', 'S002', '{"title":"Retry again","updated_at":"2026-01-01"}');
               insert into minutes (id, product, question, status, created_at, data) values
                 ('2026-01-01-launch', 'a', 'When do we launch?', 'valid', '2026-01-01', '{}');
               insert into priorities (minutes_id, idx, title, why) values
                 ('2026-01-01-launch', 1, 'Fix the retry', 'Jobs get lost');
               insert into decisions (product, minutes_id, text) values
                 ('a', '2026-01-01-launch', 'Launch on Monday');"#,
        )
        .unwrap();
        (dir, c)
    }

    fn ids(hits: &[SearchHit]) -> Vec<String> {
        hits.iter()
            .map(|h| format!("{}/{}", h.product, h.id))
            .collect()
    }

    #[test]
    fn a_title_wins_over_a_text_and_what_is_away_does_not_come() {
        let (_d, c) = data();
        let of = |q: &str| find(&c, SearchKind::Ticket, q, None, 20).unwrap();
        let hits = of("QUEUE");
        assert_eq!(ids(&hits), ["b/C001", "a/C001", "a/C002"]);
        assert_eq!(hits[0].snippet, None);
        assert_eq!(
            hits[2].snippet.as_deref(),
            Some("It says that the queue is late")
        );
        assert_eq!(ids(&of("reess que")), ["a/C001"], "accents and parts");
        assert_eq!(ids(&of("c002")), ["a/C002"]);
        assert!(of("queue nothing").is_empty());
        assert!(of("  ").is_empty());
        let one = find(&c, SearchKind::Ticket, "queue", Some("b"), 20).unwrap();
        assert_eq!(ids(&one), ["b/C001"]);
        assert_eq!(
            find(&c, SearchKind::Ticket, "queue", None, 1)
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn the_criteria_of_a_story_and_the_decisions_of_a_meeting_are_found() {
        let (_d, c) = data();
        let story = |q: &str| ids(&find(&c, SearchKind::Story, q, None, 20).unwrap());
        assert_eq!(story("retry"), ["a/S001"], "S002 is in the archive");
        assert_eq!(story("100%"), ["a/S001"], "a sign is a sign");
        assert!(story("1_0").is_empty());
        let minutes = |q: &str| ids(&find(&c, SearchKind::Minutes, q, None, 20).unwrap());
        for q in ["launch?", "monday", "retry", "lost jobs"] {
            assert_eq!(minutes(q), ["a/2026-01-01-launch"], "{q}");
        }
    }

    #[test]
    fn a_snippet_of_a_long_text_starts_at_a_word_near_the_hit() {
        let text = format!(
            "{} İstanbul élan wörd {}",
            "abc ".repeat(40),
            "xyz ".repeat(80)
        );
        let s = snippet(&text, &["word".into()]).unwrap();
        assert!(
            s.starts_with("…abc") && s.contains("wörd") && s.ends_with('…'),
            "{s}"
        );
        assert!(s.chars().count() <= SNIPPET + 2);
        assert_eq!(snippet("short", &["none".into()]), None);
    }

    #[test]
    fn ten_thousand_tickets_are_fast() {
        let (_d, c) = data();
        let body = "The words of a ticket with some length. ".repeat(20);
        for n in 100..10_100 {
            c.execute(
                "insert into tickets (product, id, kind, state, title, body, author, updated_by,
                   created_at, updated_at) values ('a', ?1, 'todo', 'open', ?2, ?3, '{}', '{}', 't', 't')",
                params![format!("C{n}"), format!("Ticket {n}"), body],
            )
            .unwrap();
        }
        let start = Instant::now();
        find(&c, SearchKind::Ticket, "needle in it", None, 20).unwrap();
        // A debug build. A release is much faster.
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "{:?}",
            start.elapsed()
        );
    }
}
