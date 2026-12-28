//! A full data folder and config folder of version 0.2.0, read into the database: each value is
//! compared with its file, and no file changes.

use agentsi_agency::agents;
use agentsi_agency::git_env::GitConfig;
use agentsi_agency::import::{Sources, problems, run};
use agentsi_agency::registry::{self, Registry};
use agentsi_proto::settings::CONFIG_SECTIONS;
use agentsi_store::db::MIGRATIONS;
use agentsi_store::{Store, folders, paths, settings};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Each settings file of version 0.2.0, with a value for each key that it knew.
const CONFIG: [(&str, &str); 13] = [
    (
        "layout.json",
        r#"{"version":4,"active_product":"demo","tree":{"demo":false},"spaces":{"@home":{"dock":{"center":{"panel_name":"tabs"}}}},"columns":{"minutes":320.5},"hide_ignored":true,"recent":[{"label":"Desk","product":"demo","kind":"screen","target":"desk"}],"pinned":["t1-a"]}"#,
    ),
    (
        "look.toml",
        "# my colors\n[products.demo]\nlabel = \"Demo!\"\ncolor = \"teal\"\n\n[panes.t1-a]\nlabel = \"build\"\n\n[[groups]]\nname = \"Work\"\ncollapsed = true\nproducts = [\"demo\"]\n",
    ),
    (
        "favorites.toml",
        "[[favorite]]\nlabel = \"Tests\"\nproduct = \"demo\"\nkind = \"command\"\ntarget = \"cargo test\"\nfolder = \"/src/demo\"\n",
    ),
    ("features.toml", "desk = true\ngit = true\nhosts = false\n"),
    (
        "appearance.toml",
        "theme = \"dark\"\ntext_offset = 2\nmotion = \"reduced\"\nmono_font = \"JetBrains Mono\"\nnavigation = \"top\"\ndensity = \"compact\"\n",
    ),
    (
        "terminal.toml",
        "font_size = 15\nline_height = 1.15\ncursor_style = \"bar\"\nscrollback_mb = 50\nshell = \"/bin/zsh\"\ncopy_on_select = true\n",
    ),
    (
        "alerts.toml",
        "mute = false\nvolume = 30\ndone = true\nsystem = false\nquiet = [\"22:00\", \"08:00\"]\n",
    ),
    (
        "keys.toml",
        "[app]\nnew-terminal = \"ctrl-alt-y\"\n\n[dictation]\nkey = \"SUPER + F10\"\nmode = \"toggle\"\n\n[conversation]\nkey = \"SUPER + F9\"\n",
    ),
    (
        "pill.toml",
        "input = \"USB\" # the desk\noutput = \"alsa:x\"\n\n[models]\nkeep = \"1h\"\n",
    ),
    (
        "vocabulary.toml",
        "[[entry]]\nterm = \"AgentSI\"\nheard = [\"Agent C\", \"Agent sea\"]\n",
    ),
    ("dictation.toml", "send_return = true\n"),
    (
        "git.toml",
        "[shared]\n\"user.name\" = \"Ada\"\n\"commit.gpgsign\" = \"false\"\n\n[product.demo]\n\"user.email\" = \"a@work.example\"\n",
    ),
    (
        "voice.toml",
        "speed = 1.25\n\n[elevenlabs]\nenabled = true\nkey = \"keyring\"\nmodel = \"eleven_flash_v2_5\"\ndefault_voice = \"v0\"\n\n[elevenlabs.agents]\ndev = \"v1\"\n",
    ),
];

struct Old {
    dir: tempfile::TempDir,
}

impl Old {
    fn new() -> Old {
        let dir = tempfile::tempdir().unwrap();
        let old = Old { dir };
        for (name, text) in CONFIG {
            old.put(&format!("config/{name}"), text);
        }
        old.put("config/home", "/x/data\n");
        old.put("data/voices.toml", "lang = \"en-us\"\ndefault = \"kokoro:am_puck\"\n\n[roles]\npm = \"kokoro:bf_emma\"\n\"dev.api\" = \"kokoro:am_adam\"\n");
        old.put(
            "data/lexicon.toml",
            "[en]\nagentsi = \"agent S I\"\n\n[es]\ngit = \"guit\"\n",
        );
        old.put(
            "data/agentsi.config.json",
            &serde_json::to_string_pretty(&old.registry()).unwrap(),
        );
        for (name, text) in [
            ("pm", "---\nname: pm\n---\nMy own pm.\r\nWith ñ.\n"),
            ("_shared", "Rules.\n"),
            ("designer", ""),
        ] {
            old.put(&format!("data/plugin/agents/{name}.md"), text);
        }
        old.put("data/plugin/agents/notes.txt", "not a role");
        old.put("data/voice/transcripts/s-1.md", "# s-1\n\nHello.\n");
        old.put("data/voice/sessions/s-1", "");
        std::fs::File::options()
            .write(true)
            .open(old.at("data/voice/transcripts/s-1.md"))
            .unwrap()
            .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000))
            .unwrap();
        old.schema_4();
        old
    }

    /// Products in and out of the home folder, with each block, and keys that nothing knows.
    fn registry(&self) -> Value {
        let home = paths::home().unwrap();
        json!({
            "owner": {"name": "Ada", "language": "Spanish", "city": "Rosario"},
            "threshold": 2.5,
            "products": [
                {"id": "demo", "name": "Demo", "paths": [home.join("src/demo"), "/srv/demo-docs"],
                 "status": "active", "roles": ["pm", "dev.api"],
                 "stories": {"repo": home.join("src/demo"), "test": "t {files}", "gate": ["g"], "budget_usd": 5.5},
                 "color": {"deep": [1, 2]}},
                {"id": "alone", "paths": ["~/alone"], "roles": []},
                {"id": "demo", "name": "Twice", "paths": ["/x"], "roles": []},
            ],
        })
    }

    /// The rows of `products` as version 0.2.0 wrote them, and one product with rows only.
    fn schema_4(&self) {
        let conn = Connection::open(self.at("data/agentsi.db")).unwrap();
        for (n, sql) in &MIGRATIONS[..4] {
            conn.execute_batch(sql).unwrap();
            conn.pragma_update(None, "user_version", n).unwrap();
        }
        let home = paths::home().unwrap().join("src/gone");
        conn.execute(
            "insert into products values ('demo', 'Old name', '[\"/old\"]', 'planned'), ('gone', 'Gone', json_array(?1), 'active')",
            [home.display().to_string()],
        )
        .unwrap();
        conn.close().unwrap();
    }

    fn at(&self, rel: &str) -> PathBuf {
        self.dir.path().join(rel)
    }

    fn put(&self, rel: &str, text: &str) {
        std::fs::create_dir_all(self.at(rel).parent().unwrap()).unwrap();
        std::fs::write(self.at(rel), text).unwrap();
    }

    fn open(&self) -> Store {
        Store::open(&self.at("data/agentsi.db")).unwrap()
    }

    fn import(&self, store: &Store) -> Vec<String> {
        run(
            store,
            &Sources {
                config: Some(self.at("config")),
                data: self.at("data"),
            },
        )
        .unwrap()
    }

    /// The bytes and the time of each old file.
    fn files(&self) -> BTreeMap<PathBuf, (Vec<u8>, SystemTime)> {
        fn walk(dir: &Path, out: &mut BTreeMap<PathBuf, (Vec<u8>, SystemTime)>) {
            for e in std::fs::read_dir(dir).unwrap() {
                let p = e.unwrap().path();
                let name = p.file_name().unwrap().to_string_lossy().into_owned();
                if p.is_dir() && name != "backups" {
                    walk(&p, out);
                } else if p.is_file() && !name.starts_with("agentsi.db") {
                    let time = p.metadata().unwrap().modified().unwrap();
                    out.insert(p.clone(), (std::fs::read(&p).unwrap(), time));
                }
            }
        }
        let mut out = BTreeMap::new();
        walk(self.dir.path(), &mut out);
        out
    }
}

/// The JSON of a TOML text, by a parser that is not the one of the import.
fn json_of(text: &str) -> Value {
    fn value(v: toml_edit::Value) -> Value {
        match v {
            toml_edit::Value::String(s) => s.into_value().into(),
            toml_edit::Value::Integer(n) => n.into_value().into(),
            toml_edit::Value::Float(f) => f.into_value().into(),
            toml_edit::Value::Boolean(b) => b.into_value().into(),
            toml_edit::Value::Array(a) => a.into_iter().map(value).collect(),
            toml_edit::Value::InlineTable(t) => t
                .into_iter()
                .map(|(k, v)| (k.to_string(), value(v)))
                .collect(),
            other => panic!("{other}"),
        }
    }
    let doc: toml_edit::DocumentMut = text.parse().unwrap();
    value(toml_edit::Value::InlineTable(
        doc.as_table().clone().into_inline_table(),
    ))
}

#[test]
fn each_value_of_each_old_file_is_in_the_database_and_no_file_changes() {
    let old = Old::new();
    let files = old.files();
    let store = old.open();
    assert_eq!(old.import(&store), Vec::<String>::new());
    assert_eq!(old.files(), files);

    let section = |name: &str| store.read(|c| settings::section(c, name)).unwrap();
    for name in CONFIG_SECTIONS {
        let (_, text) = CONFIG
            .iter()
            .find(|(f, _)| f.split('.').next() == Some(name))
            .unwrap();
        let want = if name == "layout" {
            serde_json::from_str(text).unwrap()
        } else {
            json_of(text)
        };
        assert_eq!(Value::Object(section(name)), want, "{name}");
    }
    for name in ["voices", "lexicon"] {
        let text = std::fs::read_to_string(old.at(&format!("data/{name}.toml"))).unwrap();
        assert_eq!(Value::Object(section(name)), json_of(&text), "{name}");
    }
    assert_eq!(
        Value::Object(section("owner")),
        json!({"city": "Rosario", "language": "Spanish", "name": "Ada"})
    );
    assert_eq!(
        Value::Object(section("registry")),
        json!({"threshold": 2.5})
    );
    let git = store.read(GitConfig::load).unwrap();
    assert_eq!(git.shared[0], ("user.name".into(), "Ada".into()));

    let home = paths::home().unwrap();
    let r = store.read(Registry::load).unwrap();
    assert_eq!(
        (r.owner.name.as_str(), r.owner.language.as_str()),
        ("Ada", "Spanish")
    );
    let ids: Vec<&str> = r.products.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(
        ids,
        ["demo", "alone"],
        "the order of the file, each id once"
    );
    let demo = &r.products[0];
    assert_eq!(
        (demo.name.as_str(), demo.status.as_str()),
        ("Demo", "active")
    );
    assert_eq!(demo.roles, ["pm", "dev.api"]);
    assert_eq!(
        demo.paths,
        [
            home.join("src/demo").display().to_string(),
            "/srv/demo-docs".into()
        ]
    );
    assert_eq!(r.products[1].name, "alone");
    assert_eq!(
        r.products[1].paths,
        [home.join("alone").display().to_string()]
    );
    store
        .read(|c| {
            let stored = |p: &str| -> Vec<String> {
                folders::of(c, p)
                    .unwrap()
                    .into_iter()
                    .map(|f| f.path)
                    .collect()
            };
            assert_eq!(stored("demo"), ["src/demo", "/srv/demo-docs"]);
            assert_eq!(stored("gone"), ["src/gone"], "a product with rows only");
            assert_eq!(
                registry::stories(c, "demo")?.unwrap(),
                old.registry()["products"][0]["stories"]
            );
            let (stories, extra): (String, String) = c.query_row(
                "select stories, extra from products where id = 'demo'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            assert!(stories.contains(r#""repo":"src/demo""#), "{stories}");
            assert_eq!(extra, r#"{"color":{"deep":[1,2]}}"#);

            let stored = c
                .prepare("select name, body from role_files order by name")?
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<Vec<(String, String)>>>()?;
            let names: Vec<&str> = stored.iter().map(|(n, _)| n.as_str()).collect();
            assert_eq!(names, ["_shared", "designer", "pm"]);
            for (name, body) in &stored {
                let file = old.at(&format!("data/plugin/agents/{name}.md"));
                assert_eq!(*body, std::fs::read_to_string(file)?, "{name}");
            }
            let shared = agents::of(c, agents::ALL)?;
            let ids: Vec<&str> = shared.iter().map(|a| a.id.as_str()).collect();
            assert!(ids.contains(&"designer") && ids.contains(&"pm"), "{ids:?}");
            assert!(
                !ids.contains(&"_shared") && !ids.contains(&"notes"),
                "{ids:?}"
            );
            let turn: (String, i64) = c.query_row(
                "select body, updated_at from voice_transcripts where session = 's-1'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            assert_eq!(turn, ("# s-1\n\nHello.\n".into(), 1_700_000_000));
            Ok(())
        })
        .unwrap();
}

#[test]
fn a_file_is_read_once_and_a_later_edit_of_it_does_nothing() {
    let old = Old::new();
    let store = old.open();
    std::fs::remove_file(old.at("config/pill.toml")).unwrap();
    old.import(&store);
    store
        .write(|tx| settings::put(tx, "appearance.theme", Some(&json!("light"))))
        .unwrap();
    old.put("config/appearance.toml", "theme = \"system\"\n");
    old.put("config/pill.toml", "input = \"late\"\n");
    old.put("data/agentsi.config.json", "{\"products\":[]}");
    old.import(&store);
    let get = |key: &str| store.read(|c| settings::get(c, key)).unwrap();
    assert_eq!(get("appearance.theme"), Some(json!("light")));
    assert_eq!(get("pill.input"), None);
    assert_eq!(store.read(Registry::load).unwrap().products.len(), 2);
}

#[test]
fn a_file_that_does_not_parse_stops_nothing_and_the_next_start_reads_the_corrected_one() {
    let old = Old::new();
    let store = old.open();
    for broken in [
        "config/appearance.toml",
        "config/layout.json",
        "config/keys.toml",
        "data/agentsi.config.json",
    ] {
        old.put(broken, "{ = broken");
    }
    std::fs::write(old.at("data/voice/transcripts/bad.md"), [0xff, 0xfe]).unwrap();
    let notes = old.import(&store);
    assert_eq!(notes.len(), 5, "{notes:#?}");
    for name in [
        "appearance.toml",
        "layout.json",
        "keys.toml",
        "agentsi.config.json",
        "bad.md",
    ] {
        assert_eq!(
            notes.iter().filter(|n| n.contains(name)).count(),
            1,
            "{name}"
        );
    }
    assert_eq!(store.read(problems).unwrap().len(), 5);
    let has = |s: &str| !store.read(|c| settings::section(c, s)).unwrap().is_empty();
    assert!(!has("appearance") && has("terminal"));
    assert!(store.read(Registry::load).unwrap().products.is_empty());

    // The owner corrects two files, and chooses the keys in the window.
    old.put("config/appearance.toml", CONFIG[4].1);
    old.put("data/agentsi.config.json", &old.registry().to_string());
    std::fs::remove_file(old.at("data/voice/transcripts/bad.md")).unwrap();
    store
        .write(|tx| settings::put(tx, "keys.app", Some(&json!({"palette": "f1"}))))
        .unwrap();
    let notes = old.import(&store);
    assert_eq!(notes.len(), 1, "only the layout is left: {notes:?}");
    assert!(has("appearance"));
    assert_eq!(store.read(Registry::load).unwrap().products.len(), 2);
    assert_eq!(
        store.read(|c| settings::section(c, "keys")).unwrap().len(),
        1,
        "the choice of the owner wins"
    );
}

#[test]
fn a_git_secret_does_not_go_into_the_database() {
    let old = Old::new();
    old.put(
        "config/git.toml",
        "[shared]\n\"user.name\" = \"Ada\"\nhttp.extraHeader = \"AUTHORIZATION: nested1\"\n\"hub.oauthtoken\" = \"oauth2\"\n\"credential.helper\" = \"!f() { echo password=helper3; }; f\"\n\"http.https://h/.extraHeader\" = \"Authorization: Basic c2VjcmV0\"\n\n[product.demo]\n\"url.https://me:hunter2@h/.insteadOf\" = \"gh:\"\n\"user.email\" = \"a@x\"\n",
    );
    old.put("config/voice.toml", "[elevenlabs]\napi_key = \"eleven4\"\n");
    let store = old.open();
    let notes = old.import(&store);
    assert_eq!(notes.len(), 2, "{notes:?}");
    assert!(
        notes[0].contains("hub.oauthtoken, credential.helper, http.extraHeader, url.insteadOf"),
        "{notes:?}"
    );
    assert!(notes[1].contains("voice.toml"), "{notes:?}");
    assert!(!notes[0].contains("hunter2"));
    let git = store.read(GitConfig::load).unwrap();
    assert_eq!(git.shared, [("user.name".into(), "Ada".into())]);
    assert_eq!(git.product("demo"), [("user.email".into(), "a@x".into())]);
    drop(store);
    let bytes = std::fs::read(old.at("data/agentsi.db")).unwrap();
    for secret in [
        "hunter2", "c2VjcmV0", "nested1", "oauth2", "helper3", "eleven4",
    ] {
        assert!(!bytes.windows(secret.len()).any(|w| w == secret.as_bytes()));
    }
}

#[test]
fn a_first_install_has_no_files_and_no_notes() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("agentsi.db")).unwrap();
    let from = Sources {
        config: Some(dir.path().join("config")),
        data: dir.path().to_path_buf(),
    };
    assert_eq!(run(&store, &from).unwrap(), Vec::<String>::new());
    let r = store.read(Registry::load).unwrap();
    assert_eq!((r.owner.name.as_str(), r.products.len()), ("the owner", 0));
    let ids = store.read(|c| {
        let all = agents::all(c)?;
        Ok(all.into_iter().map(|a| a.id).collect::<Vec<_>>())
    });
    assert_eq!(ids.unwrap(), ["dev", "pm", "qa", "scout", "social"]);
}

#[test]
fn an_unreadable_role_file_keeps_the_role_of_the_build() {
    let old = Old::new();
    std::fs::create_dir_all(old.at("data/plugin/agents")).unwrap();
    std::fs::write(old.at("data/plugin/agents/dev.md"), [0xff, 0xfe]).unwrap();
    let store = old.open();
    assert_eq!(old.import(&store).len(), 1);
    let agent = |id: &str| {
        store
            .read(|c| Ok(agents::find(c, agents::ALL, id)?))
            .unwrap()
    };
    let dev = agents::templates::get("dev").unwrap();
    assert_eq!(agent("dev").unwrap().content, *dev);
    // The folder has no `qa.md`, and that was a choice.
    assert!(agent("qa").is_none());
}

#[test]
fn a_registry_with_products_of_another_form_is_told_and_read_again() {
    let old = Old::new();
    old.put("data/agentsi.config.json", r#"{"products": {"p": {}}}"#);
    let store = old.open();
    assert!(old.import(&store)[0].contains("products is not a list"));
    old.put("data/agentsi.config.json", &old.registry().to_string());
    assert!(old.import(&store).is_empty());
    assert_eq!(store.read(Registry::load).unwrap().products.len(), 2);
}
