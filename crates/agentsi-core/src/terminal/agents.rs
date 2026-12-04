//! The agent tree of a terminal. Two sources write it: the OSC 7501 records with an id, and
//! the Claude Code hooks. After the first OSC 7501 record with an id, the hooks do not write.

use agentsi_proto::events::ProgramState;
use agentsi_proto::terminal_api::{AgentRecord, AgentTokens};
use agentsi_proto::voice_api::HookKind;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// The most records of one tree, as in the OSC 7501 store of the screen.
const MAX_RECORDS: usize = 256;
/// The `app` of the records that the hooks make.
const CLAUDE_CODE: &str = "claude-code";
/// The agent type of an `Agent` call that names none.
const DEFAULT_TYPE: &str = "general-purpose";

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// The task of an `Agent` call, for the next subagent of its type.
struct Queued {
    agent_type: String,
    task: String,
    /// The calling agent, or an empty string for the program itself.
    parent: String,
}

struct Entry {
    /// The count of the last change, so the record changed longest ago is known.
    touched: u64,
    record: AgentRecord,
}

/// What a hook did to the tree.
#[derive(Debug, Default)]
pub struct Hooked {
    pub changed: bool,
    /// The agent that stopped and its transcript, for its tokens.
    pub stopped: Option<(String, PathBuf)>,
}

#[derive(Default)]
pub struct Tree {
    /// In the order of the first start.
    entries: Vec<Entry>,
    clock: u64,
    /// true after the program sent an OSC 7501 record with an id.
    osc: bool,
    queued: VecDeque<Queued>,
}

impl Tree {
    pub fn records(&self) -> Vec<AgentRecord> {
        self.entries.iter().map(|e| e.record.clone()).collect()
    }

    fn find(&self, id: &str) -> Option<usize> {
        self.entries.iter().position(|e| e.record.id == id)
    }

    /// Adds or replaces the record of its id. At the limit, the record changed longest ago goes.
    fn put(&mut self, record: AgentRecord) {
        self.clock += 1;
        if let Some(i) = self.find(&record.id) {
            self.entries[i] = Entry {
                touched: self.clock,
                record,
            };
            return;
        }
        if self.entries.len() >= MAX_RECORDS
            && let Some(oldest) = (0..self.entries.len()).min_by_key(|&i| self.entries[i].touched)
        {
            self.entries.remove(oldest);
        }
        self.entries.push(Entry {
            touched: self.clock,
            record,
        });
    }

    /// An OSC 7501 record with an id. The id path gives the parent: `a/b` hangs from `a`.
    pub fn osc_put(
        &mut self,
        id: &str,
        app: &str,
        title: &str,
        message: &str,
        state: ProgramState,
        now: u64,
    ) -> bool {
        if !self.osc {
            self.osc = true;
            self.entries.clear();
            self.queued.clear();
        }
        let before = self.find(id).map(|i| self.entries[i].record.clone());
        let started_ms = before.as_ref().map_or(now, |r| r.started_ms);
        let ended_ms =
            finished(state).then(|| before.as_ref().and_then(|r| r.ended_ms).unwrap_or(now));
        let record = AgentRecord {
            id: id.to_string(),
            parent: id.rsplit_once('/').map_or("", |(p, _)| p).to_string(),
            app: app.to_string(),
            agent_type: title.to_string(),
            task: message.to_string(),
            state,
            started_ms,
            ended_ms,
            tokens: before.as_ref().and_then(|r| r.tokens),
        };
        if before.as_ref() == Some(&record) {
            return false;
        }
        self.put(record);
        true
    }

    /// The program removed the OSC 7501 record `id` and the records beneath it. An empty id
    /// removes all.
    pub fn osc_clear(&mut self, id: &str) -> bool {
        if !self.osc {
            return false;
        }
        let prefix = format!("{id}/");
        let before = self.entries.len();
        self.entries
            .retain(|e| !id.is_empty() && e.record.id != id && !e.record.id.starts_with(&prefix));
        self.entries.len() != before
    }

    /// The screen dropped the OSC 7501 record `id` at its limit. The records beneath it stay.
    pub fn osc_evicted(&mut self, id: &str) -> bool {
        if !self.osc {
            return false;
        }
        let Some(i) = self.find(id) else {
            return false;
        };
        self.entries.remove(i);
        true
    }

    /// A Claude Code hook. `PreToolUse` of `Agent` queues its task by agent type, and the next
    /// `SubagentStart` of that type takes the oldest one.
    pub fn hook(&mut self, event: HookKind, payload: &Value, now: u64) -> Hooked {
        if self.osc {
            return Hooked::default();
        }
        match event {
            HookKind::PreToolUse => {
                if matches!(text(payload, "tool_name"), "Agent" | "Task") {
                    let input = &payload["tool_input"];
                    let agent_type = Some(text(input, "subagent_type"))
                        .filter(|t| !t.is_empty())
                        .unwrap_or(DEFAULT_TYPE);
                    self.queued.push_back(Queued {
                        agent_type: agent_type.to_string(),
                        task: text(input, "description").to_string(),
                        parent: text(payload, "agent_id").to_string(),
                    });
                    if self.queued.len() > MAX_RECORDS {
                        self.queued.pop_front();
                    }
                }
                Hooked::default()
            }
            HookKind::SubagentStart => Hooked {
                changed: self.start(text(payload, "agent_id"), text(payload, "agent_type"), now),
                stopped: None,
            },
            HookKind::SubagentStop => {
                let id = text(payload, "agent_id");
                let changed = self.stop(id, now);
                let path = text(payload, "agent_transcript_path");
                Hooked {
                    changed,
                    stopped: (changed && !path.is_empty())
                        .then(|| (id.to_string(), PathBuf::from(path))),
                }
            }
            HookKind::UserPromptSubmit => Hooked {
                changed: self.clear_finished(),
                stopped: None,
            },
            _ => Hooked::default(),
        }
    }

    fn start(&mut self, id: &str, agent_type: &str, now: u64) -> bool {
        if id.is_empty() || self.find(id).is_some() {
            return false;
        }
        let (task, parent) = match self
            .queued
            .iter()
            .position(|q| q.agent_type == agent_type)
            .and_then(|i| self.queued.remove(i))
        {
            Some(q) => (q.task, q.parent),
            None => (String::new(), String::new()),
        };
        // A parent that already left the tree leaves the subagent under the program.
        let parent = if self.find(&parent).is_some() {
            parent
        } else {
            String::new()
        };
        self.put(AgentRecord {
            id: id.to_string(),
            parent,
            app: CLAUDE_CODE.to_string(),
            agent_type: agent_type.to_string(),
            task,
            state: ProgramState::Working,
            started_ms: now,
            ended_ms: None,
            tokens: None,
        });
        true
    }

    fn stop(&mut self, id: &str, now: u64) -> bool {
        let Some(i) = self.find(id) else {
            return false;
        };
        let mut record = self.entries[i].record.clone();
        if record.state == ProgramState::Done {
            return false;
        }
        record.state = ProgramState::Done;
        record.ended_ms = Some(now);
        self.put(record);
        true
    }

    /// The tokens of an agent that stopped.
    pub fn set_tokens(&mut self, id: &str, tokens: AgentTokens) -> bool {
        let Some(i) = self.find(id) else {
            return false;
        };
        let mut record = self.entries[i].record.clone();
        if self.osc || record.tokens == Some(tokens) {
            return false;
        }
        record.tokens = Some(tokens);
        self.put(record);
        true
    }

    /// A new prompt: the records that are done or in error go, with the tasks that no
    /// subagent took. A finished record stays while a record beneath it works.
    fn clear_finished(&mut self) -> bool {
        self.queued.clear();
        let parents: HashMap<&str, &str> = self
            .entries
            .iter()
            .map(|e| (e.record.id.as_str(), e.record.parent.as_str()))
            .collect();
        let mut keep: HashSet<String> = HashSet::new();
        for e in self.entries.iter().filter(|e| !finished(e.record.state)) {
            let mut id = e.record.id.as_str();
            while !id.is_empty() && keep.insert(id.to_string()) {
                id = parents.get(id).copied().unwrap_or_default();
            }
        }
        let before = self.entries.len();
        self.entries.retain(|e| keep.contains(&e.record.id));
        self.entries.len() != before
    }

    /// The program stopped.
    pub fn clear(&mut self) -> bool {
        self.osc = false;
        self.queued.clear();
        let changed = !self.entries.is_empty();
        self.entries.clear();
        changed
    }
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn finished(state: ProgramState) -> bool {
    matches!(state, ProgramState::Done | ProgramState::Error)
}

/// The sum of the `usage` of each model reply in a transcript. The transcript writes one line
/// for each content block of a reply, and each line repeats the `usage` of the reply: a reply
/// counts once, with the `usage` of its last line.
pub fn tokens(path: &Path) -> std::io::Result<AgentTokens> {
    let file = std::fs::File::open(path)?;
    let mut total = AgentTokens::default();
    let mut replies: BTreeMap<String, AgentTokens> = BTreeMap::new();
    for line in std::io::BufReader::new(file).lines() {
        let Ok(line) = serde_json::from_str::<Value>(&line?) else {
            continue;
        };
        let message = &line["message"];
        let Some(usage) = message.get("usage") else {
            continue;
        };
        let n = |key: &str| usage.get(key).and_then(Value::as_u64).unwrap_or(0);
        let reply = AgentTokens {
            input_tokens: n("input_tokens"),
            output_tokens: n("output_tokens"),
            cache_read: n("cache_read_input_tokens"),
            cache_write: n("cache_creation_input_tokens"),
        };
        match message.get("id").and_then(Value::as_str) {
            Some(id) => {
                replies.insert(id.to_string(), reply);
            }
            None => add(&mut total, reply),
        }
    }
    for reply in replies.into_values() {
        add(&mut total, reply);
    }
    Ok(total)
}

fn add(total: &mut AgentTokens, reply: AgentTokens) {
    total.input_tokens += reply.input_tokens;
    total.output_tokens += reply.output_tokens;
    total.cache_read += reply.cache_read;
    total.cache_write += reply.cache_write;
}
