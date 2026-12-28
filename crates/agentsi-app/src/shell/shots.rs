//! Images of the window in each state, light and dark, with no display. They are for people and
//! agents to look at. No test compares them. How to make them: `docs/specs/redesign-n1-shell.md`.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use agentsi_ui::appearance::{Appearance, ColorTheme, Motion};
use agentsi_ui::kit::Assets;
use agentsi_ui::tokens::font;
use gpui::{AppContext as _, HeadlessAppContext, Pixels};
use gpui_kit::component::Root;
use gpui_kit::{Context, Entity, Window};
use gpui_renderer_wgpu::CosmicTextSystem;
use serde_json::{Value, json};

use super::fake::{Data, FakeCore, line, product, terminal, thread};
use super::{Open, Persist, Shell, register_panels};
use crate::connect::{First, Line};
use crate::model::{CoreState, LinkState, ProductRef};
use crate::screens::ScreenSpec;
use crate::screens::meeting::{MeetingFeed, Meetings};

type Act = fn(&mut Shell, &mut Window, &mut Context<Shell>);

/// A state of the window: its name, what the core has, and what the owner did.
struct Shot {
    name: &'static str,
    data: Data,
    acts: Vec<Act>,
    /// The link breaks after that.
    lost: bool,
    /// There was never a core.
    never: bool,
}

const AT: &str = "2026-12-28T14:32:00Z";

fn chat(title: &str, id: &str, product: &str, state: &str, at: &str) -> Value {
    thread(id, product, Some(title), state, at)
}

fn items() -> Vec<Value> {
    let by = json!({"agent": "pm", "name": "PM", "provider": null, "model": null});
    let entry = |seq: i64, by: Value, item: Value| json!({"seq": seq, "turn": null, "at": AT, "by": by, "item": item});
    vec![
        entry(
            1,
            Value::Null,
            json!({"kind": "owner", "text": "What blocks the launch of the reminders?"}),
        ),
        entry(
            2,
            by.clone(),
            json!({"kind": "step", "step": "read", "title": "Read: docs/launch.md", "status": "done"}),
        ),
        entry(
            3,
            by.clone(),
            json!({"kind": "step", "step": "search", "title": "Search: retry in src/", "status": "done"}),
        ),
        entry(
            4,
            by,
            json!({"kind": "reply", "text": "Two things block it:\n\n1. **The retry of the queue.** A job goes after one failure, so a late reminder never leaves.\n2. The text of the first message waits for your answer.\n\nThe ticket `C014` has the retry. I propose to do it first, because the text can change after the launch."}),
        ),
        entry(
            5,
            Value::Null,
            json!({"kind": "end", "cost_usd": 0.12, "duration_ms": 18_000}),
        ),
    ]
}

pub(super) fn one() -> Data {
    let mut d = Data {
        products: vec![product("lumen", "Lumen")],
        terminals: vec![
            terminal(
                "t1",
                Some("lumen"),
                "claude: retry of the queue",
                Some("working"),
            ),
            terminal("t2", Some("lumen"), "npm run dev", None),
        ],
        threads: vec![
            chat("What blocks the launch", "c1", "lumen", "idle", AT),
            chat(
                "Plan of the week",
                "c2",
                "lumen",
                "working",
                "2026-12-28T13:05:00Z",
            ),
            chat(
                "Names for the paid plan",
                "c3",
                "lumen",
                "idle",
                "2026-12-22T09:00:00Z",
            ),
        ],
        lines: vec![line(
            "lumen",
            "working",
            "Dev works on S004 Retry of the queue",
        )],
        items: items(),
        ..Data::default()
    };
    let mut old = chat("First ideas", "c0", "lumen", "idle", "2026-10-02T09:00:00Z");
    old["archived_at"] = json!(AT);
    d.threads.push(old);
    d.screens.insert("t1".into(), "\u{1b}[1m> fix the retry of the queue\u{1b}[0m\r\n\r\n\u{1b}[32m*\u{1b}[0m Read src/queue.ts\r\n\u{1b}[32m*\u{1b}[0m Edit src/queue.ts\r\n\r\n  The job now waits 2 s, 8 s and 30 s.\r\n".into());
    d.screens.insert("t2".into(), "> lumen@0.4.0 dev\r\n> vite\r\n\r\n  \u{1b}[32mready\u{1b}[0m in 412 ms\r\n\r\n  Local: http://localhost:5173/\r\n".into());
    d.files = ["src", "docs"]
        .map(|n| json!({"name": n, "kind": "folder", "size": 0}))
        .into_iter()
        .chain([
            json!({"name": "package.json", "kind": "file", "size": 812, "git": "changed"}),
            json!({"name": "README.md", "kind": "file", "size": 4210}),
            json!({"name": "queue.test.ts", "kind": "file", "size": 1830, "git": "new"}),
        ])
        .collect();
    d.tickets = vec![
        ticket("C014", "open", "Retry a reminder that failed"),
        ticket("C015", "open", "The settings page is slow on old phones"),
        ticket("C011", "waiting", "Text of the first message"),
    ];
    d
}

fn ticket(id: &str, state: &str, title: &str) -> Value {
    json!({"product": "lumen", "id": id, "scope": null, "kind": "todo", "state": state,
        "title": title, "body": "", "waiting_on": (state == "waiting").then_some("Ana"),
        "assignee": null, "author": {"by": "owner", "id": ""},
        "updated_by": {"by": "owner", "id": ""}, "links": [], "objective": null,
        "created_at": AT, "updated_at": AT, "closed_at": null})
}

pub(super) fn decision(id: i64, text: &str) -> Value {
    json!({"id": id, "kind": "product", "minutes_id": null, "reflection_id": null, "text": text,
        "why": null, "action": null, "priorities": []})
}

pub(super) fn story(id: &str, title: &str, state: &str) -> Value {
    json!({"id": id, "type": "story", "slug": id, "title": title, "owner_role": "dev",
        "status": "not_implemented", "approval": "approved", "proposed_by": "owner",
        "created_at": AT, "updated_at": AT, "session": {"state": state, "branch": "b",
        "worktree": "w", "base": "main", "log": "l", "started_at": AT}})
}

/// One project where things wait for the owner.
pub(super) fn needs() -> Data {
    let mut d = one();
    d.terminals[0] = terminal(
        "t1",
        Some("lumen"),
        "claude: retry of the queue",
        Some("blocked"),
    );
    d.threads[2]["state"] = json!("failed");
    d.threads[2]["message"] = json!("Claude did not answer. Check the network.");
    d.decisions.insert(
        "lumen".into(),
        vec![decision(
            7,
            "Move the launch to 14 January, after the retry is in",
        )],
    );
    d.stories.insert(
        "lumen".into(),
        vec![story("S004", "Retry of the queue", "ready")],
    );
    d.lines = vec![line("lumen", "needs_you", "claude asks for a permission")];
    d
}

fn twelve() -> Data {
    let names = [
        "Lumen",
        "Orchard",
        "Tidepool",
        "Atlas",
        "Kiosk",
        "Ferrovia",
        "Quill",
        "Harbor",
        "Mosaic",
        "Saffron",
        "Beacon",
        "Paperplane",
    ];
    let mut d = one();
    d.products = names
        .iter()
        .map(|n| product(&n.to_lowercase(), n))
        .collect();
    for (i, n) in names.iter().enumerate().skip(1) {
        let id = n.to_lowercase();
        let at = format!("2026-12-{:02}T10:00:00Z", 27 - i);
        d.threads
            .push(chat("Next steps", &format!("n{i}"), &id, "idle", &at));
        let text = [
            "fix: read the config one time",
            "docs: how to deploy",
            "Checks passed on main",
        ];
        d.lines.push(line(&id, "commit", text[i % 3]));
    }
    d
}

fn long() -> Data {
    let mut d = needs();
    let name = "The customer portal of the northern region, with the invoices and the contracts";
    d.products = vec![
        product("lumen", name),
        product("x", "Donaudampfschifffahrtsgesellschaftskapitaen"),
    ];
    d.threads[0]["title"] = json!(
        "Why does the nightly export of the invoices of the northern region take four hours, and what can we do about it before the audit in February"
    );
    d.terminals[1]["title"] = json!(
        "node ./scripts/a-very-long-name-of-a-script-that-imports-all-the-things.mjs --verbose --dry-run"
    );
    d.lines = vec![line(
        "lumen",
        "commit",
        "refactor(export): read the invoices in parts of a thousand rows and write them as they come",
    )];
    d
}

pub(super) fn four() -> Data {
    let mut d = one();
    for (id, title) in [("t3", "tail -f server.log"), ("t4", "zsh")] {
        d.terminals.push(terminal(id, Some("lumen"), title, None));
    }
    d.screens.insert("t3".into(), "14:31:58 GET /reminders 200 12 ms\r\n14:32:01 POST /jobs 201 8 ms\r\n14:32:04 GET /reminders 200 9 ms\r\n".into());
    d.screens
        .insert("t4".into(), "ana@box ~/code/lumen (main) $ ".into());
    d
}

fn side_by_side(s: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    use gpui_kit::component::Placement;
    use gpui_kit::component::dock::PanelId;
    let ids = ["t1", "t2", "t3", "t4"];
    for id in ids {
        s.focus_terminal(id, window, cx);
    }
    let at = |s: &Shell, id: &str, cx: &Context<Shell>| {
        PanelId::from(s.terminal_panel(id, cx).unwrap().entity_id())
    };
    let sides = [
        ("t2", "t1", Placement::Right),
        ("t3", "t1", Placement::Bottom),
        ("t4", "t2", Placement::Bottom),
    ];
    for (new, other, side) in sides {
        let (new, other) = (at(s, new, cx), at(s, other, cx));
        s.place_beside(new, other, side, window, cx);
    }
}

fn open_files(s: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    s.show_screen(ScreenSpec::files("lumen"), window, cx);
}

fn open_tickets(s: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    s.show_screen(ScreenSpec::tickets("lumen"), window, cx);
}

fn first_terminal(s: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    s.focus_terminal("t1", window, cx);
}

/// A project that the search finds things in.
fn searched() -> Data {
    let mut d = one();
    let hit = |id: &str, title: &str, snippet: Option<&str>| json!({"product": "lumen", "id": id, "title": title, "snippet": snippet, "at": AT});
    d.hits.insert(
        "minutes".into(),
        vec![hit(
            "m1",
            "What do we do first in January?",
            Some("Fix the retry before the launch"),
        )],
    );
    d.hits.insert(
        "story".into(),
        vec![hit("S004", "Retry of the queue", None)],
    );
    let tickets = (14..16).map(|n| hit(&format!("C0{n}"), "Retry a reminder that failed", None));
    d.hits.insert("ticket".into(), tickets.collect());
    d.found_files = vec!["src/queue/retry.ts".into(), "docs/how-to-retry.md".into()];
    d.found_threads = vec![
        json!({"thread": chat("Names for the paid plan", "c3", "lumen", "idle",
        "2026-12-22T09:00:00Z"), "in_title": false, "messages": [{"seq": 4, "owner": true, "at": AT,
        "parts": [{"text": "Then the ", "hit": false}, {"text": "retry", "hit": true},
            {"text": " can wait", "hit": false}]}]}),
    ];
    d
}

/// Only tickets, more than one group shows at first.
fn many_tickets() -> Data {
    let mut d = one();
    let hit = |n| {
        json!({"product": "lumen", "id": format!("C0{n}"), "title": "Retry a reminder that failed",
        "snippet": null, "at": AT})
    };
    d.hits.insert("ticket".into(), (10..18).map(hit).collect());
    d
}

fn search(s: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    s.open_palette("retry", window, cx);
}

fn with_agents() -> Data {
    let mut d = one();
    let agent = |id: &str, parent: &str, kind: &str, task: &str, state: &str, end: Option<u64>| {
        json!({"id": id, "parent": parent, "app": "claude-code", "agent_type": kind, "task": task,
            "state": state, "started_ms": 1_798_468_000_000_u64, "ended_ms": end,
            "tokens": {"input_tokens": 300, "output_tokens": 1234, "cache_read": 12_000,
                "cache_write": 0}})
    };
    let end = Some(1_798_468_192_000);
    let trees = json!({"trees": [{"id": "t1", "agents": [
        agent("a", "", "Explore", "Find each place that puts a job in the queue", "working", None),
        agent("a/b", "a", "general-purpose", "Read the tests of the queue", "done", end),
        agent("c", "", "Plan", "Plan the retry", "error", end),
    ]}]});
    d.answers.insert("terminal.agents", trees);
    d.answers.insert("roles.list", roster());
    d
}

fn roster() -> Value {
    let one = |id: &str| json!({"id": id, "role": null, "source": null, "model": null, "effort": null, "error": null});
    json!({"product": "lumen", "roster": [one("pm"), one("dev"), one("qa")], "overlays": [],
        "globals": [], "warnings": []})
}

/// Puts a meeting of three agents in the window, and opens its screen.
fn meeting(s: &mut Shell, ended: bool, window: &mut Window, cx: &mut Context<Shell>) {
    use super::fake::note;
    let progress = |stage: &str, phase: &str, more: Value| {
        let mut p = json!({"meeting": "m", "product": "lumen", "stage": stage, "phase": phase});
        p.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        note("meeting.progress", p)
    };
    let said = |role: &str, text: &str| {
        let line =
            json!({"type": "assistant", "message": {"content": [{"type": "text", "text": text}]}});
        note(
            "meeting.event",
            json!({"meeting": "m", "role": role, "line": line.to_string()}),
        )
    };
    let mut events = vec![
        progress(
            "start",
            "start",
            json!({"note": "What do we do first in January?"}),
        ),
        progress("role", "start", json!({"role": "dev"})),
        progress("role", "start", json!({"role": "qa"})),
        said(
            "dev",
            "Read: docs/launch.md\nThe retry comes first.\nA job goes after one failure.\nThe fix is small: three waits and one test.",
        ),
        progress(
            "warning",
            "end",
            json!({"note": "The index is 9 days old."}),
        ),
        progress(
            "role",
            "end",
            json!({"role": "qa", "error": "Claude exited with 1: the session limit is reached."}),
        ),
    ];
    if ended {
        events.extend([
            progress(
                "role",
                "end",
                json!({"role": "dev", "seconds": 41.0, "cost_usd": 0.0312}),
            ),
            progress(
                "done",
                "end",
                json!({"note": "2026-12-28-first-in-january", "cost_usd": 0.0921}),
            ),
        ]);
    }
    let feed = s.core.read(cx).meetings.clone().unwrap();
    feed.update(cx, |f, cx| {
        for e in &events {
            f.0.apply(e);
        }
        cx.notify();
    });
    s.show_screen(ScreenSpec::meeting("lumen"), window, cx);
}

fn all() -> Vec<Shot> {
    let shot = |name, data, acts: &[Act]| Shot {
        name,
        data,
        acts: acts.to_vec(),
        lost: false,
        never: false,
    };
    let mut noticed = one();
    noticed.notices = vec!["The file ~/.config/agentsi/keys.toml was not read: line 3 is not valid. The keys have their defaults.".into()];
    vec![
        shot("one", one(), &[]),
        shot("needs-you", needs(), &[]),
        shot("twelve", twelve(), &[]),
        shot("long-names", long(), &[]),
        shot("empty", Data::default(), &[]),
        shot("terminal", one(), &[first_terminal]),
        shot("terminal-waits", needs(), &[first_terminal]),
        shot("four-terminals", four(), &[side_by_side]),
        shot(
            "meeting-none",
            with_agents(),
            &[|s, window, cx| s.show_screen(ScreenSpec::meeting("lumen"), window, cx)],
        ),
        shot(
            "meeting-runs",
            with_agents(),
            &[|s, window, cx| meeting(s, false, window, cx)],
        ),
        shot(
            "meeting-ended",
            with_agents(),
            &[|s, window, cx| meeting(s, true, window, cx)],
        ),
        shot(
            "running-agents",
            with_agents(),
            &[|s, window, cx| s.show_screen(ScreenSpec::agents("lumen"), window, cx)],
        ),
        shot(
            "running-agents-none",
            one(),
            &[|s, window, cx| s.show_screen(ScreenSpec::agents("lumen"), window, cx)],
        ),
        shot(
            "whats-new",
            one(),
            &[|s, window, cx| s.show_screen(ScreenSpec::news(), window, cx)],
        ),
        shot(
            "guide",
            one(),
            &[|s, window, cx| s.show_screen(ScreenSpec::guide(), window, cx)],
        ),
        shot(
            "question-text",
            one(),
            &[|s, window, cx| {
                let what = super::Ask::NewTicket(ProductRef { id: "lumen".into() });
                s.ask(what, window, cx)
            }],
        ),
        shot(
            "question-choice",
            {
                let mut d = one();
                let branch = |name: &str, current: bool| {
                    json!({"name": name, "head": "a1b2c3d", "subject": "Retry", "current": current,
                        "upstream": null, "ahead": 0, "behind": 0, "worktree": null})
                };
                let list = [branch("main", true), branch("retry-of-the-queue", false)];
                d.answers.insert(
                    "git.branches",
                    json!({"local": list, "remote": [], "worktrees": []}),
                );
                d
            },
            &[|s, window, cx| {
                let what = super::Ask::SwitchBranch(ProductRef { id: "lumen".into() });
                s.ask(what, window, cx)
            }],
        ),
        shot("detail-files", one(), &[open_files]),
        shot("detail-tickets", one(), &[open_files, open_tickets]),
        shot(
            "detail-wide",
            one(),
            &[open_tickets, |s, _, cx| s.widen_detail(cx)],
        ),
        shot("detail-terminals", four(), &[side_by_side, open_files]),
        shot(
            "sidebar",
            needs(),
            &[|s, window, cx| {
                if !s.sidebar_shown(window) {
                    s.toggle_sidebar(window, cx)
                }
            }],
        ),
        shot(
            "sidebar-closed",
            one(),
            &[|s, window, cx| {
                if s.sidebar_shown(window) {
                    s.toggle_sidebar(window, cx)
                }
            }],
        ),
        shot(
            "archive",
            one(),
            &[|s, _, cx| s.sidebar.update(cx, |s, cx| s.toggle_archive("lumen", cx))],
        ),
        shot(
            "delete-chat",
            one(),
            &[|s, window, cx| {
                let chat =
                    crate::menus::Target::Chat(ProductRef { id: "lumen".into() }, "c1".into());
                s.run_menu(chat, crate::menus::Cmd::DeleteChat, window, cx)
            }],
        ),
        shot(
            "menu",
            one(),
            &[|s, window, cx| {
                let target = crate::menus::Target::Product(ProductRef { id: "lumen".into() });
                let position = gpui::Point::new(gpui::px(120.), gpui::px(120.));
                s.open_menu(crate::menus::MenuRequest { target, position }, window, cx)
            }],
        ),
        shot(
            "palette",
            one(),
            &[|s, window, cx| s.toggle_palette(window, cx)],
        ),
        shot("search", searched(), &[search, |_, _, _| {}]),
        // A long group shows five, and the rest with one press.
        shot("search-more", many_tickets(), &[search]),
        shot(
            "search-all",
            many_tickets(),
            &[search, |s, _, cx| {
                let palette = s.palette.as_mut().expect("the search is open");
                palette.whole.insert(crate::palette::Kind::Tickets);
                cx.notify();
            }],
        ),
        shot(
            "search-waiting",
            {
                let mut d = searched();
                d.silent = vec!["files.find", "search.find"];
                d
            },
            &[search],
        ),
        shot(
            "search-failed",
            {
                let mut d = searched();
                d.fails.insert("threads.search", "The database is busy.");
                d
            },
            &[search],
        ),
        shot(
            "search-recent",
            one(),
            &[|s, window, cx| {
                let spec = ScreenSpec::ticket("lumen", "C014");
                s.opened(crate::palette::Opened::Screen(spec), cx);
                s.open_palette("", window, cx);
            }],
        ),
        shot(
            "search-nothing",
            one(),
            &[|s, window, cx| s.open_palette("zeppelin", window, cx)],
        ),
        shot(
            "add-project",
            {
                let mut d = one();
                d.repos = vec![json!({"path": "/home/ana/code/orchard", "name": "orchard"})];
                d
            },
            &[|s, window, cx| s.add_project(window, cx)],
        ),
        shot(
            "folder-moved",
            {
                let mut d = one();
                d.folders = vec![json!({"id": "lumen", "name": "Lumen", "paths": ["/x"],
                    "status": "active", "folders": [{"path": "/home/ana/code/lumen", "state": "not_found"}]})];
                d
            },
            &[|s, window, cx| s.show_screen(ScreenSpec::project("lumen"), window, cx)],
        ),
        shot(
            "settings",
            one(),
            &[|s, window, cx| s.show_screen(ScreenSpec::settings(), window, cx)],
        ),
        shot(
            "notice",
            noticed,
            &[|s, _, cx| {
                s.notice(
                    "2 terminals of the last time ended with the core of AgentSI.",
                    cx,
                );
                s.failed(
                    "No new terminal",
                    "The folder /home/ana/code/lumen does not exist.",
                    cx,
                );
            }],
        ),
        Shot {
            lost: true,
            ..shot("no-core-old-data", needs(), &[])
        },
        Shot {
            never: true,
            ..shot("no-core", Data::default(), &[])
        },
        Shot {
            never: true,
            lost: true,
            ..shot("starting", Data::default(), &[])
        },
    ]
}

#[test]
#[ignore = "writes images"]
fn shots_of_the_window() {
    let dir =
        PathBuf::from(std::env::var_os("AGENTSI_SHOTS").expect("AGENTSI_SHOTS names a folder"));
    let only = std::env::var("AGENTSI_SHOTS_ONLY").unwrap_or_default();
    let text: i8 = std::env::var("AGENTSI_SHOTS_TEXT")
        .ok()
        .and_then(|t| t.parse().ok())
        .unwrap_or(0);
    std::fs::create_dir_all(&dir).unwrap();
    let mut cx = HeadlessAppContext::with_platform(
        Arc::new(CosmicTextSystem::new(font::UI)),
        Arc::new(Assets),
        gpui_platform::current_headless_renderer,
    );
    cx.update(|cx| {
        agentsi_ui::init(cx);
        crate::actions::bind(cx);
        Motion::Reduced.apply(cx);
        Appearance { text_offset: text }.apply(cx);
    });
    let mut count = 0;
    for (theme_name, theme) in [("light", ColorTheme::Light), ("dark", ColorTheme::Dark)] {
        cx.update(|cx| theme.apply(cx));
        for width in [1280., 900., 420.] {
            for shot in all() {
                let name = format!("{}-{width}-{theme_name}", shot.name);
                if !name.contains(&only) {
                    continue;
                }
                shoot(&mut cx, shot, width, &dir.join(format!("{name}.png")));
                count += 1;
            }
        }
    }
    println!("{count} images in {}", dir.display());
}

fn shoot(cx: &mut HeadlessAppContext, shot: Shot, width: f32, path: &Path) {
    cx.update(crate::alerts::Alerts::install);
    let (mut fake, events) = FakeCore::new(shot.data);
    let link = fake.link.clone();
    let core = cx.new(|_| CoreState::new(link));
    let feed = cx.new(|_| MeetingFeed(Meetings::default()));
    core.update(cx, |s, _| s.meetings = Some(feed));
    cx.update(|cx| crate::git_marks::GitMarks::install(&core, cx));
    let open = Rc::new(RefCell::new(Open::default()));
    cx.update(|cx| register_panels(&core, &open, cx));
    let (keep, wait) = futures::channel::oneshot::channel();
    let line = match (shot.never, shot.lost) {
        (false, _) => Line::of(events),
        (true, true) => Line {
            dial: None,
            first: First::Wait(wait),
        },
        (true, false) => Line {
            dial: None,
            first: First::Failed("The core does not run: Permission denied (os error 13)".into()),
        },
    };
    let mut shell: Option<Entity<Shell>> = None;
    let c = core.clone();
    let window = cx
        .open_window(
            gpui::size(Pixels::from(width), Pixels::from(800.)),
            |window, cx| {
                let view =
                    cx.new(|cx| Shell::new(c, line, open, Persist::None, None, None, window, cx));
                shell = Some(view.clone());
                cx.new(|cx| Root::new(view, window, cx))
            },
        )
        .unwrap();
    let shell = shell.unwrap();
    let settle = |cx: &mut HeadlessAppContext, fake: &mut FakeCore| {
        for _ in 0..6 {
            loop {
                cx.run_until_parked();
                if fake.answer() == 0 {
                    break;
                }
            }
            let _ = cx.update_window(window.into(), |_, window, cx| {
                window.simulate_next_frame(cx);
                window.refresh();
            });
        }
    };
    settle(cx, &mut fake);
    let _ = cx.update_window(window.into(), |_, window, cx| {
        shell.update(cx, |s, cx| {
            let first = s.products(cx).into_iter().next();
            if let Some((p, _)) = first {
                s.select_product(&p, window, cx);
            }
        })
    });
    settle(cx, &mut fake);
    for act in shot.acts {
        let _ = cx.update_window(window.into(), |_, window, cx| {
            shell.update(cx, |s, cx| act(s, window, cx))
        });
        // The search waits for a pause in the typing.
        cx.advance_clock(Duration::from_millis(200));
        settle(cx, &mut fake);
    }
    if shot.lost && !shot.never {
        fake.stop("the core closed the connection");
        settle(cx, &mut fake);
        assert!(core.read_with(cx, |s, _| matches!(s.link_state, LinkState::Off(_))));
    }
    // A loading notice shows after a delay.
    cx.advance_clock(Duration::from_millis(400));
    settle(cx, &mut fake);
    let image = cx.capture_screenshot(window.into()).unwrap();
    image.save(path).unwrap();
    let _ = cx.update_window(window.into(), |_, window, _| window.remove_window());
    cx.run_until_parked();
    drop(keep);
}
