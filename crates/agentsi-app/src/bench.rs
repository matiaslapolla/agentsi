//! The bench modes of the app, on top of `agentsi_ui::bench`.
//!
//! A bench run uses no layout file. It opens its own panes in a grid, on the
//! running core, and kills their terminals when it quits.
//!
//! - `--screen desk|minutes|settings` shows that screen (of the first product) in place of panes, in any
//!   bench: `--bench idle --screen desk` counts the frames of an idle conversation.
//! - `--bench scroll`: the minutes list of the first product. The core needs a product with
//!   about 1,000 minutes, and the bench scrolls the list at `--speed` px per second.
//! - `--bench idle`: one idle `sh` pane. `--panes 8 --program "<sh command>"` with
//!   `--seconds 60` gives the RSS with 8 panes.
//! - `--bench terminal`: one pane with the writer of the terminal bench.
//! - `--bench attention`: one pane of the first product, whose program turns `blocked`
//!   and `idle` on a line of input. The bench sends the line and takes the time to the
//!   paint of both markers: on the pane and on the product.
//! - `--bench alert`: two panes in one zone. The second pane is not in view. Its program
//!   turns `blocked` after the start, the glow runs, and the bench waits 10 s before it counts frames.
//! - `--bench start --runs 10`: the normal start, with the layout file read only.
//! - `--bench open --panes 20`: 19 idle `sh` panes. The bench then opens and closes one more
//!   terminal 50 times, and takes the time from each open to the paint of its prompt.
//! - `--bench keys --panes 20 --seconds 36`: 20 `cat` panes, the first one in view. The bench
//!   sends 1000 keys at 30 per second into it, and takes the time from each key to its echo.
//! - `--bench tui --replay nvim --panes 20`: the first pane plays the TUI replay
//!   `verification/replays/nvim` at its recorded pace after the warm-up, and 19 `sh` panes stay
//!   idle. `--seconds` must cover the replay.
//! - `--bench stream --seconds 10`: a conversation of the first product. A Markdown reply of
//!   40 KB arrives in small parts over the measured time, then its stored item. The events are
//!   the ones that the core sends, and the core stores nothing. The conversation has 2,000
//!   items before that: `--items` sets another number. `--wheel` also turns the wheel over it,
//!   up in the first half of the time and down in the second.
//! - `--size WxH` fixes the area of the panes, so that runs on different monitors compare.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use agentsi_proto::rpc::Notification;
use agentsi_proto::terminal_api::{Create, CreateParams, Input, InputParams, Kill, TerminalId};
use agentsi_proto::threads_api::{
    StepKind, StepStatus, ThreadEntry, ThreadItem, ThreadsCreate, ThreadsCreateParams,
    ThreadsDelta, ThreadsDeltaParams, ThreadsItemEvent, ThreadsItemEventParams,
};
use agentsi_ui::bench::{Bench, BenchKind, OPEN_RUNS};
use gpui_kit::component::dock::{DockLayout, DockPlacement, panel_handle};
use gpui_kit::*;

use crate::grid::GridId;
use crate::model::{ChatNotice, CoreState, ProductRef};
use crate::pane::{AttentionProbe, TerminalPanel};
use crate::screens::{ScreenKind, ScreenSpec};
use crate::shell::Shell;

const WRITER: &str = include_str!("../../agentsi-term-view/bench/terminal.sh");
/// Prints an OSC 7501 `blocked` record on the line `b`, and `idle` on each other line.
const ATTENTION: &str = r#"stty -echo; while read l; do if [ "$l" = b ]; then printf '\033]7501;state=blocked:kind=permission:msg=YmVuY2g=\007'; else printf '\033]7501;state=idle\007'; fi; done"#;
/// One `blocked` and one `idle` in each cycle of the attention bench.
const CYCLE: Duration = Duration::from_millis(400);
/// The time before the first cycle: the pane attaches and the first paint ends.
const SETTLE: Duration = Duration::from_millis(800);

/// The open bench waits this long for the prompt of a new terminal.
const OPEN_TIMEOUT: Duration = Duration::from_secs(5);
/// The pause after the close of each terminal of the open bench.
const OPEN_GAP: Duration = Duration::from_millis(200);
/// The keys bench sends this many keys, one each `KEY_GAP`: 30 per second.
const KEY_EVENTS: usize = 1000;
const KEY_GAP: Duration = Duration::from_micros(33_333);
const KEY_CHARS: [&str; 26] = [
    "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p", "q", "r", "s",
    "t", "u", "v", "w", "x", "y", "z",
];

/// Plays the TUI replay of the timing file `$1` and the output file `$2` after `$3` seconds.
/// After the replay the pane stays silent.
const REPLAYER: &str =
    r#"sleep "$3"; scriptreplay --log-timing "$1" --log-out "$2"; exec sleep 86400"#;
/// The folder of the TUI replays, in the repo of this build.
const REPLAYS_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../verification/replays");

/// The most panes of one bench run.
const PANES_MAX: usize = 32;

/// The stream bench streams this many bytes, in parts of `STREAM_PART` characters.
const STREAM_BYTES: usize = 40 * 1024;
const STREAM_PART: usize = 64;
/// The share of the measured time that the stream takes. The stored item comes after it.
const STREAM_SHARE: f64 = 0.9;
/// The items of the conversation before the reply of the stream bench.
const STREAM_ITEMS: usize = 2000;
/// The wheel of the stream bench goes this far with each part of the reply.
const WHEEL_STEP: Pixels = px(60.);

/// The bench of this run, for a screen that the bench drives: the minutes list in the scroll bench.
pub struct BenchHandle(pub Bench);

impl Global for BenchHandle {}

#[derive(Clone)]
pub struct BenchPlan {
    /// A bench that shows a screen of the first product in place of panes.
    screen: Option<ScreenKind>,
    pub panes: usize,
    kind: BenchKind,
    /// `--size WxH`: the size in pixels of the area of the panes. Without it, the
    /// panes fill the window, whose size the window manager decides.
    pub size: Option<(f32, f32)>,
    pub argv: Vec<String>,
    /// The program of the first pane, when it is not `argv`: the replay of the tui bench.
    lead: Option<Vec<String>>,
    pub probe: Option<AttentionProbe>,
    /// The items before the reply of the stream bench, and whether the wheel turns.
    items: usize,
    wheel: bool,
    /// The terminals that the bench made, to kill at the end.
    pub made: Rc<RefCell<Vec<String>>>,
}

impl BenchPlan {
    /// The plan of a bench, or `None` for the start bench, which uses the normal start.
    pub fn new(bench: &Bench, args: &[String]) -> Option<BenchPlan> {
        let kind = bench.kind();
        if kind == BenchKind::Start {
            return None;
        }
        let flag = |name: &str| {
            args.iter()
                .position(|a| a == name)
                .and_then(|i| args.get(i + 1))
                .cloned()
        };
        let panes = flag("--panes")
            .and_then(|n| n.parse().ok())
            .unwrap_or(1usize)
            .clamp(1, PANES_MAX);
        let panes = if kind == BenchKind::Alert {
            panes.max(2)
        } else {
            panes
        };
        let script = match (flag("--program"), kind) {
            (Some(p), _) => p,
            (None, BenchKind::Terminal) => WRITER.to_string(),
            (None, BenchKind::Attention | BenchKind::Alert) => ATTENTION.to_string(),
            (None, BenchKind::Keys) => "exec cat".to_string(),
            (None, _) => "exec sh".to_string(),
        };
        let size = flag("--size").and_then(|s| {
            let (w, h) = s.split_once('x')?;
            Some((w.parse().ok()?, h.parse().ok()?))
        });
        Some(BenchPlan {
            screen: flag("--screen")
                // `minute` needs a minutes id, which a bench does not have.
                .and_then(|n| ScreenKind::parse(&n))
                .filter(|k| *k != ScreenKind::Minute)
                .or(match kind {
                    BenchKind::Scroll => Some(ScreenKind::Minutes),
                    BenchKind::Stream => Some(ScreenKind::Desk),
                    _ => None,
                }),
            panes,
            kind,
            size,
            argv: vec!["sh".into(), "-c".into(), script],
            lead: bench
                .args()
                .replay
                .map(|name| replay_argv(&name, bench.args().warmup.as_secs_f64())),
            probe: (kind == BenchKind::Attention).then(AttentionProbe::default),
            items: flag("--items")
                .and_then(|n| n.parse().ok())
                .unwrap_or(STREAM_ITEMS),
            wheel: args.iter().any(|a| a == "--wheel"),
            made: Rc::default(),
        })
    }

    /// Makes the terminals, lays out their panes in a grid, and starts the attention driver.
    pub fn run(&self, shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
        if self.screen == Some(ScreenKind::Settings) {
            shell.show_screen(ScreenSpec::settings(), window, cx);
            return;
        }
        if let Some(kind) = self.screen {
            let product = shell.core().read(cx).products.first().map(|p| p.id.clone());
            let Some(product) = product else {
                eprintln!("agentsi-app bench: the core has no project to show");
                return;
            };
            if self.kind == BenchKind::Stream {
                stream_in_a_chat(product, self.items, self.wheel, shell, window, cx);
                return;
            }
            let spec = ScreenSpec {
                kind,
                product,
                arg: None,
            };
            shell.show_screen(spec, window, cx);
            return;
        }
        let link = shell.core().read(cx).link.clone();
        let cwd = std::env::temp_dir().display().to_string();
        // A pane of the first product, so the attention bench also times the product marker.
        let product = shell.core().read(cx).products.first().map(|p| p.id.clone());
        let params = CreateParams {
            cwd,
            argv: self.argv.clone(),
            env: Default::default(),
            product: product.clone(),
            cols: None,
            rows: None,
            scrollback_bytes: Some(crate::terminal_settings::scrollback_bytes(cx) as u64),
        };
        // The open bench opens its last terminal itself, again and again.
        let first = match self.kind {
            BenchKind::Open => self.panes.saturating_sub(1).max(1),
            _ => self.panes,
        };
        let created: Vec<_> = (0..first)
            .map(|i| match (i, &self.lead) {
                (0, Some(argv)) => link.call::<Create>(&CreateParams {
                    argv: argv.clone(),
                    ..params.clone()
                }),
                _ => link.call::<Create>(&params),
            })
            .collect();
        let plan = self.clone();
        let alert = self.kind == BenchKind::Alert;
        cx.spawn_in(window, async move |this, cx| {
            let mut ids = Vec::new();
            for c in created {
                match c.await {
                    Ok(info) => ids.push(info),
                    Err(e) => eprintln!("agentsi-app bench: terminal.create: {e}"),
                }
            }
            plan.made
                .borrow_mut()
                .extend(ids.iter().map(|t| t.id.clone()));
            let first = ids.first().map(|t| t.id.clone());
            let hidden = ids.get(1).map(|t| t.id.clone());
            let _ = this.update_in(cx, |shell, window, cx| {
                let core = shell.core().clone();
                // Only the benches that the pane records give the bench to the pane.
                let bench = shell.bench().cloned().filter(|b| b.kind().pane_records());
                let mut panels = Vec::new();
                for info in ids {
                    let id = info.id.clone();
                    core.update(cx, |s, _| s.put(info));
                    let (c, b, p) = (core.clone(), bench.clone(), plan.probe.clone());
                    let panel = cx.new(|cx| TerminalPanel::new(id, c, b, p, window, cx));
                    shell.open().borrow_mut().terminals.push(panel.downgrade());
                    panels.push(panel);
                }
                let grid = if alert {
                    tab_group(&panels, cx)
                } else {
                    grid(&panels, cx)
                };
                let id = GridId::of(plan.product(&core, cx));
                shell.show_layout(id, grid, window, cx);
                if let Some(p) = panels.first() {
                    window.focus(&p.focus_handle(cx), cx);
                }
            });
            if let (true, Some(id)) = (alert, hidden) {
                cx.background_executor().timer(SETTLE).await;
                drop(
                    link.call::<Input>(&InputParams {
                        id,
                        text: "b\n".into(),
                        submit: false,
                    })
                    .await,
                );
            }
            let bench = this.update(cx, |s, _| s.bench().cloned()).ok().flatten();
            match (plan.kind, bench) {
                (BenchKind::Open, Some(b)) => {
                    drive_open(this.clone(), b, params, link.clone(), cx).await
                }
                (BenchKind::Keys, Some(b)) => drive_keys(b, cx).await,
                _ => {}
            }
            if let (Some(id), Some(probe), Some(bench)) = (
                first,
                plan.probe.clone(),
                this.update(cx, |s, _| s.bench().cloned()).ok().flatten(),
            ) {
                drive_attention(id, probe, bench, product.is_some(), link, cx).await;
            }
        })
        .detach();
    }

    /// The product whose terminals the bench opens: the first one.
    fn product(&self, core: &Entity<CoreState>, cx: &App) -> Option<ProductRef> {
        let first = core.read(cx).products.first();
        first.map(|p| ProductRef { id: p.id.clone() })
    }

    /// Kills the terminals of the bench. Each call is written before this returns.
    pub fn finish(&self, link: &crate::link::Link) {
        for id in self.made.borrow().iter() {
            drop(link.call::<Kill>(&TerminalId { id: id.clone() }));
        }
    }
}

/// The program that plays the TUI replay `name` after `delay` seconds.
fn replay_argv(name: &str, delay: f64) -> Vec<String> {
    let file = |ext: &str| format!("{REPLAYS_DIR}/{name}.{ext}");
    let (timing, out) = (file("timing"), file("out"));
    if !std::path::Path::new(&out).is_file() {
        eprintln!(
            "agentsi-app bench: no replay {out}. verification/replays/README.md says how to record it."
        );
    }
    let delay = format!("{delay:.3}");
    [
        "sh",
        "-c",
        REPLAYER,
        "sh",
        timing.as_str(),
        out.as_str(),
        delay.as_str(),
    ]
    .map(String::from)
    .to_vec()
}

/// All the panes in one zone. The first one is in view.
fn tab_group(panels: &[Entity<TerminalPanel>], cx: &App) -> DockLayout {
    let mut tabs = DockLayout::tabs();
    for p in panels {
        tabs = tabs.panel_view(panel_handle(p.clone()), cx);
    }
    tabs
}

/// The panes in rows of at most 4.
fn grid(panels: &[Entity<TerminalPanel>], cx: &App) -> DockLayout {
    let mut rows = DockLayout::v_split();
    for row in panels.chunks(4) {
        let mut line = DockLayout::h_split();
        for p in row {
            line = line.child(
                DockLayout::tabs().panel_view(panel_handle(p.clone()), cx),
                None,
            );
        }
        rows = rows.child(line, None);
    }
    rows
}

/// Opens and closes one terminal `OPEN_RUNS` times, as the "New terminal" action does. The
/// new pane records the time from the open to its first paint of text, the prompt.
async fn drive_open(
    this: WeakEntity<Shell>,
    bench: Bench,
    params: CreateParams,
    link: std::sync::Arc<crate::link::Link>,
    cx: &mut AsyncWindowContext,
) {
    cx.background_executor().timer(SETTLE).await;
    for _ in 0..OPEN_RUNS {
        bench.arm(Instant::now());
        let info = match link.call::<Create>(&params).await {
            Ok(info) => info,
            Err(e) => {
                eprintln!("agentsi-app bench: terminal.create: {e}");
                return;
            }
        };
        let b = bench.clone();
        let panel = this.update_in(cx, |shell, window, cx| {
            let id = info.id.clone();
            let core = shell.core().clone();
            core.update(cx, |s, _| s.put(info));
            let panel = cx.new(|cx| TerminalPanel::new(id, core, Some(b), None, window, cx));
            shell.open().borrow_mut().terminals.push(panel.downgrade());
            let dock = shell.dock().expect("the terminals of the bench");
            dock.update(cx, |d, cx| {
                d.add_panel_view(
                    panel_handle(panel.clone()),
                    DockPlacement::Center,
                    None,
                    window,
                    cx,
                )
            });
            window.focus(&panel.focus_handle(cx), cx);
            panel
        });
        let Ok(panel) = panel else {
            return;
        };
        let deadline = Instant::now() + OPEN_TIMEOUT;
        while bench.is_armed() && Instant::now() < deadline {
            cx.background_executor()
                .timer(Duration::from_millis(1))
                .await;
        }
        // A terminal with no prompt gives no sample, and the report fails.
        bench.take_armed();
        // The removal kills the terminal, as a close of the tab does.
        let _ = this.update_in(cx, |shell, window, cx| {
            if let Some(dock) = shell.dock() {
                dock.update(cx, |d, cx| d.remove_panel(panel, window, cx))
            }
        });
        cx.background_executor().timer(OPEN_GAP).await;
    }
}

/// Opens a conversation of `product` with `items` items, and streams a reply into it.
fn stream_in_a_chat(
    product: String,
    items: usize,
    wheel: bool,
    shell: &mut Shell,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let (core, bench) = (shell.core().clone(), shell.bench().cloned());
    let call = core
        .read(cx)
        .link
        .call::<ThreadsCreate>(&ThreadsCreateParams {
            product,
            agent: None,
        });
    cx.spawn_in(window, async move |this, cx| {
        let thread = match call.await {
            Ok(r) => r.thread,
            Err(e) => {
                eprintln!("agentsi-app bench: threads.create: {e}");
                return;
            }
        };
        let (product, id) = (thread.product.clone(), thread.id.clone());
        core.update(cx, |s, _| s.chats.put(thread));
        let spec = ScreenSpec::chat(&product, &id);
        let _ = this.update_in(cx, |this, window, cx| this.show_screen(spec, window, cx));
        if let Some(bench) = bench {
            for entry in (1..=items).map(old_item) {
                let params = ThreadsItemEventParams {
                    product: product.clone(),
                    thread: id.clone(),
                    entry,
                };
                let n = Notification::of::<ThreadsItemEvent>(&params);
                core.update(cx, |_, cx| cx.emit(ChatNotice(n)));
            }
            drive_stream(product, id, core, bench, wheel, cx).await;
        }
    })
    .detach();
}

/// One stored item of a long conversation: mostly steps, and a message after each three.
fn old_item(n: usize) -> ThreadEntry {
    let item = match n % 40 {
        1 => ThreadItem::Owner {
            text: format!("Look at the retry rule of job {n}."),
            attachments: Vec::new(),
        },
        r if r % 4 == 0 => ThreadItem::Reply {
            text: format!(
                "The worker in `src/queue.ts` drops job **{n}** after one failure.\n\n\
                 - It reads the state.\n- It calls the provider."
            ),
            partial: false,
        },
        _ => ThreadItem::Step {
            step: StepKind::Read,
            title: format!("Read: src/job-{n}.ts"),
            status: StepStatus::Done,
            ms: Some(40),
            files: Vec::new(),
            has_output: false,
        },
    };
    ThreadEntry {
        seq: n as i64,
        turn: Some(n as i64 / 40 + 1),
        at: String::new(),
        by: None,
        item,
    }
}

/// Sends the reply of `stream_reply` to the conversation `thread`, as events of the core.
async fn drive_stream(
    product: String,
    thread: String,
    core: Entity<CoreState>,
    bench: Bench,
    wheel: bool,
    cx: &mut AsyncWindowContext,
) {
    let args = bench.args();
    while !bench.measuring() {
        cx.background_executor()
            .timer(Duration::from_millis(5))
            .await;
    }
    let send = |n: Notification, cx: &mut AsyncWindowContext| {
        core.update(cx, |_, cx| cx.emit(ChatNotice(n)));
    };
    let reply = stream_reply();
    let parts = parts(&reply);
    let from = Instant::now();
    let gap = Duration::from_secs_f64(args.seconds * STREAM_SHARE) / parts.len() as u32;
    for (i, text) in parts.iter().enumerate() {
        // The time of each part counts from the start, so a slow frame does not slow the stream.
        let due = from + gap * i as u32;
        let wait = due.saturating_duration_since(Instant::now());
        cx.background_executor().timer(wait).await;
        let params = ThreadsDeltaParams {
            product: product.clone(),
            thread: thread.clone(),
            agent: String::new(),
            // The text is ASCII, so each part before this one has the same number of bytes.
            offset: (i * STREAM_PART) as u64,
            text: text.clone(),
        };
        send(Notification::of::<ThreadsDelta>(&params), cx);
        if wheel {
            let up = i < parts.len() / 2;
            let _ = cx.update(|window, cx| {
                let turn = ScrollEvent {
                    position: window.viewport_size().center(),
                    delta: ScrollDelta::Pixels(point(
                        Pixels::ZERO,
                        if up { WHEEL_STEP } else { -WHEEL_STEP },
                    )),
                    ..Default::default()
                };
                bench.drive(|| window.dispatch_event(PlatformInput::Scroll(turn), cx))
            });
        }
    }
    let params = ThreadsItemEventParams {
        product,
        thread,
        entry: ThreadEntry {
            seq: i64::MAX,
            turn: None,
            at: String::new(),
            by: None,
            item: ThreadItem::Reply {
                text: reply,
                partial: false,
            },
        },
    };
    send(Notification::of::<ThreadsItemEvent>(&params), cx);
    bench.stream_done();
}

/// A Markdown reply of `STREAM_BYTES`: headings, prose, lists, a table and code.
fn stream_reply() -> String {
    let mut out = String::new();
    for i in 1.. {
        out += &format!(
            "## Step {i}: the retry rule of the queue\n\n\
             The queue drops a job after **one** failure, so a late reminder never leaves. The \
             worker in `src/queue.ts` reads the job, calls the provider and marks it *done*, even \
             when the provider answers with an error. See [the vision](docs/vision.md).\n\n\
             - Read the state of job `{i}` before the call.\n\
             - Wait 2 s, 8 s and 30 s between the attempts.\n  \
             - The third failure moves the job to the dead list.\n\
             - Write one line in the log for each attempt.\n\n\
             | Attempt | Wait | Result |\n|---|---|---|\n\
             | 1 | 2 s | {i} failed |\n| 2 | 8 s | sent |\n\n\
             ```rust\nfn retry(job: &Job) -> Result<(), Error> {{\n    \
             for wait in [2, 8, 30] {{\n        \
             if send(job).is_ok() {{\n            return Ok(());\n        }}\n        \
             sleep(Duration::from_secs(wait)); // attempt {i}\n    }}\n    \
             Err(Error::Dead)\n}}\n```\n\n"
        );
        if out.len() >= STREAM_BYTES {
            break;
        }
    }
    // The text is ASCII, so each byte is a character.
    out.truncate(STREAM_BYTES);
    out
}

fn parts(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    chars
        .chunks(STREAM_PART)
        .map(|c| c.iter().collect())
        .collect()
}

/// Sends `KEY_EVENTS` keys through the key path of the window into the focused pane. The
/// marker of the bench does not count them as input.
async fn drive_keys(bench: Bench, cx: &mut AsyncWindowContext) {
    cx.background_executor()
        .timer(bench.args().warmup.max(SETTLE))
        .await;
    for i in 0..KEY_EVENTS {
        let Ok(key) = Keystroke::parse(KEY_CHARS[i % KEY_CHARS.len()]) else {
            return;
        };
        let b = bench.clone();
        let sent = cx.update(|window, cx| b.drive(|| window.dispatch_keystroke(key, cx)));
        if sent.is_err() {
            return;
        }
        cx.background_executor().timer(KEY_GAP).await;
    }
}

/// Each cycle sends `b` (the program turns `blocked`), then a blank line (`idle`).
/// The probe records the time from the send of `b` to the paint of the marker.
async fn drive_attention(
    id: String,
    probe: AttentionProbe,
    bench: Bench,
    with_product: bool,
    link: std::sync::Arc<crate::link::Link>,
    cx: &mut AsyncWindowContext,
) {
    cx.background_executor().timer(SETTLE).await;
    loop {
        probe.arm(Instant::now(), bench.clone(), with_product);
        let sent = link.call::<Input>(&InputParams {
            id: id.clone(),
            text: "b\n".into(),
            submit: false,
        });
        if sent.await.is_err() {
            return;
        }
        cx.background_executor().timer(CYCLE / 2).await;
        let sent = link.call::<Input>(&InputParams {
            id: id.clone(),
            text: "\n".into(),
            submit: false,
        });
        if sent.await.is_err() {
            return;
        }
        cx.background_executor().timer(CYCLE / 2).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // `gpui_kit::*` exports gpui's `test` macro, which would shadow the built-in one here.
    use agentsi_ui::bench::BenchArgs;
    use core::prelude::v1::test;

    fn plan(line: &str) -> BenchPlan {
        let args: Vec<String> = line.split_whitespace().map(String::from).collect();
        let bench = Bench::new(
            BenchArgs::parse(args.clone()).unwrap().unwrap(),
            Instant::now(),
        );
        BenchPlan::new(&bench, &args).unwrap()
    }

    #[test]
    fn the_tui_bench_plays_its_replay_in_the_first_pane_only() {
        let p = plan("--bench tui --replay htop --panes 20 --warmup-ms 1500");
        let lead = p.lead.expect("a replay program");
        assert_eq!(lead[2], REPLAYER);
        assert!(lead[4].ends_with("verification/replays/htop.timing"));
        assert!(lead[5].ends_with("verification/replays/htop.out"));
        assert_eq!(lead[6], "1.500");
        assert_eq!(p.argv[2], "exec sh");
        assert!(plan("--bench terminal").lead.is_none());
    }

    #[test]
    fn the_stream_bench_sends_a_whole_reply_of_40_kb_to_a_chat() {
        assert_eq!(plan("--bench stream").screen, Some(ScreenKind::Desk));
        let reply = stream_reply();
        assert_eq!(reply.len(), 40 * 1024);
        let sent = parts(&reply);
        assert_eq!(sent.len(), 640);
        assert_eq!(sent.concat(), reply);
        assert_eq!(plan("--bench stream").items, 2000);
        assert!(plan("--bench stream --items 10 --wheel").wheel);
    }

    #[test]
    fn a_bench_has_1_to_32_panes() {
        assert_eq!(plan("--bench idle --panes 20").panes, 20);
        assert_eq!(plan("--bench idle --panes 32").panes, 32);
        assert_eq!(plan("--bench idle --panes 99").panes, 32);
        assert_eq!(plan("--bench idle --panes 0").panes, 1);
    }
}
