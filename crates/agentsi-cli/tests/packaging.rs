//! The files in `packaging/` and the hooks of the plugin. The install script runs in a container
//! (`packaging/test-install-container.sh`), not here.

use serde_json::Value;
use std::path::PathBuf;

fn packaging(file: &str) -> String {
    let dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("run with cargo"));
    std::fs::read_to_string(dir.join("../../packaging").join(file)).unwrap()
}

fn commands(hooks: &Value) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (event, groups) in hooks["hooks"].as_object().unwrap() {
        for group in groups.as_array().unwrap() {
            for hook in group["hooks"].as_array().unwrap() {
                out.push((event.clone(), hook["command"].as_str().unwrap().to_string()));
            }
        }
    }
    out
}

fn plugin_hooks() -> Value {
    let dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let text = std::fs::read_to_string(dir.join("../../plugin/hooks/hooks.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}

#[test]
fn the_plugin_hooks_run_only_the_programs_of_agentsi() {
    let hooks = plugin_hooks();
    for (event, command) in commands(&hooks) {
        let program = command
            .strip_prefix("command -v ")
            .and_then(|c| c.split(' ').next())
            .unwrap_or_else(|| panic!("{event} has no test for its program: {command}"));
        assert!(
            ["agentsi", "agentsi-core"].contains(&program),
            "{event}: {command}"
        );
        let run = format!("command -v {program} >/dev/null 2>&1 || exit 0; {program} hook ");
        assert!(command.starts_with(&run), "{event}: {command}");
    }
    assert_eq!(hooks["hooks"]["PreToolUse"][0]["matcher"], "Bash");
    let guard = hooks["hooks"]["PreToolUse"][0]["hooks"][0]["command"]
        .as_str()
        .unwrap();
    assert!(guard.ends_with("agentsi hook pre-tool-use"));
}

#[test]
fn the_plugin_gives_the_core_each_event_of_the_bridge_once() {
    let mut events: Vec<String> = commands(&plugin_hooks())
        .into_iter()
        .filter(|(_, c)| c.contains("agentsi-core hook "))
        .map(|(event, command)| {
            assert!(
                command.contains(&format!("agentsi-core hook {event} ")),
                "{event}: {command}"
            );
            event
        })
        .collect();
    events.sort();
    assert_eq!(
        events,
        [
            "Notification",
            "PermissionRequest",
            "PostToolUse",
            "PreToolUse",
            "SessionStart",
            "Stop",
            "SubagentStart",
            "SubagentStop",
            "UserPromptSubmit",
        ]
    );
}

#[test]
fn the_front_desk_skill_tells_claude_to_run_archive_and_restore() {
    let dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let skill = std::fs::read_to_string(dir.join("../../plugin/skills/agentsi/SKILL.md")).unwrap();
    assert!(skill.contains("run `agentsi archive <minutes-id>"));
    assert!(skill.contains("run `agentsi restore <minutes-id>"));
}

#[test]
fn the_unit_and_the_agent_start_the_core_in_the_foreground() {
    let unit = packaging("systemd/agentsi-core.service");
    assert!(unit.contains("ExecStart=\"@BINDIR@/agentsi-core\" serve\n"));
    assert!(!unit.contains("--detach"));
    assert!(unit.contains("WantedBy=default.target"));
    let plist = packaging("launchd/dev.agentsi.core.plist");
    assert!(plist.contains("<string>@BINDIR@/agentsi-core</string>"));
    assert!(plist.contains("<string>serve</string>"));
    assert!(!plist.contains("--detach"));
}

#[test]
fn the_pill_unit_starts_the_pill_with_the_graphical_session_after_the_core() {
    let unit = packaging("systemd/agentsi-pill.service");
    assert!(unit.contains("ExecStart=\"@BINDIR@/agentsi-pill\"\n"));
    assert!(unit.contains("WantedBy=graphical-session.target\n"));
    assert!(unit.contains("PartOf=graphical-session.target\n"));
    assert!(unit.contains("Wants=agentsi-core.service\n"));
    assert!(unit.contains("After=agentsi-core.service graphical-session.target\n"));
    assert!(unit.contains("Restart=on-failure\n"));
    let script = packaging("install.sh");
    assert!(script.contains("systemd/agentsi-pill.service"));
    assert!(script.contains("enable --now agentsi-pill.service"));
}

#[test]
fn the_install_script_refuses_a_target_outside_the_home() {
    let script = packaging("install.sh");
    assert!(script.contains("outside $HOME"));
    assert!(script.contains("set -eu"));
}

#[test]
fn the_plist_comment_holds_no_double_hyphen() {
    // XML forbids `--` inside a comment, and launchctl would refuse the file.
    let plist = packaging("launchd/dev.agentsi.core.plist");
    let start = plist.find("<!-- ").unwrap() + 5;
    let comment_end = plist[start..].find("-->").unwrap() + start;
    assert!(!plist[start..comment_end].contains("--"));
}
