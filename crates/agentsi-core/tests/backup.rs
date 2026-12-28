//! `agentsi-core backup`: the file, its restore drill, and a data root with no database.

use rusqlite::Connection;
use std::path::Path;
use std::process::Command;

fn backup(root: &Path) -> (i32, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_agentsi-core"))
        .args(["backup", "--data-root"])
        .arg(root)
        .env("AGENTSI_CORE_SOCKET", root.join("run/core.sock"))
        .output()
        .unwrap();
    let text =
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    (out.status.code().unwrap_or(-1), text)
}

#[test]
fn a_restored_backup_has_the_rows_of_the_database() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("agentsi.config.json"), "{\"products\":[]}").unwrap();
    let source = agentsi_store::db::open_writer(&root.join("agentsi.db")).unwrap();
    source
        .execute_batch(
            "insert into products (id, name, status) values ('alpha', 'Alpha', 'active');
             insert into decisions (product, text, why, status, kind)
               values ('alpha', 'a', 'w', 'approved', 'product'), ('alpha', 'b', 'w', 'pending', 'product');",
        )
        .unwrap();

    let (code, out) = backup(root);
    assert_eq!(code, 0, "{out}");
    let file = out
        .lines()
        .find_map(|l| l.strip_prefix("backup: "))
        .unwrap();
    let copy = Connection::open(file).unwrap();
    assert_eq!(
        copy.query_row("pragma integrity_check", [], |r| r.get::<_, String>(0))
            .unwrap(),
        "ok"
    );
    let mut restored = Connection::open(root.join("restored.db")).unwrap();
    rusqlite::backup::Backup::new(&copy, &mut restored)
        .unwrap()
        .run_to_completion(64, std::time::Duration::ZERO, None)
        .unwrap();
    let counts = agentsi_store::read::counts(&restored).unwrap();
    assert_eq!(counts, agentsi_store::read::counts(&source).unwrap());
    assert!(counts.contains(&("decisions", 2)), "{counts:?}");
}

#[test]
fn backup_without_a_database_file_fails() {
    let dir = tempfile::tempdir().unwrap();
    let (code, out) = backup(dir.path());
    assert_eq!(code, 1);
    assert!(out.contains("does not exist"), "{out}");
}
