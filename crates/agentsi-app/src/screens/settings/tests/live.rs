//! The section "ElevenLabs" with a real core, which talks to the fake ElevenLabs of the tests of
//! the core. No test talks to the real service.

use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use agentsi_proto::elevenlabs_api::KeyPlace;
use agentsi_proto::socket::socket_path;
use futures::channel::mpsc;
use gpui::{AppContext as _, Entity, TestAppContext, VisualTestContext};
use gpui_kit::component::Root;
use serde_json::json;

use super::support::{controls, draw, keys, pick, press};
use crate::link::{Link, LinkEvent};
use crate::model::CoreState;
use crate::screens::parts::Load;
use crate::screens::settings::{Section, SettingsFeed, SettingsFeedGlobal, SettingsScreen};

#[allow(dead_code, reason = "the tests of the core use the rest")]
#[path = "../../../../../agentsi-core/tests/common/elevenlabs.rs"]
mod fake;

use fake::{KEY, Server};

/// Set in the process that [`Core::start`] makes.
const IS_CORE: &str = "AGENTSI_TEST_IS_CORE";

/// Not a test: the program of the core for the test below, in a process with its own folders. In
/// a normal run it does nothing.
#[test]
fn a_core_in_its_own_process() {
    if std::env::var_os(IS_CORE).is_none() {
        return;
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let bound = agentsi_core::server::bind(&socket_path().unwrap()).unwrap();
        let core = agentsi_core::state::Core::new();
        let uid = agentsi_core::server::euid();
        let _ = bound.serve(core, uid, std::future::pending()).await;
    });
}

struct Core {
    child: Child,
    dir: PathBuf,
}

impl Core {
    /// A core with no session bus, so with no keyring.
    fn start(eleven: &str) -> Core {
        let dir = std::env::temp_dir().join(format!("agentsi-live-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let home = dir.join("home");
        std::fs::create_dir_all(&home).unwrap();
        let owner = json!({"owner": {"name": "Ana", "language": "Spanish"}, "products": []});
        std::fs::write(home.join("agentsi.config.json"), owner.to_string()).unwrap();
        let child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "--nocapture"])
            .arg("screens::settings::tests::live::a_core_in_its_own_process")
            .env(IS_CORE, "1")
            .env("AGENTSI_CORE_SOCKET", dir.join("core.sock"))
            .env("AGENTSI_HOME", &home)
            .env("XDG_CONFIG_HOME", dir.join("config"))
            .env("XDG_DATA_HOME", dir.join("data"))
            .env("XDG_STATE_HOME", dir.join("state"))
            .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent/bus")
            .env("AGENTSI_ELEVENLABS_URL", eleven)
            .stdin(Stdio::null())
            .stdout(std::fs::File::create(dir.join("out")).unwrap())
            .stderr(std::fs::File::create(dir.join("err")).unwrap())
            .spawn()
            .unwrap();
        Core { child, dir }
    }

    fn connect(&self) -> UnixStream {
        let started = Instant::now();
        loop {
            match UnixStream::connect(self.dir.join("core.sock")) {
                Ok(s) => return s,
                Err(e) if started.elapsed() > Duration::from_secs(20) => {
                    let err = std::fs::read_to_string(self.dir.join("err")).unwrap_or_default();
                    panic!("no core: {e}\n{err}");
                }
                Err(_) => std::thread::sleep(Duration::from_millis(20)),
            }
        }
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

struct Rig {
    screen: Entity<SettingsScreen>,
    feed: Entity<SettingsFeed>,
    events: mpsc::UnboundedReceiver<LinkEvent>,
}

impl Rig {
    /// Gives the events of the core to the screen, as the shell does, until `ok`.
    fn wait(
        &mut self,
        cx: &mut VisualTestContext,
        what: &str,
        ok: impl Fn(&SettingsScreen) -> bool,
    ) {
        let started = Instant::now();
        loop {
            while let Ok(event) = self.events.try_recv() {
                if let LinkEvent::Notification(n) = event
                    && SettingsFeed::takes(&n)
                {
                    self.feed.update(cx, |_, cx| cx.emit(n));
                }
            }
            draw(cx);
            if self
                .screen
                .read_with(cx, |s, _| ok(s) && !s.writing && s.writes.is_empty())
            {
                return;
            }
            assert!(started.elapsed() < Duration::from_secs(20), "{what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Writes `key` in the field and presses the button.
    fn type_key(&self, cx: &mut VisualTestContext, key: &str) {
        let line = self
            .screen
            .read_with(cx, |s, _| s.eleven.typed().cloned())
            .expect("the field of the key");
        line.update_in(cx, |l, window, cx| l.focus(window, cx));
        cx.simulate_input(key);
        draw(cx);
        press(cx, "key-add");
    }
}

/// Each file under `dir` that holds `needle`.
fn files_with(dir: &Path, needle: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(files_with(&path, needle));
        } else if path.is_file() {
            let bytes = std::fs::read(&path).unwrap_or_default();
            if bytes.windows(needle.len()).any(|w| w == needle.as_bytes()) {
                out.push(path);
            }
        }
    }
    out
}

#[gpui::test]
fn the_owner_adds_tests_uses_replaces_and_removes_a_key(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = Server::start();
    let core = Core::start(&server.url);
    let (link, events) = Link::start(core.connect(), "test").unwrap();
    futures::executor::block_on(link.call::<agentsi_proto::core_api::Subscribe>(
        &agentsi_proto::core_api::SubscribeParams {
            topics: vec![
                agentsi_proto::core_api::Topic::Voice,
                agentsi_proto::core_api::Topic::Settings,
            ],
        },
    ))
    .unwrap();
    cx.update(agentsi_ui::init);
    let feed = cx.new(|_| SettingsFeed);
    cx.update(|cx| {
        cx.set_global(SettingsFeedGlobal(feed.clone()));
        cx.set_global(crate::screens::settings::OpenedSection(Section::ElevenLabs));
    });
    let state = cx.new(|_| CoreState::new(link));
    let screen = cx.new(|cx| SettingsScreen::new(state, cx));
    let shown = screen.clone();
    let (_, cx) = cx.add_window_view(move |window, cx| Root::new(shown, window, cx));
    cx.simulate_resize(gpui::size(
        gpui::Pixels::from(1280.),
        gpui::Pixels::from(4000.),
    ));
    let mut rig = Rig {
        screen,
        feed,
        events,
    };
    let settings = |s: &SettingsScreen| match &s.eleven.settings {
        Load::Ready(v) => Some(v.clone()),
        _ => None,
    };

    // At first there is no key, the switch is off, and nothing went to the service.
    rig.wait(cx, "the settings load", |s| settings(s).is_some());
    assert!(cx.debug_bounds("eleven-privacy").is_some());
    press(cx, "eleven");
    rig.wait(cx, "nothing changes", |_| true);
    let now = rig.screen.read_with(cx, |s, _| settings(s)).unwrap();
    assert!(!now.enabled && now.key.is_none());
    assert!(server.requests("/").is_empty());

    // A key that the service refuses is not stored, and the field keeps it hidden.
    rig.type_key(cx, "sk_1a2b3c4d5e6f_wrong");
    rig.wait(cx, "the bad key is refused", |s| {
        s.eleven.key_error.is_some()
    });
    let why = rig.screen.read_with(cx, |s, _| s.eleven.key_error.clone());
    assert_eq!(
        why.as_deref(),
        Some("ElevenLabs does not accept the key. It was not stored.")
    );
    rig.screen
        .read_with(cx, |s, _| assert!(settings(s).unwrap().key.is_none()));

    // The right one. Its field goes, with what the owner typed.
    rig.screen.update(cx, |s, cx| s.forget_typed_key(cx));
    draw(cx);
    rig.type_key(cx, KEY);
    rig.wait(cx, "the key is stored", |s| {
        settings(s).is_some_and(|s| s.key == Some(KeyPlace::File))
    });
    assert!(cx.debug_bounds("api-key").is_none());
    rig.screen
        .read_with(cx, |s, _| assert!(s.eleven.typed().is_none()));
    assert!(
        server.requests("/v2/voices").is_empty(),
        "with the switch off, only the test of the key went out"
    );

    // On: the voices, the models and the use come, and a choice applies at once.
    press(cx, "eleven");
    rig.wait(cx, "the account loads", |s| {
        matches!(&s.eleven.voices, Load::Ready(v) if v.len() == 3)
            && matches!(&s.eleven.models, Load::Ready(m) if m.len() == 2)
            && matches!(&s.eleven.usage, Load::Ready(u) if u.used == 1200)
    });
    assert!(cx.debug_bounds("usage").is_some());
    // Ana is the first voice of the account. The voices of an agent start with the default one.
    pick(cx, "eleven-default", "down enter");
    pick(cx, "eleven-dev", "down down enter");
    pick(cx, "eleven-model", "down enter");
    rig.wait(cx, "the choices are stored", |s| {
        settings(s).is_some_and(|s| {
            s.default_voice.as_deref() == Some("v-mia")
                && s.agents.get("dev").map(String::as_str) == Some("v-mia")
                && s.model == "eleven_flash_v2"
        })
    });

    // The sample needs the voice program, which does not run here.
    assert_eq!(controls(cx, "play-eleven-dev").len(), 1);

    // Replace, then remove.
    press(cx, "key-replace");
    rig.type_key(cx, KEY);
    rig.wait(cx, "the key is replaced", |s| {
        s.eleven.typed().is_none() && !s.eleven.storing
    });
    let found = files_with(&core.dir, KEY);
    assert_eq!(found, [core.dir.join("config/agentsi/elevenlabs.key")]);
    press(cx, "key-remove");
    keys(cx, "tab tab enter");
    rig.wait(cx, "the key is gone", |s| {
        settings(s).is_some_and(|s| s.key.is_none() && !s.enabled)
    });
    assert!(files_with(&core.dir, KEY).is_empty());
}
