//! The terminal panel: one pane of the dock, attached to one terminal of the core.
//!
//! The panel attaches with `terminal.attach`, feeds the stream into a
//! `TerminalPane` and returns a CREDIT for each DATA frame. The pane's input,
//! replies, size and focus go back as frames on the same channel. The header shows
//! the program state, the attention marker and the voice switch.
//!
//! The panel holds the core of its terminal's host. A stream of an SSH host ends when the
//! link breaks. The panel then keeps its last screen and says so in the header. When the
//! host answers again, the panel attaches again: the terminal may have outlived the link.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

use agentsi_proto::ErrorKind;
use agentsi_proto::events::ProgramState;
use agentsi_proto::frame::{Frame, Kind};
use agentsi_proto::terminal_api::{CloseReason, Kill, TerminalId};
use agentsi_proto::voice_api::{
    Converse, ConverseAction, ConverseParams, FocusReport, FocusReportParams, Mode, ModeParams,
};
use agentsi_term_view::{Link as PaneLink, PaneEvent, PaneOptions, PaneOutput, TerminalPane};
use agentsi_ui::bench::Bench;
use agentsi_ui::components::{ChangesDot, StateMark, StatusDot, Switch, state_icon, status_tag};
use agentsi_ui::style::{self, StyleExt as _, TipExt as _};
use agentsi_ui::tokens::WorkState;
use agentsi_ui::tokens::label::Hue;
use agentsi_ui::tokens::{Status, control, line, radius, size, space, surface, text, weight};
use futures::StreamExt;
use gpui_kit::component::dock::{BasePanel, Panel, PanelEvent, PanelState};
use gpui_kit::component::{Icon, IconName};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::alerts::{AlertTarget, Alerts, Name};
use crate::git_marks::{self, MarkChanged, Source};
use crate::layout::{TERMINAL_PANEL, terminal_info};
use crate::link::{CallError, Link, StreamItem};
use crate::look::LookGlobal;
use crate::model::{CoreEvent, CoreState, DEVICE_OFF, HostState, Term};
use crate::palette::{Closed, ClosedTab};

fn resize_of(item: &StreamItem) -> Option<(u16, u16)> {
    match item {
        StreamItem::Resize(cols, rows) => Some((*cols, *rows)),
        _ => None,
    }
}

/// With this variable set, each panel writes the time of each feed and of the frame after it
/// to stderr, from the call of `terminal.attach`. It measures the cost of the first paint.
const TRACE_ATTACH: &str = "AGENTSI_TRACE_ATTACH";

fn trace_feed(id: &str, started: Instant, bytes: usize, cx: &mut AsyncWindowContext) {
    let fed = started.elapsed();
    let id = id.to_string();
    let _ = cx.update(|window, _| {
        window.on_next_frame(move |_, _| {
            eprintln!(
                "attach {id}: fed {bytes} bytes at {:.1} ms, next frame at {:.1} ms",
                fed.as_secs_f64() * 1000.,
                started.elapsed().as_secs_f64() * 1000.
            );
        });
    });
}

/// True while the app quits: then a panel that leaves the dock keeps its terminal.
pub static QUITTING: AtomicBool = AtomicBool::new(false);

/// The order of use of the panels, across all hosts.
static LAST_USE: AtomicU64 = AtomicU64::new(0);

/// The work state of a program state.
pub fn work_state_of(t: Option<&Term>) -> WorkState {
    match t {
        None => WorkState::Off,
        Some(t) if !t.running => WorkState::Off,
        Some(t) if t.attention().is_some() => WorkState::Blocked,
        Some(t) => match t.state {
            Some(ProgramState::Working) => WorkState::Working,
            Some(ProgramState::Done) => WorkState::Done,
            Some(ProgramState::Blocked) => WorkState::Blocked,
            Some(ProgramState::Error) => WorkState::Failed,
            Some(ProgramState::Idle) | None => WorkState::Off,
        },
    }
}

/// The status color of a program state.
pub fn status_of(t: Option<&Term>) -> Status {
    work_state_of(t).status()
}

/// The state that makes a pane glow: only a program that asks for the owner.
pub fn glow_of(t: Option<&Term>) -> Option<WorkState> {
    t.and_then(Term::attention).map(|_| WorkState::Blocked)
}

/// The glow of pane `id` and the id of its alert: the state with the lowest rank of the
/// program (id 0) and of the alert that the owner did not open. A new alert has a new id, so
/// its glow pulses again.
pub fn glow_with_alert(
    t: Option<&Term>,
    host: Option<&str>,
    id: &str,
    cx: &App,
) -> Option<(WorkState, u64)> {
    let alert = Alerts::try_get(cx).and_then(|c| c.read(cx).glow_id(&pane_target(host, id)));
    [alert, glow_of(t).map(|s| (s, 0))]
        .into_iter()
        .flatten()
        .min_by_key(|(s, _)| s.rank())
}

pub fn pane_target(host: Option<&str>, id: &str) -> AlertTarget {
    AlertTarget::Pane {
        host: host.map(str::to_string),
        id: id.to_string(),
    }
}

/// What the tab and the header of a pane show: the label of the owner, else the program title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub title: String,
    /// The program title that a label replaced.
    pub tooltip: Option<String>,
    /// The color of the pane, else the color of its product.
    pub hue: Option<Hue>,
}

/// Names terminal `id` of `core` for the tab, the header and the tree.
pub fn shown(core: &CoreState, id: &str, cx: &App) -> Shown {
    let term = core.terminals.get(id);
    let program = term
        .map(|t| t.title.clone())
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| id.to_string());
    let host = core.remote.as_deref();
    let product = term.and_then(|t| t.product.clone());
    let (label, pane_hue, product_hue) = LookGlobal::with(cx, |look| {
        let pane = look.pane(host, id);
        let product = product.map(|p| look.product(host, &p).hue);
        (pane.label, pane.hue, product.flatten())
    })
    .unwrap_or((None, None, None));
    match label {
        Some(label) => Shown {
            title: label,
            tooltip: Some(program),
            hue: pane_hue.or(product_hue),
        },
        None => Shown {
            title: program,
            tooltip: None,
            hue: pane_hue.or(product_hue),
        },
    }
}

/// The 3 px bar of a color at the start of a tab title.
pub fn tab_bar(hue: Hue, selector: String) -> impl IntoElement {
    div()
        .debug_selector(|| selector)
        .flex_none()
        .w(control::COLOR_BAR)
        .h(control::icon_sm())
        .rounded(radius::FULL)
        .bg(hue.color())
}

/// The attention bench: the time when the bench asked for a `blocked` state.
/// The pane marker and the product marker record their paint. The sample is the time
/// to the later of the two, or to the pane marker for a terminal with no product.
#[derive(Clone, Default)]
pub struct AttentionProbe(Rc<RefCell<Probe>>);

#[derive(Default)]
struct Probe {
    armed: Option<(Instant, Bench)>,
    with_product: bool,
    pane: bool,
    product: bool,
}

/// A marker that the attention bench times.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Marker {
    Pane,
    Product,
}

impl AttentionProbe {
    pub fn arm(&self, at: Instant, bench: Bench, with_product: bool) {
        *self.0.borrow_mut() = Probe {
            armed: Some((at, bench)),
            with_product,
            pane: false,
            product: false,
        };
    }

    pub fn painted(&self, marker: Marker) {
        let mut p = self.0.borrow_mut();
        if p.armed.is_none() {
            return;
        }
        match marker {
            Marker::Pane => p.pane = true,
            Marker::Product => p.product = true,
        }
        if p.pane
            && (p.product || !p.with_product)
            && let Some((at, bench)) = p.armed.take()
        {
            bench.record_latency(at.elapsed().as_secs_f64() * 1000.);
        }
    }

    /// An element that tells the probe that `marker` painted.
    pub fn element(&self, marker: Marker) -> impl IntoElement + use<> {
        let probe = self.clone();
        canvas(|_, _, _| (), move |_, _, _, _| probe.painted(marker)).size_0()
    }
}

enum Stream {
    /// `terminal.attach` has not answered yet.
    Attaching,
    /// A channel belongs to one link: the panel never sends it on the next link of its host.
    Open(u32, Arc<Link>),
    /// The stream ended. The header shows the reason.
    Closed,
    /// The link of an SSH host broke. The panel attaches again when the host answers.
    Lost,
}

pub struct TerminalPanel {
    pub id: String,
    core: Entity<CoreState>,
    pane: Entity<TerminalPane>,
    stream: Stream,
    /// The last size of the pane, sent again after the attach.
    size: Option<(u16, u16)>,
    focused: bool,
    /// When this panel last took the focus, or 0. The palette takes the focus while it is
    /// open, and its actions act on the panel with the highest number.
    pub last_use: u64,
    /// True while the dock displays this tab. A hidden pane takes no keys.
    pub shown: bool,
    /// The tab moves to another space: its removal lets the terminal go and does not end it.
    kept: bool,
    header: Entity<PaneHeader>,
    _subscriptions: Vec<Subscription>,
    _stream: Option<Task<()>>,
}

impl TerminalPanel {
    pub fn new(
        id: String,
        core: Entity<CoreState>,
        bench: Option<Bench>,
        probe: Option<AttentionProbe>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let scrollback_bytes = crate::terminal_settings::scrollback_bytes(cx);
        let pane = cx.new(|cx| {
            TerminalPane::new(
                PaneOptions {
                    scrollback_bytes,
                    bench,
                },
                window,
                cx,
            )
        });
        let subscriptions = vec![
            cx.subscribe_in(&pane, window, |this, _, event, window, cx| {
                this.on_pane(event, window, cx)
            }),
            cx.subscribe_in(&core, window, |this, _, event: &CoreEvent, window, cx| {
                if *event == CoreEvent::Up && matches!(this.stream, Stream::Lost) {
                    this.attach(window, cx);
                    this.read_voice(cx);
                }
            }),
        ];
        let mut subscriptions = subscriptions;
        if let Some(center) = Alerts::try_get(cx) {
            subscriptions.push(cx.observe(&center, |_, _, cx| cx.notify()));
        }
        if let Some(git) = core.read(cx).git.clone() {
            subscriptions.push(cx.subscribe(&git, |this, _, e: &MarkChanged, cx| {
                let cwd = this.core.read(cx).terminals.get(&this.id).map(|t| &t.cwd);
                if matches!(&e.0, Source::Folder(f) if Some(f) == cwd) {
                    cx.notify();
                }
            }));
        }
        let header = cx.new(|cx| PaneHeader::new(id.clone(), core.clone(), probe, cx));
        let mut panel = TerminalPanel {
            id,
            core,
            pane,
            stream: Stream::Attaching,
            size: None,
            focused: false,
            last_use: 0,
            shown: false,
            kept: false,
            header,
            _subscriptions: subscriptions,
            _stream: None,
        };
        panel.attach(window, cx);
        panel.read_voice(cx);
        panel
    }

    /// This panel shows terminal `id` of `host`.
    pub fn is(&self, host: Option<&str>, id: &str, cx: &App) -> bool {
        self.id == id && self.core.read(cx).remote.as_deref() == host
    }

    pub fn core(&self) -> &Entity<CoreState> {
        &self.core
    }

    /// The next removal of this tab keeps the terminal: a new tab attaches to it.
    pub fn keep_terminal(&mut self) {
        self.kept = true;
    }

    /// The SSH host of this terminal, or `None` for this device.
    pub fn host(&self, cx: &App) -> Option<String> {
        self.core.read(cx).remote.clone()
    }

    /// A program runs in the terminal: closing the tab stops it.
    pub fn running(&self, cx: &App) -> bool {
        self.core
            .read(cx)
            .terminals
            .get(&self.id)
            .is_some_and(|t| t.running)
    }

    /// The link under the pointer in the pane, for its context menu.
    pub fn link_at_pointer(&self, cx: &App) -> Option<PaneLink> {
        self.pane.read(cx).link_at_pointer()
    }

    /// A URL goes to the system browser. A path goes to the shell, which opens it in `$EDITOR`.
    pub fn open_link(&self, link: PaneLink, cx: &mut App) {
        match link {
            PaneLink::Url(url) => cx.open_url(&url),
            PaneLink::Path { path, line, .. } => crate::nav::Edits::send(
                cx,
                crate::nav::EditRequest {
                    host: self.host(cx),
                    pane: self.id.clone(),
                    path,
                    line,
                },
            ),
        }
    }

    fn attach(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let link = self.core.read(cx).link.clone();
        self.stream = Stream::Attaching;
        self.header.update(cx, |h, cx| {
            h.closed = None;
            h.lost = false;
            cx.notify();
        });
        let started = Instant::now();
        let opened = link.attach(&self.id);
        let pane = self.pane.clone();
        let trace = std::env::var_os(TRACE_ATTACH)
            .is_some()
            .then(|| self.id.clone());
        self._stream = Some(cx.spawn_in(window, async move |this, cx| {
            let (channel, mut stream) = match opened.await {
                Ok(s) => s,
                Err(e) => {
                    let _ =
                        this.update_in(cx, |p, window, cx| p.attach_failed(e, &link, window, cx));
                    return;
                }
            };
            let open = link.clone();
            let _ = this.update(cx, |p, cx| {
                p.stream = Stream::Open(channel, open);
                if let Some((cols, rows)) = p.size {
                    link.send(&Frame::resize(channel, cols, rows));
                }
                if p.focused {
                    link.send(&Frame::focus(channel, true));
                }
                cx.notify();
            });
            // The core sends the size of its screen before the bytes at that size, for
            // example before a first paint. The pane takes it with the next feed.
            let mut source = None;
            while let Some(item) = stream.next().await {
                match item {
                    StreamItem::Data(at, mut bytes) => {
                        // Join the frames that already wait into one feed, as the pane wants.
                        let mut pending = None;
                        while let Ok(next) = stream.try_recv() {
                            match next {
                                StreamItem::Data(_, more) => bytes.extend(more),
                                other => {
                                    pending = Some(other);
                                    break;
                                }
                            }
                        }
                        let n = bytes.len();
                        pane.update(cx, |p, cx| {
                            if let Some((cols, rows)) = source.take() {
                                p.source_size(cols, rows);
                            }
                            p.feed(&bytes, at, cx)
                        });
                        link.send(&Frame::credit(channel, n as u32));
                        if let Some(id) = &trace {
                            trace_feed(id, started, n, cx);
                        }
                        source = pending.as_ref().and_then(resize_of).or(source);
                        if let Some(item) = pending
                            && !this
                                .update(cx, |p, cx| p.on_stream(item, cx))
                                .unwrap_or(false)
                        {
                            return;
                        }
                    }
                    other => {
                        source = resize_of(&other).or(source);
                        if !this
                            .update(cx, |p, cx| p.on_stream(other, cx))
                            .unwrap_or(false)
                        {
                            return;
                        }
                    }
                }
            }
        }));
    }

    /// A RESIZE or a CLOSE of the stream. Returns false when the stream ended.
    /// The stream loop keeps the size of a RESIZE for the next feed. The pane sends its own size
    /// after the attach, and the core then sends the bytes at that size.
    fn on_stream(&mut self, item: StreamItem, cx: &mut Context<Self>) -> bool {
        match item {
            StreamItem::Data(..) | StreamItem::Resize(..) => true,
            StreamItem::Close(reason) => {
                let why: String = match reason {
                    Some(CloseReason::Exit { code: Some(c) }) => format!("exited with code {c}"),
                    Some(CloseReason::Exit { code: None }) => "stopped by a signal".into(),
                    None if self.core.read(cx).remote.is_some() => {
                        self.set_lost(cx);
                        return false;
                    }
                    None => "the core is gone".into(),
                };
                self.set_closed(why, cx);
                false
            }
        }
    }

    /// The attach on `link` failed. On a host, a broken link waits for the host, unless the
    /// host came back while this attach ran: then no other event follows. A terminal that
    /// the core no longer knows has ended.
    fn attach_failed(
        &mut self,
        e: CallError,
        link: &Arc<Link>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match e {
            CallError::Link(_) if self.core.read(cx).remote.is_some() => {
                let core = self.core.read(cx);
                let newer = core.host == HostState::Up && !Arc::ptr_eq(&core.link, link);
                if newer {
                    self.attach(window, cx);
                } else {
                    self.set_lost(cx);
                }
            }
            CallError::Rpc(e)
                if e.kind() == ErrorKind::NotFound && self.core.read(cx).remote.is_some() =>
            {
                self.set_closed("the terminal ended".into(), cx)
            }
            e => self.set_closed(format!("no attach: {e}"), cx),
        }
    }

    /// The link of the host broke. The header follows the state of the host.
    fn set_lost(&mut self, cx: &mut Context<Self>) {
        self.stream = Stream::Lost;
        self.header.update(cx, |h, cx| {
            h.lost = true;
            cx.notify();
        });
    }

    fn set_closed(&mut self, why: String, cx: &mut Context<Self>) {
        self.stream = Stream::Closed;
        self.header.update(cx, |h, cx| {
            h.closed = Some(why);
            cx.notify();
        });
    }

    /// The open channel, with the link that it belongs to.
    fn channel(&self) -> Option<(u32, Arc<Link>)> {
        match &self.stream {
            Stream::Open(c, link) => Some((*c, link.clone())),
            _ => None,
        }
    }

    fn on_pane(&mut self, event: &PaneEvent, window: &mut Window, cx: &mut Context<Self>) {
        let channel = self.channel();
        match event {
            PaneEvent::Output(PaneOutput::Input(b)) => {
                if let Some((c, link)) = channel {
                    link.send(&Frame::new(c, Kind::DATA, b.clone()));
                }
            }
            PaneEvent::Output(PaneOutput::Auto(b)) => {
                if let Some((c, link)) = channel {
                    link.send(&Frame::new(c, Kind::AUTO, b.clone()));
                }
            }
            PaneEvent::Output(PaneOutput::Resize { cols, rows }) => {
                self.size = Some((*cols, *rows));
                if let Some((c, link)) = channel {
                    link.send(&Frame::resize(c, *cols, *rows));
                }
            }
            PaneEvent::Output(PaneOutput::Focus(f)) => {
                self.focused = *f;
                if let Some((c, link)) = channel {
                    link.send(&Frame::focus(c, *f));
                }
                self.report_focus(*f, window, cx);
            }
            PaneEvent::Bell => self.bell(cx),
            PaneEvent::OpenLink(link) => self.open_link(link.clone(), cx),
            PaneEvent::ContextMenu(at) => {
                let target = crate::menus::Target::Pane(crate::shell::PaneRef {
                    host: self.host(cx),
                    id: self.id.clone(),
                });
                crate::menus::request(cx, target, *at);
            }
            PaneEvent::Title(_) => {}
        }
    }

    /// Event 21: a bell in the terminal is an alert. The focused pane of an active window
    /// is in view, so its glow would end at once: the alert still reaches the log.
    fn bell(&mut self, cx: &mut Context<Self>) {
        let Some(center) = Alerts::try_get(cx) else {
            return;
        };
        let core = self.core.read(cx);
        let term = core.terminals.get(&self.id);
        let name = Name {
            title: term.map(|t| t.title.clone()).unwrap_or_default(),
            product: term.and_then(|t| t.product.clone()),
        };
        let host = core.remote.clone();
        let id = self.id.clone();
        center.update(cx, |c, cx| {
            c.bell(host.as_deref(), &id, &|_| name.clone(), cx)
        });
    }

    /// The state that makes this pane glow: a program that asks for the owner, or the state of
    /// an alert that the owner did not open.
    fn glow(&self, cx: &App) -> Option<(WorkState, u64)> {
        let core = self.core.read(cx);
        glow_with_alert(
            core.terminals.get(&self.id),
            core.remote.as_deref(),
            &self.id,
            cx,
        )
    }

    /// `focus.report`: dictated text goes to the focused pane. A window that loses
    /// the focus keeps its target, so the owner can dictate from another window.
    fn report_focus(&mut self, focused: bool, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.id.clone();
        let core = self.core.clone();
        if focused {
            self.last_use = LAST_USE.fetch_add(1, Ordering::Relaxed) + 1;
            if let Some(center) = Alerts::try_get(cx) {
                let host = self.core.read(cx).remote.clone();
                let id = self.id.clone();
                center.update(cx, |c, cx| c.focused(host.as_deref(), &id, cx));
            }
            core.update(cx, |s, _| s.focused = Some(id.clone()));
            let call = core
                .read(cx)
                .link
                .call::<FocusReport>(&FocusReportParams { terminal: Some(id) });
            cx.background_spawn(async move {
                let _ = call.await;
            })
            .detach();
            return;
        }
        if !window.is_window_active() {
            return;
        }
        // Another pane can take the focus in the same frame: report none only if none did.
        cx.spawn_in(window, async move |_, cx| {
            let _ = cx.update(|_, cx| {
                let still = core.read(cx).focused.as_deref() == Some(id.as_str());
                if still {
                    core.update(cx, |s, _| s.focused = None);
                    let call = core
                        .read(cx)
                        .link
                        .call::<FocusReport>(&FocusReportParams::default());
                    cx.background_spawn(async move {
                        let _ = call.await;
                    })
                    .detach();
                }
            });
        })
        .detach();
    }

    fn read_voice(&self, cx: &mut Context<Self>) {
        self.voice(None, cx);
    }

    pub fn toggle_voice(&self, cx: &mut Context<Self>) {
        let on = self
            .core
            .read(cx)
            .terminals
            .get(&self.id)
            .is_some_and(|t| t.voice);
        self.voice(Some(!on), cx);
    }

    /// Starts conversation mode with this pane, or stops it (`voice.converse` toggle). The
    /// core turns voice mode of the pane on with the mode and puts it back at the stop, so the
    /// switch of the header reads the state again when the call ends.
    pub fn talk(&self, cx: &mut Context<Self>) {
        let call = self.core.read(cx).link.call::<Converse>(&ConverseParams {
            action: ConverseAction::Toggle,
            terminal: Some(self.id.clone()),
        });
        let (core, id) = (self.core.clone(), self.id.clone());
        cx.spawn(async move |_, cx| {
            if let Err(e) = call.await {
                eprintln!("agentsi-app: conversation mode: {e}");
            }
            cx.update(|cx| voice_mode(&core, &id, None, cx));
        })
        .detach();
    }

    /// Calls `voice.mode`, and shows the state from its reply.
    pub fn voice(&self, on: Option<bool>, cx: &mut Context<Self>) {
        voice_mode(&self.core, &self.id, on, cx);
    }
}

/// `voice.mode {terminal, on}`. The state of the reply goes into `CoreState`.
pub fn voice_mode(core: &Entity<CoreState>, id: &str, on: Option<bool>, cx: &mut App) {
    let call = core.read(cx).link.call::<Mode>(&ModeParams {
        terminal: id.to_string(),
        on,
    });
    let core = core.clone();
    cx.spawn(async move |cx| {
        if let Ok(r) = call.await {
            core.update(cx, |s, cx| {
                if let Some(t) = s.terminals.get_mut(&r.terminal)
                    && t.voice != r.on
                {
                    t.voice = r.on;
                    cx.notify();
                }
            });
        }
    })
    .detach();
}

/// The header of a terminal panel, in its own cached view: a frame of the pane
/// does not draw it again.
pub struct PaneHeader {
    id: String,
    core: Entity<CoreState>,
    /// Why the stream ended, once it ended.
    closed: Option<String>,
    /// The link of the host broke. The state of the host gives the word, and the link can
    /// break before the host thread reports it.
    lost: bool,
    probe: Option<AttentionProbe>,
    _observe: Subscription,
}

impl PaneHeader {
    fn new(
        id: String,
        core: Entity<CoreState>,
        probe: Option<AttentionProbe>,
        cx: &mut Context<Self>,
    ) -> Self {
        PaneHeader {
            _observe: cx.observe(&core, |_, _, cx| cx.notify()),
            id,
            core,
            closed: None,
            lost: false,
            probe,
        }
    }
}

impl PaneHeader {
    /// The tag of a stream that ended.
    fn shown_state(&self, host: &HostState) -> Option<String> {
        match (host, self.lost) {
            (HostState::Connecting, true) => Some(HostState::Connecting.word().to_string()),
            (_, true) => Some(DEVICE_OFF.to_string()),
            (_, false) => self.closed.clone(),
        }
    }
}

impl Render for PaneHeader {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let core = self.core.read(cx);
        let term = core.terminals.get(&self.id);
        let shown = shown(core, &self.id, cx);
        let (title, hue) = (shown.title, shown.hue);
        let product = term
            .and_then(|t| t.product.clone())
            .and_then(|p| core.product(&p).map(|p| p.name.clone()).or(Some(p)));
        let place = match (product, &core.remote) {
            (Some(p), Some(host)) => Some(format!("{p} · {host}")),
            (None, Some(host)) => Some(host.clone()),
            (p, None) => p,
        };
        let attention = term.and_then(Term::attention);
        let voice = term.is_some_and(|t| t.voice);
        let closed = self.shown_state(&core.host);
        let probe = self.probe.clone();
        div()
            .size_full()
            .flex()
            .flex_none()
            .items_center()
            .gap(space(2))
            .h(control::height_md())
            .pad_x(space(2))
            .bg(surface::panel())
            .border_b_1()
            .border_color(line::border())
            .text_size(size::sm())
            .when_some(hue, |el, h| {
                el.child(tab_bar(h, format!("header-color:{}", self.id)))
            })
            .child(StatusDot(status_of(term)))
            .child(
                div()
                    .id(SharedString::from(format!("header-title:{}", self.id)))
                    .debug_selector(|| "header-title".into())
                    .shrink_text()
                    .text_color(text::primary())
                    .font_weight(weight::MEDIUM)
                    .full_text(title.clone())
                    .child(title),
            )
            .when_some(place, |el, p| {
                el.child(
                    div()
                        .id(SharedString::from(format!("header-place:{}", self.id)))
                        .debug_selector(|| "header-place".into())
                        .max_w(control::TRAILING_MAX)
                        .shrink_text()
                        .text_color(text::tertiary())
                        .full_text(p.clone())
                        .child(p),
                )
            })
            .child(div().flex_1())
            .when_some(closed, |el, why| {
                el.child(
                    div()
                        .id(SharedString::from(format!("header-closed:{}", self.id)))
                        .debug_selector(|| "header-closed".into())
                        .flex()
                        .min_w_0()
                        .full_text(why.clone())
                        .child(status_tag(why, Status::Off)),
                )
            })
            .when_some(attention, |el, msg| {
                el.child(
                    div()
                        .id(SharedString::from(format!("header-attention:{}", self.id)))
                        .debug_selector(|| "header-attention".into())
                        .flex()
                        .min_w_0()
                        .full_text(msg.clone())
                        .child(StateMark::new(WorkState::Blocked).reason(msg)),
                )
                .when_some(probe, |el, probe| el.child(probe.element(Marker::Pane)))
            })
            .child(
                div()
                    .debug_selector(|| "header-voice".into())
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(space(2))
                    .child(
                        Switch::new(ElementId::Name(format!("voice-{}", self.id).into()))
                            .checked(voice)
                            .accessibility_label("Voice mode")
                            .on_click(cx.listener(|this, on: &bool, _, cx| {
                                voice_mode(&this.core, &this.id, Some(*on), cx)
                            })),
                    )
                    .child(div().text_color(text::secondary()).child(if voice {
                        "Voice on"
                    } else {
                        "Voice off"
                    })),
            )
    }
}

impl EventEmitter<PanelEvent> for TerminalPanel {}

impl Focusable for TerminalPanel {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.pane.focus_handle(cx)
    }
}

impl BasePanel for TerminalPanel {
    fn panel_name(&self) -> &'static str {
        TERMINAL_PANEL
    }

    fn zoomable(&self, _: &App) -> bool {
        true
    }

    /// The pane of the displayed tab takes the keys, also after a restore.
    fn set_active(&mut self, active: bool, window: &mut Window, cx: &mut Context<Self>) {
        let active = active && !crate::tabs::hidden(cx.entity_id(), cx);
        self.shown = active;
        if active {
            window.focus(&self.pane.focus_handle(cx), cx);
        }
    }

    /// The owner closed the tab: the terminal ends too. A quit keeps it.
    fn on_removed(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let link = self.core.read(cx).link.clone();
        if let Some((c, open)) = self.channel() {
            open.send(&Frame::close(c, ""));
        }
        self.stream = Stream::Closed;
        if QUITTING.load(Ordering::Relaxed) || self.kept {
            return;
        }
        let id = self.id.clone();
        let closed = self
            .core
            .read(cx)
            .terminals
            .get(&id)
            .map(|t| ClosedTab::Terminal {
                host: self.core.read(cx).remote.clone(),
                product: t.product.clone(),
                argv: t.argv.clone(),
                cwd: t.cwd.clone(),
            });
        if let Some(tab) = closed {
            Closed::push(cx, tab);
        }
        let was_focused = self.core.update(cx, |s, cx| {
            s.close(&id);
            cx.notify();
            let was = s.focused.as_deref() == Some(id.as_str());
            if was {
                s.focused = None;
            }
            was
        });
        // The pane goes away with no Focus(false): report the end of its focus here.
        if was_focused {
            drop(link.call::<FocusReport>(&FocusReportParams::default()));
        }
        drop(link.call::<Kill>(&TerminalId { id }));
    }

    fn dump(&self, cx: &App) -> PanelState {
        PanelState {
            info: terminal_info(&self.id, self.core.read(cx).remote.as_deref()),
            ..PanelState::new(TERMINAL_PANEL)
        }
    }
}

impl TerminalPanel {
    /// What the tab shows while it is pinned: the terminal icon and the state of the program,
    /// with the title as the tooltip.
    pub fn mark(&self, cx: &App) -> AnyElement {
        let core = self.core.read(cx);
        let term = core.terminals.get(&self.id);
        let git = git_marks::of_terminal(core, &self.id, cx);
        let dirty = git.is_some_and(|g| g.changed > 0);
        let title = tooltip_lines([
            Some(shown(core, &self.id, cx).title),
            git.map(git_marks::tooltip),
        ]);
        let glow = glow_with_alert(term, core.remote.as_deref(), &self.id, cx);
        let glow_key = format!("tab-glow:{}:{}", self.id, glow.map_or(0, |g| g.1));
        div()
            .id(SharedString::from(format!(
                "tab-mark:{}:{}",
                core.remote.as_deref().unwrap_or_default(),
                self.id
            )))
            .flex()
            .items_center()
            .gap(space(1))
            .glow(glow_key, glow.map(|g| g.0))
            .child(
                Icon::new(IconName::SquareTerminal)
                    .flex_none()
                    .size(control::icon_sm())
                    .text_color(Hsla::from(text::secondary())),
            )
            .child(StatusDot(status_of(term)))
            .when(dirty, |el| el.child(changes_dot(&self.id)))
            .when_some(title, |el, title| {
                el.tooltip(move |window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(title.clone()).build(window, cx)
                })
            })
            .into_any_element()
    }
}

/// The tree of the terminal folder has changes.
fn changes_dot(id: &str) -> impl IntoElement {
    let selector = format!("tab-git-dot:{id}");
    div().debug_selector(move || selector).child(ChangesDot)
}

/// The lines that are there, one under the other, or `None` with no line.
fn tooltip_lines<const N: usize>(lines: [Option<String>; N]) -> Option<String> {
    let lines: Vec<String> = lines.into_iter().flatten().collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

impl Panel for TerminalPanel {
    fn title(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let core = self.core.read(cx);
        let term = core.terminals.get(&self.id);
        let shown = shown(core, &self.id, cx);
        // The same title on two hosts must not read as one terminal.
        let title = match &core.remote {
            Some(host) => format!("{host} · {}", shown.title),
            None => shown.title,
        };
        let work = work_state_of(term);
        let git = git_marks::of_terminal(core, &self.id, cx);
        let dirty = git.is_some_and(|g| g.changed > 0);
        let tooltip = tooltip_lines([shown.tooltip, git.map(git_marks::tooltip)])
            .or_else(|| Some(title.clone()));
        let glow = glow_with_alert(term, core.remote.as_deref(), &self.id, cx);
        let glow_key = format!("tab-glow:{}:{}", self.id, glow.map_or(0, |g| g.1));
        div()
            .flex()
            .items_center()
            .gap(space(2))
            .min_w_0()
            .glow(glow_key, glow.map(|g| g.0))
            .when_some(shown.hue, |el, h| {
                el.child(tab_bar(h, format!("tab-color:{}", self.id)))
            })
            .child(StatusDot(status_of(term)))
            .when_some(
                matches!(work, WorkState::Blocked | WorkState::Failed)
                    .then(|| state_icon(work))
                    .flatten(),
                |el, icon| {
                    el.child(
                        Icon::new(icon)
                            .flex_none()
                            .size(control::icon_sm())
                            .text_color(Hsla::from(work.color())),
                    )
                },
            )
            .child(
                div()
                    .id(SharedString::from(format!("tab-title:{}", self.id)))
                    .shrink_text()
                    .when_some(tooltip, |el, tooltip| {
                        el.tooltip(move |window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(tooltip.clone())
                                .build(window, cx)
                        })
                    })
                    .child(title),
            )
            .when(dirty, |el| el.child(changes_dot(&self.id)))
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Render for TerminalPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let glow = self.glow(cx);
        let host = self.core.read(cx).remote.clone();
        let (fade, listening) = match Alerts::try_get(cx) {
            Some(c) => {
                let c = c.read(cx);
                (
                    c.fade(&pane_target(host.as_deref(), &self.id)),
                    c.is_listening(host.as_deref(), &self.id),
                )
            }
            None => (None, false),
        };
        let key = glow.map_or(0, |g| g.1);
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(surface::base())
            .glow(format!("pane-glow:{}:{key}", self.id), glow.map(|g| g.0))
            .child(
                self.header.clone().cached(
                    StyleRefinement::default()
                        .w_full()
                        .h(control::height_md())
                        .flex_none(),
                ),
            )
            .child(div().flex_1().min_h_0().child(self.pane.clone()))
            .when_some(fade, |el, (state, alert)| {
                el.child(style::tint_fade(
                    format!("pane-tint:{}:{alert}", self.id),
                    state,
                ))
            })
            .when(listening, |el| {
                el.child(style::edge(
                    format!("pane-listen:{}", self.id),
                    WorkState::Listening,
                ))
            })
    }
}

/// The path of a link as an absolute path: an absolute path stays, `~/` is the home folder and
/// any other path is in `cwd`. `None` when the folder it needs is not known.
pub fn resolve_path(path: &str, cwd: &str, home: Option<&str>) -> Option<String> {
    if path.starts_with('/') {
        return Some(path.to_string());
    }
    if let Some(rest) = path.strip_prefix("~/") {
        return home.map(|h| format!("{}/{rest}", h.trim_end_matches('/')));
    }
    if cwd.is_empty() {
        return None;
    }
    let rest = path.strip_prefix("./").unwrap_or(path);
    Some(format!("{}/{rest}", cwd.trim_end_matches('/')))
}

/// The program of a new terminal that opens `path` at `line` in the editor: `editor` (the
/// `$EDITOR` of this device) for a pane of this device, the `$EDITOR` of the host (else `vi`)
/// for a pane of a host. `None` for a pane of this device with no editor.
///
/// The editor is a value, not code: `sh` splits it into words, so `code -w` works, and runs it.
pub fn editor_argv(
    path: &str,
    line: u32,
    remote: bool,
    editor: Option<&str>,
) -> Option<Vec<String>> {
    let mut argv: Vec<String> = vec!["/bin/sh".into(), "-c".into()];
    if remote {
        argv.extend(["exec ${EDITOR:-vi} \"$@\"".into(), "sh".into()]);
    } else {
        let editor = editor.filter(|e| !e.trim().is_empty())?;
        argv.extend([
            "e=$1; shift; exec $e \"$@\"".into(),
            "sh".into(),
            editor.into(),
        ]);
    }
    // A path that starts with `-` would read as an option of the editor.
    let path = if path.starts_with('-') {
        format!("./{path}")
    } else {
        path.to_string()
    };
    argv.extend([format!("+{line}"), path]);
    Some(argv)
}

/// `file://` and the path, with each byte outside the unreserved set and `/` in `%XX` form.
pub fn file_url(path: &str) -> String {
    let mut url = String::from("file://");
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.' | b'~') {
            url.push(b as char);
        } else {
            url.push_str(&format!("%{b:02X}"));
        }
    }
    url
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;
    use std::sync::Arc;

    use gpui::TestAppContext;
    use gpui_kit::{AppContext as _, Entity};

    use super::{Stream, TerminalPanel};
    use crate::link::Link;
    use crate::model::two_cores::methods;
    use crate::model::{CoreEvent, CoreState, HostState};

    /// A new link of the host, and the socket of its core.
    fn host_link() -> (Arc<Link>, UnixStream) {
        let (end, other) = UnixStream::pair().unwrap();
        other.set_nonblocking(true).unwrap();
        (Arc::new(Link::for_tests(end)), other)
    }

    fn panel(
        cx: &mut TestAppContext,
    ) -> (
        Entity<CoreState>,
        Entity<TerminalPanel>,
        &mut gpui::VisualTestContext,
    ) {
        cx.update(agentsi_ui::init);
        let core = cx.new(|_| CoreState::remote("studio", Vec::new()));
        let c = core.clone();
        let (panel, cx) = cx.add_window_view(|window, cx| {
            TerminalPanel::new("t1-a".into(), c, None, None, window, cx)
        });
        (core, panel, cx)
    }

    fn word(panel: &Entity<TerminalPanel>, cx: &mut gpui::VisualTestContext) -> Option<String> {
        panel.read_with(cx, |p, cx| {
            let h = p.header.read(cx);
            h.shown_state(&p.core.read(cx).host)
        })
    }

    #[gpui::test]
    fn the_header_of_a_lost_pane_follows_the_state_of_the_host(cx: &mut TestAppContext) {
        let (core, panel, cx) = panel(cx);
        cx.run_until_parked();
        assert!(panel.read_with(cx, |p, _| matches!(p.stream, Stream::Lost)));
        assert_eq!(word(&panel, cx).as_deref(), Some("connecting"));
        core.update(cx, |s, cx| {
            s.host = HostState::Off("refused".into());
            cx.notify();
        });
        assert_eq!(word(&panel, cx).as_deref(), Some("device off"));
    }

    #[gpui::test]
    fn a_lost_pane_attaches_on_the_new_link_when_the_host_is_up(cx: &mut TestAppContext) {
        let (core, panel, cx) = panel(cx);
        cx.run_until_parked();
        let (link, mut fake) = host_link();
        core.update(cx, |s, cx| {
            s.link = link;
            s.host = HostState::Up;
            cx.emit(CoreEvent::Up);
        });
        cx.run_until_parked();
        assert_eq!(methods(&mut fake), ["terminal.attach", "voice.mode"]);
        assert_eq!(word(&panel, cx), None);
    }

    #[gpui::test]
    fn an_attach_that_fails_after_the_host_came_back_attaches_again(cx: &mut TestAppContext) {
        cx.update(agentsi_ui::init);
        let core = cx.new(|_| CoreState::remote("studio", Vec::new()));
        let (link, mut fake) = host_link();
        // The host comes back before the failed attach of the old link runs, so the panel
        // takes the event while it attaches.
        let (_panel, cx) = cx.add_window_view(|window, cx| {
            let panel = TerminalPanel::new("t1-a".into(), core.clone(), None, None, window, cx);
            core.update(cx, |s, cx| {
                s.link = link;
                s.host = HostState::Up;
                cx.emit(CoreEvent::Up);
            });
            panel
        });
        cx.run_until_parked();
        assert_eq!(methods(&mut fake), ["terminal.attach"]);
    }

    /// The tab title of a panel, as the tab bar draws it.
    struct TitleOf(Entity<TerminalPanel>);

    impl gpui_kit::Render for TitleOf {
        fn render(
            &mut self,
            window: &mut gpui_kit::Window,
            cx: &mut gpui_kit::Context<Self>,
        ) -> impl gpui_kit::IntoElement {
            use gpui_kit::IntoElement as _;
            use gpui_kit::component::dock::Panel as _;
            self.0
                .update(cx, |p, cx| p.title(window, cx).into_any_element())
        }
    }

    #[gpui::test]
    fn the_header_keeps_a_long_title_place_and_question_inside_the_pane(cx: &mut TestAppContext) {
        use crate::overflow_tests::{assert_before, assert_inside, draw, sentence, word};
        use agentsi_proto::desk_api::ProductInfo;
        let (link, _socket) = host_link();
        let core = cx.new(|_| CoreState::new(link));
        core.update(cx, |s, cx| {
            s.set_products(
                vec![ProductInfo {
                    id: "a".into(),
                    name: word(),
                    path: None,
                    archived: false,
                }],
                cx,
            );
            s.put(
                serde_json::from_value(serde_json::json!({
                    "id": "t1-a", "argv": ["sh"], "cwd": "/", "product": "a", "pid": 1,
                    "cols": 80, "rows": 24, "title": sentence(), "state": "blocked",
                    "kind": "question", "msg": word(), "running": true, "code": null,
                }))
                .unwrap(),
            )
        });
        let header = cx.new(|cx| super::PaneHeader::new("t1-a".into(), core, None, cx));
        let cx = draw(cx, move |_, _| header.clone());
        assert_inside(
            cx,
            &[
                "header-title",
                "header-place",
                "header-attention",
                "header-voice",
            ],
        );
        assert_before(cx, "header-title", "header-place");
        assert_before(cx, "header-place", "header-attention");
        assert_before(cx, "header-attention", "header-voice");
    }

    #[gpui::test]
    fn the_tab_shows_a_dot_when_the_tree_of_its_folder_has_changes(cx: &mut TestAppContext) {
        use crate::git_marks::{GitMarks, Source};
        use agentsi_proto::git_api::GitSummaryInfo;
        cx.update(agentsi_ui::init);
        let (link, _socket) = host_link();
        let core = cx.new(|_| CoreState::new(link));
        core.update(cx, |s, _| {
            s.put(
                serde_json::from_value(serde_json::json!({
                    "id": "t1-a", "argv": ["sh"], "cwd": "/w/sub", "product": "a", "pid": 1,
                    "cols": 80, "rows": 24, "title": "", "state": null, "running": true,
                    "code": null,
                }))
                .unwrap(),
            )
        });
        let marks = cx.update(|cx| GitMarks::install(&core, cx));
        let c = core.clone();
        let (view, cx) = cx.add_window_view(|window, cx| {
            TitleOf(cx.new(|cx| TerminalPanel::new("t1-a".into(), c, None, None, window, cx)))
        });
        let panel = view.read_with(cx, |v, _| v.0.clone());
        let told = std::rc::Rc::new(std::cell::Cell::new(0));
        let t = told.clone();
        cx.update(|_, cx| cx.observe(&panel, move |_, _| t.set(t.get() + 1)).detach());
        let summary = |changed| {
            Ok(Some(GitSummaryInfo {
                repo: "/w".into(),
                branch: Some("main".into()),
                changed,
                ..Default::default()
            }))
        };
        let dot = |cx: &mut gpui::VisualTestContext| {
            cx.update(|window, cx| window.draw(cx).clear(cx));
            cx.debug_bounds("tab-git-dot:t1-a").is_some()
        };
        assert!(!dot(cx));
        marks.update(cx, |m, cx| {
            m.loaded(Source::Folder("/w/sub".into()), summary(2), cx)
        });
        assert_eq!(told.get(), 1);
        assert!(dot(cx));
        // A summary of another source does not redraw the tab.
        marks.update(cx, |m, cx| {
            m.loaded(Source::Product("a".into()), summary(5), cx)
        });
        assert_eq!(told.get(), 1);
        marks.update(cx, |m, cx| {
            m.loaded(Source::Folder("/w/sub".into()), summary(0), cx)
        });
        assert_eq!(told.get(), 2);
        assert!(!dot(cx));
    }

    #[test]
    fn a_path_link_resolves_against_the_folder_of_the_pane() {
        use super::resolve_path;
        let home = Some("/home/me");
        assert_eq!(
            resolve_path("src/main.rs", "/w/app/", home).unwrap(),
            "/w/app/src/main.rs"
        );
        assert_eq!(resolve_path("./a.rs", "/w", home).unwrap(), "/w/a.rs");
        assert_eq!(
            resolve_path("/etc/x.conf", "", home).unwrap(),
            "/etc/x.conf"
        );
        assert_eq!(resolve_path("~/n.md", "/w", home).unwrap(), "/home/me/n.md");
        assert_eq!(resolve_path("src/main.rs", "", home), None);
        assert_eq!(resolve_path("~/n.md", "/w", None), None);
    }

    #[test]
    fn the_editor_runs_with_the_line_and_the_path_as_words() {
        use super::{editor_argv, file_url};
        let argv = editor_argv("src/main.rs", 12, false, Some("code -w")).unwrap();
        assert_eq!(argv[..3], ["/bin/sh", "-c", "e=$1; shift; exec $e \"$@\""]);
        assert_eq!(argv[3..], ["sh", "code -w", "+12", "src/main.rs"]);
        let out = std::process::Command::new(&argv[0])
            .args(&argv[1..3])
            .args(["sh", "echo", "+12", "a b; rm -rf x"])
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout), "+12 a b; rm -rf x\n");
        assert_eq!(editor_argv("-x.rs", 1, true, None).unwrap()[5], "./-x.rs");
        assert_eq!(editor_argv("a.rs", 1, false, None), None);
        assert_eq!(editor_argv("a.rs", 1, false, Some(" ")), None);
        let host = editor_argv("a.rs", 3, true, None).unwrap();
        assert_eq!(host[2..], ["exec ${EDITOR:-vi} \"$@\"", "sh", "+3", "a.rs"]);
        assert_eq!(file_url("/w/my file#1.rs"), "file:///w/my%20file%231.rs");
    }
}
