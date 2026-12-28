//! The gallery of `agentsi-ui`: each component of the kit in each state.
//!
//! `cargo run -p agentsi-ui --example gallery`
//! `cargo run -p agentsi-ui --example gallery --release -- --bench idle --seconds 10 --json`
//!
//! `AGENTSI_LIFETIME=<s>` closes the window after that many seconds.
mod shots;
mod specimens;

use std::time::{Duration, Instant};

use agentsi_ui::bench::Bench;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

const USAGE: &str = "\
gallery                                 the kit in a window, to try it with the pointer and the keys
gallery --bench idle --seconds <n>      the frames of the window at rest
gallery --shots <dir> [--only <name>] [--long] [--text <offset>]
                                        an image of each component, with no display";

/// The page of the components, with the marker of the bench.
struct Gallery {
    bench: Option<Bench>,
    book: Entity<shots::Book>,
}

impl Render for Gallery {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .when_some(self.bench.as_ref(), |el, b| el.child(b.marker()))
            .child(
                self.book
                    .clone()
                    .cached(StyleRefinement::default().size_full()),
            )
    }
}

/// The value after `name` on the command line.
fn option(args: &[String], name: &str) -> Option<String> {
    let at = args.iter().position(|a| a == name)?;
    match args.get(at + 1) {
        Some(value) => Some(value.clone()),
        None => {
            eprintln!("{name} needs a value.\n{USAGE}");
            std::process::exit(2);
        }
    }
}

fn main() {
    let main_start = Instant::now();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(dir) = option(&args, "--shots") {
        let text_offset = option(&args, "--text").map_or(0, |n| {
            n.parse().unwrap_or_else(|_| {
                eprintln!("--text needs a number from -2 to 4.\n{USAGE}");
                std::process::exit(2);
            })
        });
        return shots::write(shots::Shots {
            dir: dir.into(),
            only: option(&args, "--only"),
            long: args.iter().any(|a| a == "--long"),
            text_offset,
        });
    }
    let bench = Bench::from_env(main_start);
    let lifetime = std::env::var("AGENTSI_LIFETIME")
        .ok()
        .and_then(|s| s.parse::<u64>().ok());
    gpui_kit::application()
        .with_assets(agentsi_ui::kit::Assets)
        .run(move |cx| {
            agentsi_ui::init(cx);
            let opts = WindowOptions {
                app_id: Some("agentsi-ui-gallery".into()),
                ..Default::default()
            };
            gpui_kit::open_window(opts, cx, move |window, cx| {
                if let Some(s) = lifetime {
                    window
                        .spawn(cx, async move |cx| {
                            cx.background_executor().timer(Duration::from_secs(s)).await;
                            _ = cx.update(|_, cx| cx.quit());
                        })
                        .detach();
                }
                let book = cx.new(|_| shots::Book);
                cx.new(|cx| {
                    if let Some(b) = &bench {
                        b.start(window, cx);
                    }
                    Gallery { bench, book }
                })
            })
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
