//! The one place of the data and the settings on a real core: a first install, the update of a
//! whole folder of version 0.2.0, an older core that still runs, and `settings.*`.

mod common;

use common::framed::Framed;
use common::{CoreProc, TempDir, cell};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

struct World {
    dir: TempDir,
}

impl World {
    fn at(&self, rel: &str) -> PathBuf {
        self.dir.0.join(rel)
    }
    fn data(&self) -> PathBuf {
        self.at("share/agentsi/data")
    }
    fn put(&self, rel: &str, text: &str) {
        std::fs::create_dir_all(self.at(rel).parent().unwrap()).unwrap();
        std::fs::write(self.at(rel), text).unwrap();
    }
    /// A core with no `AGENTSI_HOME`, as the owner has it.
    fn start(&self) -> CoreProc {
        CoreProc::start_with(
            &self.dir,
            &[
                ("XDG_DATA_HOME", &self.at("share")),
                ("XDG_CONFIG_HOME", &self.at("config")),
                ("XDG_STATE_HOME", &self.at("state")),
                ("HOME", &self.dir.0),
            ],
        )
    }
}

/// The folder and the config of version 0.2.0, with a row and a file of each kind.
fn version_0_2() -> World {
    version_0_2_in("checkout/data")
}

fn version_0_2_in(folder: &str) -> World {
    let w = World {
        dir: TempDir::new(),
    };
    let old = w.at(folder);
    w.put("config/agentsi/home", &format!("{}\n", old.display()));
    w.put("config/agentsi/appearance.toml", "theme = \"dark\"\n");
    w.put("config/agentsi/alerts.toml", "mute = \n");
    w.put(
        &format!("{folder}/agentsi.config.json"),
        &json!({"owner": {"name": "Ada", "language": "Spanish"}, "products": [
            {"id": "alpha", "name": "Alpha", "paths": [w.at("src/alpha")], "status": "active", "roles": ["pm", "designer"]}]})
        .to_string(),
    );
    w.put(
        &format!("{folder}/plugin/agents/designer.md"),
        "---\nname: designer\n---\nMine.\n",
    );
    w.put(
        &format!("{folder}/plugin/agents/pm.md"),
        "---\nname: pm\n---\nMy pm.\n",
    );
    w.put(&format!("{folder}/voice/transcripts/s1.md"), "# s1\n");
    w.put(&format!("{folder}/voice/sessions/s1"), "");
    w.put(
        &format!("{folder}/workspace/alpha/audio/m1/call.opus"),
        "sound",
    );
    let conn = rusqlite::Connection::open(old.join("agentsi.db")).unwrap();
    conn.pragma_update(None, "journal_mode", "WAL").unwrap();
    for (n, sql) in &agentsi_store::db::MIGRATIONS[..4] {
        conn.execute_batch(sql).unwrap();
        conn.pragma_update(None, "user_version", n).unwrap();
    }
    conn.execute_batch(
        "insert into products values ('alpha', 'Alpha', '[]', 'active');
         insert into tickets (product, id, kind, state, title, author, updated_by, created_at, updated_at)
           values ('alpha', 'C001', 'todo', 'open', 'Keep me', '{\"by\":\"owner\",\"id\":\"owner\"}', '{\"by\":\"owner\",\"id\":\"owner\"}', 'x', 'x');",
    )
    .unwrap();
    conn.close().unwrap();
    w
}

fn tree(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            out.extend(tree(&p));
        } else {
            out.push((p.clone(), std::fs::read(&p).unwrap()));
        }
    }
    out.sort();
    out
}

#[test]
fn a_first_install_has_its_data_in_the_one_place() {
    let w = World {
        dir: TempDir::new(),
    };
    let core = w.start();
    let mut c = Framed::connect(&core.socket.path);
    assert_eq!(c.ok("product.list", json!({})), json!({"products": []}));
    let s = c.ok("core.status", json!({}));
    assert_eq!(s["data_root"], w.data().display().to_string());
    assert_eq!(s["old_data_root"], Value::Null);
    assert_eq!(s["updated_data"], false);
    assert_eq!(s["notices"], json!([]));
    let home = c.ok("product.whoami", json!({"home": true}));
    assert_eq!(home["home"]["from"], "default");
}

#[test]
fn an_update_from_0_2_0_brings_each_kind_of_data_and_changes_no_old_file() {
    let w = version_0_2();
    let before = (tree(&w.at("checkout")), tree(&w.at("config")));
    let core = w.start();
    let mut c = Framed::connect(&core.socket.path);
    // The first call moves the data, and names the old folder at once.
    assert_eq!(
        c.ok("core.status", json!({}))["old_data_root"],
        w.at("checkout/data").display().to_string()
    );
    let r = c.ok("registry.get", json!({}));
    assert_eq!(r["owner"], json!({"name": "Ada", "language": "Spanish"}));
    assert_eq!(r["products"][0]["id"], "alpha");
    assert_eq!(
        cell(&w.data(), "select path from product_folders"),
        "src/alpha"
    );
    let t = c.ok("ticket.list", json!({"product": "alpha"}));
    assert_eq!(t["tickets"][0]["title"], "Keep me");
    // The general role is an agent for all projects now.
    assert_eq!(
        cell(
            &w.data(),
            "select v.prompt from agents a join agent_versions v on v.agent = a.id \
             and v.product = a.product and v.version = a.version \
             where a.product = '' and v.prompt = 'Mine.'"
        ),
        "Mine."
    );
    assert_eq!(
        c.ok(
            "settings.get",
            json!({"sections": ["appearance", "alerts"]})
        ),
        json!({"values": {"appearance.theme": "dark"}})
    );
    assert!(w.data().join("workspace/alpha/audio/m1/call.opus").exists());

    let s = c.ok("core.status", json!({}));
    assert_eq!(
        s["old_data_root"],
        w.at("checkout/data").display().to_string()
    );
    let notices = s["notices"].as_array().unwrap();
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert!(notices[0].as_str().unwrap().contains("alerts.toml"));

    // The daily backup holds the role that the owner changed, the registry and the settings.
    let done = c.ok("data.backup", json!({}));
    let copy = PathBuf::from(done["file"].as_str().unwrap());
    assert!(copy.starts_with(w.data().join("backups")));
    let aside = w.at("aside");
    std::fs::create_dir_all(&aside).unwrap();
    std::fs::copy(&copy, aside.join("agentsi.db")).unwrap();
    for (sql, want) in [
        (
            "select body from role_files where name = 'pm'",
            "---\nname: pm\n---\nMy pm.\n",
        ),
        ("select roster from products", r#"["pm","designer"]"#),
        (
            "select value from settings where key = 'appearance.theme'",
            "\"dark\"",
        ),
        ("select body from voice_transcripts", "# s1\n"),
    ] {
        assert_eq!(cell(&aside, sql), want, "{sql}");
    }

    // A second start changes nothing, and new work goes to the new place only.
    c.ok("registry.update", json!({"owner": {"name": "Bea"}}));
    drop(c);
    drop(core);
    let core = w.start();
    let mut c = Framed::connect(&core.socket.path);
    assert_eq!(c.ok("registry.get", json!({}))["owner"]["name"], "Bea");
    assert_eq!((tree(&w.at("checkout")), tree(&w.at("config"))), before);
}

/// The window reads these values: `the_window_of_0_2_0_opens…` of `agentsi-app` has the same files.
#[test]
fn the_settings_files_of_the_window_of_0_2_0_come_with_no_note() {
    let w = version_0_2();
    w.put("config/agentsi/alerts.toml", "");
    let from =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../agentsi-app/tests/fixtures/version-0.2.0");
    let mut layout = Value::Null;
    for f in std::fs::read_dir(from).unwrap() {
        let f = f.unwrap();
        let (name, text) = (
            f.file_name().into_string().unwrap(),
            std::fs::read_to_string(f.path()).unwrap(),
        );
        if name == "layout.json" {
            layout = serde_json::from_str(&text).unwrap();
        }
        w.put(&format!("config/agentsi/{name}"), &text);
    }
    let core = w.start();
    let mut c = Framed::connect(&core.socket.path);
    let status = c.ok("core.status", json!({}));
    assert_eq!(status["notices"], json!([]));
    assert_eq!(status["updated_data"], true);
    let sections = ["layout", "appearance", "terminal", "keys", "alerts"];
    let r = c.ok("settings.get", json!({ "sections": sections }));
    for (key, value) in layout.as_object().unwrap() {
        assert_eq!(&r["values"][format!("layout.{key}")], value, "{key}");
    }
    assert_eq!(r["values"]["appearance.theme"], "light");
    assert_eq!(r["values"]["terminal.font_size"], 15);
    assert_eq!(r["values"]["alerts.volume"], 30);
}

#[test]
fn an_older_core_on_the_old_folder_stops_the_start_with_words_for_the_owner() {
    let w = version_0_2();
    // This process plays the older core: it holds the old database open.
    let old = rusqlite::Connection::open(w.at("checkout/data/agentsi.db")).unwrap();
    old.query_row("select count(*) from tickets", [], |r| r.get::<_, i64>(0))
        .unwrap();
    let core = w.start();
    let mut c = Framed::connect(&core.socket.path);
    for (method, params) in [
        ("product.list", json!({})),
        ("registry.get", json!({})),
        ("settings.get", json!({})),
        (
            "settings.set",
            json!({"changes": [{"key": "alerts.mute", "value": true}]}),
        ),
    ] {
        let r = c.call(method, params);
        let message = r["error"]["message"]
            .as_str()
            .unwrap_or_else(|| panic!("{r}"));
        assert!(message.contains("older AgentSI still runs"), "{message}");
        assert!(message.contains("Close each AgentSI window"), "{message}");
    }
    assert!(!w.data().join("agentsi.db").exists());
    // A terminal works without the data.
    c.ok(
        "terminal.create",
        json!({"cwd": w.dir.0, "argv": ["sleep", "30"]}),
    );
}

#[test]
fn settings_are_checked_stored_together_and_announced() {
    let w = World {
        dir: TempDir::new(),
    };
    let core = w.start();
    let mut c = Framed::connect(&core.socket.path);
    let mut other = Framed::connect(&core.socket.path);
    other.ok("core.subscribe", json!({"topics": ["settings", "voice"]}));
    let set = |c: &mut Framed, changes: Value| c.call("settings.set", json!({"changes": changes}));
    let r = set(
        &mut c,
        json!([
            {"key": "appearance.theme", "value": "dark"},
            {"key": "pill.models.keep", "value": "1h"},
            {"key": "voices.roles.dev", "value": "kokoro:bf_emma"},
        ]),
    );
    let keys = json!(["appearance.theme", "pill.models", "voices.roles"]);
    assert_eq!(r["result"]["keys"], keys, "{r}");
    assert_eq!(other.next_event("settings.changed"), json!({"keys": keys}));
    assert_eq!(other.next_event("voice.models"), json!({"keep": "1h"}));
    // One part of the voices changed. The other voices of the build stay.
    let voices = c.ok("models.voices", json!({}));
    let voice = |role: &str| {
        let roles = voices["roles"].as_array().unwrap();
        roles.iter().find(|r| r["role"] == role).unwrap()["voice"].clone()
    };
    assert_eq!(
        (voice("dev"), voice("qa")),
        (json!("kokoro:bf_emma"), json!("kokoro:am_puck"))
    );

    // One bad value stops the whole call.
    let r = set(
        &mut c,
        json!([
            {"key": "alerts.mute", "value": true},
            {"key": "appearance.theme", "value": "purple"},
        ]),
    );
    assert_eq!(r["error"]["data"]["kind"], "invalid");
    assert!(
        r["error"]["message"]
            .as_str()
            .unwrap()
            .contains("system, dark, light")
    );
    let r = set(
        &mut c,
        json!([{"key": "git.shared.http.extraHeader", "value": "Authorization: x"}]),
    );
    assert_eq!(r["error"]["data"]["kind"], "invalid");
    let list = c.ok("settings.list", json!({}));
    let of = |key: &str| {
        let all = list["settings"].as_array().unwrap();
        all.iter().find(|s| s["key"] == key).unwrap().clone()
    };
    assert_eq!(
        (
            of("alerts.mute")["value"].clone(),
            of("alerts.mute")["stored"].clone()
        ),
        (json!(false), json!(false))
    );
    assert_eq!(of("appearance.theme")["value"], "dark");
    assert_eq!(of("lexicon.en")["value"]["qa"], "Q A");

    // The same value again tells nobody. Null goes back to the default.
    let r = set(
        &mut c,
        json!([{"key": "appearance.theme", "value": "dark"}]),
    );
    assert_eq!(r["result"]["keys"], json!([]));
    set(&mut c, json!([{"key": "appearance.theme", "value": null}]));
    assert_eq!(
        other.next_event("settings.changed"),
        json!({"keys": ["appearance.theme"]})
    );
    // The owner of the registry is a setting too.
    c.ok("registry.update", json!({"owner": {"name": "Ada"}}));
    assert_eq!(
        other.next_event("settings.changed"),
        json!({"keys": ["owner.name"]})
    );
    assert_eq!(
        c.ok("settings.get", json!({"sections": ["owner", "appearance"]})),
        json!({"values": {"owner.name": "Ada"}})
    );
}

/// The commands of a section of the page "Go back to the previous version", block by block.
fn commands(section: &str) -> Vec<String> {
    let page = include_str!("../../../docs/guide/go-back.md");
    let text = page.split("\n## ").find(|s| s.starts_with(section));
    let mut out = Vec::new();
    for block in text.unwrap().split("```sh\n").skip(1) {
        let block = block.split("```").next().unwrap();
        let lines: Vec<&str> = block.lines().map(str::trim).collect();
        out.push(lines.join("\n"));
    }
    out
}

/// The block of the page that has `part`.
fn step(blocks: &[String], part: &str) -> String {
    let found = blocks.iter().find(|b| b.contains(part));
    found
        .unwrap_or_else(|| panic!("no step with {part}"))
        .clone()
}

/// Runs steps of the page in one shell, as the owner does.
fn shell(w: &World, steps: &[String]) -> String {
    let out = std::process::Command::new("sh")
        .args(["-ec", &steps.join("\n")])
        .env("HOME", &w.dir.0)
        .env("XDG_DATA_HOME", w.at("share"))
        .env("XDG_CONFIG_HOME", w.at("config"))
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

/// What version 0.2.0 needs: schema 4, the row, and its registry file.
fn old_version_reads(root: &Path) {
    let one = |sql: &str| cell(root, sql);
    assert_eq!(one("select title from tickets"), "Keep me");
    assert_eq!(one("select paths from products"), "[]");
    let conn = rusqlite::Connection::open(root.join("agentsi.db")).unwrap();
    let version: u32 = conn
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    assert_eq!(version, 4);
    let registry = std::fs::read_to_string(root.join("agentsi.config.json")).unwrap();
    assert!(registry.contains("designer"));
}

#[test]
fn the_way_back_when_both_versions_use_one_folder() {
    let w = version_0_2_in("share/agentsi/data");
    let core = w.start();
    let mut c = Framed::connect(&core.socket.path);
    assert_eq!(
        c.ok("core.status", json!({}))["old_data_root"],
        Value::Null,
        "the data did not move"
    );
    let ask = json!({"changes": [{"key": "owner.name", "value": "Bea"}]});
    c.ok("settings.set", ask);
    drop((c, core));

    let steps = commands("Steps");
    let find = step(&steps, "agentsi/home");
    let said = shell(&w, std::slice::from_ref(&find));
    let lines: Vec<&str> = said.lines().collect();
    assert_eq!(
        lines[0], lines[1],
        "the page tells this case by two equal lines"
    );
    let listed = shell(&w, &[find.clone(), step(&steps, "ls backups/")]);
    let name = listed.lines().last().unwrap();
    let old = name
        .strip_prefix("backups/agentsi-")
        .and_then(|n| n.strip_suffix(".db"))
        .unwrap();
    let choose = step(&steps, "old=").replace("schema-4-2026-12-28", old);
    shell(
        &w,
        &[find.clone(), choose, step(&steps, "mkdir newer-data")],
    );
    old_version_reads(&w.data());

    shell(&w, &[find, commands("If you change your mind").remove(0)]);
    let core = w.start();
    let mut c = Framed::connect(&core.socket.path);
    assert_eq!(c.ok("registry.get", json!({}))["owner"]["name"], "Bea");
    assert_eq!(cell(&w.data(), "select title from tickets"), "Keep me");
}

#[test]
fn the_way_back_when_the_data_moved() {
    let w = version_0_2();
    let core = w.start();
    let mut c = Framed::connect(&core.socket.path);
    c.ok("registry.update", json!({"owner": {"name": "Bea"}}));
    drop((c, core));
    let said = shell(&w, &[step(&commands("Steps"), "agentsi/home")]);
    let lines: Vec<&str> = said.lines().collect();
    assert_eq!(
        lines,
        [
            w.at("checkout/data").to_str().unwrap(),
            w.data().to_str().unwrap()
        ]
    );
    old_version_reads(Path::new(lines[0]));

    // The old version works on, and then the owner comes forward again.
    let conn = rusqlite::Connection::open(w.at("checkout/data/agentsi.db")).unwrap();
    conn.execute("update tickets set title = 'From the old version'", [])
        .unwrap();
    conn.close().unwrap();
    let core = w.start();
    let mut c = Framed::connect(&core.socket.path);
    assert_eq!(c.ok("registry.get", json!({}))["owner"]["name"], "Bea");
    let notices = c.ok("core.status", json!({}))["notices"].to_string();
    assert!(notices.contains("changed after the move"), "{notices}");
    drop((c, core));

    // With the new folder renamed, the work of the old version comes along.
    std::fs::rename(w.data(), w.at("share/agentsi/data-aside")).unwrap();
    let core = w.start();
    let mut c = Framed::connect(&core.socket.path);
    let t = c.ok("ticket.list", json!({"product": "alpha"}));
    assert_eq!(t["tickets"][0]["title"], "From the old version");
}

#[test]
fn a_home_that_is_a_link_takes_a_path_in_its_real_form() {
    let w = version_0_2();
    let real = w.at("real");
    std::fs::create_dir_all(real.join("src/alpha")).unwrap();
    std::os::unix::fs::symlink(&real, w.at("link")).unwrap();
    w.put(
        "checkout/data/agentsi.config.json",
        &json!({"products": [{"id": "alpha", "name": "Alpha", "paths": [real.join("src/alpha")], "status": "active", "roles": ["pm"]}]}).to_string(),
    );
    let core = CoreProc::start_with(
        &w.dir,
        &[
            ("XDG_DATA_HOME", &w.at("share")),
            ("XDG_CONFIG_HOME", &w.at("config")),
            ("XDG_STATE_HOME", &w.at("state")),
            ("HOME", &w.at("link")),
        ],
    );
    let mut c = Framed::connect(&core.socket.path);
    let r = c.ok("registry.get", json!({}));
    assert_eq!(
        r["products"][0]["paths"],
        json!([w.at("link/src/alpha").display().to_string()])
    );
}

#[test]
fn a_corrected_vocabulary_is_read_after_a_first_use_with_a_broken_one() {
    let w = version_0_2();
    w.put("config/agentsi/vocabulary.toml", "[[entry]\n");
    let core = w.start();
    let mut c = Framed::connect(&core.socket.path);
    c.ok("vocabulary.get", json!({}));
    drop((c, core));
    w.put(
        "config/agentsi/vocabulary.toml",
        "[[entry]]\nterm = \"Lumen\"\nheard = [\"loo men\"]\n",
    );
    let core = w.start();
    let mut c = Framed::connect(&core.socket.path);
    let v = c.ok("vocabulary.get", json!({})).to_string();
    assert!(v.contains("loo men"), "{v}");
}

#[test]
fn a_secret_cannot_go_into_a_setting_of_the_window() {
    let w = World {
        dir: TempDir::new(),
    };
    let core = w.start();
    let mut c = Framed::connect(&core.socket.path);
    let r = c.call(
        "settings.set",
        json!({"changes": [{"key": "voice.elevenlabs", "value": {"api_key": "SECRET"}}]}),
    );
    assert_eq!(r["error"]["data"]["kind"], "invalid");
    assert!(!r.to_string().contains("SECRET"));
}
