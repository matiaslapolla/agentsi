//! The upgrade to a newer schema: the backup before it, a stop at any moment, two processes
//! at once, and a program that is older than the database.
//!
//! Each test upgrades with `later()`: the first four migrations and one that the program
//! does not have yet. So the start is a schema 4 file, whatever the newest schema is.

mod common;

use agentsi_store::backup::backup;
use agentsi_store::db::{MIGRATIONS, open_writer};
use agentsi_store::schema::{TABLES, Table};
use agentsi_store::upgrade::{self, Step};
use agentsi_store::{Error, Result, Store};
use common::{row, select_all};
use rusqlite::Connection;
use rusqlite::types::Value;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, SystemTime};

const DAY: u64 = 86_400;
/// 2026-12-28, 04:40 UTC.
const NOW: u64 = 1_798_432_800;
const FIFTH: &str = "create table later (n integer not null);
    insert into later select count(*) from tickets;
    alter table tickets add column later text;";
const REGISTRY: &str = r#"{"products":["old"]}"#;

fn at(secs: u64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(secs)
}

fn later() -> Vec<(u32, &'static str)> {
    let mut m = MIGRATIONS[..4].to_vec();
    m.push((5, FIFTH));
    m
}

/// A closed database file of `version`, with a row in each table that it has.
fn old_file(root: &Path, version: usize) -> PathBuf {
    let db = root.join("agentsi.db");
    let conn = Connection::open(&db).unwrap();
    conn.pragma_update(None, "journal_mode", "WAL").unwrap();
    for (n, sql) in &MIGRATIONS[..version] {
        conn.execute_batch(sql).unwrap();
        conn.pragma_update(None, "user_version", n).unwrap();
    }
    for table in TABLES {
        let columns: Vec<String> = conn
            .prepare("select name from pragma_table_info(?1)")
            .unwrap()
            .query_map([table.name], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        if columns.is_empty() {
            continue;
        }
        let new_row = row(table.name, &[]);
        let values: Vec<Value> = columns
            .iter()
            .map(|name| {
                let at = table.columns.iter().position(|c| c.name == name);
                // `products.paths` is not in the newest schema.
                at.map_or_else(
                    || Value::Text(r#"["/x/old"]"#.into()),
                    |i| new_row[i].clone(),
                )
            })
            .collect();
        let marks: Vec<String> = (1..=values.len()).map(|k| format!("?{k}")).collect();
        conn.execute(
            &format!(
                "insert into \"{}\" ({}) values ({})",
                table.name,
                columns.join(", "),
                marks.join(", ")
            ),
            rusqlite::params_from_iter(values.iter()),
        )
        .unwrap();
    }
    // The desk conversation is not in the newest schema.
    if (3..8).contains(&version) {
        conn.execute_batch(
            r#"insert into desk_sessions (product, session, created_at) values ('p', 'u', '2026-11-02T10:00:00.000Z');
               insert into desk_items values ('p', 1, 'owner', '{"kind":"owner","text":"Hi"}', 0, '2026-11-02T10:00:01.000Z');"#,
        )
        .unwrap();
    }
    conn.close().unwrap();
    std::fs::write(root.join("agentsi.config.json"), REGISTRY).unwrap();
    db
}

/// A schema 4 file with a row in each table and enough text for a copy of several steps.
fn schema_4() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let db = old_file(dir.path(), 4);
    let conn = Connection::open(&db).unwrap();
    conn.execute(
        "insert into snapshots (product, minutes_id, body) values ('p', 'big', hex(zeroblob(5000000)))",
        [],
    )
    .unwrap();
    conn.close().unwrap();
    (dir, db)
}

fn upgrade_at(db: &Path, now: u64, step: &mut dyn FnMut(Step)) -> Result<u32> {
    let mut conn = Connection::open(db)?;
    agentsi_store::db::configure(&conn)?;
    upgrade::run(&mut conn, db.parent().unwrap(), &later(), at(now), step)
}

fn version(db: &Path) -> u32 {
    Connection::open(db)
        .unwrap()
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap()
}

fn assert_sound(db: &Path) {
    let check: String = Connection::open(db)
        .unwrap()
        .query_row("pragma integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(check, "ok");
}

/// The rows of a table with the columns that schema 10 has: schema 11 adds two at the end of the
/// minutes and of the decisions.
fn old_columns(conn: &Connection, table: &Table) -> Vec<Vec<Value>> {
    let mut found = select_all(conn, table);
    if ["minutes", "decisions"].contains(&table.name) {
        for row in &mut found {
            row.truncate(table.columns.len() - 2);
        }
    }
    found
}

/// Each row of each table that schema 4 has. The products and the desk conversation have their
/// own columns there.
fn rows(db: &Path) -> Vec<(&'static str, Vec<Vec<Value>>)> {
    let conn = Connection::open(db).unwrap();
    // From schema 6 on, the paths have their own table.
    let paths = if conn.table_exists(None, "product_folders").unwrap() {
        "(select json_group_array(path) from product_folders where product = id)"
    } else {
        "paths"
    };
    let own = |n: usize, sql: &str| -> Vec<Vec<Value>> {
        conn.prepare(sql)
            .unwrap()
            .query_map([], |r| (0..n).map(|k| r.get(k)).collect())
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    };
    let products = own(
        4,
        &format!("select id, name, {paths}, status from products"),
    );
    // From schema 8 on, the desk conversation is one of many.
    let (desks, desk_items) = if conn.table_exists(None, "threads").unwrap() {
        (
            "select product, id, created_at, model, effort from threads",
            "select t.product, seq, kind, body, sent, at from thread_items i
               join threads t on t.id = i.thread",
        )
    } else {
        (
            "select product, session, created_at, desk_model, desk_effort from desk_sessions",
            "select product, seq, kind, body, sent, at from desk_items",
        )
    };
    let (desks, desk_items) = (own(5, desks), own(6, desk_items));
    let mut all: Vec<_> = TABLES
        .iter()
        .filter(|t| t.name != "products")
        .filter(|t| conn.table_exists(None, t.name).unwrap())
        .map(|t| (t.name, old_columns(&conn, t)))
        .collect();
    all.push(("products", products));
    all.push(("desk_sessions", desks));
    all.push(("desk_items", desk_items));
    all
}

fn select_columns(c: &Connection, table: &str, columns: &[String]) -> Vec<Vec<Value>> {
    let sql = format!(
        "select {} from \"{table}\" order by rowid",
        columns.join(", ")
    );
    let n = columns.len();
    c.prepare(&sql)
        .unwrap()
        .query_map([], |r| (0..n).map(|k| r.get(k)).collect())
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

fn backups(root: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(root.join("backups"))
        .map(|dir| {
            dir.map(|e| e.unwrap().file_name().into_string().unwrap())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

fn blocked(e: Error) -> (String, String) {
    e.blocked().unwrap_or_else(|| panic!("not blocked: {e}"))
}

#[test]
fn a_schema_4_file_gets_a_complete_backup_and_then_the_new_schema() {
    let (dir, db) = schema_4();
    let before = rows(&db);
    assert!(before.iter().all(|(_, rows)| !rows.is_empty()));
    let mut steps = Vec::new();
    assert_eq!(upgrade_at(&db, NOW, &mut |s| steps.push(s)).unwrap(), 5);
    steps.dedup();
    assert_eq!(
        steps,
        [
            Step::Copying,
            Step::Copied,
            Step::Kept,
            Step::Migrated(5),
            Step::Committed
        ]
    );
    assert_eq!(version(&db), 5);
    assert_eq!(rows(&db), before);
    assert_eq!(
        backups(dir.path()),
        [
            "agentsi-schema-4-2026-12-28.db",
            "agentsi.config-schema-4-2026-12-28.json"
        ],
        "the backup is one file with no -wal or -shm"
    );
    let copy = dir.path().join("backups/agentsi-schema-4-2026-12-28.db");
    assert_sound(&copy);
    assert_eq!(version(&copy), 4);
    assert_eq!(rows(&copy), before);
    assert_eq!(
        std::fs::read_to_string(
            dir.path()
                .join("backups/agentsi.config-schema-4-2026-12-28.json")
        )
        .unwrap(),
        REGISTRY
    );
    // The next open has nothing to do.
    upgrade_at(&db, NOW + DAY, &mut |s| panic!("{s:?}")).unwrap();
}

#[test]
fn a_schema_1_file_gets_a_backup_with_each_row_and_opens_in_the_store() {
    let dir = tempfile::tempdir().unwrap();
    let db = old_file(dir.path(), 1);
    let store = Store::open(&db).unwrap();
    let newest = MIGRATIONS.last().unwrap().0;
    let (now, mode) = store
        .read(|c| {
            Ok((
                c.pragma_query_value(None, "user_version", |r| r.get::<_, u32>(0))?,
                c.pragma_query_value(None, "journal_mode", |r| r.get::<_, String>(0))?,
            ))
        })
        .unwrap();
    assert_eq!((now, mode.as_str()), (newest, "wal"));
    let names = backups(dir.path());
    assert_eq!(names.len(), 2);
    assert!(names[0].starts_with("agentsi-schema-1-"), "{names:?}");
    let copy = Connection::open(dir.path().join("backups").join(&names[0])).unwrap();
    let in_copy = |name: &str| copy.table_exists(None, name).unwrap();
    let tables: Vec<_> = TABLES.iter().filter(|t| in_copy(t.name)).collect();
    assert_eq!(tables.len(), 17, "the tables of schema 1");
    // The products have other columns now. `the_folders_of_schema_4_get_a_table` compares them.
    for table in tables.iter().filter(|t| t.name != "products") {
        let old = old_columns(&copy, table);
        assert_eq!(old.len(), 1, "{}", table.name);
        assert_eq!(
            store.read(|c| Ok(old_columns(c, table))).unwrap(),
            old,
            "{}",
            table.name
        );
    }
}

#[test]
fn the_folders_of_schema_4_get_a_table() {
    let dir = tempfile::tempdir().unwrap();
    let db = old_file(dir.path(), 4);
    let conn = Connection::open(&db).unwrap();
    conn.execute_batch(
        r#"insert into products values ('two', 'Two', '["/a/1","/b/2"]', 'planned'), ('none', null, null, null),
             ('odd', 'Odd', '{"a":1}', 'active');"#,
    )
    .unwrap();
    conn.close().unwrap();
    let conn = open_writer(&db).unwrap();
    let all = |sql: &str| -> Vec<Vec<Value>> {
        let mut stmt = conn.prepare(sql).unwrap();
        let n = stmt.column_count();
        let rows = stmt.query_map([], |r| (0..n).map(|k| r.get(k)).collect());
        rows.unwrap().collect::<rusqlite::Result<_>>().unwrap()
    };
    let t = |s: &str| Value::Text(s.into());
    assert_eq!(
        all("select id, name, status, roster from products order by id"),
        [
            vec![t("none"), Value::Null, Value::Null, Value::Null],
            vec![t("odd"), t("Odd"), t("active"), Value::Null],
            vec![
                t("products-id"),
                t("products-name"),
                t("products-status"),
                Value::Null
            ],
            vec![t("two"), t("Two"), t("planned"), Value::Null],
        ]
    );
    assert_eq!(
        all("select product, position, path from product_folders order by 1, 2"),
        [
            vec![t("products-id"), Value::Integer(0), t("/x/old")],
            vec![t("two"), Value::Integer(0), t("/a/1")],
            vec![t("two"), Value::Integer(1), t("/b/2")],
        ]
    );
}

/// A desk conversation as version 0.2.0 (schema 4) and the present one (schema 7) store it:
/// two projects with answers, one with only a model, and items with no session.
fn desk_file(root: &Path, version: usize) -> PathBuf {
    let db = root.join("agentsi.db");
    let conn = Connection::open(&db).unwrap();
    for (n, sql) in &MIGRATIONS[..4] {
        conn.execute_batch(sql).unwrap();
        conn.pragma_update(None, "user_version", n).unwrap();
    }
    conn.execute_batch(&format!(
        r#"insert into desk_sessions (product, session, created_at, desk_model, desk_effort) values
             ('alpha', 'u-alpha', '2026-11-09T10:00:00.000Z', 'opus', null),
             ('beta', 'u-beta', '2026-11-10T10:00:00.000Z', null, null),
             ('model', 'u-model', '2026-11-11T10:00:00.000Z', null, 'high');
           insert into desk_items (product, seq, kind, body, sent, at) values
             ('alpha', 1, 'owner', '{{"kind":"owner","text":"\nWhat waits for me?\nSecond line"}}', 0, '2026-11-09T10:00:01.000Z'),
             ('alpha', 2, 'tool', '{{"kind":"tool","line":"Read: docs/a.md"}}', 0, '2026-11-09T10:00:02.000Z'),
             ('alpha', 3, 'view', '{{"kind":"view","view":{{"kind":"decisions","ids":[1]}}}}', 0, '2026-11-09T10:00:03.000Z'),
             ('alpha', 4, 'reply', '{{"kind":"reply","text":"Two decisions."}}', 0, '2026-11-09T10:00:04.000Z'),
             ('alpha', 5, 'end', '{{"kind":"end","cost_usd":0.024,"duration_ms":1200}}', 0, '2026-11-09T10:00:05.000Z'),
             ('alpha', 6, 'note', '{{"kind":"note","text":"The owner approved decision 1."}}', 1, '2026-11-09T10:00:06.000Z'),
             ('alpha', 7, 'owner', '{{"kind":"owner","text":"And now?"}}', 0, '2026-11-09T10:00:07.000Z'),
             ('alpha', 8, 'error', '{{"kind":"error","message":"it broke"}}', 0, '2026-11-09T10:00:08.000Z'),
             ('alpha', 9, 'note', '{{"kind":"note","text":"Not sent"}}', 0, '2026-11-09T10:00:09.000Z'),
             ('beta', 1, 'owner', '{{"kind":"owner","text":"{long}"}}', 0, '2026-11-10T10:00:01.000Z'),
             ('lost', 4, 'owner', '{{"kind":"owner","text":"No session"}}', 0, '2026-11-08T10:00:01.000Z');"#,
        long = "ábcdefghi ".repeat(8).trim_end(),
    ))
    .unwrap();
    for (n, sql) in &MIGRATIONS[4..version] {
        conn.execute_batch(sql).unwrap();
        conn.pragma_update(None, "user_version", n).unwrap();
    }
    if version >= 7 {
        conn.execute_batch(
            "update desk_sessions set provider = 'codex', thread = 'codex-1' where product = 'beta';",
        )
        .unwrap();
    }
    conn.close().unwrap();
    db
}

#[test]
fn the_desk_conversation_becomes_a_conversation_with_each_row() {
    let all = |c: &Connection, sql: &str| -> Vec<Vec<Value>> {
        let mut stmt = c.prepare(sql).unwrap();
        let n = stmt.column_count();
        let rows = stmt.query_map([], |r| (0..n).map(|k| r.get(k)).collect());
        rows.unwrap().collect::<rusqlite::Result<_>>().unwrap()
    };
    let t = |s: &str| Value::Text(s.into());
    for version in [4, 7] {
        let dir = tempfile::tempdir().unwrap();
        let db = desk_file(dir.path(), version);
        let before = Connection::open(&db).unwrap();
        let items = all(
            &before,
            "select product, seq, kind, body, sent, at from desk_items order by product, seq",
        );
        let sessions = all(
            &before,
            "select product, session, created_at, desk_model, desk_effort from desk_sessions order by product",
        );
        assert_eq!((items.len(), sessions.len()), (11, 3));
        before.close().unwrap();

        let conn = open_writer(&db).unwrap();
        assert_eq!(
            all(
                &conn,
                "select t.product, i.seq, i.kind, i.body, i.sent, i.at
                 from thread_items i join threads t on t.id = i.thread order by t.product, i.seq",
            ),
            items,
            "schema {version}"
        );
        assert_eq!(
            all(
                &conn,
                "select t.product, a.session, t.created_at, t.model, t.effort
                 from threads t join thread_agents a on a.thread = t.id and a.agent = t.agent
                 where t.product <> 'lost' order by t.product",
            ),
            sessions,
            "schema {version}"
        );
        assert!(!conn.table_exists(None, "desk_items").unwrap());
        // Claude saved the conversation at the end of the answer, so it goes on from there.
        let beta = match version {
            4 => [t("claude"), Value::Null],
            _ => [t("codex"), t("codex-1")],
        };
        assert_eq!(
            all(
                &conn,
                "select t.product, t.agent, a.provider, a.provider_session, t.updated_at
                 from threads t join thread_agents a on a.thread = t.id order by t.product",
            ),
            [
                vec![
                    t("alpha"),
                    t("pm"),
                    t("claude"),
                    t("u-alpha"),
                    t("2026-11-09T10:00:09.000Z")
                ],
                [
                    vec![t("beta"), t("pm")],
                    beta.to_vec(),
                    vec![t("2026-11-10T10:00:01.000Z")]
                ]
                .concat(),
                vec![
                    t("lost"),
                    t("pm"),
                    t("claude"),
                    Value::Null,
                    t("2026-11-08T10:00:01.000Z")
                ],
                vec![
                    t("model"),
                    t("pm"),
                    t("claude"),
                    Value::Null,
                    t("2026-11-11T10:00:00.000Z")
                ],
            ],
            "schema {version}"
        );
        let long = format!("{}…", "ábcdefghi ".repeat(6).trim_end());
        assert_eq!(
            all(&conn, "select title from threads order by product"),
            [
                vec![t("What waits for me?")],
                vec![t(&long)],
                vec![t("No session")],
                vec![Value::Null]
            ]
        );
        assert_eq!(
            all(
                &conn,
                "select i.seq, i.turn, i.agent, i.provider from thread_items i
                 join threads t on t.id = i.thread where t.product = 'alpha' order by i.seq",
            ),
            (1..=9)
                .map(|seq| {
                    let core = [1, 6, 7, 9].contains(&seq);
                    let who = |name| if core { Value::Null } else { t(name) };
                    vec![
                        Value::Integer(seq),
                        Value::Integer(if seq < 7 { 1 } else { 7 }),
                        who("pm"),
                        who("claude"),
                    ]
                })
                .collect::<Vec<_>>()
        );
        let found = agentsi_store::threads::search(&conn, "decisions", None, 9).unwrap();
        assert_eq!(found.len(), 1, "the old messages are in the search");
    }
}

#[test]
fn a_new_file_and_a_current_file_get_no_backup() {
    let dir = tempfile::tempdir().unwrap();
    for _ in 0..2 {
        drop(open_writer(&dir.path().join("agentsi.db")).unwrap());
        assert!(!dir.path().join("backups").exists());
    }
}

#[test]
fn rows_that_are_only_in_the_wal_are_in_the_backup() {
    let (dir, db) = schema_4();
    let other = Connection::open(&db).unwrap();
    other.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
    other
        .execute("insert into products (id) values ('late')", [])
        .unwrap();
    assert!(
        std::fs::metadata(dir.path().join("agentsi.db-wal"))
            .unwrap()
            .len()
            > 0
    );
    upgrade_at(&db, NOW, &mut |_| {}).unwrap();
    let copy = Connection::open(dir.path().join("backups/agentsi-schema-4-2026-12-28.db")).unwrap();
    let late: i64 = copy
        .query_row("select count(*) from products where id = 'late'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(late, 1);
}

#[test]
fn no_pruning_and_no_clear_of_the_backups_takes_the_backup_of_an_upgrade() {
    let (dir, db) = schema_4();
    upgrade_at(&db, NOW, &mut |_| {}).unwrap();
    let conn = Connection::open(&db).unwrap();
    for day in 0..40 {
        backup(&conn, dir.path(), 1, at(NOW + day * DAY)).unwrap();
    }
    let kept = backups(dir.path());
    assert!(kept.contains(&"agentsi-schema-4-2026-12-28.db".to_string()));
    assert!(kept.contains(&"agentsi.config-schema-4-2026-12-28.json".to_string()));
    assert_eq!(kept.len(), 3, "one daily backup: {kept:?}");
}

#[test]
fn the_same_data_gives_one_backup_and_other_data_never_replaces_one() {
    let (dir, db) = schema_4();
    let old = std::fs::read(&db).unwrap();
    upgrade_at(&db, NOW, &mut |_| {}).unwrap();
    // The owner goes back, and updates again.
    let again = |bytes: &[u8]| {
        std::fs::write(&db, bytes).unwrap();
        upgrade_at(&db, NOW, &mut |_| {}).unwrap();
        backups(dir.path())
            .into_iter()
            .filter(|n| n.ends_with(".db"))
            .collect::<Vec<_>>()
    };
    assert_eq!(again(&old), ["agentsi-schema-4-2026-12-28.db"]);
    // This time with work done after the return.
    std::fs::write(&db, &old).unwrap();
    let conn = Connection::open(&db).unwrap();
    conn.execute("delete from tickets", []).unwrap();
    conn.close().unwrap();
    let worked = std::fs::read(&db).unwrap();
    assert_eq!(
        again(&worked),
        [
            "agentsi-schema-4-2026-12-28-2.db",
            "agentsi-schema-4-2026-12-28.db"
        ]
    );
    let first =
        Connection::open(dir.path().join("backups/agentsi-schema-4-2026-12-28.db")).unwrap();
    let tickets: i64 = first
        .query_row("select count(*) from tickets", [], |r| r.get(0))
        .unwrap();
    assert_eq!(tickets, 1, "the first backup stays as it was");
}

#[test]
fn a_failed_backup_means_no_migration_and_the_error_says_what_to_do() {
    let (dir, db) = schema_4();
    let before = std::fs::read(&db).unwrap();
    std::fs::write(dir.path().join("backups"), "not a folder").unwrap();
    let mut migrated = false;
    let e = upgrade_at(&db, NOW, &mut |s| {
        migrated |= matches!(s, Step::Migrated(_))
    })
    .unwrap_err();
    assert!(!migrated);
    let (why, next) = blocked(e);
    assert!(why.contains("the backup before the update failed"), "{why}");
    assert!(why.contains("Nothing changed"), "{why}");
    assert!(
        next.contains(&dir.path().join("backups").display().to_string()),
        "{next}"
    );
    assert!(next.contains("restart the core"), "{next}");
    assert_eq!(std::fs::read(&db).unwrap(), before);
}

#[test]
fn a_damaged_file_is_not_migrated_and_the_error_names_the_newest_backup() {
    let (dir, db) = schema_4();
    let conn = Connection::open(&db).unwrap();
    let daily = backup(&conn, dir.path(), 14, at(NOW - DAY)).unwrap().file;
    let page: i64 = conn
        .query_row(
            "select rootpage from sqlite_schema where name = 'tickets'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    conn.close().unwrap();
    let mut bytes = std::fs::read(&db).unwrap();
    let start = (page as usize - 1) * 4096;
    bytes[start..start + 4096].fill(0xa5);
    std::fs::write(&db, &bytes).unwrap();
    let (why, next) = blocked(upgrade_at(&db, NOW, &mut |_| {}).unwrap_err());
    assert!(why.contains("damaged"), "{why}");
    assert!(next.contains(&daily.display().to_string()), "{next}");
    assert_eq!(std::fs::read(&db).unwrap(), bytes);
    assert_eq!(backups(dir.path()).len(), 1, "only the daily backup stays");

    // A daily copy of the damaged file has the same damage, so it is not the one to use.
    let conn = Connection::open(&db).unwrap();
    backup(&conn, dir.path(), 14, at(NOW)).unwrap();
    conn.close().unwrap();
    let (_, next) = blocked(upgrade_at(&db, NOW, &mut |_| {}).unwrap_err());
    assert!(next.contains(&daily.display().to_string()), "{next}");
    assert_eq!(backups(dir.path()).len(), 2, "the check writes no file");

    // A file with no SQLite header has no version to read.
    std::fs::write(&db, vec![7u8; 8192]).unwrap();
    let (why, next) = blocked(upgrade_at(&db, NOW, &mut |_| {}).unwrap_err());
    assert!(why.contains("damaged"), "{why}");
    assert!(next.contains(&daily.display().to_string()), "{next}");
    assert_eq!(std::fs::read(&db).unwrap(), vec![7u8; 8192]);
}

#[test]
fn a_failed_migration_rolls_back_each_step_and_names_the_backup() {
    let (dir, db) = schema_4();
    let before = rows(&db);
    let mut steps = later();
    steps.push((6, "create table sixth (n); insert into missing values (1);"));
    let mut conn = Connection::open(&db).unwrap();
    for day in 0..3 {
        let e = upgrade::run(
            &mut conn,
            dir.path(),
            &steps,
            at(NOW + day * DAY),
            &mut |_| {},
        )
        .unwrap_err();
        let (why, _) = blocked(e);
        assert!(why.contains("agentsi-schema-4-2026-12-28.db"), "{why}");
        assert!(why.contains("Nothing changed"), "{why}");
        assert_eq!(version(&db), 4, "the fifth migration is rolled back too");
        assert_eq!(rows(&db), before);
        assert_eq!(
            backups(dir.path()).len(),
            2,
            "a new try makes no second copy"
        );
    }
}

#[test]
fn an_older_program_names_the_backup_that_it_can_go_back_to() {
    let (dir, db) = schema_4();
    let conn = Connection::open(&db).unwrap();
    backup(&conn, dir.path(), 14, at(NOW)).unwrap();
    upgrade_at(&db, NOW, &mut |_| {}).unwrap();
    // A daily backup of the new schema is of no use to the older program.
    backup(&conn, dir.path(), 14, at(NOW + DAY)).unwrap();
    drop(conn);
    let before = std::fs::read(&db).unwrap();
    let mut conn = Connection::open(&db).unwrap();
    let e = upgrade::run(
        &mut conn,
        dir.path(),
        &MIGRATIONS[..4],
        at(NOW),
        &mut |_| {},
    )
    .unwrap_err();
    let (why, next) = blocked(e);
    assert!(
        why.contains("A newer version of AgentSI") && why.contains("schema 5"),
        "{why}"
    );
    let copy = dir.path().join("backups/agentsi-schema-4-2026-12-28.db");
    assert!(next.contains(&copy.display().to_string()), "{next}");
    assert_eq!(std::fs::read(&db).unwrap(), before);

    // Without a backup that it can open, it says so.
    std::fs::remove_file(copy).unwrap();
    std::fs::remove_file(dir.path().join("backups/agentsi-2026-12-28.db")).unwrap();
    let e = upgrade::run(
        &mut conn,
        dir.path(),
        &MIGRATIONS[..4],
        at(NOW),
        &mut |_| {},
    )
    .unwrap_err();
    assert!(blocked(e).1.contains("no backup"));
}

const CHILD_DB: &str = "AGENTSI_TEST_UPGRADE_DB";
const CHILD_STOP: &str = "AGENTSI_TEST_UPGRADE_STOP";

/// Not a test of its own: the process that the next tests start. It upgrades the file, and
/// aborts at the step that the test names. An abort runs no destructor, as a `kill -9`.
#[test]
fn child() {
    let Some(db) = std::env::var_os(CHILD_DB) else {
        return;
    };
    let stop = std::env::var(CHILD_STOP).unwrap_or_default();
    let db = PathBuf::from(db);
    if stop == "fresh" {
        open_writer(&db).unwrap();
        return;
    }
    upgrade_at(&db, NOW, &mut |s| {
        if format!("{s:?}") == stop {
            std::process::abort();
        }
    })
    .unwrap();
}

fn start(db: &Path, stop: &str) -> Child {
    Command::new(std::env::current_exe().unwrap())
        .args(["child", "--exact"])
        .env(CHILD_DB, db)
        .env(CHILD_STOP, stop)
        .stdout(Stdio::null())
        .spawn()
        .unwrap()
}

#[test]
fn a_crash_at_any_step_leaves_a_database_that_opens_with_all_its_rows() {
    for (stop, after, kept) in [
        ("Copying", 4, false),
        ("Copied", 4, false),
        ("Kept", 4, true),
        ("Migrated(5)", 4, true),
        ("Committed", 5, true),
    ] {
        let (dir, db) = schema_4();
        let before = rows(&db);
        let status = start(&db, stop).wait().unwrap();
        assert_eq!(status.signal(), Some(libc::SIGABRT), "{stop}: {status}");
        let copy = dir.path().join("backups/agentsi-schema-4-2026-12-28.db");
        assert_eq!(copy.exists(), kept, "{stop}");
        assert_sound(&db);
        assert_eq!(version(&db), after, "{stop}");
        assert_eq!(rows(&db), before, "{stop}");
        // The next start ends the upgrade, with one backup and nothing left over.
        assert_eq!(upgrade_at(&db, NOW, &mut |_| {}).unwrap(), 5, "{stop}");
        assert_eq!(rows(&db), before, "{stop}");
        assert_sound(&copy);
        assert_eq!(rows(&copy), before, "{stop}");
        assert_eq!(
            backups(dir.path()).len(),
            2,
            "{stop}: {:?}",
            backups(dir.path())
        );
    }
}

#[test]
fn processes_that_open_one_file_at_the_same_time_migrate_it_once() {
    let (dir, db) = schema_4();
    let children: Vec<Child> = (0..6).map(|_| start(&db, "")).collect();
    for mut c in children {
        assert!(c.wait().unwrap().success());
    }
    let conn = Connection::open(&db).unwrap();
    let later: Vec<i64> = conn
        .prepare("select n from later")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(later, [1], "the migration ran one time");
    assert_eq!(backups(dir.path()).len(), 2);
}

#[test]
fn processes_that_make_one_new_file_at_the_same_time_all_open_it() {
    for _ in 0..5 {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("agentsi.db");
        let children: Vec<Child> = (0..6).map(|_| start(&db, "fresh")).collect();
        for mut c in children {
            assert!(c.wait().unwrap().success());
        }
        assert_eq!(version(&db), MIGRATIONS.last().unwrap().0);
        assert!(!dir.path().join("backups").exists());
    }
}

#[test]
fn a_read_only_connection_gets_no_backup_and_the_permission_text() {
    let (dir, db) = schema_4();
    let mut conn =
        Connection::open_with_flags(&db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let e = upgrade::run(&mut conn, dir.path(), &later(), at(NOW), &mut |s| {
        panic!("{s:?}")
    });
    let (why, next) = blocked(e.unwrap_err());
    assert!(why.contains("read-only"), "{why}");
    assert!(next.contains("write permission"), "{next}");
    assert!(backups(dir.path()).is_empty());
}

#[test]
fn a_disk_that_fills_up_in_the_migration_asks_for_space() {
    let (dir, db) = schema_4();
    let mut steps = later();
    steps.push((6, "create table big as select hex(zeroblob(5000000)) as x;"));
    let mut conn = Connection::open(&db).unwrap();
    let pages: i64 = conn
        .pragma_query_value(None, "page_count", |r| r.get(0))
        .unwrap();
    // SQLite gives the error of a full disk at this limit too.
    conn.pragma_update_and_check(None, "max_page_count", pages + 20, |_| Ok(()))
        .unwrap();
    let (why, next) =
        blocked(upgrade::run(&mut conn, dir.path(), &steps, at(NOW), &mut |_| {}).unwrap_err());
    assert!(why.contains("agentsi-schema-4-2026-12-28.db"), "{why}");
    assert!(next.contains("MB free"), "{next}");
    assert_eq!(version(&db), 4);
}

#[test]
fn a_schema_4_file_gets_the_tables_of_the_activity_record_and_keeps_its_rows() {
    let (dir, db) = schema_4();
    let before = rows(&db);
    let store = Store::open(&db).unwrap();
    store
        .write(|tx| {
            agentsi_store::activity::set_state(tx, "p", "since", "1")?;
            agentsi_store::activity::add(
                tx,
                "p",
                &agentsi_store::activity::New {
                    at: "2026-12-28T04:40:00.000Z".into(),
                    kind: "commit",
                    key: "k".into(),
                    actor: Some(("Claude".into(), "agent")),
                    text: "t".into(),
                    state: None,
                    reference: r#"{"kind":"chat"}"#.into(),
                },
            )
        })
        .unwrap();
    assert_eq!(
        store
            .read(|c| agentsi_store::activity::agents(c, "p"))
            .unwrap(),
        ["Claude"]
    );
    drop(store);
    assert_eq!(version(&db), MIGRATIONS.last().unwrap().0);
    assert_sound(&db);
    let after: Vec<_> = rows(&db)
        .into_iter()
        .filter(|(name, _)| before.iter().any(|(b, _)| b == name))
        .collect();
    assert_eq!(after, before);
    assert!(
        dir.path()
            .join("backups")
            .read_dir()
            .unwrap()
            .next()
            .is_some()
    );
}

#[test]
fn an_old_decision_gets_its_agent_only_where_the_minutes_say_it() {
    let (_dir, db) = schema_4();
    let conn = Connection::open(&db).unwrap();
    let data = r#"{"decisions": [
        {"text": "one", "priorities": [0, 1]}, {"text": "two", "priorities": [0, 2]},
        {"text": "three", "priorities": []}, "four", {"text": "five", "priorities": [0, 9]},
        {"text": "six", "priorities": [3]}, {"text": "another text", "priorities": [0]},
        {"text": "eight"}]}"#;
    conn.execute(
        "insert into minutes (id, product, data) values ('old', 'q', ?1), ('none', 'q', null),
           ('odd', 'q', '{\"decisions\": 3}')",
        [data],
    )
    .unwrap();
    conn.execute_batch(
        "insert into priorities (minutes_id, idx, owner_role) values
           ('old', 0, 'dev'), ('old', 1, 'dev'), ('old', 2, 'qa'), ('old', 3, null);
         insert into decisions (product, minutes_id, text) values
           ('q', 'old', 'one'), ('q', 'old', 'two'), ('q', 'old', 'three'), ('q', 'old', 'four'),
           ('q', 'old', 'five'), ('q', 'old', 'six'), ('q', 'old', 'seven'), ('q', 'old', 'eight'),
           ('q', 'none', 'nine'), ('q', 'odd', 'ten'), ('q', 'gone', 'eleven');
         insert into decisions (product, text, kind) values ('q', 'twelve', 'product');",
    )
    .unwrap();
    conn.close().unwrap();
    let store = Store::open(&db).unwrap();
    let found: Vec<(String, Option<String>)> = store
        .read(|c| {
            Ok(agentsi_store::read::decisions(c, "q", None)?
                .into_iter()
                .map(|d| (d.text.unwrap(), d.agent))
                .collect())
        })
        .unwrap();
    assert_eq!(found.len(), 12);
    for (text, agent) in found {
        let want = (text == "one").then_some("dev");
        assert_eq!(agent.as_deref(), want, "{text}");
    }
}

#[test]
fn an_upgrade_from_an_older_schema_adds_the_new_tables_and_keeps_each_row() {
    for version in [4, 7, 8, 9, 10] {
        let dir = tempfile::tempdir().unwrap();
        let db = old_file(dir.path(), version);
        // Schema 6 moves the folders of a product, and schema 8 the desk conversation.
        let old = Connection::open(&db).unwrap();
        let kept: Vec<_> = TABLES
            .iter()
            .filter(|t| t.name != "products" && old.table_exists(None, t.name).unwrap())
            .map(|t| {
                // A later migration can add a column to a table that is already there.
                let sql = format!("select name from pragma_table_info('{}')", t.name);
                let columns: Vec<String> = old
                    .prepare(&sql)
                    .unwrap()
                    .query_map([], |r| r.get(0))
                    .unwrap()
                    .collect::<rusqlite::Result<_>>()
                    .unwrap();
                (t, columns.clone(), select_columns(&old, t.name, &columns))
            })
            .collect();
        old.close().unwrap();
        let conn = open_writer(&db).unwrap();
        for (table, columns, rows) in &kept {
            // The upgrade of the desk conversation adds its rows to these.
            let now = select_columns(&conn, table.name, columns);
            assert!(!rows.is_empty(), "schema {version}, {}", table.name);
            assert!(
                rows.iter().all(|row| now.contains(row)),
                "schema {version}, {}",
                table.name
            );
        }
        let new = TABLES.iter().filter(|t| match t.name {
            "trigger_on" | "trigger_limits" | "trigger_events" | "trigger_runs"
            | "trigger_state" => version < 9,
            "thread_permissions" | "thread_allowed" | "thread_work" => version < 10,
            "decision_delays" | "learning_off" | "memory_evidence" | "memory_changes" => true,
            _ => false,
        });
        for table in new {
            assert!(select_all(&conn, table).is_empty(), "{}", table.name);
        }
        // Each conversation from before the modes only reads.
        let mode = if version < 10 { "read" } else { "ask" };
        let modes = select_columns(&conn, "threads", &["mode".to_string()]);
        assert!(!modes.is_empty(), "schema {version}");
        assert!(
            modes.iter().all(|m| m[0] == Value::Text(mode.into())),
            "schema {version}"
        );
        let names = backups(dir.path());
        assert!(
            names[0].starts_with(&format!("agentsi-schema-{version}-")),
            "{names:?}"
        );
    }
}

#[test]
fn the_daily_backup_holds_each_table() {
    let dir = tempfile::tempdir().unwrap();
    let newest = MIGRATIONS.len();
    let db = old_file(dir.path(), newest);
    let conn = Connection::open(&db).unwrap();
    let file = backup(&conn, dir.path(), 14, at(NOW)).unwrap().file;
    let copy = Connection::open(file).unwrap();
    for table in TABLES {
        let rows = select_all(&conn, table);
        assert_eq!(rows.len(), 1, "{}", table.name);
        assert_eq!(select_all(&copy, table), rows, "{}", table.name);
    }
}
