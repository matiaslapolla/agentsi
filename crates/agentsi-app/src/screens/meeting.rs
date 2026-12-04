//! The meeting of a product (U22): one live role card for each role.
//!
//! Each core has its own `MeetingFeed` entity in `CoreState`, and takes each `meeting.*` event
//! of that core. So a local product and a product of a host with the same id share nothing. The
//! feed keeps the last meeting of each product, so a meeting that the CLI started shows
//! here too, and a screen that opens late shows what the feed already has. A screen
//! draws only when the feed changes.

use std::cell::Cell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

use agentsi_proto::agency_api::{DataSnapshot, SnapshotParams};
use agentsi_proto::call_api::{CallGet, CallGetParams, CallGetResult};
use agentsi_proto::events::{Lagged, MeetingEvent};
use agentsi_proto::meeting_api::{
    MeetingAsk, MeetingAskParams, MeetingAskResult, MeetingCancel, MeetingCancelParams,
    MeetingProgress, MeetingProgressParams, MeetingStart, MeetingStartParams, MeetingStartResult,
};
use agentsi_proto::roles_api::{RolesList, RolesListParams};
use agentsi_proto::rpc::Notification;
use agentsi_ui::components::{Button, Tag, status_tag};
use agentsi_ui::style::StyleExt as _;
use agentsi_ui::tokens::{
    Status, WorkState, control, font, line, radius, size, space, surface, text, weight,
};
use gpui_kit::component::Disableable as _;
use gpui_kit::component::IconName;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::Value;

use super::parts::{CallInfo, first_screen_ready, notice};
use crate::link::CallError;
use crate::menus::{self, Target};
use crate::model::{CoreState, ProductRef};
use crate::nav::{Nav, ScreenRequest};

/// The lines that a role card keeps. A role that writes more loses its oldest lines.
const ROLE_CARD_LINES: usize = 400;
/// The most role cards in one row of the screen.
const ROLE_CARD_COLUMNS: usize = 3;
/// The narrowest role card. A narrower screen puts fewer cards in a row.
const ROLE_CARD_MIN_WIDTH: Pixels = px(280.);
/// The lowest role card. Rows that do not fit scroll.
const ROLE_CARD_MIN_HEIGHT: Pixels = px(200.);

/// The role cards in one row of a grid `width` wide, with `gap` between the cards and at
/// both sides: as many as fit at `ROLE_CARD_MIN_WIDTH`, from 1 to `ROLE_CARD_COLUMNS`.
fn role_card_columns(width: Pixels, gap: Pixels) -> usize {
    let (width, gap, card) = (
        f32::from(width),
        f32::from(gap),
        f32::from(ROLE_CARD_MIN_WIDTH),
    );
    (1..=ROLE_CARD_COLUMNS)
        .rev()
        .find(|&n| card * n as f32 + gap * (n + 1) as f32 <= width)
        .unwrap_or(1)
}

#[derive(Clone, Debug, PartialEq)]
pub enum RoleState {
    Running,
    Done,
    Failed(String),
}

/// One Claude run of a meeting: a role, or the synthesis.
#[derive(Clone, Debug, PartialEq)]
pub struct RoleCard {
    pub role: String,
    pub state: RoleState,
    pub lines: VecDeque<String>,
    pub seconds: Option<f64>,
    pub cost_usd: Option<f64>,
    /// What the last assistant line of the run did, for the agent card.
    pub activity: Option<String>,
    /// The synthesis run is the repair of the minutes.
    pub repair: bool,
}

impl RoleCard {
    fn new(role: &str) -> RoleCard {
        RoleCard {
            role: role.into(),
            state: RoleState::Running,
            lines: VecDeque::new(),
            seconds: None,
            cost_usd: None,
            activity: None,
            repair: false,
        }
    }

    fn push(&mut self, new: Vec<String>) {
        self.lines.extend(new);
        while self.lines.len() > ROLE_CARD_LINES {
            self.lines.pop_front();
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum MeetingState {
    Running,
    /// The id of the minutes.
    Done(String),
    Failed(String),
}

/// The last meeting of one product.
#[derive(Clone, Debug, PartialEq)]
pub struct LiveMeeting {
    pub meeting: String,
    pub question: String,
    pub stage: String,
    pub state: MeetingState,
    pub role_cards: Vec<RoleCard>,
    pub warnings: Vec<String>,
    /// The cost at the end of the meeting.
    pub cost_usd: Option<f64>,
    /// The core dropped events for this app, so a role card can miss lines.
    pub lost_events: bool,
    /// The check of the minutes runs: the PM card shows "Checking".
    pub checking: bool,
}

impl LiveMeeting {
    fn new(meeting: &str) -> LiveMeeting {
        LiveMeeting {
            meeting: meeting.into(),
            question: String::new(),
            stage: "Starting".into(),
            state: MeetingState::Running,
            role_cards: Vec::new(),
            warnings: Vec::new(),
            cost_usd: None,
            lost_events: false,
            checking: false,
        }
    }

    fn role_card(&mut self, role: &str) -> &mut RoleCard {
        let at = match self.role_cards.iter().position(|p| p.role == role) {
            Some(at) => at,
            None => {
                self.role_cards.push(RoleCard::new(role));
                self.role_cards.len() - 1
            }
        };
        &mut self.role_cards[at]
    }

    pub fn running(&self) -> bool {
        self.state == MeetingState::Running
    }

    /// The cost so far: the total at the end, else the sum of the finished runs.
    pub fn cost(&self) -> f64 {
        self.cost_usd
            .unwrap_or_else(|| self.role_cards.iter().filter_map(|p| p.cost_usd).sum())
    }

    fn progress(&mut self, p: &MeetingProgressParams) {
        let ended = p.phase == "end";
        match p.stage.as_str() {
            "start" => self.question = p.note.clone().unwrap_or_default(),
            "index" if !ended => self.stage = "Reading the product".into(),
            "check" => {
                self.checking = !ended;
                if !ended {
                    self.stage = "Checking the minutes".into();
                }
            }
            "warning" => self.warnings.extend(p.note.clone()),
            "role" | "synthesis" => {
                if p.stage == "role" {
                    self.stage = "The roles answer".into();
                } else {
                    self.stage = "The PM writes the minutes".into();
                }
                if let Some(role) = &p.role {
                    let role_card = self.role_card(role);
                    if ended {
                        role_card.seconds = p.seconds;
                        role_card.cost_usd = p.cost_usd;
                        role_card.state = match &p.error {
                            Some(e) => RoleState::Failed(e.clone()),
                            None => RoleState::Done,
                        };
                    } else {
                        role_card.state = RoleState::Running;
                        role_card.activity = None;
                        role_card.repair = p.note.as_deref() == Some("repair");
                    }
                }
            }
            "done" => {
                self.cost_usd = p.cost_usd;
                self.state = match (&p.error, &p.note) {
                    (Some(e), _) => MeetingState::Failed(e.clone()),
                    (None, Some(id)) => MeetingState::Done(id.clone()),
                    (None, None) => MeetingState::Failed("The meeting gave no minutes.".into()),
                };
                self.end();
            }
            _ => {}
        }
    }

    /// The state and the words of the agent card of `role`, or none when the role has no run in
    /// this meeting. Each word comes from an event that was seen.
    pub fn card(&self, role: &str) -> Option<(WorkState, String)> {
        let role_card = self.role_cards.iter().find(|p| p.role == role)?;
        Some(match &role_card.state {
            RoleState::Failed(_) => (WorkState::Failed, "Failed".into()),
            RoleState::Done if self.checking && role == "pm" => {
                (WorkState::Working, "Checking".into())
            }
            RoleState::Done => (
                WorkState::Done,
                format!("Done, {}", card_figures(role_card)),
            ),
            RoleState::Running if role_card.repair => (WorkState::Repairing, String::new()),
            RoleState::Running if role == "pm" && self.stage == "The PM writes the minutes" => {
                let word = role_card.activity.clone();
                (
                    WorkState::Working,
                    word.unwrap_or_else(|| "Writing the minutes".into()),
                )
            }
            RoleState::Running => (
                WorkState::Working,
                role_card
                    .activity
                    .clone()
                    .unwrap_or_else(|| "Starting".into()),
            ),
        })
    }

    /// The meeting stopped, so no role card runs any more.
    fn end(&mut self) {
        self.stage = "Finished".into();
        for role_card in &mut self.role_cards {
            if role_card.state == RoleState::Running {
                role_card.state = RoleState::Failed("Stopped with the meeting.".into());
            }
        }
    }
}

fn tool_line(name: &str, input: &Value) -> String {
    let arg = ["file_path", "pattern", "query", "path"]
        .iter()
        .find_map(|k| input.get(*k).and_then(Value::as_str));
    match arg {
        Some(arg) => format!("{name}: {arg}"),
        None => name.to_string(),
    }
}

/// What the structured answer of a run shows: the view of a role, or the priorities of the minutes.
fn answer_lines(input: &Value) -> Vec<String> {
    let mut out: Vec<String> = input
        .get("answer")
        .and_then(Value::as_str)
        .map(|a| a.lines().map(String::from).collect())
        .unwrap_or_default();
    let titles = input
        .get("priorities")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .filter_map(|p| p.get("title").and_then(Value::as_str));
    out.extend(titles.enumerate().map(|(i, t)| format!("{}. {t}", i + 1)));
    out
}

/// The activity word of one stream-json line, or none when the line shows no work: "Reading" and a
/// file name, "Searching", "Writing" or "Answering". The last block of a line wins.
pub fn activity(stream_line: &str) -> Option<String> {
    let v = serde_json::from_str::<Value>(stream_line).ok()?;
    if v.get("type").and_then(Value::as_str) != Some("assistant") {
        return None;
    }
    let blocks = v.pointer("/message/content")?.as_array()?;
    blocks
        .iter()
        .rev()
        .find_map(|b| match b.get("type")?.as_str()? {
            "text" => Some("Writing".to_string()),
            "tool_use" => {
                let name = b.get("name").and_then(Value::as_str).unwrap_or_default();
                let input = b.get("input").unwrap_or(&Value::Null);
                match name {
                    "StructuredOutput" => Some("Answering".into()),
                    "Read" | "Grep" | "Glob" => {
                        let target = ["file_path", "path", "pattern"]
                            .iter()
                            .find_map(|k| input.get(*k).and_then(Value::as_str))
                            .map(|t| t.rsplit('/').next().unwrap_or(t))
                            .filter(|t| !t.is_empty());
                        Some(match target {
                            Some(t) => format!("Reading {t}"),
                            None => "Reading".into(),
                        })
                    }
                    n if n.starts_with("mcp__") => Some("Searching".into()),
                    _ => None,
                }
            }
            _ => None,
        })
}

/// The lines of a role card for one stream-json line. A line that is not an assistant
/// message shows nothing: the progress events tell the start and the end of a run.
pub fn card_lines(stream_line: &str) -> Vec<String> {
    let Ok(v) = serde_json::from_str::<Value>(stream_line) else {
        return Vec::new();
    };
    if v.get("type").and_then(Value::as_str) != Some("assistant") {
        return Vec::new();
    }
    let blocks = v
        .pointer("/message/content")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    let mut out = Vec::new();
    for b in blocks {
        match b.get("type").and_then(Value::as_str) {
            Some("text") => {
                let body = b.get("text").and_then(Value::as_str).unwrap_or_default();
                out.extend(body.lines().filter(|l| !l.is_empty()).map(String::from));
            }
            Some("tool_use") => {
                let name = b.get("name").and_then(Value::as_str).unwrap_or("tool");
                let input = b.get("input").unwrap_or(&Value::Null);
                if name == "StructuredOutput" {
                    out.extend(answer_lines(input));
                } else {
                    out.push(tool_line(name, input));
                }
            }
            _ => {}
        }
    }
    out
}

/// The last meeting of each product.
#[derive(Default)]
pub struct Meetings {
    live: HashMap<String, LiveMeeting>,
}

impl Meetings {
    pub fn live(&self, product: &str) -> Option<&LiveMeeting> {
        self.live.get(product)
    }

    /// Takes one event. Returns false when nothing changed.
    pub fn apply(&mut self, n: &Notification) -> bool {
        if let Some(p) = n.parse::<MeetingProgress>() {
            let shown = self.live.get(&p.product);
            if !shown.is_some_and(|r| r.meeting == p.meeting) {
                // The newest meeting of a product owns the screen, so a late event of an older one is dropped.
                if p.stage != "start" && shown.is_some_and(LiveMeeting::running) {
                    return false;
                }
                self.live
                    .insert(p.product.clone(), LiveMeeting::new(&p.meeting));
            }
            if let Some(run) = self.live.get_mut(&p.product) {
                run.progress(&p);
            }
            return true;
        }
        if let Some(e) = n.parse::<MeetingEvent>() {
            let lines = card_lines(&e.line);
            let word = activity(&e.line);
            let run = self.live.values_mut().find(|r| r.meeting == e.meeting);
            return match run {
                Some(run) if !lines.is_empty() || word.is_some() => {
                    let role_card = run.role_card(&e.role);
                    role_card.push(lines);
                    if word.is_some() {
                        role_card.activity = word;
                    }
                    true
                }
                _ => false,
            };
        }
        if n.parse::<Lagged>().is_some() {
            let mut changed = false;
            for run in self.live.values_mut().filter(|r| r.running()) {
                changed |= !run.lost_events;
                run.lost_events = true;
            }
            return changed;
        }
        false
    }

    /// The link to the core broke, so no meeting can report its end.
    pub fn link_lost(&mut self) -> bool {
        let mut changed = false;
        for run in self.live.values_mut().filter(|r| r.running()) {
            run.state = MeetingState::Failed("The link to the core broke.".into());
            run.end();
            changed = true;
        }
        changed
    }

    /// Ends `meeting` when its `done` event was lost. Returns false when nothing changed.
    pub fn finish(&mut self, product: &str, meeting: &str, state: MeetingState) -> bool {
        match self.live.get_mut(product) {
            Some(run) if run.meeting == meeting && run.running() => {
                run.state = state;
                run.end();
                true
            }
            _ => false,
        }
    }

    /// Takes the reply of `meeting.cancel`. With no such meeting in the core, its `done`
    /// event was lost, and only this ends it here. Returns false when nothing changed.
    pub fn cancel_replied(&mut self, product: &str, meeting: &str, canceled: bool) -> bool {
        let ended = MeetingState::Failed("The meeting no longer runs.".into());
        !canceled && self.finish(product, meeting, ended)
    }

    /// The id of the minutes of the last meeting of `product`, when it ended with them.
    pub fn minutes_of(&self, product: &str) -> Option<&str> {
        match &self.live.get(product)?.state {
            MeetingState::Done(id) => Some(id),
            _ => None,
        }
    }
}

/// The meetings of this window, as an entity that the screens observe.
pub struct MeetingFeed(pub Meetings);

/// Stops the meeting that runs on `product`. With none, nothing happens.
pub fn cancel(product: &str, core: &Entity<CoreState>, cx: &mut App) {
    let Some(feed) = core.read(cx).meetings.clone() else {
        return;
    };
    let Some(meeting) = feed
        .read(cx)
        .0
        .live(product)
        .filter(|r| r.running())
        .map(|r| r.meeting.clone())
    else {
        return;
    };
    let call = core
        .read(cx)
        .link
        .call::<MeetingCancel>(&MeetingCancelParams {
            meeting: meeting.clone(),
        });
    let product = product.to_string();
    cx.spawn(async move |cx| {
        if let Ok(reply) = call.await {
            feed.update(cx, |f, cx| {
                if f.0.cancel_replied(&product, &meeting, reply.canceled) {
                    cx.notify();
                }
            });
        }
    })
    .detach();
}

/// The id of the minutes of the last meeting of `product`.
pub fn minutes_of(product: &str, core: &Entity<CoreState>, cx: &App) -> Option<String> {
    let feed = core.read(cx).meetings.as_ref()?.read(cx);
    feed.0.minutes_of(product).map(String::from)
}

/// A new meeting name for `meeting.start` on `product`.
pub fn meeting_name(product: &str) -> String {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    format!("app-{product}-{ms}")
}

/// Takes the reply of `meeting.start` of the meeting `name`, which also ends the meeting when
/// its `done` event was lost. Returns the error of a failed start.
pub fn take_start_reply(
    core: &Entity<CoreState>,
    product: &str,
    name: &str,
    result: Result<MeetingStartResult, CallError>,
    cx: &mut App,
) -> Option<String> {
    let (ended, error) = match result {
        Ok(r) => (
            r.minutes["id"].as_str().map_or(
                MeetingState::Failed("The meeting gave no minutes.".into()),
                |id| MeetingState::Done(id.to_string()),
            ),
            None,
        ),
        Err(e) => (MeetingState::Failed(e.to_string()), Some(e.to_string())),
    };
    if let Some(feed) = core.read(cx).meetings.clone() {
        feed.update(cx, |f, cx| {
            if f.0.finish(product, name, ended) {
                cx.notify();
            }
        });
    }
    error
}

pub fn card_tag(state: &RoleState) -> Tag {
    match state {
        RoleState::Running => status_tag("running", Status::Info),
        RoleState::Done => status_tag("done", Status::Ok),
        RoleState::Failed(_) => status_tag("failed", Status::Danger),
    }
}

/// The figures of a finished run: `12 s · $0.0312`.
pub fn card_figures(p: &RoleCard) -> String {
    let mut parts = Vec::new();
    if let Some(s) = p.seconds {
        parts.push(format!("{s:.0} s"));
    }
    if let Some(c) = p.cost_usd {
        parts.push(format!("${c:.4}"));
    }
    parts.join(" · ")
}

/// The line of the toolbar.
pub fn status_line(run: &LiveMeeting) -> String {
    let cost = run.cost();
    match &run.state {
        MeetingState::Running if cost > 0.0 => format!("{} · ${cost:.4} so far", run.stage),
        MeetingState::Running => run.stage.clone(),
        MeetingState::Done(id) => format!("Minutes {id} · ${cost:.4}"),
        MeetingState::Failed(_) => "The meeting stopped".into(),
    }
}

pub struct MeetingScreen {
    product: String,
    core: Entity<CoreState>,
    feed: Option<Entity<MeetingFeed>>,
    input: Option<Entity<InputState>>,
    /// The focus of the screen while the question field is hidden. Without it, the focus stays
    /// on the hidden field and no key reaches the window.
    focus: FocusHandle,
    /// The name of the meeting that this screen started and that has no reply yet.
    starting: Option<String>,
    /// A failed `meeting.start` that reached no run.
    message: Option<String>,
    scrolls: HashMap<String, ScrollHandle>,
    /// The width of the role card grid at the last paint, and the column count drawn with it.
    grid_width: Rc<Cell<Pixels>>,
    grid_columns: Rc<Cell<usize>>,
    /// What `call.get` said about the minutes of the last meeting that ended.
    call: Option<(String, CallInfo)>,
    /// The minutes whose call is being read.
    asking: Option<String>,
    /// The agents of the roster and whether each attends. `pm` always attends.
    roster: Vec<(String, bool)>,
    /// The question field of "Ask one role", and the role it asks.
    ask_input: Option<Entity<InputState>>,
    ask_role: usize,
    /// The owner clicked "Ask" and the screen waits for the Confirm.
    ask_confirm: bool,
    /// A `meeting.ask` runs.
    ask_running: bool,
    /// The answer of the last `meeting.ask`, or its error.
    answer: Option<(String, Result<String, String>)>,
    /// The Markdown of `data.snapshot`, while the panel shows.
    context: Option<Result<String, String>>,
    _subscriptions: Vec<Subscription>,
}

impl MeetingScreen {
    pub fn new(product: String, core: Entity<CoreState>, cx: &mut Context<Self>) -> Self {
        let feed = core.read(cx).meetings.clone();
        let mut subscriptions = Vec::new();
        if let Some(feed) = &feed {
            subscriptions.push(cx.observe(feed, |this, _, cx| {
                this.follow(cx);
                this.check_call(cx);
                cx.notify();
            }));
        }
        subscriptions.extend(super::agent_row::watch(&core, cx));
        first_screen_ready();
        let mut screen = MeetingScreen {
            product,
            core,
            feed,
            input: None,
            focus: cx.focus_handle(),
            starting: None,
            message: None,
            scrolls: HashMap::new(),
            grid_width: Rc::default(),
            grid_columns: Rc::new(Cell::new(1)),
            call: None,
            asking: None,
            roster: Vec::new(),
            ask_input: None,
            ask_role: 0,
            ask_confirm: false,
            ask_running: false,
            answer: None,
            context: None,
            _subscriptions: subscriptions,
        };
        screen.load_roster(cx);
        screen.check_call(cx);
        screen
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    fn load_roster(&mut self, cx: &mut Context<Self>) {
        let call = self.core.read(cx).link.call::<RolesList>(&RolesListParams {
            product: self.product.clone(),
            agent: None,
        });
        cx.spawn(async move |this, cx| {
            let result = call.await;
            let _ = this.update(cx, |this, cx| this.roster_loaded(result, cx));
        })
        .detach();
    }

    pub(super) fn roster_loaded(
        &mut self,
        result: Result<agentsi_proto::roles_api::RolesListResult, CallError>,
        cx: &mut Context<Self>,
    ) {
        if let Ok(r) = result {
            let old = std::mem::take(&mut self.roster);
            self.roster = r
                .roster
                .unwrap_or_default()
                .into_iter()
                .map(|e| {
                    let on = old
                        .iter()
                        .find(|(id, _)| *id == e.id)
                        .is_none_or(|(_, on)| *on);
                    (e.id, on)
                })
                .collect();
            self.ask_role = self.ask_role.min(self.roster.len().saturating_sub(1));
            cx.notify();
        }
    }

    fn toggle_attendee(&mut self, i: usize, on: bool, cx: &mut Context<Self>) {
        // The PM writes the synthesis, so the PM always attends.
        if let Some((id, attends)) = self.roster.get_mut(i)
            && id != "pm"
        {
            *attends = on;
            cx.notify();
        }
    }

    /// `meeting.ask`: the first click asks for the Confirm, the second one asks the role.
    pub fn ask_role(&mut self, cx: &mut Context<Self>) {
        let Some(input) = &self.ask_input else {
            return;
        };
        let question = input.read(cx).value().trim().to_string();
        if question.is_empty() || self.ask_running || self.roster.is_empty() {
            return;
        }
        if !self.ask_confirm {
            self.ask_confirm = true;
            cx.notify();
            return;
        }
        self.ask_confirm = false;
        let role = self.roster[self.ask_role.min(self.roster.len() - 1)]
            .0
            .clone();
        let call = self
            .core
            .read(cx)
            .link
            .call::<MeetingAsk>(&MeetingAskParams {
                product: self.product.clone(),
                scope: None,
                role: role.clone(),
                question,
                meeting: None,
            });
        self.ask_running = true;
        self.answer = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = call.await;
            let _ = this.update(cx, |this, cx| this.asked(role, result, cx));
        })
        .detach();
    }

    pub(super) fn asked(
        &mut self,
        role: String,
        result: Result<MeetingAskResult, CallError>,
        cx: &mut Context<Self>,
    ) {
        self.ask_running = false;
        self.answer = Some((role, result.map(|r| r.answer).map_err(|e| e.to_string())));
        cx.notify();
    }

    /// `data.snapshot`: shows the context of the next meeting.
    pub fn show_context(&mut self, cx: &mut Context<Self>) {
        if self.context.take().is_some() {
            cx.notify();
            return;
        }
        let call = self
            .core
            .read(cx)
            .link
            .call::<DataSnapshot>(&SnapshotParams {
                product: self.product.clone(),
                scope: None,
            });
        cx.spawn(async move |this, cx| {
            let result = call.await.map(|r| r.markdown).map_err(|e| e.to_string());
            let _ = this.update(cx, |this, cx| {
                this.context = Some(result);
                cx.notify();
            });
        })
        .detach();
    }

    /// The minutes of the meeting on screen, once it is done.
    fn minutes_id(&self, cx: &App) -> Option<String> {
        match &self.live(cx)?.state {
            MeetingState::Done(id) => Some(id.clone()),
            _ => None,
        }
    }

    /// When the meeting on screen has ended, asks the core whether its minutes have a call.
    fn check_call(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.minutes_id(cx) else {
            return;
        };
        let known = self.call.as_ref().is_some_and(|(known, _)| *known == id);
        if known || self.asking.as_ref() == Some(&id) {
            return;
        }
        self.asking = Some(id.clone());
        let reply = self.core.read(cx).link.call::<CallGet>(&CallGetParams {
            product: self.product.clone(),
            minutes_id: id.clone(),
        });
        cx.spawn(async move |this, cx| {
            let result = reply.await.map_err(|e| e.to_string());
            let _ = this.update(cx, |this, cx| this.call_loaded(id, result, cx));
        })
        .detach();
    }

    /// Keeps what `call.get` said. A call that cannot be read is no call to listen to.
    fn call_loaded(
        &mut self,
        id: String,
        result: Result<CallGetResult, String>,
        cx: &mut Context<Self>,
    ) {
        if self.asking.as_ref() == Some(&id) {
            self.asking = None;
        }
        let info = result.as_ref().map(CallInfo::from).unwrap_or_default();
        self.call = Some((id, info));
        cx.notify();
    }

    fn live<'a>(&self, cx: &'a App) -> Option<&'a LiveMeeting> {
        self.feed.as_ref()?.read(cx).0.live(&self.product)
    }

    /// A role card that shows its last line keeps showing it as lines come.
    fn follow(&self, cx: &App) {
        let Some(run) = self.live(cx) else {
            return;
        };
        for role_card in &run.role_cards {
            if let Some(scroll) = self.scrolls.get(&role_card.role)
                && scroll.offset().y <= -scroll.max_offset().y
            {
                scroll.scroll_to_bottom();
            }
        }
    }

    fn input(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        if let Some(input) = &self.input {
            return input.clone();
        }
        let input =
            cx.new(|cx| InputState::new(window, cx).placeholder("What should the roles answer?"));
        self._subscriptions
            .push(cx.subscribe(&input, |this, _, e: &InputEvent, cx| {
                if let InputEvent::PressEnter { .. } = e {
                    this.start(cx);
                }
            }));
        let focus = input.focus_handle(cx);
        window.defer(cx, move |window, cx| window.focus(&focus, cx));
        self.input = Some(input.clone());
        input
    }

    /// The checked agents, or none when each agent attends: the roster of the product then holds.
    fn attendees(&self) -> Option<Vec<String>> {
        if self.roster.iter().all(|(_, on)| *on) {
            return None;
        }
        Some(
            self.roster
                .iter()
                .filter(|(_, on)| *on)
                .map(|(id, _)| id.clone())
                .collect(),
        )
    }

    /// Moves the focus to the question field of "Ask one role".
    pub fn focus_ask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_field(window, cx);
        if let Some(input) = &self.ask_input {
            let focus = input.focus_handle(cx);
            window.defer(cx, move |window, cx| window.focus(&focus, cx));
        }
    }

    fn ask_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ask_input.is_some() {
            return;
        }
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Ask one role a question"));
        self._subscriptions
            .push(cx.subscribe(&input, |this, _, e: &InputEvent, cx| match e {
                InputEvent::PressEnter { .. } => this.ask_role(cx),
                InputEvent::Change => {
                    this.ask_confirm = false;
                    cx.notify();
                }
                _ => {}
            }));
        self.ask_input = Some(input);
    }

    pub fn start(&mut self, cx: &mut Context<Self>) {
        let Some(input) = &self.input else {
            return;
        };
        let question = input.read(cx).value().trim().to_string();
        if question.is_empty() {
            self.message = Some("Write the question first.".into());
            cx.notify();
            return;
        }
        if self.starting.is_some() || self.live(cx).is_some_and(LiveMeeting::running) {
            return;
        }
        let name = meeting_name(&self.product);
        let call = self
            .core
            .read(cx)
            .link
            .call::<MeetingStart>(&MeetingStartParams {
                product: self.product.clone(),
                question,
                meeting: Some(name.clone()),
                roles: self.attendees(),
                ..MeetingStartParams::default()
            });
        self.starting = Some(name.clone());
        self.message = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = call.await;
            let _ = this.update(cx, |this, cx| this.start_replied(&name, result, cx));
        })
        .detach();
    }

    /// Takes the reply of `meeting.start`, which also ends a meeting whose `done` event was lost.
    fn start_replied(
        &mut self,
        name: &str,
        result: Result<MeetingStartResult, CallError>,
        cx: &mut Context<Self>,
    ) {
        self.starting = None;
        let shown = self.live(cx).is_some_and(|r| r.meeting == name);
        let error = take_start_reply(&self.core, &self.product, name, result, cx);
        if !shown && let Some(e) = error {
            self.message = Some(e);
        }
        cx.notify();
    }

    fn toolbar(&self, run: Option<&LiveMeeting>, cx: &mut Context<Self>) -> Div {
        let running = run.is_some_and(LiveMeeting::running);
        let minutes = run.and_then(|r| match &r.state {
            MeetingState::Done(id) => Some(id.clone()),
            _ => None,
        });
        div()
            .flex()
            .items_center()
            .gap(space(3))
            .h(control::TOOLBAR_HEIGHT)
            .flex_none()
            .pad_x(space(4))
            .border_b_1()
            .border_color(line::border())
            .child(
                div()
                    .text_size(size::md())
                    .font_weight(weight::SEMIBOLD)
                    .text_color(text::primary())
                    .child("Meeting"),
            )
            .when_some(run, |el, r| {
                el.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(size::sm())
                        .text_color(text::tertiary())
                        .child(status_line(r)),
                )
            })
            .when(run.is_none(), |el| el.child(div().flex_1()))
            .when(running, |el| {
                el.child(
                    Button::new("meeting-cancel")
                        .danger()
                        .small()
                        .label("Cancel")
                        .on_click(cx.listener(|this, _, _, cx| {
                            cancel(&this.product, &this.core, cx);
                        })),
                )
            })
            .when_some(minutes, |el, id| {
                let listen = self
                    .call
                    .as_ref()
                    .is_some_and(|(known, info)| *known == id && info.audio);
                let call_id = id.clone();
                el.child(
                    Button::new("meeting-minutes")
                        .secondary()
                        .small()
                        .label("Open the minutes")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            Nav::open(cx, &this.core, ScreenRequest::minute(&this.product, &id));
                        })),
                )
                .when(listen, |el| {
                    el.child(
                        Button::new("meeting-listen")
                            .secondary()
                            .small()
                            .icon(IconName::Play)
                            .label("Listen")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                Nav::open(
                                    cx,
                                    &this.core,
                                    ScreenRequest::call(&this.product, &call_id),
                                );
                            })),
                    )
                })
            })
    }

    fn form(&self, input: &Entity<InputState>, cx: &mut Context<Self>) -> Div {
        let starting = self.starting.is_some();
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(space(2))
            .p(space(4))
            .border_b_1()
            .border_color(line::border())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(space(2))
                    .child(div().flex_1().min_w_0().child(Input::new(input)))
                    .child(
                        Button::new("meeting-start")
                            .primary()
                            .small()
                            .label("Start the meeting")
                            .disabled(starting)
                            .on_click(cx.listener(|this, _, _, cx| this.start(cx))),
                    ),
            )
            .child(
                div()
                    .text_size(size::sm())
                    .text_color(text::tertiary())
                    .child("A meeting runs one Claude call for each role, then the synthesis. It costs money and takes minutes."),
            )
            .when_some(self.message.clone(), |el, m| {
                el.child(div().text_size(size::sm()).text_color(text::secondary()).child(m))
            })
            .child(self.attendees_row(cx))
            .child(self.ask_row(cx))
            .child(
                div().child(
                    Button::new("meeting-context")
                        .ghost()
                        .small()
                        .label(if self.context.is_some() { "Hide the context" } else { "Show the context" })
                        .on_click(cx.listener(|this, _, _, cx| this.show_context(cx))),
                ),
            )
            .when_some(self.context.clone(), |el, c| el.child(self.panel("meeting-context-panel", c)))
            .when_some(self.answer.clone(), |el, (role, a)| {
                el.child(self.panel("meeting-answer", a.map(|a| format!("{role}: {a}"))))
            })
    }

    fn attendees_row(&self, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(space(3))
            .child(
                div()
                    .text_size(size::sm())
                    .text_color(text::secondary())
                    .child("Roles that attend"),
            )
            .children(self.roster.iter().enumerate().map(|(i, (id, on))| {
                let pm = id == "pm";
                Checkbox::new(("meeting-attends", i))
                    .label(super::parts::role_label(id))
                    .checked(*on)
                    .disabled(pm)
                    .on_click(
                        cx.listener(move |this, c: &bool, _, cx| this.toggle_attendee(i, *c, cx)),
                    )
            }))
    }

    fn ask_row(&self, cx: &mut Context<Self>) -> Div {
        let Some(input) = &self.ask_input else {
            return div();
        };
        div()
            .flex()
            .flex_col()
            .gap(space(2))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(space(2))
                    .child(
                        div()
                            .text_size(size::sm())
                            .text_color(text::secondary())
                            .child("Ask one role"),
                    )
                    .children(self.roster.iter().enumerate().map(|(i, (id, _))| {
                        let b = Button::new(("meeting-ask-role", i))
                            .small()
                            .label(super::parts::role_label(id))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.ask_role = i;
                                this.ask_confirm = false;
                                cx.notify();
                            }));
                        if i == self.ask_role {
                            b.primary()
                        } else {
                            b.secondary()
                        }
                    })),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(space(2))
                    .child(div().flex_1().min_w_0().child(Input::new(input)))
                    .child(
                        Button::new("meeting-ask")
                            .secondary()
                            .small()
                            .label(if self.ask_confirm { "Confirm" } else { "Ask" })
                            .disabled(self.ask_running)
                            .on_click(cx.listener(|this, _, _, cx| this.ask_role(cx))),
                    ),
            )
            .when(self.ask_confirm, |el| {
                el.child(
                    div()
                        .text_size(size::sm())
                        .text_color(Status::Warn.color())
                        .child("This is one Claude call. It costs money. Click Confirm to ask."),
                )
            })
    }

    /// A bordered text panel that scrolls: the context or the answer of one role.
    fn panel(&self, id: &'static str, body: Result<String, String>) -> Stateful<Div> {
        let (text_color, body) = match body {
            Ok(b) => (text::primary(), b),
            Err(e) => (Status::Danger.color(), e),
        };
        div()
            .id(id)
            .debug_selector(move || id.to_string())
            .max_h(space(80))
            .overflow_y_scroll()
            .p(space(3))
            .rounded(radius::md())
            .border_1()
            .border_color(line::border())
            .bg(surface::raised())
            .font_family(font::mono())
            .text_size(size::xs())
            .text_color(text_color)
            .child(body)
    }

    fn role_card(&mut self, role_card: &RoleCard, i: usize) -> Stateful<Div> {
        let scroll = self
            .scrolls
            .entry(role_card.role.clone())
            .or_default()
            .clone();
        let failure = match &role_card.state {
            RoleState::Failed(e) => Some(e.clone()),
            _ => None,
        };
        let empty = role_card.lines.is_empty() && failure.is_none();
        div()
            .id(("meeting-role-card", i))
            .flex()
            .flex_col()
            .min_h_0()
            .min_w_0()
            .rounded(radius::lg())
            .border_1()
            .border_color(line::border())
            .bg(surface::raised())
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_none()
                    .gap(space(2))
                    .p(space(2))
                    .border_b_1()
                    .border_color(line::border())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(font::mono())
                            .text_size(size::sm())
                            .text_color(text::primary())
                            .child(role_card.role.clone()),
                    )
                    .child(
                        div()
                            .text_size(size::xs())
                            .text_color(text::tertiary())
                            .child(card_figures(role_card)),
                    )
                    .child(card_tag(&role_card.state)),
            )
            .child(
                div()
                    .id(("meeting-role-card-lines", i))
                    .track_scroll(&scroll)
                    .overflow_y_scroll()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap(space(1))
                    .p(space(2))
                    .text_size(size::sm())
                    .text_color(text::secondary())
                    .children(role_card.lines.iter().map(|l| div().child(l.clone())))
                    .when(empty, |el| {
                        el.child(
                            div()
                                .text_color(text::tertiary())
                                .child("Waiting for the first line…"),
                        )
                    })
                    .when_some(failure, |el, e| el.child(div().child(e))),
            )
    }

    /// The role cards in a grid whose column count follows its width. The width is known
    /// only after a paint, so a paint that changes the count draws the screen again.
    fn role_cards(&mut self, run: &LiveMeeting, me: EntityId) -> Div {
        let gap = space(2);
        let columns = role_card_columns(self.grid_width.get(), gap)
            .min(run.role_cards.len())
            .max(1);
        self.grid_columns.set(columns);
        let rows = run.role_cards.len().div_ceil(columns).max(1);
        let cells: Vec<_> = run
            .role_cards
            .iter()
            .enumerate()
            .map(|(i, p)| self.role_card(p, i).min_h(ROLE_CARD_MIN_HEIGHT))
            .collect();
        let (width, drawn) = (self.grid_width.clone(), self.grid_columns.clone());
        let cards = run.role_cards.len();
        div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(
                canvas(
                    move |bounds, _, cx| {
                        width.set(bounds.size.width);
                        let fit = role_card_columns(bounds.size.width, gap).min(cards).max(1);
                        if fit != drawn.get() {
                            drawn.set(fit);
                            cx.defer(move |cx| cx.notify(me));
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .child(
                div()
                    .id("meeting-role-cards")
                    .debug_selector(move || format!("meeting-role-cards:{columns}"))
                    .overflow_y_scroll()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .grid()
                            .grid_cols(columns as u16)
                            .grid_rows_min_content(rows as u16)
                            .gap(gap)
                            .min_h_full()
                            .p(gap)
                            .children(cells),
                    ),
            )
    }
}

impl Render for MeetingScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let run = self.live(cx).cloned();
        let input = self.input(window, cx);
        self.ask_field(window, cx);
        let running = run.as_ref().is_some_and(LiveMeeting::running);
        if running {
            // The form hides while a meeting runs. A focused field that is not drawn takes every
            // key, so the screen takes the focus back. The defer runs after the one that
            // focuses a new field.
            let (field, screen) = (input.focus_handle(cx), self.focus.clone());
            window.defer(cx, move |window, cx| {
                if field.is_focused(window) || window.focused(cx).is_none() {
                    window.focus(&screen, cx);
                }
            });
        }
        let product = ProductRef {
            host: self.core.read(cx).remote.clone(),
            id: self.product.clone(),
        };
        let root = div()
            .debug_selector(|| "meeting-screen".into())
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(surface::panel())
            .on_mouse_down(MouseButton::Right, move |e, _, cx| {
                menus::request(cx, Target::Meeting(product.clone()), e.position)
            })
            .child(self.toolbar(run.as_ref(), cx))
            .when(!running, |el| el.child(self.form(&input, cx)));
        let Some(run) = run else {
            return root.child(notice(
                "No meeting on this product since the app started.",
                Some("Write a question above, or run agentsi meet in a terminal.".into()),
            ));
        };
        let roster: Vec<String> = self.roster.iter().map(|(id, _)| id.clone()).collect();
        let mut notes: Vec<String> = Vec::new();
        if !run.question.is_empty() {
            notes.push(run.question.clone());
        }
        if let MeetingState::Failed(e) = &run.state {
            notes.push(e.clone());
        }
        notes.extend(run.warnings.iter().cloned());
        if run.lost_events {
            notes.push("The core dropped some events, so a role card can miss lines.".into());
        }
        root.child(
            div()
                .flex()
                .flex_col()
                .flex_none()
                .gap(space(1))
                .pad_x(space(4))
                .pt(space(2))
                .text_size(size::sm())
                .text_color(text::secondary())
                .children(notes.into_iter().map(|n| div().child(n))),
        )
        .child(
            super::agent_row::row(super::agent_row::meeting_cards(
                &run,
                &roster,
                self.core.read(cx).remote.as_deref(),
                cx,
            ))
            .pad_x(space(4))
            .pt(space(2)),
        )
        .child(self.role_cards(&run, cx.entity_id()))
    }
}

#[cfg(test)]
mod tests {
    use super::CallError;
    use super::{
        Lagged, MeetingEvent, MeetingFeed, MeetingProgress, MeetingProgressParams, MeetingScreen,
        MeetingState, Meetings, Notification, ROLE_CARD_LINES, RoleCard, RoleState, activity,
        cancel, card_figures, card_lines, role_card_columns, status_line,
    };
    use crate::link::Link;
    use crate::link::tests::FakeCore;
    use crate::model::CoreState;
    use agentsi_proto::Event as _;
    use agentsi_proto::call_api::CallGetResult;
    use agentsi_proto::events::MeetingEventParams;
    use agentsi_proto::meeting_api::{MeetingAskResult, MeetingStartResult};
    use agentsi_proto::rpc::V2;
    use gpui::{AppContext as _, Entity, Focusable as _, TestAppContext, VisualTestContext};
    use serde_json::json;
    use std::os::unix::net::UnixStream;
    use std::sync::Arc;

    fn note<E: agentsi_proto::Event>(params: &E::Params) -> Notification {
        Notification {
            jsonrpc: V2,
            method: E::NAME.into(),
            params: serde_json::to_value(params).unwrap(),
        }
    }

    fn progress(stage: &str, phase: &str, f: impl Fn(&mut MeetingProgressParams)) -> Notification {
        let mut p = MeetingProgressParams {
            meeting: "m1".into(),
            product: "alpha".into(),
            stage: stage.into(),
            phase: phase.into(),
            ..MeetingProgressParams::default()
        };
        f(&mut p);
        note::<MeetingProgress>(&p)
    }

    fn line(role: &str, text: &str) -> Notification {
        let body =
            json!({"type": "assistant", "message": {"content": [{"type": "text", "text": text}]}});
        note::<MeetingEvent>(&MeetingEventParams {
            meeting: "m1".into(),
            role: role.into(),
            line: body.to_string(),
        })
    }

    struct Ui<'a> {
        screen: Entity<MeetingScreen>,
        core: Entity<CoreState>,
        feed: Entity<MeetingFeed>,
        fake: FakeCore,
        cx: &'a mut VisualTestContext,
    }

    /// A link with no reader thread: a thread of its own would wake a task under the test
    /// scheduler, which aborts the test binary. A test hands each reply to the screen itself.
    fn ui(cx: &mut TestAppContext) -> Ui<'_> {
        cx.update(agentsi_ui::init);
        let (end, other) = UnixStream::pair().unwrap();
        let fake = FakeCore(other);
        let feed = cx.new(|_| MeetingFeed(Meetings::default()));
        let core = cx.new(|_| CoreState {
            meetings: Some(feed.clone()),
            ..CoreState::new(Arc::new(Link::for_tests(end)))
        });
        let for_view = core.clone();
        let (screen, cx) =
            cx.add_window_view(|_, cx| MeetingScreen::new("alpha".into(), for_view, cx));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let mut fake = fake;
        assert_eq!(fake.request()["method"], "roles.list");
        Ui {
            screen,
            core,
            feed,
            fake,
            cx,
        }
    }

    impl Ui<'_> {
        fn ask(&mut self, question: &str) {
            let question = question.to_string();
            self.screen.update_in(self.cx, |s, window, cx| {
                let input = s.input.clone().unwrap();
                input.update(cx, |i, cx| i.set_value(question, window, cx));
                s.start(cx);
            });
        }

        fn feed(&mut self, n: &Notification) {
            self.feed.update(self.cx, |f, cx| {
                f.0.apply(n);
                cx.notify();
            });
            self.cx.update(|window, cx| window.draw(cx).clear(cx));
        }

        /// Gives the screen the reply of `meeting.start`, as the task of `start` does.
        fn start_reply(&mut self, name: &str, result: Result<MeetingStartResult, CallError>) {
            self.screen
                .update(self.cx, |s, cx| s.start_replied(name, result, cx));
        }
    }

    #[gpui::test]
    fn a_running_meeting_moves_the_focus_from_the_hidden_field_to_the_screen(
        cx: &mut TestAppContext,
    ) {
        let mut ui = ui(cx);
        ui.cx.run_until_parked();
        let (field, screen) = ui.screen.read_with(ui.cx, |s, cx| {
            (s.input.clone().unwrap().focus_handle(cx), s.focus.clone())
        });
        ui.cx
            .update(|window, _| assert!(field.is_focused(window), "the field starts focused"));
        ui.feed(&progress("start", "start", |p| p.meeting = "m1".into()));
        ui.cx.run_until_parked();
        ui.cx.update(|window, _| {
            assert!(
                !field.is_focused(window),
                "the hidden field keeps the focus"
            );
            assert!(screen.is_focused(window), "the screen takes the focus");
        });
    }

    #[gpui::test]
    fn an_empty_question_starts_nothing(cx: &mut TestAppContext) {
        let mut ui = ui(cx);
        ui.ask("   ");
        ui.screen.read_with(ui.cx, |s, _| {
            assert_eq!(s.message.as_deref(), Some("Write the question first."));
            assert!(s.starting.is_none());
        });
    }

    #[gpui::test]
    fn start_sends_the_question_and_a_second_start_waits(cx: &mut TestAppContext) {
        let mut ui = ui(cx);
        ui.ask("  Why now?  ");
        let req = ui.fake.request();
        assert_eq!(req["method"], "meeting.start");
        assert_eq!(req["params"]["product"], "alpha");
        assert_eq!(req["params"]["question"], "Why now?");
        assert!(req["params"].get("roles").is_none());
        let name = req["params"]["meeting"].as_str().unwrap().to_string();
        assert!(name.starts_with("app-alpha-"), "{name}");

        ui.ask("Again?");
        let started = ui.screen.read_with(ui.cx, |s, _| s.starting.clone());
        assert_eq!(started.as_deref(), Some(name.as_str()));

        let shown = name.clone();
        ui.feed(&progress("start", "start", move |p| {
            p.meeting = shown.clone()
        }));
        let reply = MeetingStartResult {
            meeting: name.clone(),
            minutes: json!({"id": "2026-a"}),
            usage: Vec::new(),
            total_cost_usd: 0.0,
        };
        ui.start_reply(&name, Ok(reply));
        ui.screen.read_with(ui.cx, |s, _| {
            assert!(s.message.is_none());
            assert!(s.starting.is_none());
        });
        // No `done` event came, so the reply ended the meeting.
        ui.feed.read_with(ui.cx, |f, _| {
            assert_eq!(f.0.minutes_of("alpha"), Some("2026-a"));
        });
    }

    #[gpui::test]
    fn listen_shows_after_the_minutes_of_the_meeting_have_a_call(cx: &mut TestAppContext) {
        let (nav, mut requests) = crate::nav::Nav::channel();
        cx.update(|cx| cx.set_global(nav));
        let mut ui = ui(cx);
        ui.ask("Why now?");
        let req = ui.fake.request();
        let name = req["params"]["meeting"].as_str().unwrap().to_string();
        let shown = name.clone();
        ui.feed(&progress("start", "start", move |p| {
            p.meeting = shown.clone()
        }));
        let reply = MeetingStartResult {
            meeting: name.clone(),
            minutes: json!({"id": "2026-a"}),
            usage: Vec::new(),
            total_cost_usd: 0.0,
        };
        ui.start_reply(&name, Ok(reply));
        ui.cx.update(|window, cx| window.draw(cx).clear(cx));
        // The meeting ended: the screen asks whether the minutes have a call.
        let ask = ui.fake.request();
        assert_eq!(ask["method"], "call.get");
        assert_eq!(
            ask["params"],
            json!({"product": "alpha", "minutes_id": "2026-a"})
        );
        assert!(ui.cx.debug_bounds("button:meeting-minutes").is_some());
        assert!(ui.cx.debug_bounds("button:meeting-listen").is_none());

        let call = |extra: serde_json::Value| -> CallGetResult {
            let mut v = json!({"product": "alpha", "minutes_id": "2026-a", "question": "Q?",
                "segments": [], "timed": true, "heard": false});
            v.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            serde_json::from_value(v).unwrap()
        };
        ui.screen.update(ui.cx, |s, cx| {
            s.call_loaded("2026-a".into(), Ok(call(json!({}))), cx)
        });
        ui.cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(ui.cx.debug_bounds("button:meeting-listen").is_none());

        ui.screen.update(ui.cx, |s, cx| {
            let audio = json!({"audio": {"format": "opus", "bytes": 10}});
            s.call_loaded("2026-a".into(), Ok(call(audio)), cx)
        });
        ui.cx.update(|window, cx| window.draw(cx).clear(cx));
        let listen = ui
            .cx
            .debug_bounds("button:meeting-listen")
            .expect("a Listen button");
        ui.cx
            .simulate_click(listen.center(), gpui::Modifiers::none());
        assert_eq!(
            requests.try_recv().unwrap(),
            crate::nav::ScreenRequest::call("alpha", "2026-a")
        );
    }

    #[test]
    fn a_cancel_that_finds_no_meeting_ends_it_here() {
        let mut m = Meetings::default();
        m.apply(&progress("start", "start", |_| {}));
        assert!(!m.cancel_replied("alpha", "m1", true));
        assert!(m.live("alpha").unwrap().running());
        assert!(m.cancel_replied("alpha", "m1", false));
        assert!(!m.live("alpha").unwrap().running());
    }

    #[gpui::test]
    fn cancel_names_the_meeting_that_runs(cx: &mut TestAppContext) {
        let mut ui = ui(cx);
        ui.ask("Why now?");
        let start = ui.fake.request();
        let name = start["params"]["meeting"].as_str().unwrap().to_string();
        let first = name.clone();
        ui.feed(&progress("start", "start", move |p| {
            p.meeting = first.clone();
            p.note = Some("Why now?".into());
        }));
        let (core, cx) = (ui.core.clone(), &mut *ui.cx);
        cx.update(|_, cx| cancel("alpha", &core, cx));
        let req = ui.fake.request();
        assert_eq!(req["method"], "meeting.cancel");
        assert_eq!(req["params"]["meeting"], json!(name));

        // The run shows the reason, so the error of the reply adds no second line.
        let last = name.clone();
        ui.feed(&progress("done", "end", move |p| {
            p.meeting = last.clone();
            p.error = Some("Canceled.".into());
        }));
        ui.start_reply(&name, Err(CallError::Link("Canceled.".into())));
        ui.screen
            .read_with(ui.cx, |s, _| assert!(s.message.is_none()));
    }

    #[gpui::test]
    fn a_start_that_reaches_no_run_shows_its_error(cx: &mut TestAppContext) {
        let mut ui = ui(cx);
        ui.ask("Why now?");
        let req = ui.fake.request();
        let name = req["params"]["meeting"].as_str().unwrap().to_string();
        ui.start_reply(&name, Err(CallError::Link("Unknown product".into())));
        let message = ui.screen.read_with(ui.cx, |s, _| s.message.clone());
        assert!(message.unwrap().contains("Unknown product"));
    }

    #[gpui::test]
    fn two_cores_with_the_same_product_id_share_no_meeting(cx: &mut TestAppContext) {
        use crate::model::take_event;
        use crate::model::two_cores::{methods, two_cores};
        cx.update(agentsi_ui::init);
        let mut t = two_cores(cx);
        let local = t.cores.local.clone();
        let studio = t.cores.of(Some("studio")).unwrap().clone();
        for core in [&local, &studio] {
            let feed = cx.new(|_| MeetingFeed(Meetings::default()));
            core.update(cx, |s, _| s.meetings = Some(feed));
        }
        let shown = |core: &Entity<CoreState>, cx: &mut TestAppContext| {
            core.read_with(cx, |s, cx| {
                let feed = s.meetings.as_ref().unwrap().read(cx);
                feed.0.live("alpha").map(|r| r.meeting.clone())
            })
        };
        let mut a = cx.to_async();
        take_event(&studio, &progress("start", "start", |_| {}), &mut a);
        assert_eq!(shown(&studio, cx).as_deref(), Some("m1"));
        assert_eq!(shown(&local, cx), None);

        // A local meeting of the same product and the same name stays on its own feed.
        take_event(&local, &progress("start", "start", |_| {}), &mut a);
        take_event(&studio, &line("dev", "On the host"), &mut a);
        let lines = |core: &Entity<CoreState>, cx: &mut TestAppContext| {
            core.read_with(cx, |s, cx| {
                let feed = s.meetings.as_ref().unwrap().read(cx);
                feed.0.live("alpha").unwrap().role_cards.len()
            })
        };
        assert_eq!(lines(&studio, cx), 1);
        assert_eq!(lines(&local, cx), 0);

        // A cancel of the host reaches its core only, and a lost host ends only its meeting.
        cx.update(|cx| cancel("alpha", &studio, cx));
        assert_eq!(methods(&mut t.studio), ["meeting.cancel"]);
        assert_eq!(methods(&mut t.local), Vec::<String>::new());
        studio.update(cx, |s, cx| s.meetings_lost(cx));
        let running = |core: &Entity<CoreState>, cx: &mut TestAppContext| {
            core.read_with(cx, |s, cx| {
                let feed = s.meetings.as_ref().unwrap().read(cx);
                feed.0.live("alpha").unwrap().running()
            })
        };
        assert!(!running(&studio, cx));
        assert!(running(&local, cx));
    }

    #[gpui::test]
    fn a_meeting_screen_of_a_host_starts_its_meeting_on_that_core(cx: &mut TestAppContext) {
        use crate::model::two_cores::{methods, two_cores};
        cx.update(agentsi_ui::init);
        let mut t = two_cores(cx);
        let studio = t.cores.of(Some("studio")).unwrap().clone();
        let (screen, cx) =
            cx.add_window_view(|_, cx| MeetingScreen::new("alpha".into(), studio, cx));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        screen.update_in(cx, |s, window, cx| {
            let input = s.input.clone().unwrap();
            input.update(cx, |i, cx| i.set_value("What next?", window, cx));
            s.start(cx);
        });
        assert_eq!(methods(&mut t.studio), ["roles.list", "meeting.start"]);
        assert_eq!(methods(&mut t.local), Vec::<String>::new());
    }

    #[gpui::test]
    fn cancel_with_no_running_meeting_sends_nothing(cx: &mut TestAppContext) {
        let ui = ui(cx);
        let core = ui.core.clone();
        ui.cx.update(|_, cx| cancel("alpha", &core, cx));
        ui.cx.update(|_, cx| cancel("other", &core, cx));
        ui.fake.0.set_nonblocking(true).unwrap();
        let mut byte = [0u8; 1];
        let read = std::io::Read::read(&mut &ui.fake.0, &mut byte);
        assert_eq!(read.unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
    }

    #[gpui::test]
    fn the_screen_draws_in_each_state(cx: &mut TestAppContext) {
        let mut ui = ui(cx);
        ui.feed(&progress("start", "start", |p| {
            p.note = Some("Why?".into())
        }));
        ui.feed(&progress("role", "start", |p| p.role = Some("dev".into())));
        ui.feed(&line("dev", "Hello"));
        ui.feed(&progress("warning", "end", |p| {
            p.note = Some("Careful.".into())
        }));
        ui.feed(&progress("role", "end", |p| {
            p.role = Some("qa".into());
            p.error = Some("boom".into());
        }));
        ui.feed(&progress("done", "end", |p| p.note = Some("2026-a".into())));
        ui.feed(&progress("start", "start", |p| p.meeting = "m2".into()));
        ui.feed(&progress("done", "end", |p| {
            p.meeting = "m2".into();
            p.error = Some("Canceled.".into());
        }));
    }

    #[test]
    fn the_stream_shows_text_tools_and_the_structured_answer() {
        let text = json!({"type": "assistant", "message": {"content": [
            {"type": "text", "text": "First\n\nSecond"},
            {"type": "tool_use", "name": "Read", "input": {"file_path": "docs/a.md"}},
            {"type": "tool_use", "name": "Other", "input": {}},
        ]}});
        assert_eq!(
            card_lines(&text.to_string()),
            ["First", "Second", "Read: docs/a.md", "Other"]
        );
        let answer = json!({"type": "assistant", "message": {"content": [
            {"type": "tool_use", "name": "StructuredOutput", "input": {
                "answer": "My view", "priorities": [{"title": "Ship"}, {"title": "Test"}]}},
        ]}});
        assert_eq!(
            card_lines(&answer.to_string()),
            ["My view", "1. Ship", "2. Test"]
        );
        assert!(card_lines("not json").is_empty());
        assert!(card_lines(r#"{"type":"result","result":"x"}"#).is_empty());
    }

    #[test]
    fn a_meeting_fills_its_role_cards_and_ends_with_its_minutes() {
        let mut m = Meetings::default();
        assert!(m.apply(&progress("start", "start", |p| p.note = Some("Why?".into()))));
        m.apply(&progress("index", "start", |_| {}));
        assert_eq!(m.live("alpha").unwrap().stage, "Reading the product");
        m.apply(&progress("role", "start", |p| p.role = Some("dev".into())));
        assert!(m.apply(&line("dev", "Hello")));
        m.apply(&progress("role", "end", |p| {
            p.role = Some("dev".into());
            p.seconds = Some(12.4);
            p.cost_usd = Some(0.03);
        }));
        m.apply(&progress("role", "end", |p| {
            p.role = Some("qa".into());
            p.error = Some("boom".into());
        }));
        let run = m.live("alpha").unwrap();
        assert_eq!(run.question, "Why?");
        assert_eq!(run.role_cards[0].lines, ["Hello"]);
        assert_eq!(run.role_cards[0].state, RoleState::Done);
        assert_eq!(card_figures(&run.role_cards[0]), "12 s · $0.0300");
        assert_eq!(run.role_cards[1].state, RoleState::Failed("boom".into()));
        assert_eq!(status_line(run), "The roles answer · $0.0300 so far");
        m.apply(&progress("done", "end", |p| {
            p.note = Some("2026-a".into());
            p.cost_usd = Some(0.5);
        }));
        let run = m.live("alpha").unwrap();
        assert_eq!(run.state, MeetingState::Done("2026-a".into()));
        assert_eq!(status_line(run), "Minutes 2026-a · $0.5000");
    }

    fn assistant(block: serde_json::Value) -> String {
        json!({"type": "assistant", "message": {"content": [block]}}).to_string()
    }

    fn tool(name: &str, input: serde_json::Value) -> String {
        assistant(json!({"type": "tool_use", "name": name, "input": input}))
    }

    #[test]
    fn each_line_kind_gives_its_activity_word() {
        let read = tool("Read", json!({"file_path": "/work/docs/plan.md"}));
        assert_eq!(activity(&read).as_deref(), Some("Reading plan.md"));
        let grep = tool("Grep", json!({"pattern": "todo"}));
        assert_eq!(activity(&grep).as_deref(), Some("Reading todo"));
        assert_eq!(
            activity(&tool("Glob", json!({}))).as_deref(),
            Some("Reading")
        );
        let mcp = tool("mcp__agentsi__search", json!({"query": "x"}));
        assert_eq!(activity(&mcp).as_deref(), Some("Searching"));
        let text = assistant(json!({"type": "text", "text": "Hi"}));
        assert_eq!(activity(&text).as_deref(), Some("Writing"));
        let out = tool("StructuredOutput", json!({"answer": "A"}));
        assert_eq!(activity(&out).as_deref(), Some("Answering"));
        assert_eq!(activity(&tool("Bash", json!({}))), None, "an unmapped tool");
        assert_eq!(activity(r#"{"type":"system"}"#), None);
        assert_eq!(activity("not json"), None);
    }

    #[test]
    fn a_card_shows_only_what_an_event_set() {
        use agentsi_ui::tokens::WorkState::{Done, Failed, Repairing, Working};
        let mut m = Meetings::default();
        m.apply(&progress("start", "start", |_| {}));
        assert_eq!(
            m.live("alpha").unwrap().card("dev"),
            None,
            "no event for dev yet"
        );
        m.apply(&progress("role", "start", |p| p.role = Some("dev".into())));
        assert_eq!(
            m.live("alpha").unwrap().card("dev"),
            Some((Working, "Starting".into()))
        );
        let read = note::<MeetingEvent>(&MeetingEventParams {
            meeting: "m1".into(),
            role: "dev".into(),
            line: tool("Read", json!({"file_path": "a/b.rs"})),
        });
        m.apply(&read);
        assert_eq!(
            m.live("alpha").unwrap().card("dev"),
            Some((Working, "Reading b.rs".into()))
        );
        m.apply(&progress("role", "end", |p| {
            p.role = Some("dev".into());
            p.seconds = Some(12.4);
            p.cost_usd = Some(0.03);
        }));
        assert_eq!(
            m.live("alpha").unwrap().card("dev"),
            Some((Done, "Done, 12 s · $0.0300".into()))
        );
        m.apply(&progress("role", "end", |p| {
            p.role = Some("qa".into());
            p.error = Some("boom".into());
        }));
        assert_eq!(
            m.live("alpha").unwrap().card("qa"),
            Some((Failed, "Failed".into()))
        );
        // The PM: minutes, then the check, then the repair.
        m.apply(&progress("synthesis", "start", |p| {
            p.role = Some("pm".into())
        }));
        assert_eq!(
            m.live("alpha").unwrap().card("pm"),
            Some((Working, "Writing the minutes".into()))
        );
        m.apply(&progress("synthesis", "end", |p| {
            p.role = Some("pm".into())
        }));
        m.apply(&progress("check", "start", |_| {}));
        assert_eq!(
            m.live("alpha").unwrap().card("pm"),
            Some((Working, "Checking".into()))
        );
        m.apply(&progress("synthesis", "start", |p| {
            p.role = Some("pm".into());
            p.note = Some("repair".into());
        }));
        assert_eq!(
            m.live("alpha").unwrap().card("pm").map(|c| c.0),
            Some(Repairing)
        );
    }

    #[test]
    fn a_late_event_of_an_older_meeting_changes_nothing() {
        let mut m = Meetings::default();
        m.apply(&progress("start", "start", |p| p.meeting = "new".into()));
        m.apply(&progress("role", "start", |p| {
            p.meeting = "new".into();
            p.role = Some("dev".into());
        }));
        let old = progress("role", "end", |p| p.role = Some("qa".into()));
        assert!(!m.apply(&old));
        let run = m.live("alpha").unwrap();
        assert_eq!((run.meeting.as_str(), run.role_cards.len()), ("new", 1));
    }

    #[test]
    fn a_meeting_that_ended_gives_way_to_any_event_of_another() {
        let mut m = Meetings::default();
        m.apply(&progress("done", "end", |p| p.note = Some("2026-a".into())));
        assert_eq!(m.minutes_of("alpha"), Some("2026-a"));
        assert!(m.apply(&progress("role", "start", |p| {
            p.meeting = "m2".into();
            p.role = Some("dev".into());
        })));
        assert_eq!(m.live("alpha").unwrap().meeting, "m2");
        assert_eq!(m.minutes_of("alpha"), None);
    }

    #[test]
    fn finish_ends_a_meeting_whose_done_event_was_lost() {
        let mut m = Meetings::default();
        m.apply(&progress("role", "start", |p| p.role = Some("dev".into())));
        assert!(!m.finish("alpha", "other", MeetingState::Done("x".into())));
        assert!(m.finish("alpha", "m1", MeetingState::Done("2026-a".into())));
        let run = m.live("alpha").unwrap();
        assert_eq!(run.state, MeetingState::Done("2026-a".into()));
        assert!(matches!(run.role_cards[0].state, RoleState::Failed(_)));
        assert!(!m.finish("alpha", "m1", MeetingState::Done("again".into())));
    }

    #[test]
    fn a_new_meeting_of_a_product_replaces_the_last_one() {
        let mut m = Meetings::default();
        m.apply(&progress("role", "start", |p| p.role = Some("dev".into())));
        m.apply(&progress("start", "start", |p| p.meeting = "m2".into()));
        let run = m.live("alpha").unwrap();
        assert_eq!((run.meeting.as_str(), run.role_cards.len()), ("m2", 0));
    }

    #[test]
    fn a_line_of_an_unknown_meeting_changes_nothing() {
        let mut m = Meetings::default();
        assert!(!m.apply(&line("dev", "Hello")));
    }

    #[test]
    fn a_role_card_keeps_only_its_last_lines() {
        let mut p = RoleCard::new("dev");
        p.push((0..ROLE_CARD_LINES + 5).map(|i| i.to_string()).collect());
        assert_eq!(p.lines.len(), ROLE_CARD_LINES);
        assert_eq!(p.lines[0], "5");
    }

    #[test]
    fn the_role_card_grid_takes_3_2_or_1_columns_by_width() {
        let gap = gpui::px(8.);
        let columns = [1200., 800., 400.].map(|w| role_card_columns(gpui::px(w), gap));
        assert_eq!(columns, [3, 2, 1]);
        assert_eq!(role_card_columns(gpui::px(100.), gap), 1);
    }

    #[test]
    fn a_canceled_meeting_stops_its_running_role_cards() {
        let mut m = Meetings::default();
        m.apply(&progress("role", "start", |p| p.role = Some("dev".into())));
        m.apply(&progress("done", "end", |p| {
            p.error = Some("Canceled.".into())
        }));
        let run = m.live("alpha").unwrap();
        assert_eq!(run.state, MeetingState::Failed("Canceled.".into()));
        assert!(matches!(run.role_cards[0].state, RoleState::Failed(_)));
    }

    #[test]
    fn lost_events_and_a_lost_link_mark_only_a_running_meeting() {
        let mut m = Meetings::default();
        m.apply(&progress("role", "start", |p| p.role = Some("dev".into())));
        let lagged = Notification {
            jsonrpc: V2,
            method: Lagged::NAME.into(),
            params: json!({"missed": 2}),
        };
        assert!(m.apply(&lagged));
        assert!(m.live("alpha").unwrap().lost_events);
        assert!(!m.apply(&lagged));
        assert!(m.link_lost());
        assert!(!m.link_lost());
        let run = m.live("alpha").unwrap();
        assert!(!run.running());
        assert!(matches!(run.role_cards[0].state, RoleState::Failed(_)));
    }

    fn roster_of(ids: &[&str]) -> agentsi_proto::roles_api::RolesListResult {
        let roster: Vec<_> = ids
            .iter()
            .map(|id| {
                json!({"id": id, "role": null, "source": null, "model": null,
                             "effort": null, "error": null})
            })
            .collect();
        serde_json::from_value(json!({"product": "alpha", "roster": roster, "overlays": [],
                                      "globals": [], "warnings": []}))
        .unwrap()
    }

    #[gpui::test]
    fn the_checked_roles_go_to_the_start_and_the_pm_stays_on(cx: &mut TestAppContext) {
        let mut ui = ui(cx);
        ui.screen.update(ui.cx, |s, cx| {
            s.roster_loaded(Ok(roster_of(&["pm", "dev", "qa"])), cx)
        });
        ui.screen.update(ui.cx, |s, cx| {
            s.toggle_attendee(0, false, cx);
            s.toggle_attendee(1, false, cx);
        });
        ui.ask("Why?");
        let req = ui.fake.request();
        assert_eq!(req["params"]["roles"], json!(["pm", "qa"]));
    }

    #[gpui::test]
    fn ask_one_role_waits_for_one_confirm_then_sends_the_call(cx: &mut TestAppContext) {
        let mut ui = ui(cx);
        ui.screen.update(ui.cx, |s, cx| {
            s.roster_loaded(Ok(roster_of(&["pm", "dev"])), cx)
        });
        ui.cx.update(|window, cx| window.draw(cx).clear(cx));
        ui.screen.update_in(ui.cx, |s, window, cx| {
            s.ask_role = 1;
            let input = s.ask_input.clone().unwrap();
            input.update(cx, |i, cx| i.set_value("Is it safe?", window, cx));
            s.ask_role(cx);
        });
        assert!(ui.screen.read_with(ui.cx, |s, _| s.ask_confirm));
        ui.fake.0.set_nonblocking(true).unwrap();
        assert!(
            agentsi_proto::frame::read_frame(&mut ui.fake.0)
                .ok()
                .flatten()
                .is_none(),
            "nothing is sent before the Confirm"
        );
        ui.fake.0.set_nonblocking(false).unwrap();
        ui.screen.update(ui.cx, |s, cx| s.ask_role(cx));
        let req = ui.fake.request();
        assert_eq!(req["method"], "meeting.ask");
        assert_eq!(req["params"]["role"], "dev");
        assert_eq!(req["params"]["question"], "Is it safe?");
        let reply = MeetingAskResult {
            answer: "Yes.".into(),
            usage: agentsi_proto::story_api::StoryUsage {
                role: "dev".into(),
                model: "m".into(),
                input_tokens: 0,
                output_tokens: 0,
                cache_read: 0,
                cache_write: 0,
                cost_usd: 0.0,
                duration_ms: 0,
            },
            warnings: Vec::new(),
        };
        ui.screen
            .update(ui.cx, |s, cx| s.asked("dev".into(), Ok(reply), cx));
        ui.cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(ui.cx.debug_bounds("meeting-answer").is_some());
    }

    #[gpui::test]
    fn show_the_context_calls_data_snapshot_and_shows_the_markdown(cx: &mut TestAppContext) {
        let mut ui = ui(cx);
        ui.screen.update(ui.cx, |s, cx| s.show_context(cx));
        let req = ui.fake.request();
        assert_eq!(req["method"], "data.snapshot");
        assert_eq!(req["params"]["product"], "alpha");
        ui.screen.update(ui.cx, |s, cx| {
            s.context = Some(Ok("# Context".into()));
            cx.notify();
        });
        ui.cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(ui.cx.debug_bounds("meeting-context-panel").is_some());
    }
}
