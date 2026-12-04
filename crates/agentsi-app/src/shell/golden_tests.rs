//! The goldens of the shell: each screen at 3 window sizes and 2 themes, with real fonts and
//! GPU drawing, over a fake core. `crate::goldens` holds the harness.

use std::cell::RefCell;
use std::os::unix::net::UnixStream;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use agentsi_ui::appearance::Appearance;
use futures::channel::mpsc;
use gpui::{AnyWindowHandle, AppContext as _, Context, Entity, Pixels, Point, WeakEntity, Window};
use gpui_kit::component::dock::PanelId;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Placement, WindowExt as _};

use super::tests::{folder, product, progress, terminal};
use super::{Ask, Open, Persist, Shell, register_panels};
use crate::appearance::Navigation;
use crate::goldens::{
    Headless, Shot, Theme, WindowSize, assert_golden, compare, describe, failed_dir, golden_name,
    updating,
};
use crate::link::{Link, LinkEvent};
use crate::menus::{MenuRequest, Target};
use crate::model::{CoreState, Cores, ProductRef, StorySessionItem};
use crate::panes::{Drop, PaneKind, Panes, Side};
use crate::screens::ScreenSpec;
use crate::screens::meeting::{MeetingFeed, Meetings};
use crate::screens::settings::{PillMemory, Section};

/// The real shell in a headless window. Product `a` has the panes `t1-a`, `t2-a` and `t4-a`, a
/// running meeting, a story session and a reflection. Product `b` has the pane `t3-b`. No pane
/// has a tab until a case opens one.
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
            cx.set_global(PillMemory(|| Some(140 * 1024)));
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
            s.put(terminal("t4-a", "a", "zsh"));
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

    /// Opens a tab for each terminal of `ids`, in the space of product `a`.
    fn tabs(&mut self, ids: &[&str]) {
        for id in ids {
            self.act(|s, window, cx| {
                let core = s.core.clone();
                s.add_terminal_panel(id.to_string(), core, window, cx);
            });
        }
    }

    /// Moves the tab of terminal `new` into a new tab group at the `side` of the group of `other`.
    fn split(&mut self, new: &str, other: &str, side: Placement) {
        self.act(|s, window, cx| {
            let panel = |id: &str| {
                s.open
                    .borrow()
                    .terminals
                    .iter()
                    .filter_map(WeakEntity::upgrade)
                    .find(|p| p.read(cx).id == id)
                    .map(|p| PanelId::from(p.entity_id()))
            };
            let found = (panel(new), panel(other));
            if let (Some(new), Some(other)) = found {
                s.place_beside(new, other, side, window, cx);
            }
        });
    }

    fn panes(&mut self, f: impl FnOnce(&mut Panes)) {
        self.act(|s, window, cx| {
            let mut panes = s.panes.clone();
            f(&mut panes);
            s.set_panes(panes, window, cx);
        });
    }

    /// Shows `kind` and hides every other pane.
    fn pane_alone(&mut self, kind: PaneKind) {
        self.panes(|p| {
            for k in PaneKind::ALL {
                p.set_open(k, k == kind);
            }
        });
    }

    fn top_bar(&mut self) {
        self.act(|_, _, cx| Navigation::Top.apply(cx));
    }

    fn menu(&mut self) {
        self.act(|s, window, cx| {
            let request = MenuRequest {
                target: Target::Product(product_a()),
                position: Point::new(Pixels::from(40.), Pixels::from(400.)),
            };
            s.open_menu(request, window, cx);
        });
    }

    fn palette(&mut self) {
        self.act(|s, window, cx| s.open_palette("", window, cx));
    }

    fn prompt(&mut self) {
        self.act(|s, window, cx| s.ask(Ask::ProductColor(product_a()), window, cx));
    }

    fn toast(&mut self) {
        self.act(|_, window, cx| {
            let toast = Notification::new().message("t1-a is blocked: it waits for an answer");
            window.push_notification(toast, cx);
        });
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

fn product_a() -> ProductRef {
    ProductRef {
        host: None,
        id: "a".into(),
    }
}

/// One test for each screen, so the screens render in parallel. The golden of `name` is
/// `<name>-<size>-<theme>.png`, with `-` for each `_`.
macro_rules! goldens {
    ($($name:ident => $setup:expr;)+) => {
        $(
            #[test]
            fn $name() {
                golden(&stringify!($name).replace('_', "-"), $setup);
            }
        )+
    };
}

goldens! {
    settings_owner => |g| g.show(ScreenSpec::settings_at(Section::Owner));
    settings_appearance => |g| g.show(ScreenSpec::settings_at(Section::Appearance));
    settings_fonts => |g| g.show(ScreenSpec::settings_at(Section::Fonts));
    settings_terminal => |g| g.show(ScreenSpec::settings_at(Section::Terminal));
    settings_alerts => |g| g.show(ScreenSpec::settings_at(Section::Alerts));
    settings_features => |g| g.show(ScreenSpec::settings_at(Section::Features));
    settings_voice_models => |g| g.show(ScreenSpec::settings_at(Section::VoiceModels));
    settings_vocabulary => |g| g.show(ScreenSpec::settings_at(Section::Vocabulary));
    settings_voices => |g| g.show(ScreenSpec::settings_at(Section::Voices));
    settings_keys => |g| g.show(ScreenSpec::settings_at(Section::Keys));
    settings_dictation_key => |g| g.show(ScreenSpec::settings_at(Section::DictationKey));
    settings_git => |g| g.show(ScreenSpec::settings_at(Section::Git));
    settings_hosts => |g| g.show(ScreenSpec::settings_at(Section::Hosts));
    settings_guide => |g| g.show(ScreenSpec::settings_at(Section::Guide));
    settings_health => |g| g.show(ScreenSpec::settings_at(Section::Health));
    settings_data => |g| g.show(ScreenSpec::settings_at(Section::Data));

    dock_empty => |_| {};
    dock_1_split => |g| g.tabs(&["t1-a", "t2-a"]);
    dock_2_splits => |g| {
        g.tabs(&["t1-a", "t2-a"]);
        g.split("t2-a", "t1-a", Placement::Right);
    };
    dock_4_splits => |g| {
        g.tabs(&["t1-a", "t2-a", "t3-b", "t4-a"]);
        g.split("t2-a", "t1-a", Placement::Right);
        g.split("t3-b", "t1-a", Placement::Bottom);
        g.split("t4-a", "t2-a", Placement::Bottom);
    };

    pane_products => |g| g.pane_alone(PaneKind::Products);
    pane_files => |g| g.pane_alone(PaneKind::Files);
    pane_alerts => |g| g.pane_alone(PaneKind::Alerts);
    pane_agents => |g| g.pane_alone(PaneKind::Agents);
    pane_meetings => |g| g.pane_alone(PaneKind::Meetings);
    pane_tickets => |g| g.pane_alone(PaneKind::Tickets);
    panes_stacked => |g| g.panes(|p| {
        for k in PaneKind::ALL {
            p.set_open(k, true);
        }
    });
    panes_bottom => |g| g.panes(|p| {
        for k in [PaneKind::Meetings, PaneKind::Tickets] {
            p.move_to(k, Drop::Split { side: Side::Bottom, before: None });
        }
        p.set_open(PaneKind::Products, true);
    });

    navigation_sidebar => |g| g.tabs(&["t1-a", "t2-a"]);
    navigation_top_bar => |g| {
        g.top_bar();
        g.tabs(&["t1-a", "t2-a"]);
    };
    pinned_sidebar => |g| {
        g.tabs(&["t1-a", "t2-a"]);
        g.act(|s, window, cx| s.set_pin("t1-a", true, window, cx));
    };
    pinned_top_bar => |g| {
        g.top_bar();
        g.tabs(&["t1-a", "t2-a"]);
        g.act(|s, window, cx| s.set_pin("t1-a", true, window, cx));
    };

    tickets => |g| g.show(ScreenSpec::tickets("a"));
    ticket => |g| g.show(ScreenSpec::ticket("a", "T1"));
    meeting => |g| g.show(ScreenSpec::meeting("a"));
    minutes => |g| g.show(ScreenSpec::minutes("a"));
    minute => |g| g.show(ScreenSpec::minute("a", "m1"));
    stories => |g| g.show(ScreenSpec::stories("a"));
    story => |g| g.show(ScreenSpec::story("a", "S1"));

    page_desk => |g| g.show(ScreenSpec::desk(&product_a()));
    page_git => |g| g.show(ScreenSpec::git("a"));
    page_setup => |g| g.show(ScreenSpec::setup("a"));
    page_roles => |g| g.show(ScreenSpec::roles("a"));
    page_memory => |g| g.show(ScreenSpec::memory("a"));
    page_guide => |g| g.show(ScreenSpec::guide());

    palette => |g| g.palette();
    menu => |g| g.menu();
    prompt => |g| g.prompt();
    toast => |g| g.toast();
    layers => |g| {
        g.toast();
        g.menu();
        g.palette();
        g.prompt();
    };
}

/// A screen of the appearance check and the steps that open it.
type Setup = fn(&mut ShellGolden);

/// Each of the 63 appearances in both themes keeps Settings, the dock with a pane in each
/// column and the palette free of overlap and cut text at 1280x800.
#[test]
fn appearance_combinations() {
    let screens: [(&str, Setup); 3] = [
        ("settings", |g| {
            g.show(ScreenSpec::settings_at(Section::Appearance))
        }),
        ("columns", |g| {
            g.tabs(&["t1-a", "t2-a"]);
            g.panes(|p| {
                p.move_to(
                    PaneKind::Tickets,
                    Drop::Split {
                        side: Side::Bottom,
                        before: None,
                    },
                );
                for k in [PaneKind::Products, PaneKind::Agents, PaneKind::Tickets] {
                    p.set_open(k, true);
                }
            });
        }),
        ("palette", |g| g.palette()),
    ];
    let mut failed = Vec::new();
    for theme in Theme::ALL {
        for (screen, setup) in screens {
            let mut g = ShellGolden::new(WindowSize::Laptop, theme);
            setup(&mut g);
            for appearance in Appearance::all() {
                g.act(|_, _, cx| appearance.apply(cx));
                let faults = g.capture().faults;
                if !faults.is_empty() {
                    failed.push(format!(
                        "{screen} {} {appearance:?}: {}",
                        theme.name(),
                        describe(&faults)
                    ));
                }
            }
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

#[test]
fn a_one_pixel_token_change_fails_the_golden_and_writes_a_diff() {
    if updating() {
        return;
    }
    agentsi_ui::tokens::nudge_space(2, 1.);
    let mut g = ShellGolden::new(WindowSize::Laptop, Theme::Dark);
    g.show(ScreenSpec::settings_at(Section::Owner));
    let image = g.capture().image;
    let golden = golden_name("settings-owner", WindowSize::Laptop, Theme::Dark);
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
