use super::*;
use crate::Store;
use std::time::{Duration, Instant};

fn store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("agentsi.db")).unwrap();
    (dir, store)
}

fn thread(c: &Connection, id: &str, product: &str) {
    let new = New {
        id,
        product,
        agent: "pm",
        provider: "claude",
        at: "2026-12-01T00:00:00.000Z",
        parent: None,
    };
    add(c, &new).unwrap();
}

fn say(c: &Connection, thread: &str, kind: &str, text: &str, at: &str) -> i64 {
    let item = NewItem {
        kind: kind.into(),
        body: serde_json::json!({"kind": kind, "text": text}).to_string(),
        at: at.into(),
        ..NewItem::default()
    };
    add_item(c, thread, &item).unwrap().unwrap()
}

#[test]
fn a_project_has_many_conversations_and_the_newest_message_is_first() {
    let (_d, s) = store();
    s.write(|tx| {
        for (id, product) in [("a", "alpha"), ("b", "alpha"), ("c", "beta")] {
            thread(tx, id, product);
        }
        say(tx, "a", "owner", "hi", "2026-12-03T00:00:00.000Z");
        let ids = |f: &Filter| -> Vec<String> {
            list(tx, f).unwrap().into_iter().map(|t| t.id).collect()
        };
        let all = Filter {
            limit: 10,
            ..Filter::default()
        };
        assert_eq!(ids(&all), ["a", "c", "b"]);
        let alpha = Filter {
            product: Some("alpha"),
            ..all.clone()
        };
        assert_eq!(ids(&alpha), ["a", "b"]);
        // A page goes on after the last one, also between two with the same time.
        let page = Filter { limit: 2, ..all };
        let last = list(tx, &page)?.pop().unwrap();
        let next = Filter {
            before: Some((&last.updated_at, last.n)),
            ..page
        };
        assert_eq!(ids(&next), ["b"]);

        assert_eq!(newest(tx, "alpha")?.as_deref(), Some("b"));
        assert_eq!(newest_with_owner(tx, "alpha")?.as_deref(), Some("a"));
        set_archived(tx, "b", Some("t"))?;
        assert_eq!(newest(tx, "alpha")?.as_deref(), Some("a"));
        assert_eq!(ids(&alpha), ["a"]);
        let archive = Filter {
            archived: true,
            ..alpha
        };
        assert_eq!(ids(&archive), ["b"]);
        set_archived(tx, "b", None)?;
        assert_eq!(newest(tx, "alpha")?.as_deref(), Some("b"));
        Ok(())
    })
    .unwrap();
}

#[test]
fn items_count_up_in_each_conversation_and_page_both_ways() {
    let (_d, s) = store();
    s.write(|tx| {
        thread(tx, "a", "alpha");
        thread(tx, "b", "alpha");
        for n in 1..=5 {
            assert_eq!(say(tx, "a", "reply", "x", "t"), n);
        }
        assert_eq!(say(tx, "b", "owner", "x", "t"), 1);
        assert_eq!(add_item(tx, "gone", &NewItem::default())?, None);
        let seqs = |before, after| -> Vec<i64> {
            let rows = items(tx, "a", before, after, 2).unwrap();
            rows.into_iter().map(|r| r.seq).collect()
        };
        assert_eq!(seqs(None, None), [4, 5]);
        assert_eq!(seqs(Some(4), None), [2, 3]);
        assert_eq!(seqs(None, Some(2)), [3, 4]);
        assert_eq!(ends(tx, "a")?, Some((1, 5)));
        assert!(set_item(tx, "a", 2, r#"{"a":2}"#, Some("out"))?);
        assert!(!set_item(tx, "a", 9, "{}", None)?);
        let (two, output) = item(tx, "a", 2)?.unwrap();
        assert_eq!(
            (two.body.as_str(), output.as_deref()),
            (r#"{"a":2}"#, Some("out"))
        );
        assert_eq!(items(tx, "b", None, None, 9)?[0].turn, Some(1));
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_blank_conversation_has_nothing_of_the_owner() {
    let (_d, s) = store();
    s.write(|tx| {
        thread(tx, "a", "alpha");
        assert!(is_blank(tx, "a")?);
        set_draft(tx, "a", r#"{"text":"later"}"#)?;
        assert!(!is_blank(tx, "a")?);
        set_draft(tx, "a", "{}")?;
        enqueue(tx, "a", "{}", "t")?;
        assert!(!is_blank(tx, "a")?);
        assert!(!is_blank(tx, "gone")?);
        Ok(())
    })
    .unwrap();
}

#[test]
fn the_queue_keeps_its_order_and_a_changed_message_is_not_taken() {
    let (_d, s) = store();
    s.write(|tx| {
        thread(tx, "a", "alpha");
        let ids: Vec<i64> = (0..4)
            .map(|n| enqueue(tx, "a", &n.to_string(), "t").unwrap())
            .collect();
        let bodies = || -> Vec<String> {
            let all = queue(tx, "a").unwrap();
            all.into_iter().map(|q| q.body).collect()
        };
        order_queue(tx, "a", &[ids[2], ids[0]])?;
        assert_eq!(bodies(), ["2", "0", "1", "3"]);
        assert!(edit_queued(tx, "a", ids[2], "20")?);
        assert!(!dequeue(tx, "a", ids[2], Some("2"))?);
        assert!(dequeue(tx, "a", ids[2], Some("20"))?);
        assert!(!edit_queued(tx, "a", ids[2], "x")?);
        assert_eq!(get(tx, "a")?.unwrap().queued, 3);
        assert_eq!(clear_queue(tx, "a")?, 3);
        assert!(bodies().is_empty());
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_change_of_the_project_reaches_each_conversation_once() {
    let (_d, s) = store();
    s.write(|tx| {
        for id in ["a", "b", "c"] {
            thread(tx, id, "alpha");
        }
        thread(tx, "other", "beta");
        for id in ["a", "b", "other"] {
            say(tx, id, "owner", "hi", "2026-12-02T00:00:00.000Z");
        }
        say(tx, "b", "note", "old", "2026-12-01T00:00:00.000Z");
        say(tx, "b", "note", "new", "2026-12-03T00:00:00.000Z");
        add_item(
            tx,
            "b",
            &NewItem {
                kind: "note".into(),
                body: r#"{"text":"mine","only_here":true}"#.into(),
                at: "2026-12-03T00:00:00.001Z".into(),
                ..NewItem::default()
            },
        )?;
        let texts = |id: &str| -> Vec<String> {
            let all = unsent(tx, id).unwrap();
            all.into_iter().map(|(_, body)| body).collect()
        };
        assert_eq!(gather_notes(tx, "a")?.len(), 1);
        assert!(texts("a")[0].contains("new"), "{:?}", texts("a"));
        // The copy does not go back to where it came from, and does not come twice.
        assert!(gather_notes(tx, "a")?.is_empty());
        assert!(gather_notes(tx, "b")?.is_empty());
        assert!(gather_notes(tx, "c")?.is_empty(), "it has no owner message");
        assert!(gather_notes(tx, "other")?.is_empty());
        let seqs: Vec<i64> = unsent(tx, "a")?.into_iter().map(|(seq, _)| seq).collect();
        mark_sent(tx, "a", &seqs)?;
        assert!(texts("a").is_empty());
        Ok(())
    })
    .unwrap();
}

#[test]
fn an_image_that_nothing_names_goes_after_a_day() {
    let (_d, s) = store();
    s.write(|tx| {
        thread(tx, "a", "alpha");
        let put = |id: &str, at: &str| {
            let image = Image {
                id: id.into(),
                name: "x.png".into(),
                mime: "image/png".into(),
                bytes: vec![1, 2],
            };
            add_image(tx, "a", &image, at).unwrap();
        };
        for id in ["loose", "draft", "queue", "sent"] {
            put(id, "2026-12-01T00:00:00.000Z");
        }
        set_draft(tx, "a", r#"{"id":"draft"}"#)?;
        enqueue(tx, "a", r#"{"id":"queue"}"#, "t")?;
        say(tx, "a", "owner", "sent", "t");
        put("soon", "2026-12-01T23:00:00.000Z");
        assert!(image(tx, "a", "loose")?.is_some());
        put("late", "2026-12-02T01:00:00.000Z");
        assert!(image(tx, "a", "loose")?.is_none());
        for id in ["draft", "queue", "sent", "soon", "late"] {
            assert!(image(tx, "a", id)?.is_some(), "{id}");
        }
        assert!(image(tx, "b", "late")?.is_none(), "another conversation");
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_delete_leaves_no_row_and_no_word_in_the_search() {
    let (_d, s) = store();
    s.write(|tx| {
        thread(tx, "a", "alpha");
        thread(tx, "b", "alpha");
        for id in ["a", "b"] {
            set_title(tx, id, "Retry rule")?;
            say(tx, id, "reply", "The limit is read twice", "t");
            enqueue(tx, id, "{}", "t")?;
        }
        assert!(delete(tx, "a")?);
        assert!(!delete(tx, "a")?);
        for table in ["threads", "thread_agents", "thread_items", "thread_queue"] {
            let n: i64 =
                tx.query_row(&format!("select count(*) from {table}"), [], |r| r.get(0))?;
            assert_eq!(n, 1, "{table}");
        }
        let left = |q: &str| search(tx, q, None, 9).unwrap().len();
        assert_eq!((left("retry"), left("twice")), (1, 1));
        for fts in ["threads_fts", "thread_messages_fts"] {
            tx.execute(
                &format!("insert into {fts} ({fts}, rank) values ('integrity-check', 1)"),
                [],
            )?;
        }
        Ok(())
    })
    .unwrap();
}

#[test]
fn search_finds_titles_and_messages_of_all_projects_and_of_the_archive() {
    let (_d, s) = store();
    s.write(|tx| {
        thread(tx, "a", "alpha");
        thread(tx, "b", "beta");
        thread(tx, "c", "beta");
        set_title(tx, "a", "Precios de España")?;
        say(tx, "b", "owner", "Is the pricing page ready?", "t");
        say(tx, "b", "reply", "The pricing page has no price.", "t");
        say(tx, "b", "tool", "pricing", "t");
        say(tx, "c", "owner", "nothing", "t");
        set_archived(tx, "b", Some("t"))?;
        let ids = |q: &str, p: Option<&str>| -> Vec<String> {
            let all = search(tx, q, p, 9).unwrap();
            all.into_iter().map(|f| f.thread.id).collect()
        };
        assert_eq!(ids("espana", None), ["a"], "with no accent");
        assert_eq!(ids("pric", None), ["b"], "the start of the last word");
        assert_eq!(ids("page pric", None), ["b"]);
        assert!(ids("page nothing", None).is_empty(), "each word");
        assert!(ids("pricing", Some("alpha")).is_empty());
        assert_eq!(ids("pricing", Some("beta")), ["b"]);
        assert!(ids(" -\"* ", None).is_empty());
        assert!(ids("AND", None).is_empty(), "no operator");
        let found = search(tx, "pricing", None, 9)?;
        assert!(!found[0].in_title);
        assert_eq!(found[0].hits.len(), 2, "a tool is no message");
        assert_eq!(found[0].hits[0].seq, 2, "the newest first");
        assert_eq!(
            found[0].hits[0].snippet,
            "The \u{2}pricing\u{3} page has no price."
        );
        // A rename moves the words.
        set_title(tx, "a", "Tarifas")?;
        assert!(ids("espana", None).is_empty());
        assert_eq!(ids("tarifas", None), ["a"]);
        Ok(())
    })
    .unwrap();
}

#[test]
fn search_is_fast_with_ten_thousand_messages() {
    let (_d, s) = store();
    s.write(|tx| {
        for t in 0..100 {
            let id = format!("t{t}");
            thread(tx, &id, if t % 2 == 0 { "alpha" } else { "beta" });
            for n in 0..100 {
                let text = format!(
                    "message {n} of {t} says that the common word is here {}",
                    "and more text ".repeat(20)
                );
                say(tx, &id, "reply", &text, "t");
            }
        }
        say(tx, "t0", "reply", "one needle", "t");
        Ok(())
    })
    .unwrap();
    let timed = |q: &str, limit: usize, n: usize| {
        let start = Instant::now();
        let found = s.read(|c| search(c, q, None, limit)).unwrap();
        assert_eq!(found.len(), n, "{q}");
        start.elapsed()
    };
    timed("needle", 50, 1);
    // About 0.2 ms, 80 ms and 150 ms in a debug build. The limits leave room for a busy machine.
    assert!(timed("needle", 50, 1) < Duration::from_millis(200));
    assert!(timed("common", 50, 50) < Duration::from_millis(1_000));
    // Also the oldest one, behind thousands of newer messages with the word.
    assert!(timed("common", 100, 100) < Duration::from_millis(1_000));
}
