//! `agentsi-app`: the window of AgentSI. It is a client of the core of this device.
//!
//! The app connects to the core, or starts one. The core owns the terminals, so they
//! keep running when the window closes. The next start opens the same panes again.

#![cfg_attr(test, recursion_limit = "256")]

mod actions;
mod agents;
mod alerts;
mod alerts_file;
mod appearance;
mod atomic;
mod bench;
mod chime;
mod columns;
mod delayed;
mod dictation_bind;
mod favorites;
mod features;
mod files;
mod format;
mod git_marks;
mod guide;
mod keys;
mod layout;
mod link;
mod look;
mod menus;
mod minutes_list;
mod model;
mod nav;
mod palette;
mod pane;
mod panes;
mod prompt;
mod screens;
mod shelf;
mod shell;
#[cfg(test)]
mod shots;
mod sidebar;
mod tab_bar;
mod tabs;
mod terminal_settings;
mod top_row;
mod tree;

use std::cell::RefCell;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use agentsi_proto::client::{connect_or_start, find_core_bin};
use agentsi_proto::socket::socket_path;
use agentsi_ui::bench::{Bench, BenchKind};
use agentsi_ui::tokens::control;
use gpui_kit::*;

use crate::bench::BenchPlan;
use crate::link::Link;
use crate::model::CoreState;
use crate::screens::meeting::{MeetingFeed, Meetings};
use crate::shelf::Shelf;
use crate::shell::{Open, Persist, Shell, register_panels};

fn fail(message: impl std::fmt::Display) -> ExitCode {
    eprintln!("agentsi-app: {message}");
    ExitCode::FAILURE
}

fn main() -> ExitCode {
    let main_start = Instant::now();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--version") {
        println!("agentsi-app {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    let bench = Bench::from_env(main_start);
    let socket = match socket_path() {
        Ok(s) => s,
        Err(e) => return fail(e),
    };
    let Some(core_bin) = find_core_bin() else {
        return fail(
            "no agentsi-core program: put it next to agentsi-app, on the PATH, or in AGENTSI_CORE_BIN",
        );
    };
    let stream = match connect_or_start(&socket, &core_bin) {
        Ok(s) => s,
        Err(e) => return fail(format!("no core: {e}")),
    };
    let (link, events) = match Link::start(stream, "agentsi-app") {
        Ok(l) => l,
        Err(e) => return fail(format!("the core does not answer: {e}")),
    };
    let shelf = Shelf::open(&link);
    let persist = match bench.as_ref().map(Bench::kind) {
        None => Persist::Save(shelf.doc(shelf::LAYOUT)),
        Some(BenchKind::Start) => Persist::ReadOnly(shelf.doc(shelf::LAYOUT)),
        _ => Persist::None,
    };
    let plan = bench.as_ref().and_then(|b| BenchPlan::new(b, &args));
    // The benches run without the names and the colors of the owner, and change no setting.
    let normal = matches!(persist, Persist::Save(_));
    let mut events = Some(events);

    gpui_kit::application()
        .with_assets(agentsi_ui::kit::Assets)
        .run(move |cx| {
            agentsi_ui::init(cx);
            appearance::install(cx, Some(shelf.doc("appearance")));
            terminal_settings::install(cx, Some(shelf.doc("terminal")));
            actions::bind_from(cx, Some(shelf.doc("keys")));
            if normal {
                look::install(cx, Some(shelf.doc("look")));
                favorites::install(cx, Some(shelf.doc("favorites")));
                features::install(cx, Some(shelf.doc("features")));
                // Only the normal run plays tones: a bench or a test never opens the device.
                alerts_file::install(cx, Some(shelf.doc("alerts")));
                cx.set_global(chime::ChimeGlobal(Rc::new(RefCell::new(
                    chime::Chime::new(Box::new(chime::Speaker::new())),
                ))));
            }
            if let Some(env) = screens::settings::DictationGlobal::detect() {
                cx.set_global(env);
            }
            alerts::Alerts::install(cx);
            // The name of the system notifications. Without it they show the program name.
            cx.set_app_identity("agentsi-app", "AgentSI");
            let core = cx.new(|_| CoreState::new(link.clone()));
            let feed = cx.new(|_| MeetingFeed(Meetings::default()));
            core.update(cx, |s, _| s.meetings = Some(feed));
            git_marks::GitMarks::install(&core, cx);
            shell::keep_settings(&shelf, &core, normal, cx);
            let open = Rc::new(RefCell::new(Open::default()));
            register_panels(&core, &open, cx);
            let opts = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(control::WINDOW_WIDTH, control::WINDOW_HEIGHT),
                    cx,
                ))),
                titlebar: Some(TitlebarOptions {
                    title: Some("AgentSI".into()),
                    ..Default::default()
                }),
                app_id: Some("agentsi-app".into()),
                ..Default::default()
            };
            let (b, p, e) = (bench.clone(), plan.clone(), events.take());
            let opened = gpui_kit::open_window(opts, cx, move |window, cx| {
                let events = e.expect("the window opens once");
                cx.new(|cx| Shell::new(core, events, open, persist, b, p, window, cx))
            });
            let (l, p) = (link.clone(), plan.clone());
            cx.spawn(async move |cx| {
                let opened = opened.await;
                cx.update(|cx| match opened {
                    Ok((handle, shell)) => on_open(handle, shell, l, p, cx),
                    Err(e) => {
                        eprintln!("agentsi-app: cannot open the window: {e}");
                        cx.quit();
                    }
                });
            })
            .detach();
            cx.activate(true);
        });
    ExitCode::SUCCESS
}

/// Wires the close and the quit of the window that just opened.
fn on_open(
    handle: AnyWindowHandle,
    shell: Entity<Shell>,
    link: Arc<Link>,
    plan: Option<BenchPlan>,
    cx: &mut App,
) {
    let s = shell.clone();
    let _ = handle.update(cx, |_, window, cx| {
        window
            .observe_window_appearance(|_, cx| {
                agentsi_ui::appearance::ColorTheme::get(cx).apply(cx)
            })
            .detach();
        window.on_window_should_close(cx, move |_, cx| {
            s.read(cx).before_quit(cx);
            true
        });
    });
    cx.on_window_closed(|cx, _| cx.quit()).detach();
    let shell = shell.downgrade();
    cx.on_app_quit(move |cx| {
        if let Some(shell) = shell.upgrade() {
            shell.read(cx).before_quit(cx);
        }
        if let Some(p) = &plan {
            p.finish(&link);
        }
        async {}
    })
    .detach();
}
