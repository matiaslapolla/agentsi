//! The settings of the window. The core keeps them, and this copy lets each view read and change
//! one with no wait.
//!
//! - A change applies here at once. The thread `settings` sends it to the core, in order. With no
//!   core the change fails, its section says so, and the next connection reads the settings again.
//! - The window opens with what the core answers in [`FIRST_WAIT`], else with the copy of the
//!   last run in the state folder, so it looks right before the core answers. The first run of a
//!   version with no copy reads the old files, which the core imports at that moment.
//! - A change by the CLI comes as `settings.changed`, and [`Shelf::fetch`] takes the new values.
//!
//! The layout is not in the copy: its restore needs the terminals of the core anyway.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

use agentsi_proto::settings::Values;
use agentsi_proto::settings_api::{
    SettingChange, SettingsGet, SettingsGetParams, SettingsSet, SettingsSetParams, SettingsValues,
};
use agentsi_proto::settings_toml;
use futures::channel::{mpsc, oneshot};
use futures::executor::block_on;
use futures::future::{Either, select};
use serde_json::Value;
use toml_edit::DocumentMut;

use crate::link::{CallError, Link};

/// The sections that the window reads.
const SECTIONS: [&str; 5] = ["appearance", "terminal", "alerts", "keys", LAYOUT];
pub const LAYOUT: &str = "layout";
/// How long the first window waits for the settings of the core. A core that runs answers in a
/// few milliseconds. One that moves or updates the data takes longer.
const FIRST_WAIT: Duration = Duration::from_millis(200);

/// How long a change that must be saved waits for the core.
const SAVE_WAIT: Duration = Duration::from_secs(10);

/// What the thread tells the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShelfEvent {
    /// The core changed the settings while a change of the window was on its way: read again.
    Fetch,
    /// The core refused a change. [`Doc::error`] says why.
    Failed,
}

#[derive(Default)]
struct State {
    values: Values,
    /// The changes that the core does not have yet. The first one can be on its way.
    pending: VecDeque<Vec<SettingChange>>,
    /// Why the core did not take the last change, by section. The empty name is a failed read.
    errors: BTreeMap<String, String>,
    /// The values came from the core.
    loaded: bool,
    /// The core answered, or it said that it has no data.
    ready: bool,
    waiting: Vec<oneshot::Sender<()>>,
    /// A fetch must run after the pending changes.
    fetch: bool,
    closed: bool,
    /// The core that takes the changes.
    link: Option<Arc<Link>>,
}

struct Inner {
    state: Mutex<State>,
    changed: Condvar,
    /// The copy for the next start. `None`: a bench or a test keeps none.
    copy: Option<PathBuf>,
}

#[derive(Clone)]
pub struct Shelf(Arc<Inner>);

impl gpui_kit::Global for Shelf {}

fn sections() -> SettingsGetParams {
    SettingsGetParams {
        sections: SECTIONS.map(String::from).to_vec(),
    }
}

fn section_of(key: &str) -> &str {
    key.split('.').next().unwrap_or(key)
}

impl Shelf {
    fn new(values: Values, copy: Option<PathBuf>, ready: bool) -> Shelf {
        Shelf(Arc::new(Inner {
            state: Mutex::new(State {
                values,
                ready,
                loaded: ready,
                ..State::default()
            }),
            changed: Condvar::new(),
            copy,
        }))
    }

    /// The settings of the core behind `link`. When the core does not answer in time, the values
    /// are the ones of the last run: [`Shelf::is_loaded`] is false, and a [`Shelf::fetch`] must
    /// follow.
    pub fn open(link: &Arc<Link>) -> Shelf {
        let copy = state_dir().map(|d| d.join("window.json"));
        let last = |copy: Option<PathBuf>| {
            let values = copy
                .as_deref()
                .and_then(read_copy)
                .unwrap_or_else(|| old_files(crate::layout::dir().as_deref()));
            Shelf::new(values, copy, false)
        };
        if link.is_off() {
            return last(copy);
        }
        let (tell, late) = oneshot::channel::<()>();
        std::thread::spawn(move || {
            std::thread::sleep(FIRST_WAIT);
            let _ = tell.send(());
        });
        let asked = Box::pin(link.call::<SettingsGet>(&sections()));
        match block_on(select(asked, late)) {
            Either::Left((Ok(answer), _)) => {
                let shelf = Shelf::new(answer.values, copy, true);
                shelf.write_copy();
                shelf
            }
            _ => last(copy),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn doc(&self, section: &'static str) -> Doc {
        Doc {
            section,
            store: Store::Shelf(self.clone()),
        }
    }

    #[cfg(test)]
    pub fn is_ready(&self) -> bool {
        self.lock().ready
    }

    /// False while the core has given no settings, so the layout of the owner is not known.
    pub fn is_loaded(&self) -> bool {
        self.lock().loaded
    }

    /// Ends when the core has given the settings, or has said that it cannot.
    pub fn ready(&self) -> impl Future<Output = ()> + use<> {
        let (tell, wait) = oneshot::channel();
        let mut s = self.lock();
        if !s.ready {
            s.waiting.push(tell);
        }
        drop(s);
        async move {
            let _ = wait.await;
        }
    }

    fn set_ready(s: &mut State) {
        s.ready = true;
        for w in s.waiting.drain(..) {
            let _ = w.send(());
        }
    }

    /// Reads the settings of the core and gives the sections that changed. While a change of
    /// the window is on its way it changes nothing, and [`ShelfEvent::Fetch`] comes after it.
    pub async fn fetch(&self, link: &Link) -> Vec<String> {
        {
            let mut s = self.lock();
            if !s.pending.is_empty() {
                s.fetch = true;
                return Vec::new();
            }
        }
        let answer = link.call::<SettingsGet>(&sections()).await;
        self.take(answer)
    }

    pub(crate) fn take(&self, answer: Result<SettingsValues, CallError>) -> Vec<String> {
        let mut s = self.lock();
        let values = match answer {
            Ok(a) => a.values,
            Err(e) => {
                s.errors
                    .insert(String::new(), format!("The settings were not read: {e}."));
                // With no link, the next connection reads them.
                if matches!(e, CallError::Rpc(_)) {
                    Self::set_ready(&mut s);
                }
                return Vec::new();
            }
        };
        if !s.pending.is_empty() {
            // The owner changed a setting while the core answered.
            s.fetch = true;
            Self::set_ready(&mut s);
            return Vec::new();
        }
        let changed: BTreeSet<String> = s
            .values
            .keys()
            .chain(values.keys())
            .filter(|k| s.values.get(*k) != values.get(*k))
            .map(|k| section_of(k).to_string())
            .collect();
        s.values = values;
        s.loaded = true;
        s.errors.remove("");
        Self::set_ready(&mut s);
        drop(s);
        if !changed.is_empty() {
            self.write_copy();
        }
        changed.into_iter().collect()
    }

    /// The window has another link: the next change goes there.
    pub fn use_link(&self, link: Arc<Link>) {
        self.lock().link = Some(link);
    }

    /// Starts the thread that sends the changes to the core. It sleeps while there is none.
    pub fn send_to(&self, link: Arc<Link>) -> mpsc::UnboundedReceiver<ShelfEvent> {
        let (tell, events) = mpsc::unbounded();
        self.use_link(link);
        let shelf = self.clone();
        let started = std::thread::Builder::new()
            .name("settings".into())
            .spawn(move || shelf.send_loop(&tell));
        if let Err(e) = started {
            self.lock()
                .errors
                .insert(String::new(), format!("The settings cannot be saved: {e}."));
        }
        events
    }

    fn send_loop(&self, tell: &mpsc::UnboundedSender<ShelfEvent>) {
        let mut s = self.lock();
        loop {
            let Some(changes) = s.pending.front().cloned() else {
                if s.closed {
                    return;
                }
                s = self.0.changed.wait(s).unwrap_or_else(|p| p.into_inner());
                continue;
            };
            let section = changes.first().map(|c| section_of(&c.key).to_string());
            let section = section.unwrap_or_default();
            let Some(link) = s.link.clone() else {
                return;
            };
            drop(s);
            let sent = block_on(link.call::<SettingsSet>(&SettingsSetParams { changes }));
            let failed = sent.is_err();
            s = self.lock();
            s.pending.pop_front();
            match sent {
                Ok(_) => {
                    s.errors.remove(&section);
                }
                Err(e) => {
                    let why = e.to_string();
                    let why = format!("Not saved: {}.", why.trim_end_matches('.'));
                    s.errors.insert(section, why);
                    // The window goes back to what the core has, so the same choice can be sent
                    // again.
                    s.fetch = true;
                }
            }
            let fetch = s.pending.is_empty() && std::mem::take(&mut s.fetch);
            let idle = s.pending.is_empty();
            drop(s);
            if idle {
                self.write_copy();
            }
            if failed {
                let _ = tell.unbounded_send(ShelfEvent::Failed);
            }
            if fetch {
                let _ = tell.unbounded_send(ShelfEvent::Fetch);
            }
            self.0.changed.notify_all();
            s = self.lock();
        }
    }

    /// Waits until the core has each change, at most `limit`. The quit calls it.
    pub fn close(&self, limit: Duration) {
        let mut s = self.lock();
        s.closed = true;
        self.0.changed.notify_all();
        drop(
            self.0
                .changed
                .wait_timeout_while(s, limit, |s| !s.pending.is_empty()),
        );
    }

    fn write_copy(&self) {
        let Some(path) = &self.0.copy else {
            return;
        };
        let mut values = self.lock().values.clone();
        values.retain(|k, _| section_of(k) != LAYOUT);
        // The copy only makes the next start look right, so a failed write is no error.
        let _ = crate::atomic::write(path, &Value::Object(values).to_string());
    }
}

/// `$XDG_STATE_HOME/agentsi`.
pub fn state_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))
        .map(|d| d.join("agentsi"))
}

fn read_copy(path: &Path) -> Option<Values> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

/// The old settings files, for the first window after an update. The core imports the same ones.
fn old_files(dir: Option<&Path>) -> Values {
    let mut values = Values::new();
    for section in SECTIONS.into_iter().filter(|s| *s != LAYOUT) {
        let text =
            dir.and_then(|d| std::fs::read_to_string(d.join(format!("{section}.toml"))).ok());
        values.extend(
            text.and_then(|t| settings_toml::values(section, &t).ok())
                .into_iter()
                .flatten(),
        );
    }
    values
}

#[derive(Clone)]
enum Store {
    Shelf(Shelf),
    /// A test that opens the same settings two times keeps them in a file, in the old form.
    #[cfg(test)]
    File(PathBuf),
}

/// One section of the settings.
#[derive(Clone)]
pub struct Doc {
    section: &'static str,
    store: Store,
}

impl std::fmt::Debug for Doc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Doc({})", self.section)
    }
}

impl Doc {
    /// The values of the section, by the whole key.
    pub fn values(&self) -> Values {
        match &self.store {
            Store::Shelf(shelf) => {
                let s = shelf.lock();
                let mine = s.values.iter();
                mine.filter(|(k, _)| section_of(k) == self.section)
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect()
            }
            #[cfg(test)]
            Store::File(path) => tests::read_file(self.section, path),
        }
    }

    /// The section in the form of the old file.
    pub fn read(&self) -> DocumentMut {
        settings_toml::document(self.section, &self.values())
    }

    /// Changes the section and saves what is different.
    pub fn edit(
        &self,
        f: impl FnOnce(&mut DocumentMut) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut doc = self.read();
        f(&mut doc)?;
        self.save(settings_toml::of_document(self.section, &doc))
    }

    /// [`Doc::edit`], and then waits for the core, so an error means that nothing changed. Never
    /// call it on the UI thread.
    pub fn edit_and_wait(
        &self,
        f: impl FnOnce(&mut DocumentMut) -> Result<(), String>,
    ) -> Result<(), String> {
        let before = self.values();
        self.edit(f)?;
        // A test build has a second kind of store.
        #[allow(clippy::infallible_destructuring_match)]
        let shelf = match &self.store {
            Store::Shelf(shelf) => shelf,
            #[cfg(test)]
            Store::File(_) => return Ok(()),
        };
        let (mut s, wait) = shelf
            .0
            .changed
            .wait_timeout_while(shelf.lock(), SAVE_WAIT, |s| !s.pending.is_empty())
            .unwrap_or_else(|p| p.into_inner());
        if wait.timed_out() {
            // The change is on its way, and the core can still take it.
            return Err("Not saved: the core does not answer".into());
        }
        match s.errors.get(self.section).cloned() {
            None => Ok(()),
            Some(e) => {
                s.values.retain(|k, _| section_of(k) != self.section);
                s.values.extend(before);
                Err(e.trim_end_matches('.').into())
            }
        }
    }

    /// Makes `next` the values of the section, and sends each one that is different.
    pub fn save(&self, next: Values) -> Result<(), String> {
        // A test build has a second kind of store.
        #[allow(clippy::infallible_destructuring_match)]
        let shelf = match &self.store {
            Store::Shelf(shelf) => shelf,
            #[cfg(test)]
            Store::File(path) => {
                return tests::write_file(self.section, path, &next).map_err(|e| e.to_string());
            }
        };
        let mut s = shelf.lock();
        let text = |v: Option<&Value>| v.map(Value::to_string);
        let keys: BTreeSet<String> = s
            .values
            .keys()
            .filter(|k| section_of(k) == self.section)
            .chain(next.keys())
            .cloned()
            .collect();
        let changes: Vec<SettingChange> = keys
            .into_iter()
            .filter(|k| text(s.values.get(k)) != text(next.get(k)))
            .map(|key| SettingChange {
                value: next.get(&key).cloned().unwrap_or(Value::Null),
                key,
            })
            .collect();
        if changes.is_empty() {
            return Ok(());
        }
        s.values.retain(|k, _| section_of(k) != self.section);
        s.values.extend(next);
        if !s.closed {
            s.pending.push_back(changes);
        }
        shelf.0.changed.notify_all();
        Ok(())
    }

    /// Why the core did not take the last change, or did not give the settings.
    pub fn error(&self) -> Option<String> {
        match &self.store {
            Store::Shelf(shelf) => {
                let s = shelf.lock();
                s.errors.get(self.section).or(s.errors.get("")).cloned()
            }
            #[cfg(test)]
            Store::File(_) => None,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::link::tests::pair;
    use serde_json::json;

    impl Shelf {
        pub(crate) fn empty() -> Shelf {
            Shelf::new(Values::new(), None, true)
        }
    }

    impl Doc {
        /// A section that `path` keeps, in the form of the old file.
        pub(crate) fn file(path: &Path) -> Doc {
            let stem = path.file_stem().unwrap().to_str().unwrap();
            Doc {
                section: SECTIONS
                    .into_iter()
                    .find(|s| *s == stem)
                    .unwrap_or_else(|| panic!("no section {stem}")),
                store: Store::File(path.to_path_buf()),
            }
        }

        /// Checks what `read` takes against the list of the settings that the CLI uses: each choice
        /// gives no note, and the defaults of `self`, which holds a saved default, are the same.
        pub(crate) fn agrees_with_the_catalogue(&self, read: impl Fn(&Doc) -> Option<String>) {
            use agentsi_proto::settings::{Rule, SETTINGS, default};
            let saved = self.values();
            for s in SETTINGS {
                if section_of(s.key) != self.section || s.key.ends_with('*') {
                    continue;
                }
                let of =
                    |v: Value| Shelf::new([(s.key.into(), v)].into_iter().collect(), None, true);
                if let Rule::Choice(words) = s.rule {
                    for w in words {
                        assert_eq!(read(&of(json!(w)).doc(self.section)), None, "{} {w}", s.key);
                    }
                }
                if let Some(v) = saved.get(s.key) {
                    assert_eq!(*v, default(s.key).unwrap_or(Value::Null), "{}", s.key);
                } else {
                    assert_eq!(s.default, "null", "{}: the app saves no default", s.key);
                }
            }
            for key in saved.keys() {
                assert!(agentsi_proto::settings::find(key).is_some(), "{key}");
            }
        }

        /// A section with the values of an old file.
        pub(crate) fn text(section: &'static str, text: &str) -> Doc {
            let values = settings_toml::values(section, text).unwrap();
            Shelf::new(values, None, true).doc(section)
        }
    }

    pub(super) fn read_file(section: &str, path: &Path) -> Values {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        if section != LAYOUT {
            return settings_toml::values(section, &text).unwrap();
        }
        let map: Values = serde_json::from_str(&text).unwrap_or_default();
        map.into_iter()
            .map(|(k, v)| (format!("{section}.{k}"), v))
            .collect()
    }

    pub(super) fn write_file(section: &str, path: &Path, values: &Values) -> std::io::Result<()> {
        let text = if section == LAYOUT {
            let map: Values = values
                .iter()
                .map(|(k, v)| (k[LAYOUT.len() + 1..].to_string(), v.clone()))
                .collect();
            Value::Object(map).to_string()
        } else {
            settings_toml::document(section, values).to_string()
        };
        crate::atomic::write(path, &text)
    }

    fn values(v: Value) -> Values {
        v.as_object().unwrap().clone()
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("agentsi-shelf-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn set_mute(shelf: &Shelf, on: bool) {
        shelf
            .doc("alerts")
            .edit(|d| {
                d["mute"] = toml_edit::value(on);
                Ok(())
            })
            .unwrap();
    }

    #[test]
    fn a_change_applies_at_once_goes_to_the_core_in_order_and_into_the_copy() {
        let dir = temp("order");
        let copy = dir.join("window.json");
        let (link, _events, mut core) = pair();
        let start = values(json!({"alerts.mute": false, "alerts.volume": 30, "layout.version": 4}));
        let shelf = Shelf::new(start, Some(copy.clone()), true);
        let _told = shelf.send_to(link);
        set_mute(&shelf, true);
        assert_eq!(shelf.doc("alerts").read()["mute"].as_bool(), Some(true));
        let first = core.request();
        assert_eq!(first["method"], "settings.set");
        assert_eq!(
            first["params"],
            json!({"changes": [{"key": "alerts.mute", "value": true}]}),
            "only what is different"
        );
        shelf
            .doc("alerts")
            .edit(|d| {
                d.remove("volume");
                Ok(())
            })
            .unwrap();
        core.reply(&first["id"], json!({"keys": []}));
        let second = core.request();
        assert_eq!(
            second["params"],
            json!({"changes": [{"key": "alerts.volume", "value": null}]})
        );
        core.reply(&second["id"], json!({"keys": []}));
        shelf.close(Duration::from_secs(10));
        assert_eq!(
            read_copy(&copy).unwrap(),
            values(json!({"alerts.mute": true})),
            "no layout in the copy"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_refused_change_says_why() {
        let (link, _events, mut core) = pair();
        let shelf = Shelf::new(Values::new(), None, true);
        let mut told = shelf.send_to(link);
        set_mute(&shelf, true);
        let req = core.request();
        core.send(agentsi_proto::frame::Frame::message(
            &json!({"jsonrpc": "2.0", "id": req["id"], "error": {"code": -32000, "message": "No space.", "data": {"kind": "unavailable", "hint": ""}}}).to_string(),
        ));
        use futures::StreamExt;
        assert_eq!(block_on(told.next()), Some(ShelfEvent::Failed));
        let error = shelf.doc("alerts").error().unwrap();
        assert!(error.starts_with("Not saved: No space"), "{error}");
        // The window reads the settings again, and the reason stays with its section.
        assert_eq!(block_on(told.next()), Some(ShelfEvent::Fetch));
        assert!(!shelf.take(Ok(SettingsValues::default())).is_empty());
        assert!(shelf.doc("alerts").error().is_some());
        assert!(shelf.doc("look").error().is_none());
        set_mute(&shelf, true);
        let req = core.request();
        core.reply(&req["id"], json!({"keys": ["alerts.mute"]}));
        // A caller that waits gets the reason, and its change is gone.
        let other = shelf.clone();
        let waited = std::thread::spawn(move || {
            other.doc("alerts").edit_and_wait(|d| {
                d["mute"] = toml_edit::value(false);
                Ok(())
            })
        });
        let req = core.request();
        core.send(agentsi_proto::frame::Frame::message(
            &json!({"jsonrpc": "2.0", "id": req["id"], "error": {"code": -32000, "message": "No space.", "data": {"kind": "unavailable", "hint": ""}}}).to_string(),
        ));
        assert!(waited.join().unwrap().is_err());
        assert_eq!(shelf.doc("alerts").read()["mute"].as_bool(), Some(true));
    }

    #[test]
    fn a_change_on_its_way_wins_over_an_answer_and_a_fetch_follows() {
        let (link, _events, mut core) = pair();
        let shelf = Shelf::new(values(json!({"alerts.mute": false})), None, true);
        let answer = |mute: bool| {
            Ok(SettingsValues {
                values: values(json!({"alerts.mute": mute, "appearance.theme": "dark"})),
            })
        };
        set_mute(&shelf, true);
        assert_eq!(shelf.take(answer(false)), Vec::<String>::new());
        assert_eq!(shelf.doc("alerts").read()["mute"].as_bool(), Some(true));
        let mut told = shelf.send_to(link);
        let req = core.request();
        core.reply(&req["id"], json!({"keys": []}));
        use futures::StreamExt;
        assert_eq!(block_on(told.next()), Some(ShelfEvent::Fetch));
        assert_eq!(shelf.take(answer(true)), ["appearance"]);
        assert_eq!(shelf.take(answer(true)), Vec::<String>::new());
    }

    #[test]
    fn the_first_window_of_a_new_version_takes_the_look_of_the_old_files() {
        let dir = temp("old");
        std::fs::write(dir.join("appearance.toml"), "theme = \"light\"\n").unwrap();
        std::fs::write(dir.join("keys.toml"), "[broken\n").unwrap();
        std::fs::write(dir.join("layout.json"), "{\"version\":4}").unwrap();
        assert_eq!(
            old_files(Some(&dir)),
            values(json!({"appearance.theme": "light"}))
        );
        assert!(old_files(None).is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_wait_for_the_core_ends_with_an_answer_and_not_with_a_lost_link() {
        for lost in [false, true] {
            let shelf = Shelf::new(Values::new(), None, false);
            let ready = shelf.ready();
            if lost {
                shelf.take(Err(CallError::Link("gone".into())));
                assert!(shelf.doc("alerts").error().is_some());
                assert!(!shelf.is_ready(), "the next connection reads them");
            }
            shelf.take(Ok(SettingsValues::default()));
            block_on(ready);
            block_on(shelf.ready());
            assert!(shelf.doc("alerts").error().is_none());
        }
    }
}
