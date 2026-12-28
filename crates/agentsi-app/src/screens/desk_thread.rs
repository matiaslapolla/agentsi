//! The present chat screen on one conversation of `threads.*`. It was written for the one
//! conversation of `desk.*`, so this module gives it the items and the states that it knows. The
//! next chat screen (unit U1) replaces the screen and this module.

use agentsi_proto::desk_session_api::{
    DeskChoice, DeskEntry, DeskHistoryResult, DeskItem, DeskState,
};
use agentsi_proto::permission_api::PermissionState;
use agentsi_proto::rpc::Notification;
use agentsi_proto::threads_api::{
    StepStatus, ThreadItem, ThreadState, ThreadView, ThreadsChanged, ThreadsDelta,
    ThreadsGetResult, ThreadsItemEvent,
};

/// An event of a conversation. One that comes before the history waits for it.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Row(Box<ThreadView>),
    /// A part of a message, with the bytes of the message before it.
    Delta(u64, String),
    Item(i64, DeskItem),
}

/// The event of `n`, when it is one of the conversation `thread`.
pub fn event(n: &Notification, thread: &str) -> Option<Event> {
    if let Some(p) = n.parse::<ThreadsDelta>() {
        return (p.thread == thread).then_some(Event::Delta(p.offset, p.text));
    }
    if let Some(p) = n.parse::<ThreadsItemEvent>() {
        return (p.thread == thread).then(|| Event::Item(p.entry.seq, item(p.entry.item)));
    }
    let p = n.parse::<ThreadsChanged>()?;
    (p.thread.id == thread).then(|| Event::Row(Box::new(p.thread)))
}

pub fn state(s: ThreadState) -> DeskState {
    match s {
        ThreadState::Idle => DeskState::Idle,
        ThreadState::Waiting | ThreadState::Starting => DeskState::Starting,
        ThreadState::Working | ThreadState::Stopping => DeskState::Working,
        ThreadState::Auth => DeskState::Auth,
        ThreadState::Failed => DeskState::Failed,
    }
}

/// The model and the effort of the conversation, and the ones of its agent.
pub fn choice(t: &ThreadView) -> DeskChoice {
    let own = |chosen: &Option<String>, agent: &Option<String>| match chosen {
        Some(_) => None,
        None => agent.clone(),
    };
    DeskChoice {
        model: t.model.clone(),
        effort: t.effort.clone(),
        role_model: own(&t.model, &t.agent.model).unwrap_or_else(|| t.agent.name.clone()),
        role_effort: own(&t.effort, &t.agent.effort),
    }
}

/// The history, and the text of the message that streams now.
pub fn history(r: ThreadsGetResult) -> (DeskHistoryResult, Option<String>) {
    let items = r.items.into_iter().map(|e| DeskEntry {
        seq: e.seq,
        at: e.at,
        item: item(e.item),
    });
    let history = DeskHistoryResult {
        session: None,
        items: items.collect(),
        state: state(r.thread.state),
        message: r.thread.message,
    };
    (history, r.live.map(|l| l.text))
}

pub fn item(i: ThreadItem) -> DeskItem {
    match i {
        ThreadItem::Owner { text, attachments } if text.is_empty() => DeskItem::Owner {
            text: format!("{} attachments", attachments.len()),
        },
        ThreadItem::Owner { text, .. } => DeskItem::Owner { text },
        ThreadItem::Reply { text, .. } | ThreadItem::Text { text } => DeskItem::Reply { text },
        ThreadItem::Step { title, status, .. } => DeskItem::Tool {
            line: match status {
                StepStatus::Failed | StepStatus::Denied => format!("{title} (failed)"),
                _ => title,
            },
        },
        ThreadItem::Tool { line } => DeskItem::Tool { line },
        ThreadItem::View {
            view,
            checked,
            html_len,
        } => DeskItem::View {
            view,
            checked,
            html_len,
        },
        ThreadItem::Note { text, .. } | ThreadItem::Info { text } => DeskItem::Note { text },
        ThreadItem::Link { name, title, .. } => DeskItem::Note {
            text: format!("Another chat, with {name}: {title}"),
        },
        // The chat screen of 0.3.0 draws a meeting with its own parts. Until then each part
        // shows as its text.
        ThreadItem::Meeting { run } => DeskItem::Note {
            text: match run.message {
                Some(why) => format!("Meeting: {}. {why}", run.question),
                None => format!("Meeting: {}", run.question),
            },
        },
        ThreadItem::Answer { text, .. } | ThreadItem::Card { text, .. } => DeskItem::Reply { text },
        ThreadItem::Brief { ask } => DeskItem::Note { text: ask.text },
        ThreadItem::Permission { permission: p } => DeskItem::Note {
            text: match p.state {
                PermissionState::Waiting => format!("Waits for you: {}", p.title),
                PermissionState::Allowed | PermissionState::AllowedInChat => {
                    format!("You allowed: {}", p.title)
                }
                PermissionState::Denied => format!("You denied: {}", p.title),
                PermissionState::Ended => format!("Not done: {}", p.title),
            },
        },
        ThreadItem::End {
            cost_usd,
            tokens,
            duration_ms,
            error,
            ..
        } => DeskItem::End {
            cost_usd,
            tokens,
            duration_ms,
            error,
        },
        ThreadItem::Error { message } => DeskItem::Error { message },
    }
}
