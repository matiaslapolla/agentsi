use super::*;
use crate::registry::{self, Product};
use agentsi_proto::agents_api::Trigger;

fn db() -> (tempfile::TempDir, Connection) {
    let dir = tempfile::tempdir().unwrap();
    let c = agentsi_store::db::open_writer(&dir.path().join("t.db")).unwrap();
    bring::run(&c).unwrap();
    (dir, c)
}

fn product(c: &Connection, id: &str, roles: &[&str]) {
    let p = Product {
        id: id.into(),
        name: id.into(),
        paths: vec!["/x".into()],
        status: "active".into(),
        roles: roles.iter().map(|r| r.to_string()).collect(),
    };
    registry::add(c, &p).unwrap();
}

fn roles(c: &Connection, id: &str) -> Vec<String> {
    let all = registry::Registry::load(c).unwrap();
    all.product(id).unwrap().roles.clone()
}

fn content(prompt: &str) -> AgentContent {
    check::content(&AgentContent {
        name: "Watcher".into(),
        prompt: prompt.into(),
        ..AgentContent::default()
    })
    .unwrap()
}

fn put(c: &Connection, product: &str, id: &str, prompt: &str) -> Agent {
    let new = New {
        product,
        id,
        template: None,
        author: Author::Owner,
        note: None,
    };
    add(c, &new, &content(prompt)).unwrap()
}

#[test]
fn an_agent_of_a_project_hides_the_one_for_all() {
    let (_d, c) = db();
    put(&c, ALL, "watcher", "For all.");
    put(&c, "a", "watcher", "For a.");
    assert_eq!(load(&c, "a", "watcher").unwrap().body, "For a.");
    assert_eq!(load(&c, "b", "watcher").unwrap().body, "For all.");
    let e = resolve(&c, "a", "nobody").unwrap_err().to_string();
    assert_eq!(e, "There is no agent \"nobody\" in a.");
    assert!(resolve(&c, "a", "Bad").is_err());
}

#[test]
fn each_save_is_a_version_and_any_version_comes_back_as_a_new_one() {
    let (_d, c) = db();
    let one = put(&c, "a", "watcher", "One.");
    let mut next = one.content.clone();
    next.prompt = "Two.".into();
    next.triggers = vec![Trigger::Ticket {}];
    next.tools = Some(vec!["Read".into()]);
    let two = save(&c, &one, &next, Author::Owner, None).unwrap();
    assert_eq!((two.version, two.content.clone()), (2, next.clone()));
    let same = save(&c, &two, &next, Author::Owner, None).unwrap();
    assert_eq!(same.version, 2, "the same content makes no version");
    let three = revert(&c, &two, 1).unwrap();
    assert_eq!((three.version, three.content), (3, one.content));
    let all = versions(&c, "a", "watcher").unwrap();
    let seen: Vec<_> = all
        .iter()
        .map(|v| (v.version, v.content.prompt.as_str(), v.note.as_deref()))
        .collect();
    assert_eq!(
        seen,
        [
            (3, "One.", Some("Back to version 1")),
            (2, "Two.", None),
            (1, "One.", None)
        ]
    );
    assert!(all.iter().all(|v| v.at.ends_with('Z')));
    assert!(matches!(revert(&c, &two, 9), Err(Error::NotFound(_))));
}

#[test]
fn an_archived_agent_is_off_and_comes_back_where_it_was_on() {
    let (_d, c) = db();
    product(&c, "a", &["pm", "watcher"]);
    product(&c, "b", &["pm", "watcher"]);
    let shared = put(&c, ALL, "watcher", "For all.");
    let own = put(&c, "b", "watcher", "For b.");
    let on = |a: &Agent| {
        let r = registry::Registry::load(&c).unwrap();
        roster::on_in(&c, &r, a).unwrap()
    };
    assert_eq!(
        (on(&shared), on(&own)),
        (vec!["a".into()], vec!["b".into()])
    );

    let gone = roster::archive(&c, &own).unwrap();
    assert!(gone.archived_at.is_some());
    assert_eq!(
        roles(&c, "b"),
        ["pm"],
        "the one for all does not take its place"
    );
    assert_eq!(roles(&c, "a"), ["pm", "watcher"]);
    let back = roster::restore(&c, &gone).unwrap();
    assert_eq!((back.archived_at, back.version), (None, 1));
    assert_eq!(roles(&c, "b"), ["pm", "watcher"]);
    assert_eq!(load(&c, "b", "watcher").unwrap().body, "For b.");
    assert!(matches!(
        add(
            &c,
            &New {
                product: "b",
                id: "watcher",
                template: None,
                author: Author::Owner,
                note: None
            },
            &content("x")
        ),
        Err(Error::Conflict(_))
    ));
}

#[test]
fn the_front_desk_never_loses_its_agent() {
    let (_d, c) = db();
    product(&c, "a", &["pm"]);
    roster::write(&c, "a", &["pm".into()]).unwrap();
    let shared = get(&c, ALL, LEAD).unwrap();
    assert_eq!((shared.version, shared.author), (1, Author::Template));
    assert!(matches!(
        roster::archive(&c, &shared),
        Err(Error::Invalid(_))
    ));
    // A pm of the project can go: the one for all answers then.
    let own = put(&c, "a", LEAD, "Mine.");
    roster::archive(&c, &own).unwrap();
    assert_eq!(roles(&c, "a"), ["pm"]);
    assert_eq!(load(&c, "a", LEAD).unwrap().body, shared.content.prompt);
    let own = get(&c, "a", LEAD).unwrap();
    roster::restore(&c, &own).unwrap();
    assert_eq!(load(&c, "a", LEAD).unwrap().body, "Mine.");
    assert_eq!(roles(&c, "a"), ["pm"]);
}

#[test]
fn a_project_turns_agents_on_and_off_and_its_brief_follows() {
    let (_d, c) = db();
    // As for an owner with own role files, of which none is `qa`.
    c.execute("delete from agents where id = 'qa'", []).unwrap();
    c.execute("delete from agent_versions where agent = 'qa'", [])
        .unwrap();
    product(&c, "a", &["pm"]);
    c.execute(
        "insert into briefs values ('a', '{\"roles\":{\"pm\":\"Plans\"}}')",
        [],
    )
    .unwrap();
    roster::enable(&c, "a", "qa", true).unwrap();
    assert_eq!(roles(&c, "a"), ["pm", "qa"]);
    assert_eq!(get(&c, ALL, "qa").unwrap().version, 1);
    let brief = agentsi_store::read::brief(&c, "a").unwrap().unwrap();
    assert_eq!(brief["roles"]["qa"], "");
    roster::enable(&c, "a", "qa", false).unwrap();
    let brief = agentsi_store::read::brief(&c, "a").unwrap().unwrap();
    assert_eq!(brief["roles"].as_object().unwrap().len(), 1);
    assert!(
        roster::enable(&c, "a", "pm", false).is_err(),
        "the last one"
    );
    assert!(roster::enable(&c, "a", "nobody", true).is_err());
}

#[test]
fn the_text_of_an_agent_reads_back_as_the_same_agent() {
    let (_d, c) = db();
    let parent = templates::get("dev").unwrap();
    let file = "---\nextends: dev\nmodel: opus\ntools: Read, Bash\n---\nUse Go.";
    let mut warnings = Vec::new();
    let made = text::parse("dev.api", file, &mut warnings).agent("dev.api", Some(parent), None);
    assert_eq!(
        warnings,
        ["Agent \"dev.api\": dropped tools not allowed in meetings: Bash"]
    );
    assert_eq!(made.model.as_deref(), Some("opus"));
    assert_eq!(made.effort, parent.effort);
    assert_eq!(made.purpose, parent.purpose);
    let new = New {
        product: "a",
        id: "dev.api",
        template: Some("dev"),
        author: Author::Owner,
        note: None,
    };
    let agent = add(&c, &new, &made).unwrap();
    assert_eq!(
        (agent.role(), agent.def().source),
        ("dev", RoleSource::Overlay)
    );
    let text = text_of(&c, &agent).unwrap();
    assert_eq!(
        text,
        "---\nextends: dev\nmodel: opus\ntools: Read\n---\nUse Go."
    );
    let again = with_text(&c, "a", "dev.api", &text).unwrap();
    assert_eq!(again.content, agent.content);

    // A prompt that the owner wrote again as a whole has no part of the agent for all.
    let mut whole = agent.content.clone();
    whole.prompt = "All mine.".into();
    let agent = save(&c, &agent, &whole, Author::Owner, None).unwrap();
    let text = text_of(&c, &agent).unwrap();
    assert!(!text.contains("extends"), "{text}");
    assert_eq!(
        with_text(&c, "a", "dev.api", &text).unwrap().content,
        agent.content
    );
}

#[test]
fn a_text_keeps_the_provider_that_the_owner_chose() {
    let codex = AgentContent {
        provider: ProviderId::Codex,
        turn_tokens: Some(50_000),
        ..content("x")
    };
    let parts = || text::parse("dev", "---\nmodel: sonnet\n---\nNew.", &mut Vec::new());
    let kept = parts().agent("dev", None, Some(&codex));
    assert_eq!(kept.provider, ProviderId::Codex);
    assert_eq!((kept.model, kept.turn_tokens), (codex.model, Some(50_000)));
    assert_eq!(parts().whole("dev").provider, ProviderId::Claude);
}

#[test]
fn the_owner_gets_a_reason_for_each_content_that_cannot_be_saved() {
    let ok = content("Do it.");
    assert_eq!(ok.model.as_deref(), Some("sonnet"));
    let codex = || AgentContent {
        provider: ProviderId::Codex,
        model: None,
        ..ok.clone()
    };
    assert_eq!(check::content(&codex()).unwrap().model, None);
    let set = |f: &dyn Fn(&mut AgentContent), base: AgentContent| {
        let mut c = base;
        f(&mut c);
        check::content(&c).unwrap_err().to_string()
    };
    for (why, message) in [
        (set(&|c| c.name = " ".into(), ok.clone()), "a name"),
        (set(&|c| c.purpose = "a\nb".into(), ok.clone()), "one line"),
        (
            set(&|c| c.prompt = " ".into(), ok.clone()),
            "cannot be empty",
        ),
        (
            set(&|c| c.model = Some("--x".into()), ok.clone()),
            "a model",
        ),
        (
            set(&|c| c.model = Some("gpt-6".into()), ok.clone()),
            "Claude",
        ),
        (
            set(&|c| c.effort = Some("huge".into()), ok.clone()),
            "effort",
        ),
        (
            set(&|c| c.turn_tokens = Some(50_000), ok.clone()),
            "in dollars",
        ),
        (
            set(&|c| c.tools = Some(vec!["Bash".into()]), ok.clone()),
            "Bash",
        ),
        (
            set(&|c| c.model = Some("sonnet".into()), codex()),
            "(Experimental)",
        ),
        (set(&|c| c.turn_tokens = Some(5), codex()), "token limit"),
        (
            set(
                &|c| {
                    c.triggers = vec![Trigger::Schedule {
                        days: vec![],
                        at: "9".into(),
                    }]
                },
                ok.clone(),
            ),
            "09:00",
        ),
    ] {
        assert!(why.contains(message), "{message}: {why}");
    }
}

#[test]
fn a_name_gives_a_free_id() {
    let (_d, c) = db();
    let id = |name: &str| check::free_id(&c, "a", name).unwrap();
    assert_eq!(id("Vigía de Publicación 2"), "vigia-de-publicacion");
    assert_eq!(id("QA"), "qa-b", "a template has the id");
    assert_eq!(id("你好"), "agent");
    put(&c, "a", "watcher", "x");
    put(&c, ALL, "watcher-b", "x");
    assert_eq!(id("Watcher"), "watcher-c");
    assert!(crate::roster::is_agent_id(&id("Watcher")));
}

#[test]
fn a_restore_brings_the_brief_back_and_never_turns_another_agent_on() {
    let (_d, c) = db();
    product(&c, "a", &["pm", "watcher.ci"]);
    product(&c, "b", &["pm", "watcher.ci"]);
    let shared = put(&c, ALL, "watcher.ci", "For all.");
    c.execute(
        "insert into briefs (product, data)
         values ('a', '{\"roles\":{\"pm\":\"Leads\",\"watcher.ci\":\"Reads the CI\"}}')",
        [],
    )
    .unwrap();
    let gone = roster::archive(&c, &shared).unwrap();
    put(&c, "b", "watcher.ci", "For b, and off.");
    roster::restore(&c, &gone).unwrap();
    let brief = agentsi_store::read::brief(&c, "a").unwrap().unwrap();
    assert_eq!(brief["roles"]["watcher.ci"], "Reads the CI");
    assert_eq!(roles(&c, "a"), ["pm", "watcher.ci"]);
    assert_eq!(roles(&c, "b"), ["pm"]);
}

#[test]
fn a_text_keeps_the_shared_part_and_the_empty_fields_of_the_agent() {
    let (_d, c) = db();
    let dev = shared(&c, "dev").unwrap().unwrap();
    let mut content = dev.content.clone();
    content.effort = Some("medium".into());
    save(&c, &dev, &content, Author::Owner, None).unwrap();
    content.prompt = text::join("I changed the first half.", "Old.");
    (content.model, content.effort) = (None, None);
    let new = New {
        product: "a",
        id: "dev",
        template: Some("dev"),
        author: Author::Owner,
        note: None,
    };
    add(&c, &new, &content).unwrap();
    let next = with_text(&c, "a", "dev", "---\nextends: dev\n---\nNew.").unwrap();
    assert_eq!(
        next.content.prompt,
        text::join("I changed the first half.", "New.")
    );
    assert_eq!((next.content.model, next.content.effort), (None, None));
}
