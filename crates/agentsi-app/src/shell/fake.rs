//! A core for the tests and the images of the shell. It answers from [`Data`], on the thread of
//! the test, and keeps what it was asked.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::os::unix::net::UnixStream;
use std::sync::Arc;

use agentsi_proto::frame::{Frame, Kind, read_frame};
use agentsi_proto::rpc::{Notification, V2};
use agentsi_proto::settings_api::SettingsValues;
use futures::channel::mpsc;
use serde_json::{Value, json};

use crate::link::{Link, LinkEvent};

/// What the core has.
#[derive(Clone, Default)]
pub struct Data {
    pub products: Vec<Value>,
    pub terminals: Vec<Value>,
    pub threads: Vec<Value>,
    pub lines: Vec<Value>,
    /// The pending decisions of a project, by its id.
    pub decisions: BTreeMap<String, Vec<Value>>,
    /// The stories of a project.
    pub stories: BTreeMap<String, Vec<Value>>,
    pub tickets: Vec<Value>,
    pub items: Vec<Value>,
    /// The conversation has the items 1 to the first one of `items` too.
    pub older: bool,
    pub queue: Vec<Value>,
    pub draft: Value,
    pub notices: Vec<String>,
    pub files: Vec<Value>,
    /// The answer of `registry.get`, `search.find`, `files.find` and `registry.suggest`.
    pub folders: Vec<Value>,
    pub hits: BTreeMap<String, Vec<Value>>,
    pub found_files: Vec<String>,
    pub found_threads: Vec<Value>,
    pub repos: Vec<Value>,
    /// The methods that do not answer.
    pub silent: Vec<&'static str>,
    /// The first screen of a terminal, by its id.
    pub screens: BTreeMap<String, String>,
    /// The answer of a method, in place of the one of this core.
    pub answers: BTreeMap<&'static str, Value>,
    /// The methods that fail, with the message.
    pub fails: BTreeMap<&'static str, &'static str>,
}

pub fn product(id: &str, name: &str) -> Value {
    json!({"id": id, "name": name, "path": format!("/home/ana/code/{id}"), "archived": false})
}

pub fn terminal(id: &str, product: Option<&str>, title: &str, state: Option<&str>) -> Value {
    let kind = (state == Some("blocked")).then_some("permission");
    json!({"id": id, "argv": ["/bin/zsh"], "cwd": "/home/ana/code/lumen", "product": product,
        "pid": 1, "cols": 80, "rows": 24, "title": title, "state": state, "kind": kind,
        "running": true, "code": null})
}

pub fn thread(id: &str, product: &str, title: Option<&str>, state: &str, at: &str) -> Value {
    json!({"id": id, "product": product, "title": title, "state": state,
        "agent": {"id": "pm", "name": "PM", "model": "opus", "effort": null,
            "provider": {"id": "claude", "name": "Claude", "experimental": false}},
        "created_at": at, "updated_at": at, "archived_at": null, "parent": null, "queued": 0,
        "model": null, "effort": null, "permissions": 0, "work": null,
        "mode": {"now": "read", "can": ["read", "ask", "auto_edit"], "why": null}})
}

/// A message of the agent PM.
pub fn said(seq: i64, text: &str) -> Value {
    item(seq, json!({"kind": "reply", "text": text}))
}

/// An item of the agent PM.
pub fn item(seq: i64, item: Value) -> Value {
    json!({"seq": seq, "turn": null, "at": "2026-12-28T14:32:00Z", "item": item,
        "by": {"agent": "pm", "name": "PM", "provider": null, "model": null}})
}

pub fn line(product: &str, fact: &str, text: &str) -> Value {
    json!({"product": product, "fact": fact, "text": text})
}

pub fn note(method: &str, params: Value) -> Notification {
    Notification {
        jsonrpc: V2,
        method: method.into(),
        params,
    }
}

pub struct FakeCore {
    pub link: Arc<Link>,
    socket: UnixStream,
    events: mpsc::UnboundedSender<LinkEvent>,
    pub data: Data,
    /// The requests that came since the last look.
    pub asked: Vec<Value>,
    channels: u32,
    made: u32,
    /// The window made the link itself, so an answer goes over the socket.
    wire: bool,
}

impl FakeCore {
    /// The core at the end of `stream`, which the window opened.
    pub fn over(stream: UnixStream, data: Data) -> FakeCore {
        stream.set_nonblocking(false).unwrap();
        let mut core = crate::link::tests::FakeCore(stream);
        core.hello();
        core.0.set_nonblocking(true).unwrap();
        FakeCore {
            link: Arc::new(Link::off("the window has its own")),
            socket: core.0,
            events: mpsc::unbounded().0,
            data,
            asked: Vec::new(),
            channels: 0,
            made: 0,
            wire: true,
        }
    }

    pub fn reply(&mut self, message: &Value) {
        if self.wire {
            let frame = Frame::message(&message.to_string());
            self.socket.write_all(&frame.encode()).unwrap();
        } else {
            self.link.take(message);
        }
    }

    pub fn new(data: Data) -> (FakeCore, mpsc::UnboundedReceiver<LinkEvent>) {
        let (end, socket) = UnixStream::pair().unwrap();
        socket.set_nonblocking(true).unwrap();
        let (events, rx) = mpsc::unbounded();
        let core = FakeCore {
            link: Arc::new(Link::for_tests(end)),
            socket,
            events,
            data,
            asked: Vec::new(),
            channels: 0,
            made: 0,
            wire: false,
        };
        (core, rx)
    }

    /// Sends an event.
    pub fn send(&self, method: &str, params: Value) {
        let event = LinkEvent::Notification(note(method, params));
        self.events.unbounded_send(event).unwrap();
    }

    /// The link breaks: each open call and stream ends.
    pub fn stop(&self, why: &str) {
        self.link.lose(why, &self.events);
    }

    /// Answers what came. Gives the number of requests.
    pub fn answer(&mut self) -> usize {
        let mut n = 0;
        while let Ok(Some(frame)) = read_frame(&mut self.socket) {
            let Ok(request) = serde_json::from_slice::<Value>(&frame.payload) else {
                // The bytes or the size of a terminal.
                continue;
            };
            let Some(method) = request["method"].as_str().map(String::from) else {
                continue;
            };
            n += 1;
            let id = request["id"].clone();
            let params = request["params"].clone();
            self.asked.push(request);
            if self.data.silent.contains(&method.as_str()) {
                continue;
            }
            if let Some(why) = self.data.fails.get(method.as_str()) {
                self.link.take(
                    &json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32000,
                    "message": why, "data": {"kind": "unavailable", "hint": ""}}}),
                );
                continue;
            }
            let Some(result) = self.result(&method, &params) else {
                continue;
            };
            self.reply(&json!({"jsonrpc": "2.0", "id": id, "result": result}));
            if method == "terminal.attach" {
                let screen = params["id"].as_str().and_then(|t| self.data.screens.get(t));
                let bytes = screen.cloned().unwrap_or_default().into_bytes();
                let frame = Frame::new(self.channels, Kind::DATA, bytes);
                if self.wire {
                    self.socket.write_all(&frame.encode()).unwrap();
                } else {
                    self.link.take_frame(frame);
                }
            }
        }
        let _ = self.socket.flush();
        n
    }

    fn thread(&mut self, params: &Value) -> Option<&mut Value> {
        let id = params["thread"].clone();
        self.data.threads.iter_mut().find(|t| t["id"] == id)
    }

    fn result(&mut self, method: &str, params: &Value) -> Option<Value> {
        if let Some(answer) = self.data.answers.get(method) {
            return Some(answer.clone());
        }
        let product = params["product"].as_str().unwrap_or_default().to_string();
        Some(match method {
            "core.subscribe" => json!({"topics": params["topics"]}),
            "focus.report" | "terminal.kill" | "threads.draft" => json!({}),
            "settings.get" => serde_json::to_value(SettingsValues {
                values: Default::default(),
            })
            .unwrap(),
            "product.list" => json!({"products": self.data.products}),
            "terminal.list" => json!({"terminals": self.data.terminals}),
            "terminal.agents" => json!({"trees": []}),
            "terminal.attach" => {
                self.channels += 1;
                json!({"channel": self.channels})
            }
            "terminal.create" => {
                self.made += 1;
                let id = format!("new-{}", self.made);
                let title = params["argv"][0].as_str().unwrap_or("sh").to_string();
                let new = terminal(&id, params["product"].as_str(), &title, None);
                self.data.terminals.push(new.clone());
                new
            }
            "core.status" => json!({"version": env!("CARGO_PKG_VERSION"), "data_root": "/d",
                "notices": self.data.notices, "database": null}),
            "activity.lines" => json!({"lines": self.data.lines}),
            "activity.open" => json!({"github": "ok"}),
            "activity.list" => json!({"entries": [], "next": null, "agents": []}),
            "registry.get" => json!({"owner": {"name": "Ana", "language": "English"},
                "products": self.data.folders}),
            "registry.suggest" => json!({"folders": self.data.repos, "complete": true}),
            "registry.add" => {
                let path = params["path"].as_str()?;
                let name = path.rsplit('/').next()?.to_string();
                self.data.products.push(super::fake::product(&name, &name));
                json!({"product": name, "added": true})
            }
            "threads.search" => json!({"threads": self.data.found_threads}),
            "search.find" => {
                let hits = self.data.hits.get(params["kind"].as_str()?).cloned();
                json!({"hits": hits.unwrap_or_default()})
            }
            "files.find" => json!({"paths": self.data.found_files, "truncated": false}),
            "story.list" => {
                json!({"product": product, "stories": self.data.stories.get(&product).cloned().unwrap_or_default()})
            }
            "threads.permissions" => json!({"permissions": []}),
            "ticket.list" => json!({"tickets": self.data.tickets}),
            "files.list" => {
                json!({"path": params["path"], "entries": self.data.files, "truncated": false})
            }
            "git.summary" => json!({"summary": {"repo": "/r", "branch": "main", "changed": 3,
                "head": "a1b2c3d", "ahead": 1, "behind": 0}}),
            "decision.pending" => json!({"decisions": []}),
            "triggers.needs_you" => json!({"runs": []}),
            "product.desk" => json!({
                "product": self.data.products.iter().find(|p| p["id"] == product)?,
                "status": "active", "roles": ["pm", "dev"], "objectives": [],
                "index": {"docs": 12, "commits": 240, "issues": 8, "indexed_at": null, "last_commit": null},
                "pending_decisions": self.data.decisions.get(&product).cloned().unwrap_or_default(),
                "minutes_total": 0, "last_minutes": [],
                "usage": {"rows": 0, "input_tokens": 0, "output_tokens": 0, "cache_read": 0,
                    "cache_write": 0, "cost_usd": 0.0}}),
            "threads.list" => {
                let archived = params["archived"].as_bool().unwrap_or(false);
                let rows: Vec<_> = self
                    .data
                    .threads
                    .iter()
                    .filter(|t| t["archived_at"].is_string() == archived)
                    .collect();
                json!({"threads": rows, "next": null})
            }
            "threads.get" => {
                let items = self.data.items.clone();
                let more = params["before"].is_null() && self.data.older;
                let mut answer = json!({"thread": self.thread(params)?, "items": items,
                    "more_before": more, "more_after": false, "live": null,
                    "queue": self.data.queue,
                    "draft": if self.data.draft.is_null() { json!({}) } else { self.data.draft.clone() }});
                if let Some(before) = params["before"].as_i64() {
                    let page: Vec<i64> = (before - 200..before).filter(|n| *n > 0).collect();
                    answer["items"] = page
                        .iter()
                        .map(|n| said(*n, &format!("Old message {n}")))
                        .collect();
                    answer["more_before"] = json!(page.first().is_some_and(|n| *n > 1));
                }
                answer
            }
            "threads.create" => {
                self.made += 1;
                let id = format!("made-{}", self.made);
                let new = thread(&id, &product, None, "idle", "2026-12-28T15:00:00Z");
                self.data.threads.push(new.clone());
                json!({"thread": new})
            }
            "threads.rename" => {
                let title = params["title"].clone();
                let t = self.thread(params)?;
                t["title"] = title;
                json!({"thread": t})
            }
            "threads.archive" | "threads.restore" => {
                let away = method == "threads.archive";
                let t = self.thread(params)?;
                t["archived_at"] = if away {
                    json!("2026-12-28T15:00:00Z")
                } else {
                    Value::Null
                };
                if away {
                    json!({"thread": t, "work": {"result": "none"}})
                } else {
                    json!({"thread": t})
                }
            }
            "threads.delete" => {
                let id = params["thread"].clone();
                self.data.threads.retain(|t| t["id"] != id);
                json!({"work": {"result": "none"}})
            }
            _ => return None,
        })
    }
}
