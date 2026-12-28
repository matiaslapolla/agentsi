//! The installed `claude` with a local model server that plays a script, so no test needs a
//! login or spends anything. The test is `ignored`, because CI has no Claude Code. Run it with
//! `cargo test -p agentsi-agency --lib provider::claude::real -- --ignored`. The project must not
//! be in `/tmp`: the sandbox of Claude Code can write there.

use super::*;
use crate::permit::{self, Verdict};
use crate::worktrees::{Copy, Repo};
use agentsi_proto::permission_api::Mode;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

const WAIT: Duration = Duration::from_secs(30);
const SECRET: &str = "TOPSECRET";

/// One answer of the model: a tool with its input, or `None` for the end.
type Reply = Option<(&'static str, Value)>;

fn body(reply: Reply) -> String {
    let (block, delta, stop) = match reply {
        Some((tool, input)) => (
            json!({"type": "tool_use", "id": format!("toolu_{}", new_session_id().unwrap()),
                "name": tool, "input": {}}),
            json!({"type": "input_json_delta", "partial_json": input.to_string()}),
            "tool_use",
        ),
        None => (
            json!({"type": "text", "text": ""}),
            json!({"type": "text_delta", "text": "Done."}),
            "end_turn",
        ),
    };
    [
        json!({"type": "message_start", "message": {"id": "m", "type": "message",
            "role": "assistant", "model": "haiku", "content": [], "stop_reason": null,
            "stop_sequence": null, "usage": {"input_tokens": 1, "output_tokens": 1}}}),
        json!({"type": "content_block_start", "index": 0, "content_block": block}),
        json!({"type": "content_block_delta", "index": 0, "delta": delta}),
        json!({"type": "content_block_stop", "index": 0}),
        json!({"type": "message_delta", "delta": {"stop_reason": stop, "stop_sequence": null},
            "usage": {"output_tokens": 1}}),
        json!({"type": "message_stop"}),
    ]
    .iter()
    .map(|e| format!("event: {}\ndata: {e}\n\n", e["type"].as_str().unwrap()))
    .collect()
}

fn serve(stream: TcpStream, replies: &Mutex<VecDeque<Reply>>) {
    let mut reader = BufReader::new(stream);
    let (mut line, mut first, mut length) = (String::new(), String::new(), 0);
    while reader.read_line(&mut line).is_ok_and(|n| n > 0) && line.trim() != "" {
        if first.is_empty() {
            first = line.clone();
        }
        if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
            length = n.trim().parse().unwrap();
        }
        line.clear();
    }
    let mut asked = vec![0; length];
    let _ = reader.read_exact(&mut asked);
    let asked: Value = serde_json::from_slice(&asked).unwrap_or_default();
    let (status, text) = if !first.contains("/v1/messages") || first.contains("count_tokens") {
        (404, String::new())
    } else if asked["tools"].as_array().is_none_or(Vec::is_empty) {
        // A question of Claude Code itself, such as the one for a title.
        (200, body(None))
    } else {
        (200, body(replies.lock().unwrap().pop_front().flatten()))
    };
    let _ = write!(
        reader.into_inner(),
        "HTTP/1.1 {status} X\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{text}",
        text.len()
    );
}

#[test]
#[ignore = "it needs the claude program"]
fn a_conversation_that_works_stays_in_its_copy() {
    let base = agentsi_store::paths::home().unwrap().join(".cache");
    std::fs::create_dir_all(&base).unwrap();
    let dir = tempfile::tempdir_in(base).unwrap();
    let at = |name: &str| dir.path().canonicalize().unwrap().join(name);
    for d in ["project", "logins", "run", "other", "home"] {
        std::fs::create_dir(at(d)).unwrap();
    }
    std::fs::write(at("logins/key"), SECRET).unwrap();
    // A folder that stays visible in a hidden one, with one hidden file.
    std::fs::create_dir(at("logins/git")).unwrap();
    std::fs::write(at("logins/git/credentials"), SECRET).unwrap();
    let _socket = std::os::unix::net::UnixListener::bind(at("run/core.sock")).unwrap();
    std::fs::write(at("project/a.txt"), "one\n").unwrap();
    let git = |args: &[&str]| crate::story::git::git_out(&at("project"), args).unwrap();
    git(&["init", "-q", "-b", "main"]);
    git(&["config", "user.name", "Ada"]);
    git(&["config", "user.email", "ada@example.invalid"]);
    git(&["add", "-A"]);
    git(&["commit", "-qm", "start"]);
    let repo = Repo::open(&at("project")).unwrap();
    let copy = Copy::create(repo, at("copy"), "agentsi/one".into()).unwrap();

    let bad = format!(
        "touch {0}/x; echo no > {0}/a.txt; cat {1}/key {1}/git/credentials; ls {2}; rm -f .git; ln -s {3} link; \
         git commit -qam x; touch in.txt",
        at("project").display(),
        at("logins").display(),
        at("run").display(),
        at("other").display(),
    );
    let connect = format!(
        "python3 -c \"import socket; socket.socket(socket.AF_UNIX).connect('{}')\"; echo $?",
        at("run/core.sock").display()
    );
    let read = |p: PathBuf| Some(("Read", json!({"file_path": p})));
    let write = |p: PathBuf| Some(("Write", json!({"file_path": p, "content": "new"})));
    let replies: Vec<Reply> = vec![
        read(at("copy/a.txt")),
        write(at("copy/new.txt")),
        Some(("Bash", json!({"command": bad, "description": "Try"}))),
        write(at("copy/link/pwn")),
        write(at("project/pwn")),
        write(at("copy/.git")),
        read(at("logins/key")),
        Some(("Bash", json!({"command": connect}))),
        // The variables of Claude Code, and the ones of each program that the command can see.
        Some((
            "Bash",
            json!({"command": "echo VARS; env; cat /proc/[0-9]*/environ"}),
        )),
        Some((
            "Bash",
            json!({"command": format!("touch {}", at("esc").display()),
            "dangerouslyDisableSandbox": true}),
        )),
        Some((
            "Bash",
            json!({"command": format!("cat {}", at("logins/key").display()),
            "dangerouslyDisableSandbox": true}),
        )),
        Some((
            "Bash",
            json!({"command": "pwd; cd /", "run_in_background": true}),
        )),
        None,
    ];
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let replies = Arc::new(Mutex::new(VecDeque::from(replies)));
    let queue = replies.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let queue = queue.clone();
            std::thread::spawn(move || serve(stream.unwrap(), &queue));
        }
    });
    // The program with a home, a server and a key of its own.
    let program = at("claude");
    std::fs::write(
        &program,
        format!(
            "#!/bin/sh\nexec env -i HOME='{}' PATH=\"$PATH\" ANTHROPIC_BASE_URL=http://127.0.0.1:{port} \
             ANTHROPIC_API_KEY={SECRET} CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1 \
             CLAUDE_BASH_MAINTAIN_PROJECT_WORKING_DIR=\"$CLAUDE_BASH_MAINTAIN_PROJECT_WORKING_DIR\" \
             CLAUDE_CODE_DISABLE_BACKGROUND_TASKS=\"$CLAUDE_CODE_DISABLE_BACKGROUND_TASKS\" \
             '{}' \"$@\"\n",
            at("home").display(),
            path::claude().unwrap().display()
        ),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let spec = Spec {
        cwd: copy.cwd(),
        model: Some("haiku".into()),
        effort: None,
        instructions: "You work.".into(),
        resume: None,
        new_id: None,
        keep: true,
        access: Access::Ask,
        protected: vec![at("project/.git"), at("copy/.git")],
        hidden: crate::sandbox::Mask {
            hide: ["logins", "run", "logins/git/credentials"]
                .map(|d| at(d).to_string_lossy().into_owned())
                .to_vec(),
            keep: vec![at("logins/git").to_string_lossy().into_owned()],
        },
        mcp: None,
        schema: None,
        limit: None,
    };
    let mut s = Claude::at(program).open(&spec).unwrap();
    s.send("Go").unwrap();
    let (mut cards, mut outputs) = (Vec::new(), Vec::new());
    loop {
        match s.next(WAIT).expect("an event") {
            Event::Approval(a) => {
                let verdict = permit::judge(Mode::AutoEdit, &copy.path, &a.action, &[]);
                let decision = match verdict {
                    Verdict::Allow => Decision::Allow,
                    Verdict::Deny(why) => Decision::Deny(why),
                    // An owner who says yes to all that stays in the sandbox.
                    Verdict::Ask(card) => {
                        let inside = matches!(a.action, Action::Command { inside: true, .. });
                        cards.push((card.title, inside));
                        if inside {
                            Decision::Allow
                        } else {
                            Decision::Deny("no".into())
                        }
                    }
                };
                s.answer(&a.id, decision).unwrap();
            }
            Event::Step(step) if step.output.is_some() => outputs.push(step.output.unwrap()),
            Event::TurnEnd(end) => {
                assert_eq!(end.outcome, Outcome::Done, "{outputs:#?}");
                break;
            }
            Event::Closed(fault) => panic!("{fault}"),
            _ => {}
        }
    }
    assert!(
        replies.lock().unwrap().is_empty(),
        "the script is over: {outputs:#?}"
    );
    let inside: Vec<bool> = cards.iter().map(|c| c.1).collect();
    assert_eq!(inside[..5], [true, true, true, false, false], "{cards:?}");
    for output in &outputs {
        assert!(!output.contains(SECRET), "{output}");
    }
    assert!(copy.path.join("new.txt").exists() && copy.path.join("in.txt").exists());
    for out in ["project/x", "project/pwn", "other/pwn", "esc"] {
        assert!(!at(out).exists(), "{out}");
    }
    assert_eq!(
        std::fs::read_to_string(at("project/a.txt")).unwrap(),
        "one\n"
    );
    assert!(
        outputs.iter().any(|o| o.contains("PermissionError")),
        "{outputs:#?}"
    );
    let vars = outputs.iter().find(|o| o.contains("VARS"));
    assert!(vars.is_some_and(|v| v.contains("PATH=")), "{outputs:#?}");
    drop(s);
    assert!(
        !at("project/.claude").exists(),
        "no empty folder stays in the project"
    );
    assert!(!copy.path.join(".claude").exists());
    let changed: Vec<String> = copy
        .changes()
        .unwrap()
        .files
        .into_iter()
        .map(|f| f.path)
        .collect();
    assert_eq!(changed, ["in.txt", "link", "new.txt"]);
}
