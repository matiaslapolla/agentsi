//! The goldens of the shell: each screen at 3 window sizes and 2 themes, with real fonts and
//! GPU drawing, over a fake core. `crate::goldens` holds the harness.

use std::cell::RefCell;
use std::os::unix::net::UnixStream;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use futures::channel::mpsc;
use gpui::{AnyWindowHandle, AppContext as _, Context, Entity, Window};

use super::tests::{folder, product, progress, terminal};
use super::{Open, Persist, Shell, register_panels};
use crate::goldens::{
    Headless, Shot, Theme, WindowSize, assert_golden, compare, describe, failed_dir, golden_name,
    updating,
};
use crate::link::{Link, LinkEvent};
use crate::model::{CoreState, Cores, ProductRef, StorySessionItem};
use crate::screens::ScreenSpec;
use crate::screens::meeting::{MeetingFeed, Meetings};

/// The real shell in a headless window. Product `a` has the panes `t1-a` and `t2-a`, a running
/// meeting, a story session and a reflection. Product `b` has the pane `t3-b`.
pub(super) struct ShellGolden {
    pub(super) h: Headless,
    pub(super) window: AnyWindowHandle,
    pub(super) shell: Entity<Shell>,
    size: WindowSize,
    _core_end: UnixStream,
    _events: mpsc::UnboundedSender<LinkEvent>,
}

impl ShellGolden {
    pub(super) fn new(size: WindowSize, theme: Theme) -> Self {
        static RUN: AtomicUsize = AtomicUsize::new(0);
        let dir = folder(&format!("golden-{}", RUN.fetch_add(1, Ordering::Relaxed)));
        let mut h = Headless::new(theme);
        h.cx.update(|cx| {
            crate::alerts::Alerts::install(cx);
        });
        h.cx.update(crate::actions::bind);
        let _look =
            h.cx.update(|cx| crate::look::install(cx, Some(dir.join("look.toml"))));
        let (end, core_end) = UnixStream::pair().expect("a socket pair");
        core_end
            .set_nonblocking(true)
            .expect("the fake core end does not block");
        let feed = h.cx.new(|_| MeetingFeed(Meetings::default()));
        let core = h.cx.new(|_| CoreState {
            meetings: Some(feed.clone()),
            ..CoreState::new(Arc::new(Link::for_tests(end)))
        });
        feed.update(&mut h.cx, |f, _| {
            f.0.apply(&progress("start", Some("What next?")));
            f.0.apply(&progress("role", None));
        });
        core.update(&mut h.cx, |s, cx| {
            s.set_products(vec![product("a"), product("b")], cx);
            s.put(terminal("t1-a", "a", "claude"));
            s.put(terminal("t2-a", "a", "zsh"));
            s.put(terminal("t3-b", "b", "zsh"));
            s.set_sessions(
                "a",
                vec![StorySessionItem {
                    id: "S1".into(),
                    title: "Login".into(),
                    state: "work".into(),
                    owner_role: "dev".into(),
                }],
            );
            s.set_reflecting("a", true);
            s.active = Some(ProductRef {
                host: None,
                id: "a".into(),
            });
        });
        let cores = Cores::new(core);
        let open = Rc::new(RefCell::new(Open::default()));
        h.cx.update(|cx| register_panels(&cores, &open, cx));
        let (tx, rx) = mpsc::unbounded();
        let mut built = None;
        let window = h.open(size, |window, cx| {
            let shell =
                cx.new(|cx| Shell::new(cores, rx, open, Persist::None, None, None, window, cx));
            built = Some(shell.clone());
            shell
        });
        let shell = built.expect("the window builds the shell");
        h.draw(window);
        Self {
            h,
            window,
            shell,
            size,
            _core_end: core_end,
            _events: tx,
        }
    }

    /// Runs `f` on the shell, then draws a frame.
    pub(super) fn act(&mut self, f: impl FnOnce(&mut Shell, &mut Window, &mut Context<Shell>)) {
        let shell = self.shell.clone();
        self.h.update(self.window, |window, cx| {
            shell.update(cx, |s, cx| f(s, window, cx))
        });
        self.h.draw(self.window);
    }

    pub(super) fn show(&mut self, spec: ScreenSpec) {
        self.act(|s, window, cx| s.show_screen(spec, window, cx));
    }

    pub(super) fn capture(&mut self) -> Shot {
        self.h.capture(self.window, self.size)
    }
}

/// Renders `screen` at each size and theme after `setup`, checks the fit of each render and
/// compares it with its golden. It reports every failed case at once.
pub(super) fn golden(screen: &str, setup: impl Fn(&mut ShellGolden)) {
    let mut failed = Vec::new();
    for size in WindowSize::ALL {
        for theme in Theme::ALL {
            let name = golden_name(screen, size, theme);
            let mut g = ShellGolden::new(size, theme);
            setup(&mut g);
            let shot = g.capture();
            if updating() {
                assert_golden(&name, &shot.image);
            } else if let Err(e) = compare(&name, &shot.image, &name) {
                failed.push(e);
            }
            if !shot.faults.is_empty() {
                failed.push(format!("{name}: {}", describe(&shot.faults)));
            }
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

#[test]
fn settings() {
    golden("settings", |g| g.show(ScreenSpec::settings()));
}

#[test]
fn a_one_pixel_token_change_fails_the_golden_and_writes_a_diff() {
    if updating() {
        return;
    }
    agentsi_ui::tokens::nudge_space(2, 1.);
    let mut g = ShellGolden::new(WindowSize::Laptop, Theme::Dark);
    g.show(ScreenSpec::settings());
    let image = g.capture().image;
    let golden = golden_name("settings", WindowSize::Laptop, Theme::Dark);
    let failed = "nudged-space-2";
    let _ = std::fs::remove_file(failed_dir().join(format!("{failed}.diff.png")));
    assert!(
        compare(&golden, &image, failed).is_err(),
        "space(2) one px wider changes the settings screen"
    );
    assert!(
        failed_dir().join(format!("{failed}.diff.png")).exists(),
        "the failed compare writes a diff image"
    );
}
