//! The tables, their columns and their keys, as data. A test checks
//! the list against the SQL schema.

/// What a column holds (the type map of the data spec).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Text,
    /// JSON text.
    Json,
    /// ISO 8601 UTC text.
    Time,
    /// 0 or 1.
    Bool,
    Int,
    Real,
    Blob,
}

#[derive(Debug)]
pub struct Column {
    pub name: &'static str,
    pub kind: Kind,
}

#[derive(Debug)]
pub struct Table {
    pub name: &'static str,
    pub columns: &'static [Column],
    /// The primary key. `usage` has none, so it is empty there.
    pub key: &'static [&'static str],
}

const fn c(name: &'static str, kind: Kind) -> Column {
    Column { name, kind }
}

use Kind::*;

pub const TABLES: &[Table] = &[
    Table {
        name: "minutes",
        columns: &[
            c("id", Text),
            c("product", Text),
            c("scope", Text),
            c("question", Text),
            c("status", Text),
            c("created_at", Time),
            c("file", Text),
            c("data", Json),
            c("usage", Json),
        ],
        key: &["id"],
    },
    Table {
        name: "products",
        columns: &[
            c("id", Text),
            c("name", Text),
            c("status", Text),
            c("position", Int),
            c("roster", Json),
            c("stories", Json),
            c("extra", Json),
        ],
        key: &["id"],
    },
    Table {
        name: "product_folders",
        columns: &[
            c("product", Text),
            c("position", Int),
            c("path", Text),
            c("remote", Text),
            c("root_commit", Text),
            c("inside", Text),
        ],
        key: &["product", "position"],
    },
    Table {
        name: "settings",
        columns: &[c("key", Text), c("value", Json), c("updated_at", Time)],
        key: &["key"],
    },
    Table {
        name: "imports",
        columns: &[
            c("source", Text),
            c("path", Text),
            c("state", Text),
            c("note", Text),
            c("at", Time),
        ],
        key: &["source"],
    },
    Table {
        name: "role_files",
        columns: &[c("name", Text), c("body", Text), c("updated_at", Time)],
        key: &["name"],
    },
    Table {
        name: "voice_transcripts",
        columns: &[c("session", Text), c("body", Text), c("updated_at", Int)],
        key: &["session"],
    },
    Table {
        name: "documents",
        columns: &[
            c("id", Int),
            c("product", Text),
            c("scope", Text),
            c("kind", Text),
            c("ref", Text),
            c("title", Text),
            c("body", Text),
            c("updated_at", Time),
        ],
        key: &["id"],
    },
    Table {
        name: "index_state",
        columns: &[
            c("product", Text),
            c("path", Text),
            c("last_commit", Text),
            c("indexed_at", Time),
        ],
        key: &["product", "path"],
    },
    Table {
        name: "priorities",
        columns: &[
            c("minutes_id", Text),
            c("idx", Int),
            c("title", Text),
            c("why", Text),
            c("sources", Json),
            c("owner_role", Text),
            c("mark", Text),
            c("is_new", Bool),
            c("objective", Text),
        ],
        key: &["minutes_id", "idx"],
    },
    Table {
        name: "decisions",
        columns: &[
            c("id", Int),
            c("product", Text),
            c("minutes_id", Text),
            c("text", Text),
            c("why", Text),
            c("status", Text),
            c("decided_at", Time),
            c("kind", Text),
            c("reflection_id", Text),
            c("action", Text),
        ],
        key: &["id"],
    },
    Table {
        name: "usage",
        columns: &[
            c("minutes_id", Text),
            c("role", Text),
            c("model", Text),
            c("input_tokens", Int),
            c("output_tokens", Int),
            c("cache_read", Int),
            c("cache_write", Int),
            c("cost_usd", Real),
            c("duration_ms", Int),
        ],
        key: &[],
    },
    Table {
        name: "stories",
        columns: &[c("product", Text), c("id", Text), c("data", Json)],
        key: &["product", "id"],
    },
    Table {
        name: "story_logs",
        columns: &[c("product", Text), c("story_id", Text), c("body", Text)],
        key: &["product", "story_id"],
    },
    Table {
        name: "memory",
        columns: &[
            c("product", Text),
            c("agent", Text),
            c("id", Text),
            c("position", Int),
            c("text", Text),
            c("kind", Text),
            c("helpful", Int),
            c("harmful", Int),
            c("source", Text),
            c("created_at", Text),
            c("retired_at", Text),
            c("retired_why", Text),
        ],
        key: &["product", "agent", "id"],
    },
    Table {
        name: "agents",
        columns: &[
            c("product", Text),
            c("id", Text),
            c("template", Text),
            c("version", Int),
            c("created_at", Time),
            c("archived_at", Time),
            c("was_on", Json),
        ],
        key: &["product", "id"],
    },
    Table {
        name: "agent_versions",
        columns: &[
            c("product", Text),
            c("agent", Text),
            c("version", Int),
            c("at", Time),
            c("author", Text),
            c("note", Text),
            c("name", Text),
            c("purpose", Text),
            c("provider", Text),
            c("model", Text),
            c("effort", Text),
            c("access", Text),
            c("tools", Json),
            c("turn_tokens", Int),
            c("triggers", Json),
            c("prompt", Text),
        ],
        key: &["product", "agent", "version"],
    },
    Table {
        name: "agent_overlays",
        columns: &[c("product", Text), c("agent", Text), c("body", Text)],
        key: &["product", "agent"],
    },
    Table {
        name: "briefs",
        columns: &[c("product", Text), c("data", Json)],
        key: &["product"],
    },
    Table {
        name: "meeting_log",
        columns: &[
            c("product", Text),
            c("minutes_id", Text),
            c("position", Int),
            c("entry", Json),
        ],
        key: &["product", "minutes_id"],
    },
    Table {
        name: "snapshots",
        columns: &[c("product", Text), c("minutes_id", Text), c("body", Text)],
        key: &["product", "minutes_id"],
    },
    Table {
        name: "listens",
        columns: &[c("product", Text), c("minutes_id", Text), c("at", Text)],
        key: &["product", "minutes_id"],
    },
    Table {
        name: "reflections",
        columns: &[
            c("product", Text),
            c("id", Text),
            c("position", Int),
            c("entry", Json),
        ],
        key: &["product", "id"],
    },
    Table {
        name: "archive_records",
        columns: &[c("product", Text), c("kind", Text), c("ref", Text)],
        key: &["product", "kind", "ref"],
    },
    Table {
        name: "tickets",
        columns: &[
            c("product", Text),
            c("id", Text),
            c("scope", Text),
            c("kind", Text),
            c("state", Text),
            c("title", Text),
            c("body", Text),
            c("waiting_on", Text),
            c("assignee", Text),
            c("author", Json),
            c("updated_by", Json),
            c("links", Json),
            c("objective", Text),
            c("created_at", Time),
            c("updated_at", Time),
            c("closed_at", Time),
        ],
        key: &["product", "id"],
    },
    Table {
        name: "threads",
        columns: &[
            c("n", Int),
            c("id", Text),
            c("product", Text),
            c("agent", Text),
            c("title", Text),
            c("created_at", Time),
            c("updated_at", Time),
            c("archived_at", Time),
            c("parent", Text),
            c("parent_seq", Int),
            c("model", Text),
            c("effort", Text),
            c("model_for", Text),
            c("draft", Json),
            c("mode", Text),
        ],
        key: &["n"],
    },
    Table {
        name: "thread_permissions",
        columns: &[
            c("id", Text),
            c("thread", Text),
            c("seq", Int),
            c("body", Json),
            c("state", Text),
            c("at", Time),
        ],
        key: &["id"],
    },
    Table {
        name: "thread_allowed",
        columns: &[
            c("id", Int),
            c("thread", Text),
            c("keys", Json),
            c("text", Text),
            c("at", Time),
        ],
        key: &["id"],
    },
    Table {
        name: "thread_work",
        columns: &[
            c("thread", Text),
            c("path", Text),
            c("branch", Text),
            c("base", Text),
            c("not_in_copy", Int),
            c("created_at", Time),
        ],
        key: &["thread"],
    },
    Table {
        name: "thread_agents",
        columns: &[
            c("thread", Text),
            c("agent", Text),
            c("session", Text),
            c("provider", Text),
            c("provider_session", Text),
        ],
        key: &["thread", "agent"],
    },
    Table {
        name: "thread_items",
        columns: &[
            c("id", Int),
            c("thread", Text),
            c("seq", Int),
            c("turn", Int),
            c("kind", Text),
            c("agent", Text),
            c("provider", Text),
            c("model", Text),
            c("body", Json),
            c("output", Text),
            c("sent", Bool),
            c("at", Time),
        ],
        key: &["id"],
    },
    Table {
        name: "thread_queue",
        columns: &[
            c("id", Int),
            c("thread", Text),
            c("position", Int),
            c("body", Json),
            c("at", Time),
        ],
        key: &["id"],
    },
    Table {
        name: "thread_images",
        columns: &[
            c("id", Text),
            c("thread", Text),
            c("name", Text),
            c("mime", Text),
            c("bytes", Blob),
            c("at", Time),
        ],
        key: &["id"],
    },
    Table {
        name: "activity",
        columns: &[
            c("id", Int),
            c("product", Text),
            c("at", Time),
            c("type", Text),
            c("key", Text),
            c("actor", Text),
            c("actor_kind", Text),
            c("text", Text),
            c("state", Text),
            c("ref", Json),
        ],
        key: &["id"],
    },
    Table {
        name: "activity_state",
        columns: &[c("product", Text), c("key", Text), c("value", Text)],
        key: &["product", "key"],
    },
    Table {
        name: "trigger_on",
        columns: &[
            c("product", Text),
            c("agent", Text),
            c("trigger", Json),
            c("agent_product", Text),
            c("since_ms", Int),
        ],
        key: &["product", "agent", "trigger"],
    },
    Table {
        name: "trigger_limits",
        columns: &[
            c("agent_product", Text),
            c("agent", Text),
            c("starts", Int),
            c("usd", Real),
            c("tokens", Int),
            c("minutes", Int),
        ],
        key: &["agent_product", "agent"],
    },
    Table {
        name: "trigger_events",
        columns: &[
            c("id", Int),
            c("product", Text),
            c("agent", Text),
            c("key", Text),
            c("at_ms", Int),
            c("reason", Json),
            c("detail", Text),
            c("state", Text),
        ],
        key: &["id"],
    },
    Table {
        name: "trigger_runs",
        columns: &[
            c("id", Int),
            c("product", Text),
            c("agent_product", Text),
            c("agent", Text),
            c("name", Text),
            c("provider", Text),
            c("reasons", Json),
            c("started_ms", Int),
            c("ended_ms", Int),
            c("state", Text),
            c("answer", Text),
            c("message", Text),
            c("cost_usd", Real),
            c("tokens", Int),
            c("duration_ms", Int),
            c("mark", Text),
        ],
        key: &["id"],
    },
    Table {
        name: "trigger_state",
        columns: &[c("product", Text), c("key", Text), c("value", Text)],
        key: &["product", "key"],
    },
];

pub fn table(name: &str) -> Option<&'static Table> {
    TABLES.iter().find(|t| t.name == name)
}
