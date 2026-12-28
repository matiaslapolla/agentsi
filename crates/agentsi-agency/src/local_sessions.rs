//! The sessions of Claude Code and Codex that the owner started outside AgentSI. Their files
//! are the ones of those programs, and no contract says their form. So this module reads only a
//! few fields, says why when it cannot, and never writes. Spec:
//! `docs/specs/redesign-c2-permissions.md`.
//!
//! It is fast with thousands of sessions: it looks at the time of each file, and opens the
//! newest ones until a page is full. A session has at most [`HEAD`] and [`TAIL`] bytes read.

use agentsi_proto::agents_api::ProviderId;
use serde_json::Value;
use std::collections::HashSet;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// The start of a file. The first message of Codex comes after about 80 KB of instructions.
const HEAD: u64 = 256 * 1024;
/// The end of a file: Claude Code writes the title there again and again.
const TAIL: u64 = 64 * 1024;
/// The start of a Codex file that has its folder.
const META: usize = 4096;
const TITLE_MAX: usize = 120;
/// The files with no known folder that an answer names.
const PROBLEMS_MAX: usize = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub provider: ProviderId,
    pub id: String,
    pub title: Option<String>,
    /// Unix milliseconds of the last change.
    pub at: i64,
    pub folder: Option<PathBuf>,
    /// The git branch where it last ran, or where Codex started it.
    pub branch: Option<String>,
    /// Why nobody can read or resume it.
    pub problem: Option<String>,
}

/// The place of a page: the time and the id of its last session.
pub type Before = (i64, String);

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Page {
    pub sessions: Vec<Session>,
    pub next: Option<Before>,
    pub problems: Vec<String>,
}

/// The folders of the two programs.
#[derive(Debug, Clone)]
pub struct Places {
    pub claude: PathBuf,
    pub codex: PathBuf,
}

impl Places {
    /// `CLAUDE_CONFIG_DIR` and `CODEX_HOME`, else the folders in the home folder.
    pub fn of_owner() -> Places {
        let home = agentsi_store::paths::home().unwrap_or_default();
        let place = |var: &str, name: &str| {
            std::env::var_os(var)
                .filter(|v| !v.is_empty())
                .map_or_else(|| home.join(name), PathBuf::from)
        };
        Places {
            claude: place("CLAUDE_CONFIG_DIR", ".claude"),
            codex: place("CODEX_HOME", ".codex"),
        }
    }
}

struct File {
    provider: ProviderId,
    id: String,
    path: PathBuf,
    at: i64,
    /// The place of the file says that it belongs to the project.
    ours: bool,
}

/// One page of the sessions in the folders of a project, the newest first. `own` has the ids of
/// the conversations of AgentSI.
pub fn list(
    places: &Places,
    folders: &[PathBuf],
    own: &HashSet<String>,
    before: Option<&Before>,
    limit: usize,
) -> Page {
    let mut page = Page::default();
    let folders = with_real(folders);
    let mut files = Vec::new();
    for found in [claude_files(places, &folders), codex_files(places)] {
        match found {
            Ok(mut found) => files.append(&mut found),
            Err(why) => page.problems.push(why),
        }
    }
    files.retain(|f| !own.contains(&f.id));
    files.sort_unstable_by(|a, b| (b.at, &b.id).cmp(&(a.at, &a.id)));
    let mut lost = Vec::new();
    for file in files {
        if before.is_some_and(|(at, id)| (file.at, &file.id) >= (*at, id)) {
            continue;
        }
        if page.sessions.len() == limit {
            page.next = page.sessions.last().map(|s| (s.at, s.id.clone()));
            break;
        }
        match read(&file, &folders) {
            Outcome::Session(s) => page.sessions.push(s),
            Outcome::Other => {}
            Outcome::Lost(why) => lost.push(format!(
                "AgentSI cannot read the Codex session {}: {why}",
                file.id
            )),
        }
    }
    let more = lost.len().saturating_sub(PROBLEMS_MAX);
    page.problems.extend(lost.into_iter().take(PROBLEMS_MAX));
    if more > 0 {
        page.problems.push(format!(
            "AgentSI cannot read {more} more sessions of Codex."
        ));
    }
    page
}

/// One session of a project.
pub fn find(
    places: &Places,
    folders: &[PathBuf],
    provider: ProviderId,
    id: &str,
) -> Option<Session> {
    let folders = with_real(folders);
    let files = match provider {
        ProviderId::Claude => claude_files(places, &folders),
        ProviderId::Codex => codex_files(places),
    };
    let file = files.ok()?.into_iter().find(|f| f.id == id)?;
    match read(&file, &folders) {
        Outcome::Session(s) => Some(s),
        _ => None,
    }
}

/// The program and its arguments that go on with a session. `same`: in the session itself, and
/// not in a copy.
pub fn resume_args(provider: ProviderId, id: &str, same: bool) -> Vec<String> {
    let args: &[&str] = match (provider, same) {
        (ProviderId::Claude, false) => &["--resume", id, "--fork-session"],
        (ProviderId::Claude, true) => &["--resume", id],
        (ProviderId::Codex, false) => &["fork", id],
        (ProviderId::Codex, true) => &["resume", id],
    };
    args.iter().map(|a| a.to_string()).collect()
}

/// The folders, and where they really are.
fn with_real(folders: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = folders.to_vec();
    for folder in folders {
        if let Ok(real) = std::fs::canonicalize(folder)
            && !out.contains(&real)
        {
            out.push(real);
        }
    }
    out
}

fn is_uuid(text: &str) -> bool {
    text.len() == 36
        && text.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
}

fn millis(entry: &std::fs::DirEntry) -> i64 {
    entry
        .metadata()
        .and_then(|m| m.modified())
        .unwrap_or(SystemTime::UNIX_EPOCH)
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// The entries of a folder. A folder that is not there has none.
fn entries(dir: &Path, name: &str) -> Result<Vec<std::fs::DirEntry>, String> {
    match std::fs::read_dir(dir) {
        Ok(all) => Ok(all.flatten().collect()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(format!(
            "AgentSI cannot read the sessions of {name} in {}: {}",
            dir.display(),
            reason(&e)
        )),
    }
}

fn reason(e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::PermissionDenied => "it has no permission to read them.".into(),
        _ => format!("{e}."),
    }
}

/// Claude Code has one folder for each folder where it ran, with each other character as `-`.
fn claude_files(places: &Places, folders: &[PathBuf]) -> Result<Vec<File>, String> {
    let names: Vec<String> = folders
        .iter()
        .map(|f| {
            f.to_string_lossy()
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                // It cuts a longer name.
                .take(200)
                .collect()
        })
        .collect();
    let mut files = Vec::new();
    for dir in entries(&places.claude.join("projects"), "Claude Code")? {
        let name = dir.file_name().to_string_lossy().into_owned();
        // A folder in the project has the same start. The file says its real folder.
        if !names.iter().any(|n| name.starts_with(n.as_str())) {
            continue;
        }
        let ours = names.contains(&name);
        for entry in entries(&dir.path(), "Claude Code")? {
            let name = entry.file_name().to_string_lossy().into_owned();
            if let Some(id) = name.strip_suffix(".jsonl").filter(|id| is_uuid(id)) {
                files.push(File {
                    provider: ProviderId::Claude,
                    id: id.into(),
                    at: millis(&entry),
                    path: entry.path(),
                    ours,
                });
            }
        }
    }
    Ok(files)
}

/// Codex has one file for each session: `sessions/<year>/<month>/<day>/rollout-<time>-<id>`.
fn codex_files(places: &Places) -> Result<Vec<File>, String> {
    let mut dirs = vec![places.codex.join("sessions")];
    for _ in 0..3 {
        let mut next = Vec::new();
        for dir in &dirs {
            next.extend(entries(dir, "Codex")?.into_iter().map(|e| e.path()));
        }
        dirs = next.into_iter().filter(|p| p.is_dir()).collect();
    }
    let mut files = Vec::new();
    for dir in dirs {
        for entry in entries(&dir, "Codex")? {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(stem) = name
                .strip_prefix("rollout-")
                .and_then(|n| n.split_once(".jsonl"))
                .map(|(stem, _)| stem)
            else {
                continue;
            };
            let id = stem
                .get(stem.len().saturating_sub(36)..)
                .unwrap_or_default();
            if is_uuid(id) {
                files.push(File {
                    provider: ProviderId::Codex,
                    id: id.into(),
                    at: millis(&entry),
                    path: entry.path(),
                    ours: false,
                });
            }
        }
    }
    Ok(files)
}

enum Outcome {
    Session(Session),
    /// Another project, or no session of the owner.
    Other,
    /// Nobody knows its project.
    Lost(String),
}

fn read(file: &File, folders: &[PathBuf]) -> Outcome {
    let session = |title, folder: Option<PathBuf>, branch, problem| {
        Outcome::Session(Session {
            provider: file.provider,
            id: file.id.clone(),
            title,
            at: file.at,
            folder,
            branch,
            problem,
        })
    };
    let found = match file.provider {
        ProviderId::Claude => claude(&file.path),
        ProviderId::Codex => codex(&file.path, folders),
    };
    match found {
        Ok(Some(found)) => {
            if !folders.iter().any(|f| found.folder.starts_with(f)) {
                return Outcome::Other;
            }
            let problem = (!found.folder.is_dir()).then(|| {
                format!(
                    "Its folder {} is not there any more.",
                    found.folder.display()
                )
            });
            session(found.title, Some(found.folder), found.branch, problem)
        }
        Ok(None) => Outcome::Other,
        Err(why) if file.ours => session(None, None, None, Some(why)),
        // A folder with a longer name can be of another project.
        Err(_) if file.provider.is_claude() => Outcome::Other,
        Err(why) => Outcome::Lost(why),
    }
}

struct Found {
    title: Option<String>,
    folder: PathBuf,
    branch: Option<String>,
}

const NO_PERMISSION: &str = "AgentSI has no permission to read its file.";

fn part(file: &mut std::fs::File, from: u64, most: u64) -> Result<String, String> {
    let mut bytes = Vec::new();
    file.seek(SeekFrom::Start(from))
        .and_then(|_| file.take(most).read_to_end(&mut bytes))
        .map_err(|e| format!("Its file cannot be read: {e}."))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn open(path: &Path) -> Result<(std::fs::File, u64), String> {
    let file = std::fs::File::open(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::PermissionDenied => NO_PERMISSION.to_string(),
        _ => format!("Its file cannot be read: {e}."),
    })?;
    let len = file.metadata().map_or(0, |m| m.len());
    if len == 0 {
        return Err("Its file is empty.".into());
    }
    Ok((file, len))
}

/// `Ok(None)`: a session that no owner started in a terminal.
fn claude(path: &Path) -> Result<Option<Found>, String> {
    let (mut file, len) = open(path)?;
    let head = part(&mut file, 0, HEAD)?;
    let mut first = None;
    let mut summary = None;
    let mut folder = None;
    for line in head.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if v["type"] == "summary" {
            summary = v["summary"].as_str().map(String::from);
        }
        if folder.is_none() {
            folder = v["cwd"].as_str().map(PathBuf::from);
            if folder.is_some() && (v["entrypoint"] == "sdk-cli" || v["isSidechain"] == true) {
                return Ok(None);
            }
        }
        if v["type"] == "user" && v["isMeta"] != true {
            first = first.or_else(|| said(&v["message"]["content"]));
        }
        if folder.is_some() && first.is_some() {
            break;
        }
    }
    let Some(folder) = folder else {
        return Err("Its file has no message that AgentSI can read.".into());
    };
    let tail = if len > TAIL {
        part(&mut file, len - TAIL, TAIL)?
    } else {
        head
    };
    let (mut own, mut made) = (None, None);
    for line in tail.lines().filter(|l| l.contains("-title\"")) {
        if let Ok(v) = serde_json::from_str::<Value>(line) {
            own = v["customTitle"].as_str().map(String::from).or(own);
            made = v["aiTitle"].as_str().map(String::from).or(made);
        }
    }
    let title = own.or(made).or(summary).or(first);
    // Each message has the branch of its moment.
    let branch = tail
        .rfind("\"gitBranch\":\"")
        .and_then(|at| field(&tail[at..], "gitBranch"));
    Ok(Some(Found {
        title: title.and_then(|t| line_of(&t)),
        folder,
        branch: branch.and_then(|b| branch_of(&b)),
    }))
}

fn codex(path: &Path, folders: &[PathBuf]) -> Result<Option<Found>, String> {
    if path.extension().is_none_or(|e| e != "jsonl") {
        return Err("Codex compressed its file.".into());
    }
    let (mut file, _) = open(path)?;
    // The first line is long, and most files are of other projects.
    let meta = part(&mut file, 0, META as u64)?;
    let folder = field(&meta, "cwd").ok_or("Its file does not say its folder.")?;
    let folder = PathBuf::from(folder);
    if !folders.iter().any(|f| folder.starts_with(f)) {
        return Ok(None);
    }
    let of_agentsi = field(&meta, "originator").is_some_and(|o| o == "agentsi");
    // The source of a session that an agent started is an object, not a word.
    if of_agentsi || meta.contains("\"source\":{") {
        return Ok(None);
    }
    let head = part(&mut file, 0, HEAD)?;
    let title = head
        .lines()
        .filter(|l| l.contains("\"user_message\"") || l.contains("\"role\":\"user\""))
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .find_map(|v| {
            let p = &v["payload"];
            p["message"]
                .as_str()
                .and_then(plain)
                .or_else(|| said(&p["content"]))
        });
    // The first line ends with it, after the long instructions.
    let first = head.lines().next().map(serde_json::from_str::<Value>);
    let branch = first
        .and_then(Result::ok)
        .and_then(|v| branch_of(v["payload"]["git"]["branch"].as_str()?));
    Ok(Some(Found {
        title: title.and_then(|t| line_of(&t)),
        folder,
        branch,
    }))
}

/// The text of a field in the first part of a line, which can stop anywhere.
fn field(json: &str, name: &str) -> Option<String> {
    let start = json.find(&format!("\"{name}\":\""))? + name.len() + 3;
    let rest = &json[start..];
    let mut escaped = false;
    let end = rest[1..].find(|c| {
        let ends = c == '"' && !escaped;
        escaped = c == '\\' && !escaped;
        ends
    })?;
    serde_json::from_str(&rest[..end + 2]).ok()
}

/// The words of a message of the owner. A text of the program starts with a tag.
fn said(content: &Value) -> Option<String> {
    match content {
        Value::String(text) => plain(text),
        Value::Array(parts) => parts.iter().find_map(|p| plain(p["text"].as_str()?)),
        _ => None,
    }
}

fn plain(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty() && !text.starts_with('<') && !text.starts_with("# AGENTS.md"))
        .then(|| text.to_string())
}

/// `HEAD` is no branch: git was on a commit.
fn branch_of(name: &str) -> Option<String> {
    line_of(name).filter(|b| b != "HEAD")
}

fn line_of(text: &str) -> Option<String> {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty())?;
    let line = crate::permit::visible(line);
    if line.chars().count() <= TITLE_MAX {
        return Some(line);
    }
    Some(line.chars().take(TITLE_MAX - 1).chain(['…']).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::time::{Duration, Instant};

    struct World {
        dir: tempfile::TempDir,
        places: Places,
        project: PathBuf,
    }

    fn uuid(n: u32) -> String {
        format!("{n:08x}-0000-4000-8000-000000000000")
    }

    impl World {
        fn new() -> World {
            let dir = tempfile::tempdir().unwrap();
            let project = dir.path().join("my.app");
            std::fs::create_dir_all(project.join("web")).unwrap();
            World {
                places: Places {
                    claude: dir.path().join("claude"),
                    codex: dir.path().join("codex"),
                },
                project,
                dir,
            }
        }

        fn put(&self, path: PathBuf, text: &str, at: u64) {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, text).unwrap();
            let file = std::fs::File::options().write(true).open(&path).unwrap();
            file.set_modified(UNIX_EPOCH + Duration::from_secs(at))
                .unwrap();
        }

        fn claude(&self, folder: &Path, n: u32, lines: &[Value], at: u64) {
            let slug: String = folder
                .to_string_lossy()
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                .collect();
            let path = self.places.claude.join("projects").join(slug);
            let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
            self.put(path.join(format!("{}.jsonl", uuid(n))), &text, at);
        }

        fn codex(&self, folder: &Path, n: u32, more: Value, lines: &[Value], at: u64) {
            let mut meta = json!({"id": uuid(n), "cwd": folder, "originator": "codex_cli_rs", "source": "cli"});
            for (k, v) in more.as_object().unwrap() {
                meta[k] = v.clone();
            }
            meta["base_instructions"] = json!("x".repeat(20_000));
            // In the order of the program, with the long text last.
            let text = format!(
                "{{\"type\":\"session_meta\",\"payload\":{{\"id\":{},\"cwd\":{},\"originator\":{},\"source\":{},\"base_instructions\":{},\"git\":{}}}}}\n{}",
                meta["id"],
                meta["cwd"],
                meta["originator"],
                meta["source"],
                meta["base_instructions"],
                meta["git"],
                lines.iter().map(|l| format!("{l}\n")).collect::<String>()
            );
            self.put(self.rollout(n, "jsonl"), &text, at);
        }

        fn rollout(&self, n: u32, end: &str) -> PathBuf {
            self.places
                .codex
                .join(format!("sessions/2026/12/{:02}", n % 28 + 1))
                .join(format!("rollout-2026-12-28T15-28-41-{}.{end}", uuid(n)))
        }

        fn page(&self, before: Option<&Before>, limit: usize) -> Page {
            let own = HashSet::from([uuid(900)]);
            list(
                &self.places,
                std::slice::from_ref(&self.project),
                &own,
                before,
                limit,
            )
        }
    }

    fn user(folder: &Path, text: &str) -> Value {
        json!({"type": "user", "cwd": folder, "entrypoint": "cli", "isSidechain": false,
            "message": {"role": "user", "content": text}})
    }

    fn codex_user(text: &str) -> Value {
        json!({"type": "response_item", "payload": {"type": "message", "role": "user",
            "content": [{"type": "input_text", "text": text}]}})
    }

    #[test]
    fn the_sessions_of_both_programs_have_a_title_a_time_and_a_folder() {
        let w = World::new();
        let p = &w.project;
        w.claude(
            p,
            1,
            &[
                json!({"type": "mode"}),
                user(p, "<command-name>x"),
                user(p, "Fix\nit"),
            ],
            10,
        );
        w.claude(
            p,
            2,
            &[user(p, "a"), json!({"type": "ai-title", "aiTitle": "Made"})],
            20,
        );
        w.claude(
            &p.join("web"),
            3,
            &[
                user(&p.join("web"), "a"),
                json!({"type": "custom-title", "customTitle": "Old"}),
                json!({"type": "custom-title", "customTitle": "Mine"}),
                json!({"type": "ai-title", "aiTitle": "Made"}),
            ],
            30,
        );
        w.codex(
            p,
            4,
            json!({}),
            &[
                codex_user("<environment_context>"),
                codex_user("Retry rule"),
            ],
            40,
        );
        w.codex(p, 5, json!({}), &[json!({"type": "event_msg", "payload": {"type": "user_message", "message": "Older form"}})], 50);
        let page = w.page(None, 50);
        let short: Vec<_> = page
            .sessions
            .iter()
            .map(|s| (s.title.as_deref().unwrap(), s.at, s.folder.clone().unwrap()))
            .collect();
        assert_eq!(
            short,
            [
                ("Older form", 50_000, p.clone()),
                ("Retry rule", 40_000, p.clone()),
                ("Mine", 30_000, p.join("web")),
                ("Made", 20_000, p.clone()),
                ("Fix", 10_000, p.clone()),
            ]
        );
        assert!(page.sessions.iter().all(|s| s.problem.is_none()));
        assert_eq!((page.next, page.problems), (None, vec![]));
    }

    #[test]
    fn a_session_has_the_branch_where_it_last_ran() {
        let w = World::new();
        let p = &w.project;
        let on = |branch: &str, text: &str| {
            let mut line = user(p, text);
            line["gitBranch"] = branch.into();
            line
        };
        w.claude(
            p,
            1,
            &[
                on("main", "a"),
                on("fix/retry", "it says \"gitBranch\":\"other\""),
            ],
            30,
        );
        w.claude(p, 2, &[on("HEAD", "a")], 20);
        w.codex(
            p,
            3,
            json!({"git": {"branch": "feat/x"}}),
            &[codex_user("a")],
            10,
        );
        w.codex(p, 4, json!({}), &[codex_user("a")], 5);
        let page = w.page(None, 50);
        let branches: Vec<_> = page.sessions.iter().map(|s| s.branch.as_deref()).collect();
        assert_eq!(branches, [Some("fix/retry"), None, Some("feat/x"), None]);
    }

    #[test]
    fn sessions_of_other_projects_of_agents_and_of_agentsi_are_not_here() {
        let w = World::new();
        let p = &w.project;
        // Claude Code gives these two folders the same start.
        let near = w.dir.path().join("my-app");
        w.claude(&near, 1, &[user(&near, "a")], 1);
        w.claude(p, 900, &[user(p, "of AgentSI")], 1);
        let mut print = user(p, "one question");
        print["entrypoint"] = "sdk-cli".into();
        w.claude(p, 3, &[print], 1);
        w.codex(&near, 4, json!({}), &[codex_user("a")], 1);
        w.codex(
            p,
            5,
            json!({"originator": "agentsi"}),
            &[codex_user("a")],
            1,
        );
        w.codex(
            p,
            6,
            json!({"source": {"subagent": "x"}}),
            &[codex_user("a")],
            1,
        );
        assert_eq!(w.page(None, 50), Page::default());
    }

    #[test]
    fn a_session_that_cannot_be_read_says_why() {
        let w = World::new();
        let p = &w.project;
        w.claude(p, 1, &[], 1);
        w.claude(&w.dir.path().join("my.app-old"), 6, &[], 1);
        w.claude(p, 2, &[json!("no message")], 2);
        w.claude(&p.join("old"), 3, &[user(&p.join("old"), "a")], 3);
        w.put(w.rollout(4, "jsonl"), "{broken", 4);
        w.put(w.rollout(5, "jsonl.zst"), "x", 5);
        for n in 10..20 {
            w.put(w.rollout(n, "jsonl"), "", 6);
        }
        let page = w.page(None, 50);
        let why: Vec<_> = page
            .sessions
            .iter()
            .map(|s| s.problem.as_deref().unwrap())
            .collect();
        assert!(why[0].starts_with("Its folder ") && why[0].ends_with("is not there any more."));
        assert_eq!(
            why[1..],
            [
                "Its file has no message that AgentSI can read.",
                "Its file is empty."
            ]
        );
        assert_eq!(page.problems.len(), PROBLEMS_MAX + 1);
        assert!(
            page.problems[0].contains(": Its file is empty."),
            "{:?}",
            page.problems
        );
        assert_eq!(
            page.problems[PROBLEMS_MAX],
            "AgentSI cannot read 7 more sessions of Codex."
        );
    }

    #[test]
    fn a_resume_is_a_copy_by_default() {
        let args = |p, same| resume_args(p, "id", same).join(" ");
        assert_eq!(
            args(ProviderId::Claude, false),
            "--resume id --fork-session"
        );
        assert_eq!(args(ProviderId::Claude, true), "--resume id");
        assert_eq!(args(ProviderId::Codex, false), "fork id");
        assert_eq!(args(ProviderId::Codex, true), "resume id");
    }

    #[test]
    fn thousands_of_sessions_give_a_page_fast_and_no_file_changes() {
        let w = World::new();
        let p = &w.project;
        let other = w.dir.path().join("other");
        for n in 0..3000 {
            w.codex(&other, n, json!({}), &[], u64::from(n));
        }
        for n in 3000..5000 {
            w.claude(p, n, &[user(p, "Hello")], u64::from(n));
        }
        w.codex(p, 5000, json!({}), &[codex_user("The oldest")], 1);
        let begun = Instant::now();
        let page = w.page(None, 50);
        let took = begun.elapsed();
        assert_eq!(page.sessions.len(), 50);
        assert_eq!(page.sessions[0].id, uuid(4999));
        // A debug build on a busy machine. It takes about 20 ms alone.
        assert!(took < Duration::from_secs(2), "{took:?}");
        let begun = Instant::now();
        let all = w.page(None, 5000);
        assert!(
            begun.elapsed() < Duration::from_secs(5),
            "{:?}",
            begun.elapsed()
        );
        assert_eq!(all.sessions.len(), 2001);
        assert_eq!(all.sessions[2000].title.as_deref(), Some("The oldest"));
        let next = w.page(page.next.as_ref(), 50);
        assert_eq!(next.sessions[0].id, uuid(4949));
        let found = find(
            &w.places,
            std::slice::from_ref(p),
            ProviderId::Codex,
            &uuid(5000),
        );
        assert_eq!(found.unwrap().title.as_deref(), Some("The oldest"));
        assert!(
            find(
                &w.places,
                std::slice::from_ref(p),
                ProviderId::Codex,
                &uuid(1)
            )
            .is_none()
        );
        for n in [1, 5000] {
            let at = std::fs::metadata(w.rollout(n, "jsonl"))
                .unwrap()
                .modified()
                .unwrap();
            assert_eq!(at, UNIX_EPOCH + Duration::from_secs(1));
        }
    }
}
