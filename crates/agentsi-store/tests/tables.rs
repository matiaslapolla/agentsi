//! The schema: one write and read for each table and the checks of the type map.

mod common;

use agentsi_store::Store;
use agentsi_store::schema::{TABLES, table};
use common::{row, select_all, t};
use rusqlite::types::Value;
use std::collections::BTreeSet;

fn store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("agentsi.db")).unwrap();
    (dir, store)
}

fn write_and_read(name: &'static str) {
    let (_dir, store) = store();
    let table = table(name).unwrap();
    let written = row(name, &[]);
    let values = written.clone();
    store
        .write(move |tx| {
            let marks: Vec<String> = (1..=values.len()).map(|k| format!("?{k}")).collect();
            let cols: Vec<&str> = table.columns.iter().map(|c| c.name).collect();
            tx.execute(
                &format!(
                    "insert into \"{name}\" ({}) values ({})",
                    cols.join(", "),
                    marks.join(", ")
                ),
                rusqlite::params_from_iter(values.iter()),
            )?;
            Ok(())
        })
        .unwrap();
    let read = store.read(|c| Ok(select_all(c, table))).unwrap();
    assert_eq!(read, vec![written], "{name} gives back the row it took");
}

fn newest() -> i64 {
    agentsi_store::db::MIGRATIONS.last().unwrap().0.into()
}

macro_rules! table_tests {
    ($($name:ident),* $(,)?) => {
        $(#[test] fn $name() { write_and_read(stringify!($name)); })*

        #[test]
        fn the_tests_cover_each_table() {
            let tested: BTreeSet<&str> = [$(stringify!($name)),*].into_iter().collect();
            let tables: BTreeSet<&str> = TABLES.iter().map(|t| t.name).collect();
            assert_eq!(tested, tables);
        }
    };
}

table_tests!(
    products,
    product_folders,
    settings,
    imports,
    role_files,
    voice_transcripts,
    documents,
    index_state,
    minutes,
    priorities,
    decisions,
    decision_delays,
    usage,
    stories,
    story_logs,
    memory,
    memory_evidence,
    memory_changes,
    learning_off,
    agent_overlays,
    agents,
    agent_versions,
    briefs,
    meeting_log,
    snapshots,
    listens,
    reflections,
    archive_records,
    tickets,
    threads,
    thread_agents,
    thread_items,
    thread_queue,
    thread_images,
    thread_permissions,
    thread_allowed,
    thread_work,
    activity,
    activity_state,
    trigger_on,
    trigger_limits,
    trigger_events,
    trigger_runs,
    trigger_state,
);

#[test]
fn the_sql_schema_has_the_columns_of_the_table_list() {
    let (_dir, store) = store();
    store
        .read(|c| {
            for table in TABLES {
                let mut stmt = c.prepare(&format!(
                    "select name from pragma_table_info('{}') order by cid",
                    table.name
                ))?;
                let cols: Vec<String> = stmt
                    .query_map([], |r| r.get(0))?
                    .collect::<rusqlite::Result<_>>()?;
                let want: Vec<&str> = table.columns.iter().map(|c| c.name).collect();
                assert_eq!(cols, want, "{}", table.name);
                let mut stmt = c.prepare(&format!(
                    "select name from pragma_table_info('{}') where pk > 0 order by pk",
                    table.name
                ))?;
                let key: Vec<String> = stmt
                    .query_map([], |r| r.get(0))?
                    .collect::<rusqlite::Result<_>>()?;
                assert_eq!(key, table.key, "{} key", table.name);
            }
            Ok(())
        })
        .unwrap();
}

#[test]
fn the_schema_lists_the_tables_the_fts_table_and_each_btree_index() {
    let (_dir, store) = store();
    let names = |kind: &'static str| {
        store
            .read(move |c| {
                let mut stmt = c.prepare(
                    "select name from sqlite_schema where type = ?1 and name not like 'sqlite_%'
                     and name not like '%_fts_%' order by name",
                )?;
                Ok(stmt
                    .query_map([kind], |r| r.get::<_, String>(0))?
                    .collect::<rusqlite::Result<BTreeSet<_>>>()?)
            })
            .unwrap()
    };
    let mut tables: BTreeSet<String> = TABLES.iter().map(|t| t.name.to_string()).collect();
    for fts in ["documents_fts", "threads_fts", "thread_messages_fts"] {
        tables.insert(fts.into());
    }
    assert_eq!(names("table"), tables);
    let indexes: BTreeSet<String> = [
        "documents_product_kind_idx",
        "documents_product_scope_idx",
        "minutes_product_idx",
        "decisions_product_status_idx",
        "usage_minutes_idx",
        "memory_changes_agent_idx",
        "memory_evidence_item_idx",
        "memory_product_agent_idx",
        "meeting_log_product_idx",
        "reflections_product_idx",
        "tickets_product_state_idx",
        "activity_product_at_idx",
        "threads_product_idx",
        "thread_items_meeting_idx",
        "thread_items_note_idx",
        "thread_items_open_idx",
        "thread_queue_thread_idx",
        "thread_images_thread_idx",
        "thread_permissions_waiting_idx",
        "thread_permissions_thread_idx",
        "trigger_events_state_idx",
        "trigger_runs_agent_idx",
        "trigger_runs_product_idx",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    assert_eq!(names("index"), indexes);
    let triggers = store
        .read(|c| {
            Ok(c.query_row(
                "select count(*) from sqlite_schema where type = 'trigger'",
                [],
                |r| r.get::<_, i64>(0),
            )?)
        })
        .unwrap();
    assert_eq!(triggers, 9, "three for each search table");
}

#[test]
fn the_checks_of_the_type_map_reject_bad_values() {
    let (_dir, store) = store();
    let bad: Vec<(&'static str, &'static str, Value)> = vec![
        ("stories", "data", t("{not json")),
        ("priorities", "is_new", Value::Integer(2)),
        ("decisions", "status", t("maybe")),
        ("decisions", "kind", t("other")),
        ("minutes", "status", t("unknown")),
        ("documents", "kind", t("note")),
        ("archive_records", "kind", t("other")),
        ("tickets", "kind", t("task")),
        ("tickets", "state", t("closed")),
        ("tickets", "id", t("S001")),
        ("tickets", "author", t("{not json")),
        ("tickets", "links", t("{not json")),
        ("threads", "draft", t("{not json")),
        ("threads", "model_for", t("other")),
        ("threads", "mode", t("root")),
        ("thread_permissions", "state", t("yes")),
        ("thread_permissions", "body", t("{not json")),
        ("thread_allowed", "keys", t("{not json")),
        ("thread_agents", "provider", t("other")),
        ("thread_items", "body", t("{not json")),
        ("thread_items", "sent", Value::Integer(2)),
        ("thread_queue", "body", t("{not json")),
    ];
    for (name, col, value) in bad {
        let table = table(name).unwrap();
        let values = row(name, &[(col, value)]);
        let result = store.write(move |tx| {
            let marks: Vec<String> = (1..=values.len()).map(|k| format!("?{k}")).collect();
            let cols: Vec<&str> = table.columns.iter().map(|c| c.name).collect();
            tx.execute(
                &format!(
                    "insert into \"{name}\" ({}) values ({})",
                    cols.join(", "),
                    marks.join(", ")
                ),
                rusqlite::params_from_iter(values.iter()),
            )?;
            Ok(())
        });
        assert!(result.is_err(), "{name}.{col} takes a bad value");
    }
}

#[test]
fn the_store_sets_wal_foreign_keys_and_the_migration_number() {
    let (dir, store) = store();
    let (mode, version, fk): (String, i64, i64) = store
        .read(|c| {
            Ok((
                c.pragma_query_value(None, "journal_mode", |r| r.get(0))?,
                c.pragma_query_value(None, "user_version", |r| r.get(0))?,
                c.pragma_query_value(None, "foreign_keys", |r| r.get(0))?,
            ))
        })
        .unwrap();
    assert_eq!((mode.as_str(), version, fk), ("wal", newest(), 1));
    drop(store);
    // A second open applies nothing and keeps the rows.
    let again = Store::open(&dir.path().join("agentsi.db")).unwrap();
    assert_eq!(
        again
            .read(|c| Ok(c.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))?))
            .unwrap(),
        newest()
    );
}

#[test]
fn a_database_of_the_first_migration_opens_with_the_later_migrations() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("agentsi.db");
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(agentsi_store::db::MIGRATIONS[0].1)
            .unwrap();
        conn.pragma_update(None, "user_version", 1).unwrap();
        conn.execute("insert into products (id) values ('p')", [])
            .unwrap();
    }
    let store = Store::open(&path).unwrap();
    let (version, tickets, items, products): (i64, i64, i64, i64) = store
        .read(|c| {
            Ok((
                c.pragma_query_value(None, "user_version", |r| r.get(0))?,
                c.query_row("select count(*) from tickets", [], |r| r.get(0))?,
                c.query_row("select count(*) from thread_items", [], |r| r.get(0))?,
                c.query_row("select count(*) from products", [], |r| r.get(0))?,
            ))
        })
        .unwrap();
    assert_eq!((version, tickets, items, products), (newest(), 0, 0, 1));
}

#[test]
fn a_reader_cannot_write() {
    let (_dir, store) = store();
    let result = store.read(|c| Ok(c.execute("insert into products (id) values ('x')", [])?));
    assert!(result.is_err());
}
