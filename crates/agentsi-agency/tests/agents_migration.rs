//! The roles of the versions before 0.3.0 become agents, and each one gives the model what it
//! gave before. `before` has the code that put a role together in those versions, so the test
//! compares with it and not with an expectation by hand.

use agentsi_agency::agents::{self, ALL};
use agentsi_agency::import::{Sources, run};
use agentsi_agency::knowledge::memory_text::{MEMORY_MAX_CHARS, render_for_prompt};
use agentsi_agency::meeting::prompts::{RoleContext, SynthesisContext, role_call, synthesis_call};
use agentsi_agency::prompt_inputs::memory_for_prompt;
use agentsi_agency::reflect::{Settled, settle};
use agentsi_agency::registry::Registry;
use agentsi_agency::story::claude::{Call, call_args};
use agentsi_proto::agency_api::Owner;
use agentsi_proto::agents_api::Author;
use agentsi_proto::roles_api::{RoleDef, RoleSource};
use agentsi_store::Store;
use agentsi_store::db::MIGRATIONS;
use rusqlite::{Connection, params};
use serde_json::json;
use std::path::{Path, PathBuf};

/// `load_role` of version 0.2.0, with its parser.
mod before {
    use agentsi_agency::roster::{is_agent_id, parse_agent_file};
    use agentsi_proto::roles_api::{RoleDef, RoleSource};
    use std::collections::BTreeMap;

    const ALLOWED_TOOLS: [&str; 4] = ["Read", "Grep", "Glob", "WebSearch"];

    const BUILTIN: [(&str, &str); 5] = [
        ("pm", include_str!("../../../plugin/agents/pm.md")),
        ("social", include_str!("../../../plugin/agents/social.md")),
        ("dev", include_str!("../../../plugin/agents/dev.md")),
        ("qa", include_str!("../../../plugin/agents/qa.md")),
        ("scout", include_str!("../../../plugin/agents/scout.md")),
    ];

    pub type Texts = BTreeMap<String, String>;

    fn global(id: &str, files: &Texts) -> Result<String, String> {
        let builtin = || {
            BUILTIN
                .iter()
                .find(|(n, _)| *n == id)
                .map(|(_, t)| (*t).to_string())
        };
        let found = if files.is_empty() {
            builtin()
        } else {
            files.get(id).cloned()
        };
        found.ok_or_else(|| format!("Unknown role \"{id}\""))
    }

    fn non_empty<'a>(fm: &'a BTreeMap<String, String>, key: &str) -> Option<&'a str> {
        fm.get(key).map(String::as_str).filter(|v| !v.is_empty())
    }

    fn tools(raw: &str) -> Vec<String> {
        let mut kept: Vec<String> = Vec::new();
        for t in raw.split(',').map(str::trim) {
            if ALLOWED_TOOLS.contains(&t) && !kept.iter().any(|k| k == t) {
                kept.push(t.to_string());
            }
        }
        kept
    }

    fn def(
        id: &str,
        role: &str,
        source: RoleSource,
        fm: &BTreeMap<String, String>,
        body: String,
    ) -> RoleDef {
        RoleDef {
            id: id.into(),
            role: role.into(),
            source,
            model: non_empty(fm, "model").unwrap_or("sonnet").into(),
            effort: non_empty(fm, "effort").map(String::from),
            tools: non_empty(fm, "tools").map(tools),
            provider: Default::default(),
            turn_tokens: None,
            access: agentsi_proto::agents_api::Access::Work,
            body,
        }
    }

    pub fn load_role(id: &str, files: &Texts, overlays: &Texts) -> Result<RoleDef, String> {
        if !is_agent_id(id) {
            return Err(format!("Invalid agent id \"{id}\""));
        }
        let Some((overlay_fm, overlay_body)) = overlays.get(id).map(|t| parse_agent_file(t)) else {
            if id.contains('.') {
                return Err(format!("Specialist \"{id}\" has no overlay"));
            }
            let (fm, body) = parse_agent_file(&global(id, files)?);
            return Ok(def(id, id, RoleSource::Global, &fm, body));
        };
        let Some(parent) = non_empty(&overlay_fm, "extends") else {
            let role = id.split('.').next().unwrap_or(id);
            return Ok(def(id, role, RoleSource::Custom, &overlay_fm, overlay_body));
        };
        let (mut merged, base_body) = parse_agent_file(&global(parent, files)?);
        for key in ["model", "effort", "tools"] {
            if let Some(v) = non_empty(&overlay_fm, key) {
                merged.insert(key.into(), v.into());
            }
        }
        let body = if overlay_body.is_empty() {
            base_body
        } else {
            format!("{base_body}\n\n## This product\n\n{overlay_body}")
        };
        Ok(def(id, parent, RoleSource::Overlay, &merged, body))
    }
}

/// The overlays of the product `demo`: one of each kind.
const OVERLAYS: &[(&str, &str)] = &[
    (
        "dev",
        "---\nextends: dev\neffort: high\n---\n\nUse Go.\n\n## This product\n\nTwice.\n",
    ),
    (
        "dev.api",
        "---\nextends: dev\nmodel: opus\ntools: Read, Bash, Grep, Read\n---\nREST only.",
    ),
    ("qa", "---\r\nmodel: haiku\r\n---\r\nYou break things.\r\n"),
    ("growth.data", "Count users."),
    ("scout", "---\nextends: scout\nmodel: sonnet\n---\n"),
    (
        "ux",
        "---\nextends: designer\ntitle: UX: the screens\n---\nLook at mobile.",
    ),
    ("empty", "---\ntools: \n---\nNo tools line."),
    ("notools", "---\ntools: Bash\n---\nNo tool is left."),
];
/// Overlays that gave an error before.
const BROKEN: &[(&str, &str)] = &[
    ("ghost", "---\nextends: nobody\n---\nA lost text."),
    ("Bad Name", "Another lost text."),
];
const FILES: &[(&str, &str)] = &[
    (
        "pm",
        "---\nname: pm\ndescription: Mine\nmodel: opus\neffort: high\n---\n\nMy own pm.\n",
    ),
    (
        "dev",
        "---\nname: dev\ntools: Read, Grep, mcp__x__y\n---\nMy own dev.",
    ),
    (
        "designer",
        "---\nname: designer\ntitle: Designer\nmodel: haiku\n---\n\nYou see screens.\n",
    ),
    ("scout", "No front matter at all."),
    ("_shared", "A note of the owner."),
];
const ROSTER: [&str; 9] = [
    "pm",
    "dev",
    "dev.api",
    "qa",
    "growth.data",
    "scout",
    "ux",
    "empty",
    "notools",
];

struct Old {
    dir: tempfile::TempDir,
    db: PathBuf,
    files: before::Texts,
}

fn texts(all: &[(&str, &str)]) -> before::Texts {
    all.iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

/// A database of `schema` with the roles. Before schema 6, the role files and the registry are
/// files of the data folder.
fn old(schema: usize, files: &[(&str, &str)], roster: &[&str]) -> Old {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("agentsi.db");
    let c = Connection::open(&db).unwrap();
    for (n, sql) in &MIGRATIONS[..schema] {
        c.execute_batch(sql).unwrap();
        c.pragma_update(None, "user_version", n).unwrap();
    }
    for (agent, body) in OVERLAYS.iter().chain(BROKEN) {
        c.execute(
            "insert into agent_overlays values ('demo', ?1, ?2)",
            [agent, body],
        )
        .unwrap();
    }
    for (n, agent) in roster.iter().enumerate() {
        for (id, text, retired) in [("a", "Knows it.", None), ("b", "Forgot it.", Some("t"))] {
            c.execute(
                "insert into memory (product, agent, id, position, text, kind, source, created_at,
                   retired_at) values ('demo', ?1, ?2, 0, ?3, 'lesson', 'm', '2026-01-01', ?4)",
                params![
                    agent,
                    format!("m-{id}{n}"),
                    format!("{agent}: {text}"),
                    retired
                ],
            )
            .unwrap();
        }
    }
    let hash = |text: &str| agentsi_agency::meeting::log::sha256(text);
    let proposal = |id: &str, target: &str, agent: &str, hash: Option<String>, text: &str| {
        let entry = json!({"id": id, "created_at": "t", "status": "applied", "proposal": {
            "agent": agent, "target": target, "status": "pending", "target_hash": hash,
            "content": text}});
        c.execute(
            "insert into reflections values ('demo', ?1, 0, ?2)",
            [id, &entry.to_string()],
        )
        .unwrap();
    };
    proposal(
        "r-1",
        "workspace/demo/agents/dev.api.md",
        "dev.api",
        Some(hash(OVERLAYS[1].1)),
        "---\nextends: dev\nmodel: opus\ntools: Read, Bash, Grep, Read\n---\nREST, and cite files.\n",
    );
    proposal(
        "r-2",
        "workspace/demo/agents/qa.md",
        "qa",
        Some(hash("an older text")),
        "---\nmodel: haiku\n---\nToo late.\n",
    );
    let registry = json!({"products": [
        {"id": "demo", "name": "Demo", "paths": ["/srv/demo"], "roles": roster}]});
    if schema < 6 {
        let folder = dir.path().join("plugin/agents");
        std::fs::create_dir_all(&folder).unwrap();
        for (name, body) in files {
            std::fs::write(folder.join(format!("{name}.md")), body).unwrap();
        }
        std::fs::write(dir.path().join("agentsi.config.json"), registry.to_string()).unwrap();
        c.execute(
            "insert into products (id, name, paths) values ('demo', 'Demo', '[\"/srv/demo\"]')",
            [],
        )
        .unwrap();
        c.execute_batch(
            "insert into desk_sessions (product, session, created_at, desk_model)
               values ('demo', 'u-1', 't', 'opus'), ('other', 'u-2', 't', null);
             insert into desk_items (product, seq, kind, body, at)
               values ('demo', 1, 'end', '{}', 't'), ('other', 1, 'owner', '{}', 't');",
        )
        .unwrap();
    } else {
        for (name, body) in files {
            c.execute("insert into role_files values (?1, ?2, 't')", [name, body])
                .unwrap();
        }
        c.execute(
            "insert into products (id, name, status, position, roster)
             values ('demo', 'Demo', 'active', 0, ?1)",
            [json!(roster).to_string()],
        )
        .unwrap();
        c.execute(
            "insert into product_folders (product, position, path) values ('demo', 0, '/srv/demo')",
            [],
        )
        .unwrap();
        // The core of schema 6 read the old files already.
        for source in ["folders", "registry", "roles", "transcripts"] {
            c.execute(
                "insert into imports values (?1, '', 'done', null, 't')",
                [source],
            )
            .unwrap();
        }
    }
    c.close().unwrap();
    Old {
        db,
        files: texts(files),
        dir,
    }
}

impl Old {
    fn sources(&self) -> Sources {
        Sources {
            config: None,
            data: self.dir.path().into(),
        }
    }

    /// The memory text of each agent, read from the old file.
    fn memory(&self, agent: &str) -> String {
        let c = Connection::open(&self.db).unwrap();
        // The file has no switch for the learning yet.
        let items = agentsi_store::read::memory(&c, "demo", agent).unwrap();
        render_for_prompt(&items, Some(MEMORY_MAX_CHARS))
    }
}

/// Everything that a role sends to the model: the meeting, the question and the minutes.
fn calls(def: &RoleDef, memory: &str) -> Vec<Call> {
    let owner = Owner {
        name: "Ada".into(),
        language: "Spanish".into(),
    };
    let brief = json!({"product": {"what": "w"}, "objectives": [{"id": "o1", "text": "t"}]});
    let ctx = RoleContext {
        question: "What now?",
        snapshot: "# Snapshot",
        memory,
        scope: None,
        cwd: Path::new("/srv/demo"),
        brief: Some(&brief),
        owner: &owner,
        code_graph: &["demo".into()],
        learns: true,
    };
    let answers = [(def.id.clone(), json!({"answer": "Yes."}))];
    let synthesis = SynthesisContext {
        question: "What now?",
        answers: &answers,
        compact: "# Snapshot",
        cwd: Path::new("/srv/demo"),
        brief: Some(&brief),
        owner: &owner,
    };
    vec![
        role_call(def, &ctx, true),
        role_call(def, &ctx, false),
        synthesis_call(def, &synthesis, None),
    ]
}

fn assert_same(old: &Old, roster: &[&str]) -> Store {
    let overlays = texts(OVERLAYS);
    let before: Vec<(RoleDef, String)> = roster
        .iter()
        .map(|id| {
            let def = before::load_role(id, &old.files, &overlays).unwrap();
            (def, old.memory(id))
        })
        .collect();
    let store = Store::open(&old.db).unwrap();
    let notes = run(&store, &old.sources()).unwrap();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].contains("ghost") && notes[0].contains("Bad Name"));
    store
        .read(|c| {
            assert_eq!(Registry::load(c)?.product("demo").unwrap().roles, roster);
            for (old_def, old_memory) in &before {
                let id = &old_def.id;
                let def = agents::load(c, "demo", id).unwrap();
                assert_eq!(def, *old_def, "{id}");
                let memory = memory_for_prompt(c, "demo", id)?;
                assert_eq!(memory, *old_memory, "{id}");
                assert!(memory.contains(&format!("{id}: Knows it.")));
                let new = calls(&def, &memory);
                for (new, old) in new.iter().zip(calls(old_def, old_memory)) {
                    assert_eq!(call_args(new), call_args(&old), "{id}");
                    assert_eq!(new.prompt, old.prompt, "{id}");
                }
            }
            for (id, body) in BROKEN {
                let agent = agents::get(c, "demo", id).unwrap();
                assert!(agent.archived_at.is_some(), "{id}");
                assert!(body.ends_with(&agent.content.prompt), "{id}");
            }
            for a in agents::all(c)? {
                assert_eq!(a.version, 1);
                assert!(matches!(a.author, Author::Migration | Author::Template));
            }
            Ok(())
        })
        .unwrap();
    // A second start changes nothing.
    let all = store.read(|c| Ok(agents::all(c)?)).unwrap();
    assert!(run(&store, &old.sources()).unwrap().is_empty());
    assert_eq!(store.read(|c| Ok(agents::all(c)?)).unwrap(), all);
    store
}

#[test]
fn from_schema_4_each_kind_of_role_gives_the_same_prompt_and_memory() {
    let old = old(4, FILES, &ROSTER);
    let store = assert_same(&old, &ROSTER);
    store
        .read(|c| {
            let shared: Vec<String> = agents::of(c, ALL)?.into_iter().map(|a| a.id).collect();
            assert_eq!(
                shared,
                ["designer", "dev", "pm", "scout"],
                "no qa of the program"
            );
            let designer = agents::get(c, ALL, "designer").unwrap();
            assert_eq!(designer.content.name, "Designer");
            let sources: Vec<RoleSource> = ["pm", "dev", "qa", "ux"]
                .iter()
                .map(|id| agents::load(c, "demo", id).unwrap().source)
                .collect();
            use RoleSource::*;
            assert_eq!(sources, [Global, Overlay, Custom, Overlay]);
            // The conversation goes on, and the choice of its model too.
            use agentsi_store::threads;
            let member = |id: &str| threads::member_of(c, id, "pm").unwrap().unwrap();
            assert_eq!(member("u-1").provider_session.as_deref(), Some("u-1"));
            assert_eq!(member("u-2").provider_session, None);
            assert_eq!(member("u-2").provider, "claude");
            let demo = threads::get(c, "u-1")?.unwrap();
            assert_eq!(demo.model.as_deref(), Some("opus"));
            Ok(())
        })
        .unwrap();
}

#[test]
fn from_schema_6_each_kind_of_role_gives_the_same_prompt_and_memory() {
    let old = old(6, FILES, &ROSTER);
    assert_same(&old, &ROSTER);
}

#[test]
fn an_owner_with_no_role_files_keeps_the_roles_of_the_program() {
    for schema in [4, 6] {
        let roster = ["pm", "dev", "dev.api", "qa", "scout", "social"];
        let old = old(schema, &[], &roster);
        // `ux` extends a role of a file, so it did not work here.
        let c = Connection::open(&old.db).unwrap();
        c.execute("delete from agent_overlays where agent = 'ux'", [])
            .unwrap();
        c.close().unwrap();
        let store = assert_same(&old, &roster);
        let shared = store.read(|c| Ok(agents::of(c, ALL)?)).unwrap();
        let ids: Vec<&str> = shared.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, ["dev", "pm", "qa", "scout", "social"]);
    }
}

#[test]
fn a_waiting_proposal_still_applies_and_one_for_an_older_text_is_stale() {
    let old = old(6, FILES, &ROSTER);
    let store = Store::open(&old.db).unwrap();
    run(&store, &old.sources()).unwrap();
    store
        .write(|tx| {
            assert_eq!(settle(tx, "demo", "r-2", true)?, Settled::Stale);
            assert_eq!(settle(tx, "demo", "r-1", true)?, Settled::Approved);
            let agent = agents::get(tx, "demo", "dev.api").unwrap();
            assert_eq!((agent.version, agent.author), (2, Author::Reflection));
            assert_eq!(
                agent.content.prompt,
                "My own dev.\n\n## This product\n\nREST, and cite files."
            );
            let all = agents::versions(tx, "demo", "dev.api").unwrap();
            assert!(all[1].content.prompt.ends_with("REST only."));
            assert_eq!(all[0].note.as_deref(), Some("Reflection r-1"));
            Ok(())
        })
        .unwrap();
}

#[test]
fn role_files_that_cannot_be_read_come_at_a_later_start_and_the_owner_wins() {
    let old = old(4, FILES, &ROSTER);
    let broken = old.dir.path().join("plugin/agents/designer.md");
    std::fs::write(&broken, [0xff, 0xfe]).unwrap();
    let store = Store::open(&old.db).unwrap();
    let notes = run(&store, &old.sources()).unwrap();
    assert!(notes.iter().any(|n| n.contains("designer.md")), "{notes:?}");
    store
        .write(|tx| {
            assert!(agents::get(tx, "demo", "ux").unwrap().archived_at.is_some());
            let pm = agents::get(tx, ALL, "pm").unwrap();
            let mut mine = pm.content.clone();
            mine.prompt = "I changed it.".into();
            agents::save(tx, &pm, &mine, Author::Owner, None).unwrap();
            Ok(())
        })
        .unwrap();
    std::fs::write(&broken, FILES[2].1).unwrap();
    run(&store, &old.sources()).unwrap();
    store
        .read(|c| {
            let ux = agents::load(c, "demo", "ux").unwrap();
            assert_eq!(
                ux.body,
                "You see screens.\n\n## This product\n\nLook at mobile."
            );
            assert_eq!(agents::load(c, "demo", "pm").unwrap().body, "I changed it.");
            assert!(agentsi_agency::import::problems(c)?.is_empty());
            Ok(())
        })
        .unwrap();
}

#[test]
fn a_later_start_never_undoes_what_the_owner_did_with_an_agent() {
    let old = old(4, &FILES[..2], &["pm", "dev"]);
    let bad = old.dir.path().join("plugin/agents/designer.md");
    std::fs::write(&bad, [0xff, 0xfe]).unwrap();
    let store = Store::open(&old.db).unwrap();
    run(&store, &old.sources()).unwrap();
    let demo = |tx: &Connection| Registry::load(tx).unwrap().product("demo").unwrap().clone();
    let before = store
        .write(move |tx| {
            // On from its template, moved to all projects, and back although it did not work.
            agents::roster::enable(tx, "demo", "scout", true).unwrap();
            let custom = agents::New {
                product: "demo",
                id: "guide",
                template: None,
                author: Author::Migration,
                note: None,
            };
            let content = agents::get(tx, ALL, "pm").unwrap().content;
            agents::add(tx, &custom, &content).unwrap();
            tx.execute(
                "insert into agent_overlays values ('demo', 'guide', 'You guide.')",
                [],
            )?;
            // What "Make general" did: the agent and its versions go to all projects.
            tx.execute_batch(
                "update agents set product = '' where product = 'demo' and id = 'guide';
                 update agent_versions set product = '' where product = 'demo' and agent = 'guide';",
            )?;
            let ux = agents::get(tx, "demo", "ux").unwrap();
            agents::roster::restore(tx, &ux).unwrap();
            Ok((agents::all(tx)?, demo(tx).roles))
        })
        .unwrap();
    run(&store, &old.sources()).unwrap();
    let after = store
        .read(|c| Ok((agents::all(c)?, demo(c).roles)))
        .unwrap();
    assert_eq!(after, before);
}

#[test]
fn the_upgrade_backup_and_the_daily_backup_have_the_roles_and_the_agents() {
    let old = old(4, FILES, &ROSTER);
    let store = Store::open(&old.db).unwrap();
    run(&store, &old.sources()).unwrap();
    store
        .write(|tx| {
            let pm = agents::get(tx, ALL, "pm").unwrap();
            let mut next = pm.content.clone();
            next.prompt = "Two.".into();
            agents::save(tx, &pm, &next, Author::Owner, None).unwrap();
            Ok(())
        })
        .unwrap();
    let (root, now) = (old.dir.path(), std::time::SystemTime::now());
    let made = store
        .read(|c| agentsi_store::backup::backup(c, root, 7, now))
        .unwrap();
    let copy = Connection::open(made.file).unwrap();
    let live = store
        .read(|c| {
            let mut all = agents::all(c)?;
            all.sort_by(|a, b| (&a.product, &a.id).cmp(&(&b.product, &b.id)));
            Ok((all, agents::versions(c, ALL, "pm").unwrap()))
        })
        .unwrap();
    assert_eq!(agents::all(&copy).unwrap(), live.0);
    assert_eq!(agents::versions(&copy, ALL, "pm").unwrap(), live.1);
    let backups: Vec<String> = std::fs::read_dir(old.dir.path().join("backups"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    let first = backups
        .iter()
        .find(|n| n.starts_with("agentsi-schema-4-"))
        .unwrap();
    let c = Connection::open(old.dir.path().join("backups").join(first)).unwrap();
    let n: i64 = c
        .query_row("select count(*) from agent_overlays", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n as usize, OVERLAYS.len() + BROKEN.len());
}
