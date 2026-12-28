//! What AgentSI asks of a Codex thread: the permission profile, the only MCP server and the
//! features that stay off. The settings go with `thread/start`, so AgentSI never writes the
//! configuration of the owner.

use crate::provider::{Access, Spec};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

/// The permission profile. The owner's configuration must not define this name, because Codex
/// merges both definitions.
pub const PROFILE: &str = "agentsi-session";

/// Codex features that reach past the project folder or start programs of the owner.
const FEATURES_OFF: [&str; 14] = [
    "apps",
    "browser_use",
    "computer_use",
    // A command could ask for more access than its card shows.
    "exec_permission_approvals",
    "goals",
    "hooks",
    "image_generation",
    "in_app_browser",
    "memories",
    "plugins",
    "remote_plugin",
    "request_permissions_tool",
    "skill_mcp_dependency_install",
    "tool_suggest",
];

/// What AgentSI learned from the program before it opens the thread.
pub struct Facts {
    /// The files of the Codex home that the profile denies. Never empty.
    pub denied: Vec<PathBuf>,
    /// The files that the sandbox of Codex needs to start itself.
    pub runtime: Option<PathBuf>,
    /// The MCP servers of the owner's configuration.
    pub mcp_servers: Vec<String>,
}

pub fn approval_policy(access: Access) -> &'static str {
    match access {
        Access::Read | Access::Work => "never",
        // Codex asks for each command, and runs an approved one in its sandbox. With
        // `on-request`, a command that deletes files of the folder would not ask.
        Access::Ask => "untrusted",
    }
}

/// The parameters that `thread/start` and `thread/resume` share.
pub fn thread_params(spec: &Spec, cwd: &Path, facts: &Facts) -> Map<String, Value> {
    let mut params = Map::new();
    params.insert("cwd".into(), json!(cwd));
    params.insert("approvalPolicy".into(), approval_policy(spec.access).into());
    // Without this, Codex lets a model approve the requests of a session that can write.
    params.insert("approvalsReviewer".into(), "user".into());
    params.insert("permissions".into(), PROFILE.into());
    if spec.access == Access::Ask {
        // The calls of the model. Only they say if a command stays in the sandbox.
        params.insert("experimentalRawEvents".into(), true.into());
    }
    if !spec.keep {
        params.insert("ephemeral".into(), true.into());
    }
    params.insert(
        "developerInstructions".into(),
        spec.instructions.clone().into(),
    );
    if let Some(model) = &spec.model {
        params.insert("model".into(), model.clone().into());
    }
    params.insert("config".into(), config(spec, cwd, facts));
    params
}

fn config(spec: &Spec, cwd: &Path, facts: &Facts) -> Value {
    let features: Map<String, Value> = FEATURES_OFF
        .iter()
        .map(|f| (f.to_string(), false.into()))
        .collect();
    let mut config = json!({
        "default_permissions": PROFILE,
        "permissions": {PROFILE: profile(spec, facts)},
        // The configuration, hooks and rules of the project folder stay unread, and Codex does
        // not write into the owner's configuration that it trusts the folder.
        "projects": {cwd.to_string_lossy(): {"trust_level": "untrusted"}},
        "features": features,
        "agents": {"enabled": false},
        "tools": {"experimental_request_user_input": {"enabled": false}},
        "web_search": "disabled",
        "notify": [],
        // A command does not see the variables of the core, which can hold keys.
        "shell_environment_policy": {"inherit": "core"},
        "mcp_servers": mcp_servers(spec, facts),
    });
    if let Some(effort) = &spec.effort {
        config["model_reasoning_effort"] = effort.clone().into();
    }
    config
}

fn profile(spec: &Spec, facts: &Facts) -> Value {
    let project = match spec.access {
        Access::Read => json!("read"),
        Access::Ask | Access::Work => json!({".": "write", ".git": "read"}),
    };
    let mut files = json!({
        // The programs and libraries of the system.
        ":minimal": "read",
        ":workspace_roots": project,
    });
    for path in &spec.protected {
        files[path.to_string_lossy().as_ref()] = "read".into();
    }
    // Besides the login of the owner, this protects the profile: Codex runs a command that an
    // allow rule of the owner names outside its sandbox, but not when a profile denies a read.
    for path in &facts.denied {
        files[path.to_string_lossy().as_ref()] = "deny".into();
    }
    if let Some(runtime) = &facts.runtime {
        files[runtime.to_string_lossy().as_ref()] = "read".into();
    }
    json!({"filesystem": files, "network": {"enabled": false}})
}

fn mcp_servers(spec: &Spec, facts: &Facts) -> Value {
    let mut servers: Map<String, Value> = facts
        .mcp_servers
        .iter()
        .map(|name| (name.clone(), json!({"enabled": false})))
        .collect();
    if let Some(mcp) = &spec.mcp {
        let env: Map<String, Value> = mcp
            .env
            .iter()
            .map(|(k, v)| (k.clone(), v.clone().into()))
            .collect();
        servers.insert(
            mcp.name.clone(),
            json!({
                "command": mcp.command,
                "args": mcp.args,
                "env": env,
                "enabled": true,
                "enabled_tools": mcp.tools,
                "default_tools_approval_mode": "approve",
                // `open` waits for this server, so the limit is below the one of a request.
                "startup_timeout_sec": 10,
            }),
        );
    }
    servers.into()
}
